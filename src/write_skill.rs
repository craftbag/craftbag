//! Write one skill package directory and a quoted `SKILL.md`.
//!
//! Edits parse the frontmatter the same way [`crate::parse_skill`] does,
//! then render. They do not scan for a closing fence themselves.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::ParseError;
use crate::parse::{
    EmptyScalar, KeyFold, ScalarSlot, empty_scalar, frontmatter_parts, key_fold,
    normalize_skill_name, rejected_overlong_scalar, skill_names_equal, strip_yaml_inline_comment,
    unquoted_yaml_flow_collection, validate_skill_name, yaml_block_scalar_style,
    yaml_plain_scalar_needs_quotes,
};

/// Write `root/name/SKILL.md`.
///
/// `name` is always a double-quoted scalar, so `on` and `null` load as
/// text. `description` is quoted when the bare word would be a YAML
/// boolean or null, when it contains `#`, a quote, or a newline, or
/// when it is a block header, a flow collection, or has surrounding
/// space. Any other description stays plain, which is how
/// `craftbag new demo` writes its placeholder. An IO error names the path.
/// The name must pass [`validate_skill_name`] after NFKC. An NFKC-equal
/// directory in `root`, including an empty one, is
/// `skill already exists:` and that directory's path. The exact
/// directory this call would create still names `SKILL.md` when the
/// file is already there.
/// A host that already has a markdown body or a `user-invocable` value
/// passes them to [`write_skill_package_with`].
pub fn write_skill_package(root: &Path, name: &str, description: &str) -> Result<PathBuf, String> {
    write_skill_package_with(
        root,
        name,
        &SkillPackageWrite {
            description,
            body: None,
            user_invocable: None,
            replace: false,
            triggers: None,
            license: None,
            compatibility: None,
            metadata: None,
            allowed_tools: None,
            argument_hint: None,
            when_to_use: None,
            disable_model_invocation: None,
        },
    )
}

/// Markdown body and frontmatter fields for one package.
///
/// On create, `body: None` is still the placeholder (`# {name}` and
/// `Instructions for the agent.`) and `user_invocable: None` still omits
/// the key, which parses as true. `Some` writes `user-invocable`.
/// On replace, a field the caller did not set stays, and `body: None`
/// keeps the existing body. `false` still returns `skill already exists:`.
/// An update of one field uses the same quoting and keeps the other keys.
///
/// `triggers`, `license`, `compatibility`, `metadata`, `allowed_tools`,
/// `argument_hint`, `when_to_use`, and `disable_model_invocation` use
/// the same rule as `body`: `None` keeps the previous value on replace
/// and omits the key on create; `Some` writes it. An empty trigger slice
/// writes an empty trigger list, which parses as no triggers. It does
/// not keep the previous list. `Some` metadata replaces every top-level
/// metadata map. It does not merge leftover keys from the old file.
pub struct SkillPackageWrite<'a> {
    pub description: &'a str,
    pub body: Option<&'a str>,
    pub user_invocable: Option<bool>,
    pub replace: bool,
    pub triggers: Option<&'a [&'a str]>,
    pub license: Option<&'a str>,
    pub compatibility: Option<&'a str>,
    pub metadata: Option<&'a [(&'a str, &'a str)]>,
    pub allowed_tools: Option<&'a str>,
    pub argument_hint: Option<&'a str>,
    pub when_to_use: Option<&'a str>,
    pub disable_model_invocation: Option<bool>,
}

/// Write `root/name/SKILL.md` with a host body and invocation flag.
///
/// Quoting, the name check, and the NFKC sibling refusal match
/// [`write_skill_package`].
/// On replace, a field the caller did not set stays, and `body: None`
/// keeps the existing body. Each other optional field uses that same
/// rule: `None` keeps the previous value on replace and omits the key
/// on create; `Some` writes it. That still holds when the opening `---` has
/// a leading indent or a BOM that [`crate::parse_skill`] accepts. A file
/// with no frontmatter is still refused, and the file is not replaced.
/// A different NFKC sibling is still `skill already exists:`.
/// A description longer than 1024 characters, or a compatibility longer
/// than 500 characters, is refused with the same error as
/// [`crate::parse_skill`] and does not change the file.
pub fn write_skill_package_with(
    root: &Path,
    name: &str,
    spec: &SkillPackageWrite<'_>,
) -> Result<PathBuf, String> {
    let (name, package) = prepared_package(root, name)?;
    reject_empty_description(spec.description)?;
    reject_package_spec(spec)?;
    if let Some(existing) = existing_skill_file(&package) {
        if !spec.replace {
            return Err(format!("skill already exists: {}", show_path(&existing)));
        }
        if let Some(err) = skill_symlink_refused(root, &existing) {
            return Err(err);
        }
        let text = std::fs::read_to_string(&existing).map_err(|err| io_error(&existing, &err))?;
        if let Some(err) = rejected_overlong_scalar(&text) {
            return Err(err);
        }
        let body = rewrite_package_replace(&text, &name, spec)?;
        write_file_bytes(&existing, body.as_bytes())?;
        return Ok(existing);
    }
    let skill_md = package.join("SKILL.md");
    std::fs::create_dir_all(&package).map_err(|err| {
        // io::Error does not name the path. Windows reports AlreadyExists
        // (os error 183) when a parent component is a file. Unix reports
        // NotADirectory. Either way, name that file.
        if let Some(blocked) = file_blocking_create(&package) {
            return format!("not a directory: {}", show_path(&blocked));
        }
        io_error(&package, &err)
    })?;
    let body = render_skill_markdown(&name, spec)?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&skill_md);
    let file = match file {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(format!("skill already exists: {}", show_path(&skill_md)));
        }
        Err(err) => return Err(io_error(&skill_md, &err)),
    };
    commit_new_file(file, &skill_md, body.as_bytes())?;
    Ok(skill_md)
}

/// Replace one frontmatter field in an existing `SKILL.md`.
///
/// String fields are `description`, `license`, `compatibility`,
/// `allowed-tools`, `argument-hint`, and `when-to-use`. Quoting matches
/// [`write_skill_package`]. A block header, a flow collection, and
/// surrounding space are quoted the same way as `#`, so `parse_skill`
/// returns the string the caller passed. `user-invocable` and
/// `disable-model-invocation` take `true` or `false` and leave the other
/// keys and the body in place.
/// An indented or BOM-prefixed opening `---` is kept, the same way
/// [`write_skill_package_with`] keeps it with `replace: true`. A missing
/// close is still `missing YAML frontmatter`.
/// A different NFKC sibling is still `skill already exists:`.
/// For an in-memory buffer, use [`rewrite_frontmatter_field`] /
/// [`rewrite_metadata_key`]. The on-disk setters stay for a package directory.
pub fn set_skill_frontmatter_field(
    root: &Path,
    name: &str,
    field: &str,
    value: &str,
) -> Result<PathBuf, String> {
    frontmatter_assignment(field, value)?;
    if field == "description" {
        reject_empty_description(value)?;
    }
    if let Some(err) = over_long_scalar(field, value) {
        return Err(err);
    }
    let (_name, package) = prepared_package(root, name)?;
    let Some(path) = existing_skill_file(&package) else {
        return Err(format!("no SKILL.md: {}", show_path(&package)));
    };
    if let Some(err) = skill_symlink_refused(root, &path) {
        return Err(err);
    }
    let text = std::fs::read_to_string(&path).map_err(|err| io_error(&path, &err))?;
    if let Some(err) = rejected_overlong_scalar(&text) {
        return Err(err);
    }
    let updated = rewrite_frontmatter_field(&text, field, value)?;
    write_file_bytes(&path, updated.as_bytes())?;
    Ok(path)
}

/// Set one string key inside the `metadata` map of an existing `SKILL.md`.
///
/// Quoting matches a description. Other metadata keys and the body stay.
/// An indented or BOM-prefixed opening `---` is kept. A missing close is
/// still `missing YAML frontmatter`.
/// A different NFKC sibling is still `skill already exists:`.
pub fn set_skill_metadata_field(
    root: &Path,
    name: &str,
    key: &str,
    value: &str,
) -> Result<PathBuf, String> {
    metadata_key_ok(key)?;
    let (_name, package) = prepared_package(root, name)?;
    let Some(path) = existing_skill_file(&package) else {
        return Err(format!("no SKILL.md: {}", show_path(&package)));
    };
    if let Some(err) = skill_symlink_refused(root, &path) {
        return Err(err);
    }
    let text = std::fs::read_to_string(&path).map_err(|err| io_error(&path, &err))?;
    if let Some(err) = rejected_overlong_scalar(&text) {
        return Err(err);
    }
    let updated = rewrite_metadata_key(&text, key, value)?;
    write_file_bytes(&path, updated.as_bytes())?;
    Ok(path)
}

/// Replace the `triggers` sequence on an existing `SKILL.md`.
///
/// It replaces the `triggers` sequence, quotes each item the way a
/// description is quoted, and leaves the other keys and the body in place.
/// An empty item is kept as one trigger, including the quoted form `- ""`.
/// An indented or BOM-prefixed opening `---` is kept. A missing close is
/// still `missing YAML frontmatter`.
/// A different NFKC sibling is still `skill already exists:`.
pub fn set_skill_triggers(root: &Path, name: &str, triggers: &[&str]) -> Result<PathBuf, String> {
    let (_name, package) = prepared_package(root, name)?;
    let Some(path) = existing_skill_file(&package) else {
        return Err(format!("no SKILL.md: {}", show_path(&package)));
    };
    if let Some(err) = skill_symlink_refused(root, &path) {
        return Err(err);
    }
    let text = std::fs::read_to_string(&path).map_err(|err| io_error(&path, &err))?;
    if let Some(err) = rejected_overlong_scalar(&text) {
        return Err(err);
    }
    let updated = rewrite_triggers(&text, triggers)?;
    write_file_bytes(&path, updated.as_bytes())?;
    Ok(path)
}

fn reject_package_spec(spec: &SkillPackageWrite<'_>) -> Result<(), String> {
    if let Some(err) = over_long_scalar("description", spec.description) {
        return Err(err);
    }
    if let Some(compatibility) = spec.compatibility {
        if let Some(err) = over_long_scalar("compatibility", compatibility) {
            return Err(err);
        }
    }
    if let Some(pairs) = spec.metadata {
        for (key, _) in pairs {
            metadata_key_ok(key)?;
        }
    }
    Ok(())
}

fn reject_empty_description(value: &str) -> Result<(), String> {
    if !value.is_empty() {
        return Ok(());
    }
    match empty_scalar(ScalarSlot::Description) {
        EmptyScalar::Reject(detail) => Err(detail.to_owned()),
        EmptyScalar::Quote => Err("description value is empty".to_owned()),
    }
}

fn over_long_scalar(field: &str, value: &str) -> Option<String> {
    let max = match field {
        "description" => crate::SKILL_DESCRIPTION_MAX_CHARS,
        "compatibility" => crate::SKILL_COMPATIBILITY_MAX_CHARS,
        _ => return None,
    };
    if value.chars().count() > max {
        Some(format!("{field} exceeds {max} characters"))
    } else {
        None
    }
}

fn render_trigger_scalar(value: &str) -> String {
    let flow_break = value
        .chars()
        .any(|ch| matches!(ch, ',' | ':' | '[' | ']' | '{' | '}'));
    if value.is_empty() {
        match empty_scalar(ScalarSlot::TriggerItem) {
            EmptyScalar::Quote => return quote_yaml_double(value),
            EmptyScalar::Reject(_) => {}
        }
    }
    if description_needs_quotes(value) || flow_break || value.trim() != value {
        quote_yaml_double(value)
    } else {
        value.to_owned()
    }
}

fn render_triggers_block(items: &[&str], ending: &str) -> String {
    let mut out = String::from("triggers:");
    for item in items {
        out.push_str(ending);
        out.push_str("  - ");
        out.push_str(&render_trigger_scalar(item));
    }
    out
}

fn render_skill_markdown(name: &str, file: &SkillPackageWrite<'_>) -> Result<String, String> {
    let name_yaml = quote_yaml_double(name);
    let description_yaml = if description_needs_quotes(file.description) {
        quote_yaml_double(file.description)
    } else {
        file.description.to_owned()
    };
    let mut out = format!("---\nname: {name_yaml}\ndescription: {description_yaml}\n");
    if let Some(flag) = file.user_invocable {
        out.push_str(if flag {
            "user-invocable: true\n"
        } else {
            "user-invocable: false\n"
        });
    }
    out.push_str("---\n\n");
    match file.body {
        Some(body) => {
            out.push_str(body);
            if !body.ends_with('\n') {
                out.push('\n');
            }
        }
        None => out.push_str(&format!("# {name}\n\nInstructions for the agent.\n")),
    }
    edit_document(&out, |doc| apply_optional_package_fields(doc, file))
}

fn apply_optional_package_fields(
    doc: &mut FmDoc,
    spec: &SkillPackageWrite<'_>,
) -> Result<(), String> {
    if let Some(triggers) = spec.triggers {
        let ending = doc.ending.clone();
        let block = render_triggers_block(triggers, &ending);
        assign_field(doc, "triggers", ["triggers", "triggers"], |_| block.clone());
    }
    if let Some(license) = spec.license {
        assign_field(doc, "license", ["license", "license"], |key| {
            render_field_line(key, license)
        });
    }
    if let Some(compatibility) = spec.compatibility {
        assign_field(
            doc,
            "compatibility",
            ["compatibility", "compatibility"],
            |key| render_field_line(key, compatibility),
        );
    }
    if let Some(tools) = spec.allowed_tools {
        assign_field(
            doc,
            "allowed-tools",
            ["allowed-tools", "allowed_tools"],
            |key| render_field_line(key, tools),
        );
    }
    if let Some(hint) = spec.argument_hint {
        assign_field(
            doc,
            "argument-hint",
            ["argument-hint", "argument_hint"],
            |key| render_field_line(key, hint),
        );
    }
    if let Some(when) = spec.when_to_use {
        assign_field(doc, "when-to-use", ["when-to-use", "when_to_use"], |key| {
            render_field_line(key, when)
        });
    }
    if let Some(flag) = spec.disable_model_invocation {
        assign_field(
            doc,
            "disable-model-invocation",
            ["disable-model-invocation", "disable_model_invocation"],
            |key| render_bool_line(key, flag),
        );
    }
    if let Some(pairs) = spec.metadata {
        replace_metadata_map(doc, pairs)?;
    }
    Ok(())
}

fn replace_metadata_map(doc: &mut FmDoc, pairs: &[(&str, &str)]) -> Result<(), String> {
    let ending = doc.ending.clone();
    let raw = render_metadata_map(pairs, &ending);
    let mut kept = Vec::new();
    let mut inserted = false;
    for chunk in doc.entries.drain(..) {
        if chunk.key.as_deref() == Some("metadata") {
            if !inserted {
                kept.push(FmChunk {
                    key: Some("metadata".to_owned()),
                    raw: raw.clone(),
                });
                inserted = true;
            }
        } else {
            kept.push(chunk);
        }
    }
    if !inserted {
        kept.push(FmChunk {
            key: Some("metadata".to_owned()),
            raw,
        });
    }
    doc.entries = kept;
    Ok(())
}

fn render_metadata_map(pairs: &[(&str, &str)], ending: &str) -> String {
    if pairs.is_empty() {
        return format!("metadata: {{}}{ending}");
    }
    let mut raw = String::from("metadata:");
    raw.push_str(ending);
    for (key, value) in pairs {
        raw.push_str("  ");
        raw.push_str(&render_metadata_field_line(key, value));
        raw.push_str(ending);
    }
    raw
}

fn description_needs_quotes(value: &str) -> bool {
    yaml_plain_scalar_needs_quotes(value)
        || value
            .chars()
            .any(|c| matches!(c, '#' | '"' | '\'' | '\n' | '\r') || yaml_unicode_line_break(c))
        || yaml_block_scalar_style(value).is_some()
        || unquoted_yaml_flow_collection(value)
        || value.trim() != value
}

fn yaml_unicode_line_break(c: char) -> bool {
    matches!(c, '\u{0085}' | '\u{2028}' | '\u{2029}')
}

fn quote_yaml_double(raw: &str) -> String {
    let mut out = String::from("\"");
    for c in raw.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{0085}' => out.push_str("\\u0085"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn prepared_package(root: &Path, name: &str) -> Result<(String, PathBuf), String> {
    let name = normalize_skill_name(name);
    match validate_skill_name(&name) {
        Ok(()) => {}
        Err(ParseError::InvalidYaml(msg)) => return Err(msg),
        Err(err) => return Err(err.to_string()),
    }
    let package = root.join(&name);
    if let Some(err) = package_symlink_escapes(root, &package) {
        return Err(err);
    }
    if let Some(sibling) = existing_nfkc_sibling(root, &name)? {
        return Err(format!("skill already exists: {}", show_path(&sibling)));
    }
    Ok((name, package))
}

fn existing_skill_file(package: &Path) -> Option<PathBuf> {
    let skill_md = package.join("SKILL.md");
    if skill_md.exists() {
        return Some(skill_md);
    }
    let skill_md_lower = package.join("skill.md");
    if skill_md_lower.exists() {
        return Some(skill_md_lower);
    }
    None
}

/// A `SKILL.md` symlink whose target is outside the collection root
/// would make a replace write that target. A dangling link fails closed.
fn skill_symlink_refused(root: &Path, path: &Path) -> Option<String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            return Some(io_error(path, &err));
        }
        Err(_) => return None,
    };
    if !meta.file_type().is_symlink() {
        return None;
    }
    let Some(root_c) = root.canonicalize().ok() else {
        return Some(format!(
            "package directory escapes collection root: {}",
            show_path(path)
        ));
    };
    let Some(target) = path.canonicalize().ok() else {
        return Some(format!("dangling symlink: {}", show_path(path)));
    };
    if target.starts_with(&root_c) {
        return None;
    }
    Some(format!(
        "package directory escapes collection root: {}",
        show_path(path)
    ))
}

fn write_file_bytes(path: &Path, body: &[u8]) -> Result<(), String> {
    let previous = match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(io_error(path, &err)),
    };
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .map_err(|err| io_error(path, &err))?;
    if let Err(err) = file.write_all(body) {
        drop(file);
        if let Some(prev) = previous {
            let _ = std::fs::write(path, prev);
        } else {
            let _ = std::fs::remove_file(path);
        }
        return Err(io_error(path, &err));
    }
    Ok(())
}

fn string_field_aliases(field: &str) -> Result<[&str; 2], String> {
    match field {
        "description" => Ok(["description", "description"]),
        "license" => Ok(["license", "license"]),
        "compatibility" => Ok(["compatibility", "compatibility"]),
        "allowed-tools" | "allowed_tools" => Ok(["allowed-tools", "allowed_tools"]),
        "argument-hint" | "argument_hint" => Ok(["argument-hint", "argument_hint"]),
        "when-to-use" | "when_to_use" => Ok(["when-to-use", "when_to_use"]),
        _ => Err(format!("unknown frontmatter field: {}", show_token(field))),
    }
}

fn insert_field_name(field: &str) -> &str {
    match field {
        "allowed_tools" => "allowed-tools",
        "argument_hint" => "argument-hint",
        "when_to_use" => "when-to-use",
        "user_invocable" => "user-invocable",
        "disable_model_invocation" => "disable-model-invocation",
        other => other,
    }
}

fn bool_field_aliases(field: &str) -> Result<[&str; 2], String> {
    match field {
        "user-invocable" | "user_invocable" => Ok(["user-invocable", "user_invocable"]),
        "disable-model-invocation" | "disable_model_invocation" => {
            Ok(["disable-model-invocation", "disable_model_invocation"])
        }
        _ => Err(format!("unknown frontmatter field: {}", show_token(field))),
    }
}

fn require_flag_word(field: &str, value: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("{}: expected true or false", show_token(field))),
    }
}

fn frontmatter_assignment<'a>(
    field: &'a str,
    value: &str,
) -> Result<([&'a str; 2], Option<bool>), String> {
    match string_field_aliases(field) {
        Ok(aliases) => Ok((aliases, None)),
        Err(_) => {
            let aliases = bool_field_aliases(field)?;
            Ok((aliases, Some(require_flag_word(field, value)?)))
        }
    }
}

fn render_bool_line(key: &str, value: bool) -> String {
    format!("{key}: {}", if value { "true" } else { "false" })
}

fn render_field_line(key: &str, value: &str) -> String {
    let rendered = if description_needs_quotes(value) {
        quote_yaml_double(value)
    } else {
        value.to_owned()
    };
    format!("{key}: {rendered}")
}

struct FmChunk {
    key: Option<String>,
    raw: String,
}

struct FmDoc {
    prefix: String,
    opening: String,
    entries: Vec<FmChunk>,
    closing: String,
    rest: String,
    ending: String,
}

impl FmDoc {
    fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&self.prefix);
        out.push_str(&self.opening);
        for chunk in &self.entries {
            out.push_str(&chunk.raw);
        }
        out.push_str(&self.closing);
        out.push_str(&self.rest);
        out
    }
}

fn parse_doc(content: &str) -> Result<FmDoc, String> {
    let Some(parts) = frontmatter_parts(content) else {
        return Err("missing YAML frontmatter".to_owned());
    };
    let ending = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    Ok(FmDoc {
        prefix: parts.prefix.to_owned(),
        opening: parts.opening.to_owned(),
        entries: chunks_from_yaml(parts.yaml),
        closing: parts.closing.to_owned(),
        rest: parts.rest.to_owned(),
        ending: ending.to_owned(),
    })
}

fn chunks_from_yaml(yaml: &str) -> Vec<FmChunk> {
    let lines = split_kept_lines(yaml);
    let mut chunks = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let (text, full) = lines[index];
        if let Some(key) = top_level_field_key(text) {
            let end = skip_field_tail(&lines, index + 1);
            chunks.push(FmChunk {
                key: Some(key.to_owned()),
                raw: join_full_lines(&lines[index..end]),
            });
            index = end;
        } else {
            chunks.push(FmChunk {
                key: None,
                raw: full.to_owned(),
            });
            index += 1;
        }
    }
    chunks
}

fn join_full_lines(lines: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (_, full) in lines {
        out.push_str(full);
    }
    out
}

fn edit_document(
    content: &str,
    edit: impl FnOnce(&mut FmDoc) -> Result<(), String>,
) -> Result<String, String> {
    let mut doc = parse_doc(content)?;
    edit(&mut doc)?;
    Ok(doc.render())
}

fn assign_field(
    doc: &mut FmDoc,
    field: &str,
    aliases: [&str; 2],
    line_for: impl Fn(&str) -> String,
) {
    if key_fold(field) == Some(KeyFold::MergeMap) {
        return;
    }
    let ending = doc.ending.clone();
    let mut replaced = false;
    for chunk in &mut doc.entries {
        let key = match &chunk.key {
            Some(key) => key.clone(),
            None => continue,
        };
        if !aliases.contains(&key.as_str()) {
            continue;
        }
        let line = line_for(&key);
        chunk.raw = format!("{line}{ending}");
        replaced = true;
    }
    if !replaced {
        let key = insert_field_name(field).to_owned();
        let line = line_for(&key);
        doc.entries.push(FmChunk {
            key: Some(key),
            raw: format!("{line}{ending}"),
        });
    }
}

fn assign_body(doc: &mut FmDoc, body: &str) {
    let mut rest = String::new();
    rest.push_str(&doc.ending);
    rest.push_str(body);
    if !body.ends_with('\n') {
        rest.push_str(&doc.ending);
    }
    doc.rest = rest;
}

/// Replace one frontmatter field in a markdown string.
///
/// Other keys and the body stay. An indented or BOM opening fence is kept.
/// A missing close is `missing YAML frontmatter` and the input is not rewritten.
/// This is the in-memory form of [`set_skill_frontmatter_field`].
pub fn rewrite_frontmatter_field(
    content: &str,
    field: &str,
    value: &str,
) -> Result<String, String> {
    if field == "description" {
        reject_empty_description(value)?;
    }
    let (aliases, parsed_flag) = frontmatter_assignment(field, value)?;
    edit_document(content, |doc| {
        assign_field(doc, field, aliases, |key| match parsed_flag {
            Some(flag) => render_bool_line(key, flag),
            None => render_field_line(key, value),
        });
        Ok(())
    })
}

/// Replace the `triggers` sequence in a markdown string.
///
/// This is the in-memory form of [`set_skill_triggers`]. An empty item is
/// kept. Other keys and the body stay. A missing close is
/// `missing YAML frontmatter` and the input is not rewritten.
pub fn rewrite_triggers(content: &str, triggers: &[&str]) -> Result<String, String> {
    edit_document(content, |doc| {
        let ending = doc.ending.clone();
        let block = render_triggers_block(triggers, &ending);
        assign_field(doc, "triggers", ["triggers", "triggers"], |_| block.clone());
        Ok(())
    })
}

/// In-memory form of [`write_skill_package_with`] with `replace: true`.
///
/// `body: None` keeps the body. `user_invocable: None` leaves that key
/// unset. The other optional fields use that same rule. A missing close
/// is `missing YAML frontmatter` and does not invent a document.
pub fn rewrite_package_replace(
    content: &str,
    name: &str,
    spec: &SkillPackageWrite<'_>,
) -> Result<String, String> {
    reject_empty_description(spec.description)?;
    reject_package_spec(spec)?;
    edit_document(content, |doc| {
        let quoted_name = quote_yaml_double(name);
        assign_field(doc, "name", ["name", "name"], |_| {
            format!("name: {quoted_name}")
        });
        let description = spec.description;
        assign_field(doc, "description", ["description", "description"], |key| {
            render_field_line(key, description)
        });
        if let Some(flag) = spec.user_invocable {
            assign_field(
                doc,
                "user-invocable",
                ["user-invocable", "user_invocable"],
                |key| render_bool_line(key, flag),
            );
        }
        if let Some(body) = spec.body {
            assign_body(doc, body);
        }
        apply_optional_package_fields(doc, spec)
    })
}

/// Quote unquoted YAML 1.1 boolean and null words on scalar fields.
///
/// Fields: `name`, `description`, `license`, `compatibility`,
/// `allowed-tools`, `argument-hint`, `when-to-use`, and string values
/// inside `metadata`. A value that is already quoted stays. `triggers`
/// is left alone. A missing close is [`ParseError::MissingFrontmatter`]
/// (`missing YAML frontmatter`) and the input is not rewritten.
pub fn quote_plain_scalars(content: &str) -> Result<String, ParseError> {
    let mut doc = match parse_doc(content) {
        Ok(doc) => doc,
        Err(msg) if msg == "missing YAML frontmatter" => {
            return Err(ParseError::MissingFrontmatter);
        }
        Err(msg) => return Err(ParseError::InvalidYaml(msg)),
    };
    let mut changed = false;
    for chunk in &mut doc.entries {
        let Some(key) = chunk.key.clone() else {
            continue;
        };
        if key == "triggers" {
            continue;
        }
        let next = if key == "metadata" {
            quote_metadata_chunk(&chunk.raw).map_err(ParseError::InvalidYaml)?
        } else if scalar_quote_field(&key) {
            quote_scalar_chunk(&chunk.raw).unwrap_or_else(|| chunk.raw.clone())
        } else {
            continue;
        };
        if next != chunk.raw {
            changed = true;
            chunk.raw = next;
        }
    }
    if !changed {
        return Ok(content.to_owned());
    }
    Ok(doc.render())
}

fn scalar_quote_field(key: &str) -> bool {
    matches!(
        key,
        "name"
            | "description"
            | "license"
            | "compatibility"
            | "allowed-tools"
            | "allowed_tools"
            | "argument-hint"
            | "argument_hint"
            | "when-to-use"
            | "when_to_use"
    )
}

fn quote_scalar_chunk(raw: &str) -> Option<String> {
    let lines = split_kept_lines(raw);
    if lines.len() != 1 {
        return None;
    }
    let (text, full) = lines[0];
    let quoted = quote_plain_line(text)?;
    let mut out = quoted;
    out.push_str(line_ending(full, "\n"));
    Some(out)
}

fn inline_comment_tail(rest: &str) -> &str {
    let trimmed = rest.trim();
    let value = strip_yaml_inline_comment(trimmed);
    match trimmed.get(value.len()..) {
        Some(tail) => tail.trim(),
        None => "",
    }
}

fn quote_plain_line(text: &str) -> Option<String> {
    let trimmed = text.trim().trim_start_matches('\u{feff}');
    let (key, rest) = trimmed.split_once(':')?;
    let raw_value = strip_yaml_inline_comment(rest);
    if raw_value.is_empty() || yaml_block_scalar_style(raw_value).is_some() {
        return None;
    }
    if !yaml_plain_scalar_needs_quotes(raw_value) {
        return None;
    }
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    let mut line = format!("{key}: {}", quote_yaml_double(raw_value.trim()));
    let comment = inline_comment_tail(rest);
    if !comment.is_empty() {
        line.push(' ');
        line.push_str(comment);
    }
    Some(line)
}

fn quote_metadata_chunk(raw: &str) -> Result<String, String> {
    let lines = split_kept_lines(raw);
    if lines.is_empty() {
        return Ok(raw.to_owned());
    }
    let (text, full) = lines[0];
    let inline = metadata_inline_value(text);
    if inline.starts_with('{') {
        let rewritten = quote_flow_metadata_line(text)?;
        if rewritten == text {
            return Ok(raw.to_owned());
        }
        let mut out = rewritten;
        out.push_str(line_ending(full, "\n"));
        for (_, rest) in lines.iter().skip(1) {
            out.push_str(rest);
        }
        return Ok(out);
    }
    if !inline.is_empty() {
        return Ok(raw.to_owned());
    }
    let mut out = String::new();
    out.push_str(full);
    let body = &lines[1..];
    let key_indent = first_metadata_key_indent(body);
    let mut changed = false;
    let mut index = 0;
    while index < body.len() {
        let (line_text, line_full) = body[index];
        let at_map_indent = indented_field_key(line_text).is_some()
            && key_indent.is_some_and(|indent| indent_width(line_text) == indent);
        if at_map_indent && opens_block_scalar(body, index) {
            let end = skip_deeper_than(body, index + 1, indent_width(line_text));
            for (_, kept) in body.iter().take(end).skip(index) {
                out.push_str(kept);
            }
            index = end;
            continue;
        }
        if at_map_indent {
            if let Some(quoted) = quote_metadata_value_line(line_text) {
                changed = true;
                out.push_str(&quoted);
                out.push_str(line_ending(line_full, "\n"));
                index += 1;
                continue;
            }
        }
        out.push_str(line_full);
        index += 1;
    }
    if !changed {
        return Ok(raw.to_owned());
    }
    Ok(out)
}

fn quote_metadata_value_line(text: &str) -> Option<String> {
    if !line_is_indented(text) {
        return None;
    }
    let indent = leading_ws(text);
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('-') {
        return None;
    }
    let (key, rest) = trimmed.split_once(':')?;
    let raw_value = strip_yaml_inline_comment(rest);
    if raw_value.is_empty() || yaml_block_scalar_style(raw_value).is_some() {
        return None;
    }
    if !yaml_plain_scalar_needs_quotes(raw_value) {
        return None;
    }
    let key = plain_metadata_key(key.trim());
    let mut line = format!("{indent}{key}: {}", quote_yaml_double(raw_value.trim()));
    let comment = inline_comment_tail(rest);
    if !comment.is_empty() {
        line.push(' ');
        line.push_str(comment);
    }
    Some(line)
}

fn quote_flow_metadata_line(text: &str) -> Result<String, String> {
    let trimmed = text.trim().trim_start_matches('\u{feff}');
    let Some((_, rest)) = trimmed.split_once(':') else {
        return Err("metadata must be a map".to_owned());
    };
    let (value, comment) = flow_value_and_comment(rest);
    let Some(inner) = value
        .strip_prefix('{')
        .and_then(|body| body.strip_suffix('}'))
    else {
        return Err("metadata must be a map".to_owned());
    };
    let Some(pairs) = split_flow_pairs(inner) else {
        return Err("metadata must be a map".to_owned());
    };
    let mut changed = false;
    let mut kept = Vec::new();
    for pair in pairs {
        let Some((pair_key, pair_value)) = pair.split_once(':') else {
            return Err("metadata must be a map".to_owned());
        };
        let raw_value = pair_value.trim();
        if yaml_plain_scalar_needs_quotes(raw_value) {
            changed = true;
            kept.push(format!(
                "{}: {}",
                pair_key.trim(),
                quote_yaml_double(raw_value)
            ));
        } else {
            kept.push(pair.trim().to_owned());
        }
    }
    if !changed {
        return Ok(text.to_owned());
    }
    Ok(finish_flow_line(&kept.join(", "), comment))
}

fn flow_value_and_comment(rest: &str) -> (&str, &str) {
    let trimmed = rest.trim();
    let value = strip_yaml_inline_comment(trimmed);
    let comment = match trimmed.get(value.len()..) {
        Some(tail) => tail.trim(),
        None => "",
    };
    (value, comment)
}

fn finish_flow_line(inner: &str, comment: &str) -> String {
    let mut out = format!("metadata: {{{inner}}}");
    if !comment.is_empty() {
        out.push(' ');
        out.push_str(comment);
    }
    out
}

fn metadata_key_ok(key: &str) -> Result<(), String> {
    if key.is_empty()
        || key.chars().any(char::is_whitespace)
        || key.contains(':')
        || key.contains('{')
        || key.contains('}')
    {
        return Err(format!(
            "metadata key must be one token: {}",
            show_token(key)
        ));
    }
    Ok(())
}

/// Set one string key inside the `metadata` map of a markdown string.
///
/// Other metadata keys and the body stay. An indented or BOM opening
/// fence is kept. A missing close is `missing YAML frontmatter`.
/// This is the in-memory form of [`set_skill_metadata_field`].
pub fn rewrite_metadata_key(content: &str, key: &str, value: &str) -> Result<String, String> {
    metadata_key_ok(key)?;
    edit_document(content, |doc| assign_metadata(doc, key, value))
}

fn assign_metadata(doc: &mut FmDoc, key: &str, value: &str) -> Result<(), String> {
    if key_fold("metadata") != Some(KeyFold::MergeMap) {
        return Err("metadata must be a map".to_owned());
    }
    let ending = doc.ending.clone();
    let mut replaced = false;
    for chunk in &mut doc.entries {
        if chunk.key.as_deref() != Some("metadata") {
            continue;
        }
        chunk.raw = rewrite_metadata_chunk(&chunk.raw, key, value, &ending)?;
        replaced = true;
    }
    if replaced {
        return Ok(());
    }
    let mut raw = String::from("metadata:");
    raw.push_str(&ending);
    raw.push_str("  ");
    raw.push_str(&render_metadata_field_line(key, value));
    raw.push_str(&ending);
    doc.entries.push(FmChunk {
        key: Some("metadata".to_owned()),
        raw,
    });
    Ok(())
}

fn rewrite_metadata_chunk(
    raw: &str,
    key: &str,
    value: &str,
    ending: &str,
) -> Result<String, String> {
    let lines = split_kept_lines(raw);
    if lines.is_empty() {
        return Err("metadata must be a map".to_owned());
    }
    let (text, full) = lines[0];
    let inline = metadata_inline_value(text);
    if inline.is_empty() {
        let block = rewrite_metadata_block(&lines[1..], key, value, ending)?;
        let mut out = String::new();
        out.push_str(full);
        out.push_str(&block);
        return Ok(out);
    }
    if inline.starts_with('{') {
        let rewritten = rewrite_flow_metadata_line(text, key, value)?;
        let mut out = rewritten;
        out.push_str(line_ending(full, ending));
        for (_, rest) in lines.iter().skip(1) {
            out.push_str(rest);
        }
        return Ok(out);
    }
    Err("metadata must be a map".to_owned())
}

fn metadata_inline_value(text: &str) -> &str {
    let trimmed = text.trim().trim_start_matches('\u{feff}');
    let Some((_, rest)) = trimmed.split_once(':') else {
        return "";
    };
    let rest = rest.trim();
    if rest.is_empty() || rest.starts_with('#') {
        return "";
    }
    rest
}

fn first_metadata_key_indent(lines: &[(&str, &str)]) -> Option<usize> {
    for (text, _) in lines {
        if indented_field_key(text).is_some() {
            return Some(indent_width(text));
        }
    }
    None
}

fn opens_block_scalar(lines: &[(&str, &str)], index: usize) -> bool {
    let text = lines[index].0;
    let trimmed = text.trim().trim_start_matches('\u{feff}');
    let Some((_, rest)) = trimmed.split_once(':') else {
        return false;
    };
    let raw = strip_yaml_inline_comment(rest);
    if yaml_block_scalar_style(raw).is_some() {
        return true;
    }
    if !raw.trim().is_empty() {
        return false;
    }
    let key_indent = indent_width(text);
    let mut next = index + 1;
    while next < lines.len() {
        let peek = lines[next].0;
        let peek_trimmed = peek.trim();
        if peek_trimmed.is_empty() || peek_trimmed.starts_with('#') {
            next += 1;
            continue;
        }
        if indent_width(peek) <= key_indent {
            return false;
        }
        return yaml_block_scalar_style(strip_yaml_inline_comment(peek_trimmed)).is_some();
    }
    false
}

fn rewrite_metadata_block(
    lines: &[(&str, &str)],
    key: &str,
    value: &str,
    ending: &str,
) -> Result<String, String> {
    let mut out = String::new();
    let mut replaced = false;
    let mut sibling_indent = "  ".to_owned();
    let key_indent = first_metadata_key_indent(lines);
    let mut index = 0;
    while index < lines.len() {
        let (text, full) = lines[index];
        let at_map_indent = indented_field_key(text).is_some()
            && key_indent.is_some_and(|indent| indent_width(text) == indent);
        if at_map_indent {
            let found = indented_field_key(text).unwrap_or("");
            if plain_metadata_key(found) == key {
                sibling_indent = leading_ws(text).to_owned();
                out.push_str(&sibling_indent);
                out.push_str(&render_metadata_field_line(key, value));
                out.push_str(line_ending(full, ending));
                replaced = true;
                index = skip_deeper_than(lines, index + 1, indent_width(text));
                continue;
            }
            sibling_indent = leading_ws(text).to_owned();
            if opens_block_scalar(lines, index) {
                let end = skip_deeper_than(lines, index + 1, indent_width(text));
                for (_, kept) in lines.iter().take(end).skip(index) {
                    out.push_str(kept);
                }
                index = end;
                continue;
            }
        }
        out.push_str(full);
        index += 1;
    }
    if !replaced {
        out.push_str(&sibling_indent);
        out.push_str(&render_metadata_field_line(key, value));
        out.push_str(ending);
    }
    Ok(out)
}

fn render_metadata_field_line(key: &str, value: &str) -> String {
    if value.is_empty() {
        match empty_scalar(ScalarSlot::MetadataValue) {
            EmptyScalar::Quote => return format!("{key}: {}", quote_yaml_double(value)),
            EmptyScalar::Reject(_) => {}
        }
    }
    render_field_line(key, value)
}

fn flow_metadata_value(value: &str) -> String {
    if value.is_empty() {
        match empty_scalar(ScalarSlot::MetadataValue) {
            EmptyScalar::Quote => return quote_yaml_double(value),
            EmptyScalar::Reject(_) => {}
        }
    }
    let flow_break = value
        .chars()
        .any(|ch| matches!(ch, ',' | '[' | ']' | '{' | '}' | ':'));
    if description_needs_quotes(value) || flow_break || value.trim() != value {
        quote_yaml_double(value)
    } else {
        value.to_owned()
    }
}

fn rewrite_flow_metadata_line(text: &str, key: &str, value: &str) -> Result<String, String> {
    let trimmed = text.trim().trim_start_matches('\u{feff}');
    let Some((_, rest)) = trimmed.split_once(':') else {
        return Err("metadata must be a map".to_owned());
    };
    let (flow, comment) = flow_value_and_comment(rest);
    let Some(inner) = flow
        .strip_prefix('{')
        .and_then(|body| body.strip_suffix('}'))
    else {
        return Err("metadata must be a map".to_owned());
    };
    let Some(pairs) = split_flow_pairs(inner) else {
        return Err("metadata must be a map".to_owned());
    };
    let rendered = format!("{key}: {}", flow_metadata_value(value));
    let mut kept: Vec<String> = Vec::new();
    let mut found = false;
    for pair in pairs {
        let Some((pair_key, _)) = pair.split_once(':') else {
            return Err("metadata must be a map".to_owned());
        };
        if plain_metadata_key(pair_key.trim()) == key {
            kept.push(rendered.clone());
            found = true;
        } else {
            kept.push(pair.trim().to_owned());
        }
    }
    if !found {
        kept.push(rendered);
    }
    Ok(finish_flow_line(&kept.join(", "), comment))
}

fn split_flow_pairs(inner: &str) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut escape = false;
    let mut depth = 0;
    for (index, ch) in inner.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if in_double && ch == '\\' {
            escape = true;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if in_single || in_double {
            continue;
        }
        if ch == '{' || ch == '[' {
            depth += 1;
            continue;
        }
        if ch == '}' || ch == ']' {
            if depth == 0 {
                return None;
            }
            depth -= 1;
            continue;
        }
        if ch == ',' && depth == 0 {
            parts.push(inner[start..index].trim());
            start = index + ch.len_utf8();
        }
    }
    if in_single || in_double || depth != 0 {
        return None;
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts.retain(|part| !part.is_empty());
    Some(parts)
}

fn indented_field_key(text: &str) -> Option<&str> {
    if !line_is_indented(text) {
        return None;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('-') {
        return None;
    }
    let (key, _) = trimmed.split_once(':')?;
    let key = key.trim();
    if key.is_empty() || key.chars().any(char::is_whitespace) {
        return None;
    }
    Some(key)
}

fn plain_metadata_key(key: &str) -> &str {
    let trimmed = key.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        return &trimmed[1..trimmed.len() - 1];
    }
    trimmed
}

fn leading_ws(text: &str) -> &str {
    let end = text
        .char_indices()
        .find(|(_, ch)| !ch.is_whitespace())
        .map(|(index, _)| index)
        .unwrap_or(text.len());
    &text[..end]
}

fn indent_width(text: &str) -> usize {
    text.chars().take_while(|ch| ch.is_whitespace()).count()
}

fn skip_deeper_than(lines: &[(&str, &str)], start: usize, key_indent: usize) -> usize {
    let mut index = start;
    while index < lines.len() {
        let text = lines[index].0;
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            if deeper_than_follows(lines, index + 1, key_indent) {
                index += 1;
                continue;
            }
            break;
        }
        if indent_width(text) > key_indent {
            index += 1;
            continue;
        }
        break;
    }
    index
}

fn deeper_than_follows(lines: &[(&str, &str)], start: usize, key_indent: usize) -> bool {
    let mut index = start;
    while index < lines.len() {
        let text = lines[index].0;
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            index += 1;
            continue;
        }
        return indent_width(text) > key_indent;
    }
    false
}

fn split_kept_lines(content: &str) -> Vec<(&str, &str)> {
    let mut lines = Vec::new();
    let mut rest = content;
    while !rest.is_empty() {
        if let Some(index) = rest.find('\n') {
            let full = &rest[..=index];
            let mut text = &rest[..index];
            if text.ends_with('\r') {
                text = &text[..text.len() - 1];
            }
            lines.push((text, full));
            rest = &rest[index + 1..];
        } else {
            lines.push((rest, rest));
            break;
        }
    }
    lines
}

fn line_ending<'a>(full: &'a str, fallback: &'a str) -> &'a str {
    if full.ends_with("\r\n") {
        "\r\n"
    } else if full.ends_with('\n') {
        "\n"
    } else {
        fallback
    }
}

fn line_is_indented(text: &str) -> bool {
    matches!(text.chars().next(), Some(c) if c.is_whitespace())
}

fn top_level_field_key(text: &str) -> Option<&str> {
    if line_is_indented(text) {
        return None;
    }
    let trimmed = text.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("---") {
        return None;
    }
    let (key, _) = trimmed.split_once(':')?;
    let key = key.trim();
    if key.is_empty() || key.chars().any(char::is_whitespace) {
        return None;
    }
    Some(key)
}

fn skip_field_tail(lines: &[(&str, &str)], start: usize) -> usize {
    let mut index = start;
    while index < lines.len() {
        let text = lines[index].0;
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            if indented_value_follows(lines, index + 1) {
                index += 1;
                continue;
            }
            break;
        }
        if line_is_indented(text) {
            index += 1;
            continue;
        }
        break;
    }
    index
}

fn indented_value_follows(lines: &[(&str, &str)], start: usize) -> bool {
    let mut index = start;
    while index < lines.len() {
        let text = lines[index].0;
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            index += 1;
            continue;
        }
        return line_is_indented(text);
    }
    false
}

fn commit_new_file(mut file: impl Write, path: &Path, body: &[u8]) -> Result<(), String> {
    if let Err(err) = file.write_all(body) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(io_error(path, &err));
    }
    Ok(())
}

/// Another directory in `root` whose name is the same package after
/// NFKC and case fold. The exact directory this call creates stays
/// with the `SKILL.md` check, so a second run still names that file.
fn existing_nfkc_sibling(root: &Path, name: &str) -> Result<Option<PathBuf>, String> {
    // A missing root is created later. A file here is `not a directory`
    // from create_dir_all. read_dir on that file is a different OS error.
    if !root.is_dir() {
        return Ok(None);
    }
    let exact = root.join(name);
    let rd = std::fs::read_dir(root).map_err(|err| io_error(root, &err))?;
    for entry in rd {
        let entry = entry.map_err(|err| io_error(root, &err))?;
        let path = entry.path();
        if path == exact || !path.is_dir() {
            continue;
        }
        let file_name = entry.file_name();
        let Some(dir_name) = file_name.to_str() else {
            continue;
        };
        if skill_names_equal(dir_name, name) {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// A package directory symlink whose target is outside the collection
/// root would make `new` write that target's `SKILL.md`.
fn package_symlink_escapes(root: &Path, package: &Path) -> Option<String> {
    let meta = match std::fs::symlink_metadata(package) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            return Some(io_error(package, &err));
        }
        Err(_) => return None,
    };
    if !meta.file_type().is_symlink() {
        return None;
    }
    let Some(root_c) = root.canonicalize().ok() else {
        return Some(format!(
            "package directory escapes collection root: {}",
            show_path(package)
        ));
    };
    // A dangling link fails closed in create_dir_all. Do not invent a target.
    let pkg_c = package.canonicalize().ok()?;
    if pkg_c.starts_with(&root_c) {
        return None;
    }
    Some(format!(
        "package directory escapes collection root: {}",
        show_path(package)
    ))
}

fn io_error(path: &Path, err: &std::io::Error) -> String {
    format!("{}: {}", show_path(path), show_token(&err.to_string()))
}

fn file_blocking_create(path: &Path) -> Option<PathBuf> {
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component);
        if prefix.is_file() {
            return Some(prefix);
        }
    }
    None
}

fn show_path(path: &Path) -> String {
    show_token(&path.display().to_string())
}

fn show_token(raw: &str) -> String {
    crate::sanitize_error_token(raw)
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::write_file_bytes;
    use super::{
        SkillPackageWrite, commit_new_file, quote_plain_scalars, rewrite_frontmatter_field,
        rewrite_metadata_key, rewrite_package_replace, rewrite_triggers,
        set_skill_frontmatter_field, set_skill_metadata_field, set_skill_triggers,
        write_skill_package, write_skill_package_with,
    };
    use crate::{SKILL_COMPATIBILITY_MAX_CHARS, SKILL_DESCRIPTION_MAX_CHARS, parse_skill};
    use std::io::Write;

    #[test]
    fn write_skill_package_with_rejects_a_description_parse_rejects() {
        let root = tempfile::tempdir().expect("root");
        let too_long = "d".repeat(SKILL_DESCRIPTION_MAX_CHARS + 1);
        let err = write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: &too_long,
                body: None,
                user_invocable: None,
                replace: false,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect_err("long description");
        assert_eq!(err, "description exceeds 1024 characters");
        assert!(!root.path().join("demo").exists());

        let exact = "d".repeat(SKILL_DESCRIPTION_MAX_CHARS);
        let written = write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: &exact,
                body: None,
                user_invocable: None,
                replace: false,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("1024");
        let skill = parse_skill(&std::fs::read_to_string(&written).expect("read")).expect("parse");
        assert_eq!(
            skill.description.chars().count(),
            SKILL_DESCRIPTION_MAX_CHARS
        );
    }

    #[test]
    fn set_skill_frontmatter_field_rejects_a_long_compatibility() {
        let root = tempfile::tempdir().expect("root");
        let path = root.path().join("demo").join("SKILL.md");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(
            &path,
            "---\nname: demo\ndescription: first\ncompatibility: short\n---\n\nKeep this body.\n",
        )
        .expect("fixture");
        let before = std::fs::read(&path).expect("before");
        let too_long = "c".repeat(SKILL_COMPATIBILITY_MAX_CHARS + 1);
        let err = set_skill_frontmatter_field(root.path(), "demo", "compatibility", &too_long)
            .expect_err("long compatibility");
        assert_eq!(err, "compatibility exceeds 500 characters");
        let text = std::fs::read(&path).expect("after");
        assert_eq!(text, before);
        let parsed = String::from_utf8(text).expect("utf8");
        assert!(parsed.contains("compatibility: short"), "{parsed}");
        assert!(parsed.contains("Keep this body."), "{parsed}");
    }

    #[test]
    fn set_skill_triggers_writes_a_block_list() {
        let root = tempfile::tempdir().expect("root");
        let path = root.path().join("demo").join("SKILL.md");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(
            &path,
            "---\nname: demo\ndescription: first\nlicense: MIT\n---\n\nKeep this body.\n",
        )
        .expect("fixture");
        set_skill_triggers(root.path(), "demo", &["on", "a, b"]).expect("triggers");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.contains("\n  - \"on\"\n"), "{text}");
        assert!(text.contains("\n  - \"a, b\"\n"), "{text}");
        let skill = parse_skill(&text).expect("parse");
        assert_eq!(skill.triggers, vec!["on".to_owned(), "a, b".to_owned()]);
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.description, "first");
        assert_eq!(skill.content.trim_end(), "Keep this body.");

        set_skill_triggers(root.path(), "demo", &[]).expect("clear");
        let text = std::fs::read_to_string(&path).expect("read clear");
        let skill = parse_skill(&text).expect("parse clear");
        assert!(skill.triggers.is_empty(), "{text}");
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.description, "first");
        assert_eq!(skill.content.trim_end(), "Keep this body.");
    }

    #[test]
    fn empty_quoted_trigger_round_trips() {
        let root = tempfile::tempdir().expect("root");
        let path = root.path().join("demo").join("SKILL.md");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(
            &path,
            "---\nname: demo\ndescription: first\nlicense: MIT\n---\n\nKeep this body.\n",
        )
        .expect("fixture");
        set_skill_triggers(root.path(), "demo", &[""]).expect("triggers");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.contains("\n  - \"\"\n"), "{text}");
        let skill = parse_skill(&text).expect("parse");
        assert_eq!(skill.triggers, vec!["".to_owned()]);
        assert_eq!(skill.description, "first");
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.content.trim_end(), "Keep this body.");
    }

    #[test]
    fn write_quotes_bool_words_and_leaves_a_normal_description_plain() {
        let root = tempfile::tempdir().expect("root");
        let written = write_skill_package(root.path(), "on", "yes").expect("write");
        let text = std::fs::read_to_string(&written).expect("read");
        assert!(
            text.contains("name: \"on\"") && text.contains("description: \"yes\""),
            "{text}"
        );
        let skill = parse_skill(&text).expect("parse");
        assert_eq!(skill.name, "on");
        assert_eq!(skill.description, "yes");

        let demo_root = tempfile::tempdir().expect("demo root");
        let demo =
            write_skill_package(demo_root.path(), "demo", "Describe when to use this skill.")
                .expect("demo");
        let demo_text = std::fs::read_to_string(&demo).expect("read demo");
        assert!(
            demo_text.contains("name: \"demo\"\ndescription: Describe when to use this skill.\n"),
            "{demo_text}"
        );
    }

    #[test]
    fn write_skill_package_keeps_a_host_body_and_invocation_flag() {
        let root = tempfile::tempdir().expect("root");
        let written = write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: "yes",
                body: Some("run the command"),
                user_invocable: Some(false),
                replace: false,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("write");
        let text = std::fs::read_to_string(&written).expect("read");
        assert!(
            text.contains("description: \"yes\"")
                && text.contains("user-invocable: false")
                && text.contains("run the command"),
            "{text}"
        );
        let skill = parse_skill(&text).expect("parse");
        assert_eq!(skill.description, "yes");
        assert!(!skill.user_invocable);
        assert_eq!(skill.content.trim_end(), "run the command");
        assert!(
            !root.path().join("foo").exists(),
            "must not also write the placeholder package"
        );
    }

    #[test]
    fn write_skill_package_refuses_an_empty_nfkc_sibling() {
        let root = tempfile::tempdir().expect("root");
        let fullwidth = root.path().join("ｆｏｏ");
        std::fs::create_dir_all(&fullwidth).expect("mkdir");
        let err = write_skill_package(root.path(), "foo", "desc").expect_err("empty sibling");
        assert!(
            err.contains("skill already exists:") && err.contains(&fullwidth.display().to_string()),
            "{err}"
        );
        assert!(
            !root.path().join("foo").exists(),
            "must not create foo beside an empty fullwidth directory"
        );

        std::fs::write(fullwidth.join("SKILL.md"), "kept\n").expect("skill");
        let err = write_skill_package(root.path(), "foo", "desc").expect_err("sibling package");
        assert!(
            err.contains("skill already exists:") && err.contains(&fullwidth.display().to_string()),
            "{err}"
        );
        assert_eq!(
            std::fs::read_to_string(fullwidth.join("SKILL.md")).expect("read"),
            "kept\n"
        );
        assert!(!root.path().join("foo").exists());

        write_skill_package(root.path(), "bar", "other").expect("different name");
        assert!(root.path().join("bar").join("SKILL.md").is_file());
        assert_eq!(
            std::fs::read_to_string(fullwidth.join("SKILL.md")).expect("still kept"),
            "kept\n"
        );
    }

    #[test]
    fn write_quotes_a_description_the_parser_would_cut() {
        let cases = [
            ("Use #1", "description: \"Use #1\""),
            ("say \"hi\"", "description: \"say \\\"hi\\\"\""),
            ("it's", "description: \"it's\""),
            ("line one\nline two", "description: \"line one\\nline two\""),
        ];
        for (description, needle) in cases {
            let root = tempfile::tempdir().expect("root");
            let written = write_skill_package(root.path(), "demo", description).expect(description);
            let text = std::fs::read_to_string(&written).expect("read");
            assert!(text.contains(needle), "{description}: {text}");
            let skill = parse_skill(&text).unwrap_or_else(|e| panic!("{description}: {e}\n{text}"));
            assert_eq!(skill.description, description, "{text}");
        }
    }

    #[test]
    fn write_skill_package_quotes_block_and_flow_scalars() {
        let root = tempfile::tempdir().expect("root");
        let written = write_skill_package(root.path(), "demo", "|").expect("pipe");
        let text = std::fs::read_to_string(&written).expect("read pipe");
        assert!(text.contains("description: \"|\""), "{text}");
        let skill = parse_skill(&text).expect("parse pipe");
        assert_eq!(skill.description, "|");

        set_skill_frontmatter_field(root.path(), "demo", "description", "[one]").expect("brackets");
        let text = std::fs::read_to_string(&written).expect("read brackets");
        assert!(text.contains("description: \"[one]\""), "{text}");
        let skill = parse_skill(&text).expect("parse brackets");
        assert_eq!(skill.description, "[one]");

        set_skill_frontmatter_field(root.path(), "demo", "description", "  padded  ")
            .expect("padded");
        let text = std::fs::read_to_string(&written).expect("read padded");
        assert!(text.contains("description: \"  padded  \""), "{text}");
        let skill = parse_skill(&text).expect("parse padded");
        assert_eq!(skill.description, "  padded  ");

        set_skill_frontmatter_field(root.path(), "demo", "license", ">").expect("license");
        let text = std::fs::read_to_string(&written).expect("read license");
        assert!(text.contains("license: \">\""), "{text}");
        let skill = parse_skill(&text).expect("parse license");
        assert_eq!(skill.license.as_deref(), Some(">"));

        set_skill_frontmatter_field(root.path(), "demo", "description", "|-").expect("chomp");
        let text = std::fs::read_to_string(&written).expect("read chomp");
        assert!(text.contains("description: \"|-\""), "{text}");
        let skill = parse_skill(&text).expect("parse chomp");
        assert_eq!(skill.description, "|-");

        set_skill_frontmatter_field(root.path(), "demo", "description", "{a: b}")
            .expect("flow map");
        let text = std::fs::read_to_string(&written).expect("read flow map");
        assert!(text.contains("description: \"{a: b}\""), "{text}");
        assert!(text.contains("name: \"demo\""), "{text}");
        assert!(text.contains("Instructions for the agent."), "{text}");
        let skill = parse_skill(&text).expect("parse flow map");
        assert_eq!(skill.description, "{a: b}");
        assert_eq!(skill.license.as_deref(), Some(">"));
    }

    #[test]
    fn write_names_the_file_blocking_the_package_directory() {
        let root = tempfile::tempdir().expect("root");
        let blocked = root.path().join("notdir");
        std::fs::write(&blocked, b"x").expect("file");
        let err = write_skill_package(&blocked, "demo", "Describe when to use this skill.")
            .expect_err("parent is a file");
        assert!(
            err.starts_with("not a directory:") && err.contains(&blocked.display().to_string()),
            "{err}"
        );
        assert!(blocked.is_file(), "the blocking file must stay");
    }

    #[test]
    fn failed_write_removes_the_partial_file_and_names_it() {
        let root = tempfile::tempdir().expect("root");
        let path = root.path().join("SKILL.md");
        std::fs::write(&path, b"partial").expect("partial");
        let err = commit_new_file(BoomWrite, &path, b"body").expect_err("write");
        assert!(err.contains(&path.display().to_string()), "{err}");
        assert!(!path.exists(), "partial SKILL.md must be removed");
    }

    #[test]
    #[cfg(unix)]
    fn replace_refuses_when_existing_skill_md_cannot_be_read() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().expect("root");
        let written = write_skill_package(root.path(), "demo", "Describe when to use this skill.")
            .expect("create");
        let original = std::fs::read(&written).expect("original");
        let mut write_only = std::fs::metadata(&written).expect("meta").permissions();
        write_only.set_mode(0o222);
        std::fs::set_permissions(&written, write_only).expect("chmod");
        let err = write_file_bytes(&written, b"truncated").expect_err("unreadable");
        let mut restore = std::fs::metadata(&written).expect("meta").permissions();
        restore.set_mode(0o644);
        std::fs::set_permissions(&written, restore).expect("chmod back");
        assert!(
            err.contains(&written.display().to_string()),
            "replace must name the unreadable file: {err}"
        );
        assert_eq!(
            std::fs::read(&written).expect("kept"),
            original,
            "unreadable replace must not truncate SKILL.md"
        );
    }

    struct BoomWrite;

    impl Write for BoomWrite {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "disk full",
            ))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn write_skill_package_with_replaces_the_same_directory() {
        let root = tempfile::tempdir().expect("root");
        let first = write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: "first",
                body: Some("one"),
                user_invocable: Some(true),
                replace: false,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("create");
        let blocked = write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: "second",
                body: Some("two"),
                user_invocable: None,
                replace: false,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect_err("second create");
        assert!(
            blocked.contains("skill already exists:")
                && blocked.contains(&first.display().to_string()),
            "{blocked}"
        );
        let skill = parse_skill(&std::fs::read_to_string(&first).expect("read")).expect("parse");
        assert_eq!(skill.description, "first");
        assert_eq!(skill.content.trim_end(), "one");

        let second = write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: "second",
                body: Some("two"),
                user_invocable: Some(false),
                replace: true,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("replace");
        assert_eq!(first, second);
        let text = std::fs::read_to_string(&second).expect("read");
        let skill = parse_skill(&text).expect("parse");
        assert_eq!(skill.description, "second");
        assert_eq!(skill.content.trim_end(), "two");
        assert!(!skill.user_invocable);

        let fullwidth = root.path().join("ｆｏｏ");
        std::fs::create_dir_all(&fullwidth).expect("mkdir");
        let err = write_skill_package_with(
            root.path(),
            "foo",
            &SkillPackageWrite {
                description: "next",
                body: Some("new body"),
                user_invocable: None,
                replace: true,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect_err("empty sibling");
        assert!(
            err.contains("skill already exists:") && err.contains(&fullwidth.display().to_string()),
            "{err}"
        );
        assert!(
            !root.path().join("foo").exists(),
            "must not create foo beside an empty fullwidth directory"
        );
    }

    #[test]
    fn replace_keeps_keys_and_body_the_caller_did_not_set() {
        let root = tempfile::tempdir().expect("root");
        let path = root.path().join("demo").join("SKILL.md");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(
            &path,
            "---\nname: demo\ndescription: first\ntriggers:\n  - git\n  - commit\nlicense: MIT\nallowed-tools: Read\nmetadata:\n  origin: community\ndisable-model-invocation: true\nuser-invocable: false\n---\n\nKeep this body.\n",
        )
        .expect("fixture");
        write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: "second",
                body: None,
                user_invocable: None,
                replace: true,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("replace");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(!text.contains("Instructions for the agent."), "{text}");
        let skill = parse_skill(&text).expect("parse");
        assert_eq!(skill.description, "second");
        assert_eq!(skill.triggers, vec!["git".to_owned(), "commit".to_owned()]);
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.allowed_tools.as_deref(), Some("Read"));
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("community")
        );
        assert!(skill.disable_model_invocation);
        assert!(!skill.user_invocable);
        assert_eq!(skill.content.trim_end(), "Keep this body.");

        write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: "second",
                body: Some("Fresh body."),
                user_invocable: Some(true),
                replace: true,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("replace set fields");
        let text = std::fs::read_to_string(&path).expect("read set");
        let skill = parse_skill(&text).expect("parse set");
        assert_eq!(skill.description, "second");
        assert_eq!(skill.triggers, vec!["git".to_owned(), "commit".to_owned()]);
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.allowed_tools.as_deref(), Some("Read"));
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("community")
        );
        assert!(skill.disable_model_invocation);
        assert!(skill.user_invocable);
        assert_eq!(skill.content.trim_end(), "Fresh body.");
        assert!(!text.contains("Instructions for the agent."), "{text}");
    }

    fn replace_prefixed_once(prefix: &str) -> (tempfile::TempDir, String) {
        let root = tempfile::tempdir().expect("root");
        let path = root.path().join("demo").join("SKILL.md");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        let original = format!(
            "{prefix}---\nname: demo\ndescription: first\nlicense: MIT\n---\n\nKeep this body.\n"
        );
        std::fs::write(&path, original).expect("fixture");
        write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: "second",
                body: None,
                user_invocable: None,
                replace: true,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("replace");
        let text = std::fs::read_to_string(&path).expect("read");
        (root, text)
    }

    fn assert_prefixed_replace(text: &str, prefix: &str) {
        assert!(text.starts_with(&format!("{prefix}---")), "{text}");
        assert!(!text.contains("Instructions for the agent."), "{text}");
        assert!(!text.contains("description: first"), "{text}");
        let skill = parse_skill(text).expect("parse");
        assert_eq!(skill.description, "second");
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.content.trim_end(), "Keep this body.");
    }

    #[test]
    fn replace_keeps_keys_when_the_opening_fence_is_indented() {
        let (root, text) = replace_prefixed_once("   ");
        assert_prefixed_replace(&text, "   ");
        write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: "second",
                body: Some("Fresh body."),
                user_invocable: Some(true),
                replace: true,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("replace set fields");
        let text =
            std::fs::read_to_string(root.path().join("demo").join("SKILL.md")).expect("read");
        assert!(text.starts_with("   ---"), "{text}");
        assert!(!text.contains("Instructions for the agent."), "{text}");
        let skill = parse_skill(&text).expect("parse set");
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.content.trim_end(), "Fresh body.");
        assert!(skill.user_invocable);
    }

    #[test]
    fn replace_keeps_keys_when_a_bom_follows_indent() {
        for prefix in ["  \u{feff}", "\u{feff}   "] {
            let (_root, text) = replace_prefixed_once(prefix);
            assert_prefixed_replace(&text, prefix);
        }
    }

    #[test]
    fn field_setters_keep_an_indented_opening_fence() {
        for prefix in [" ", "   ", "  \u{feff}", "\u{feff}   "] {
            let root = tempfile::tempdir().expect("root");
            let path = root.path().join("demo").join("SKILL.md");
            std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            let original = format!(
                "{prefix}---\nname: demo\ndescription: first\nlicense: MIT\n---\n\nKeep this body.\n"
            );
            std::fs::write(&path, original).expect("fixture");
            set_skill_frontmatter_field(root.path(), "demo", "license", "Apache-2.0")
                .expect("license");
            let text = std::fs::read_to_string(&path).expect("read license");
            assert!(text.starts_with(&format!("{prefix}---")), "{text}");
            let skill = parse_skill(&text).expect("parse license");
            assert_eq!(skill.license.as_deref(), Some("Apache-2.0"));
            assert_eq!(skill.description, "first");
            assert_eq!(skill.content.trim_end(), "Keep this body.");

            set_skill_triggers(root.path(), "demo", &["on"]).expect("triggers");
            let text = std::fs::read_to_string(&path).expect("read triggers");
            assert!(text.starts_with(&format!("{prefix}---")), "{text}");
            let skill = parse_skill(&text).expect("parse triggers");
            assert_eq!(skill.triggers, vec!["on".to_owned()]);
            assert_eq!(skill.license.as_deref(), Some("Apache-2.0"));

            set_skill_metadata_field(root.path(), "demo", "origin", "community").expect("origin");
            let text = std::fs::read_to_string(&path).expect("read origin");
            assert!(text.starts_with(&format!("{prefix}---")), "{text}");
            let skill = parse_skill(&text).expect("parse origin");
            assert_eq!(
                skill.metadata.get("origin").map(String::as_str),
                Some("community")
            );
            assert_eq!(skill.content.trim_end(), "Keep this body.");
        }
    }

    #[test]
    fn field_setters_refuse_an_indented_open_without_a_close() {
        let original = " ---\nname: demo\ndescription: first\n";
        let root = tempfile::tempdir().expect("root");
        let path = root.path().join("demo").join("SKILL.md");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(&path, original).expect("fixture");
        let err = set_skill_frontmatter_field(root.path(), "demo", "license", "MIT")
            .expect_err("license");
        assert!(err.contains("missing YAML frontmatter"), "{err}");
        let err = set_skill_triggers(root.path(), "demo", &["on"]).expect_err("triggers");
        assert!(err.contains("missing YAML frontmatter"), "{err}");
        let err = set_skill_metadata_field(root.path(), "demo", "origin", "community")
            .expect_err("origin");
        assert!(err.contains("missing YAML frontmatter"), "{err}");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), original);
    }

    #[test]
    fn replace_refuses_a_file_without_frontmatter() {
        let fixtures: &[&[u8]] = &[
            b"no fence\n",
            b"---\nname: demo\ndescription: first\n",
            b"   ---\nname: demo\ndescription: first\n   ---\n\nKeep this body.\n",
        ];
        for original in fixtures {
            let root = tempfile::tempdir().expect("root");
            let path = root.path().join("demo").join("SKILL.md");
            std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            std::fs::write(&path, original).expect("fixture");
            let err = write_skill_package_with(
                root.path(),
                "demo",
                &SkillPackageWrite {
                    description: "second",
                    body: None,
                    user_invocable: None,
                    replace: true,
                    triggers: None,
                    license: None,
                    compatibility: None,
                    metadata: None,
                    allowed_tools: None,
                    argument_hint: None,
                    when_to_use: None,
                    disable_model_invocation: None,
                },
            )
            .expect_err("missing frontmatter");
            assert!(err.contains("missing YAML frontmatter"), "{err}");
            assert_eq!(std::fs::read(&path).expect("read"), *original);
            let text = String::from_utf8(original.to_vec()).expect("utf8");
            assert!(!text.contains("Instructions for the agent."), "{text}");
        }
    }

    #[test]
    fn set_skill_frontmatter_field_quotes_one_description() {
        let root = tempfile::tempdir().expect("root");
        let written = write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: "A new skill",
                body: Some("Keep this body.\n"),
                user_invocable: Some(false),
                replace: false,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("create");
        let cases = [
            ("yes", "description: \"yes\""),
            ("Use #1", "description: \"Use #1\""),
            ("A plain sentence", "description: A plain sentence"),
        ];
        for (value, needle) in cases {
            set_skill_frontmatter_field(root.path(), "demo", "description", value).expect(value);
            let text = std::fs::read_to_string(&written).expect("read");
            assert!(text.contains(needle), "{value}: {text}");
            assert!(text.contains("name: \"demo\""), "{text}");
            assert!(text.contains("user-invocable: false"), "{text}");
            assert!(text.contains("Keep this body."), "{text}");
            let skill = parse_skill(&text).unwrap_or_else(|err| panic!("{value}: {err}\n{text}"));
            assert_eq!(skill.name, "demo");
            assert_eq!(skill.description, value);
            assert_eq!(skill.content.trim_end(), "Keep this body.");
            assert!(!skill.user_invocable);
        }
    }

    #[test]
    fn set_skill_frontmatter_field_replaces_a_block_and_keeps_other_keys() {
        let root = tempfile::tempdir().expect("root");
        let package = root.path().join("demo");
        std::fs::create_dir_all(&package).expect("mkdir");
        let path = package.join("SKILL.md");
        std::fs::write(
            &path,
            "---\r\nname: \"demo\"\r\ndescription: |\r\n  old line\r\nlicense: MIT\r\n---\r\n\r\nKeep this body.\r\n",
        )
        .expect("fixture");
        set_skill_frontmatter_field(root.path(), "demo", "description", "A plain sentence")
            .expect("update");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.contains("description: A plain sentence\r\n"), "{text}");
        assert!(!text.contains("old line"), "{text}");
        assert!(text.contains("license: MIT\r\n"), "{text}");
        assert!(text.contains("\r\n"), "{text}");
        let skill = parse_skill(&text).expect("parse");
        assert_eq!(skill.name, "demo");
        assert_eq!(skill.description, "A plain sentence");
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.content.trim_end(), "Keep this body.");

        let fullwidth = root.path().join("ｆｏｏ");
        std::fs::create_dir_all(&fullwidth).expect("mkdir");
        let err = set_skill_frontmatter_field(root.path(), "foo", "description", "yes")
            .expect_err("sibling");
        assert!(
            err.contains("skill already exists:") && err.contains(&fullwidth.display().to_string()),
            "{err}"
        );
        assert!(!root.path().join("foo").exists());

        let unknown =
            set_skill_frontmatter_field(root.path(), "demo", "author", "Ada").expect_err("unknown");
        assert!(unknown.contains("unknown frontmatter field:"), "{unknown}");
        assert!(
            std::fs::read_to_string(&path)
                .expect("read")
                .contains("description: A plain sentence"),
            "unknown field must not rewrite the file"
        );
    }

    #[test]
    fn set_skill_frontmatter_field_inserts_a_missing_license() {
        let root = tempfile::tempdir().expect("root");
        let written = write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: "A new skill",
                body: Some("Keep this body.\n"),
                user_invocable: Some(false),
                replace: false,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("create");
        set_skill_frontmatter_field(root.path(), "demo", "license", "MIT").expect("insert");
        let text = std::fs::read_to_string(&written).expect("read");
        assert!(text.contains("license: MIT"), "{text}");
        assert!(text.contains("description: A new skill"), "{text}");
        let skill = parse_skill(&text).expect("parse");
        assert_eq!(skill.description, "A new skill");
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.name, "demo");
        assert_eq!(skill.content.trim(), "Keep this body.");
        assert!(!skill.user_invocable);
    }

    #[test]
    fn set_skill_frontmatter_field_refuses_a_file_without_frontmatter() {
        let root = tempfile::tempdir().expect("root");
        let written = write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: "A new skill",
                body: Some("Keep this body.\n"),
                user_invocable: Some(false),
                replace: false,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("create");
        std::fs::write(&written, b"no fence\n").expect("overwrite");
        let err = set_skill_frontmatter_field(root.path(), "demo", "description", "yes")
            .expect_err("missing fence");
        assert!(err.contains("missing YAML frontmatter"), "{err}");
        assert_eq!(std::fs::read(&written).expect("read"), b"no fence\n");
    }

    #[test]
    fn set_skill_frontmatter_field_sets_invocation_flags() {
        let root = tempfile::tempdir().expect("root");
        let path = root.path().join("demo").join("SKILL.md");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(
            &path,
            "---\nname: demo\ndescription: first\nlicense: MIT\nuser-invocable: true\ndisable-model-invocation: false\n---\n\nKeep this body.\n",
        )
        .expect("fixture");
        set_skill_frontmatter_field(root.path(), "demo", "user-invocable", "false").expect("user");
        let text = std::fs::read_to_string(&path).expect("read");
        let skill = parse_skill(&text).expect("parse user");
        assert!(!skill.user_invocable);
        assert!(!skill.disable_model_invocation);
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.content.trim_end(), "Keep this body.");

        set_skill_frontmatter_field(root.path(), "demo", "disable-model-invocation", "true")
            .expect("disable");
        let text = std::fs::read_to_string(&path).expect("read");
        let skill = parse_skill(&text).expect("parse disable");
        assert!(skill.disable_model_invocation);
        assert!(!skill.user_invocable);
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.content.trim_end(), "Keep this body.");

        let before = std::fs::read(&path).expect("before");
        let bad = set_skill_frontmatter_field(root.path(), "demo", "user-invocable", "yes")
            .expect_err("yes");
        assert!(bad.contains("expected true or false"), "{bad}");
        let unknown =
            set_skill_frontmatter_field(root.path(), "demo", "author", "Ada").expect_err("author");
        assert!(unknown.contains("unknown frontmatter field:"), "{unknown}");
        assert_eq!(std::fs::read(&path).expect("after"), before);
    }

    #[test]
    fn set_skill_frontmatter_field_names_a_missing_package() {
        let root = tempfile::tempdir().expect("root");
        let err = set_skill_frontmatter_field(root.path(), "missing", "description", "yes")
            .expect_err("missing package");
        assert!(err.contains("no SKILL.md"), "{err}");
        assert!(!root.path().join("missing").exists());
    }

    #[test]
    fn set_skill_metadata_field_sets_origin_inside_the_map() {
        let root = tempfile::tempdir().expect("root");
        let path = root.path().join("demo").join("SKILL.md");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        let raw = "---\nname: \"demo\"\ndescription: A new skill\nmetadata:\n  version: \"1\"\n---\n\nKeep this body.\n";
        std::fs::write(&path, raw).expect("fixture");
        set_skill_metadata_field(root.path(), "demo", "origin", "community").expect("origin");
        let text = std::fs::read_to_string(&path).expect("read");
        let skill = parse_skill(&text).expect("parse");
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("community")
        );
        assert_eq!(skill.metadata.get("version").map(String::as_str), Some("1"));
        assert_eq!(skill.description, "A new skill");
        assert_eq!(skill.content.trim_end(), "Keep this body.");

        set_skill_metadata_field(root.path(), "demo", "origin", "yes").expect("yes");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.contains("origin: \"yes\""), "{text}");
        assert!(text.contains("version: \"1\""), "{text}");
        let skill = parse_skill(&text).expect("parse yes");
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("yes")
        );
        assert_eq!(skill.metadata.get("version").map(String::as_str), Some("1"));
        assert_eq!(skill.content.trim_end(), "Keep this body.");

        set_skill_metadata_field(root.path(), "demo", "origin", "Use #1").expect("hash");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.contains("origin: \"Use #1\""), "{text}");
        let skill = parse_skill(&text).expect("parse hash");
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("Use #1")
        );
        assert_eq!(skill.metadata.get("version").map(String::as_str), Some("1"));

        let before = std::fs::read(&path).expect("before");
        let err =
            set_skill_frontmatter_field(root.path(), "demo", "author", "Ada").expect_err("author");
        assert!(err.contains("unknown frontmatter field:"), "{err}");
        assert_eq!(std::fs::read(&path).expect("after"), before);
    }

    #[test]
    fn set_skill_metadata_field_adds_a_metadata_map() {
        let root = tempfile::tempdir().expect("root");
        write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: "A new skill",
                body: Some("Keep this body.\n"),
                user_invocable: Some(false),
                replace: false,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("create");
        let path =
            set_skill_metadata_field(root.path(), "demo", "origin", "community").expect("insert");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.contains("metadata:\n  origin: community\n"), "{text}");
        let skill = parse_skill(&text).expect("parse");
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("community")
        );
        assert_eq!(skill.description, "A new skill");
        assert_eq!(skill.content.trim_end(), "Keep this body.");
        assert!(!skill.user_invocable);
    }

    #[test]
    fn set_skill_metadata_field_updates_a_flow_map_and_drops_a_block_value() {
        let root = tempfile::tempdir().expect("root");
        let path = root.path().join("demo").join("SKILL.md");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(
            &path,
            "---\nname: \"demo\"\ndescription: A new skill\nmetadata: {version: \"1\"}\n---\n\nKeep this body.\n",
        )
        .expect("flow");
        set_skill_metadata_field(root.path(), "demo", "origin", "community").expect("flow origin");
        let text = std::fs::read_to_string(&path).expect("read");
        assert_eq!(text.matches("metadata:").count(), 1, "{text}");
        let skill = parse_skill(&text).expect("parse flow");
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("community")
        );
        assert_eq!(skill.metadata.get("version").map(String::as_str), Some("1"));
        assert_eq!(skill.content.trim_end(), "Keep this body.");

        set_skill_metadata_field(root.path(), "demo", "origin", "Doe, Jane").expect("comma");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.contains("origin: \"Doe, Jane\""), "{text}");
        let skill = parse_skill(&text).expect("parse comma");
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("Doe, Jane")
        );
        assert_eq!(skill.metadata.get("version").map(String::as_str), Some("1"));

        std::fs::write(
            &path,
            "---\nname: \"demo\"\ndescription: A new skill\nmetadata:\n  version: \"1\"\n  origin: |\n    old line\n---\n\nKeep this body.\n",
        )
        .expect("block");
        set_skill_metadata_field(root.path(), "demo", "origin", "community")
            .expect("replace block");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(!text.contains("old line"), "{text}");
        assert!(text.contains("origin: community"), "{text}");
        let skill = parse_skill(&text).expect("parse block");
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("community")
        );
        assert_eq!(skill.metadata.get("version").map(String::as_str), Some("1"));
        assert_eq!(skill.content.trim_end(), "Keep this body.");
    }

    #[cfg(unix)]
    #[test]
    fn write_refuses_a_package_symlink_outside_the_collection_root() {
        let proj = tempfile::tempdir().expect("proj");
        let outside = tempfile::tempdir().expect("outside");
        let link = proj.path().join("demo");
        std::os::unix::fs::symlink(outside.path(), &link).expect("symlink");
        let err = write_skill_package(proj.path(), "demo", "Describe when to use this skill.")
            .expect_err("escape");
        assert!(
            err.contains("package directory escapes collection root:")
                && err.contains(&link.display().to_string()),
            "{err}"
        );
        assert!(
            !outside.path().join("SKILL.md").exists(),
            "must not write through the symlink"
        );

        let inside = proj.path().join("real");
        std::fs::create_dir_all(&inside).expect("inside");
        let alias = proj.path().join("alias");
        std::os::unix::fs::symlink(&inside, &alias).expect("inside symlink");
        write_skill_package(proj.path(), "alias", "Describe when to use this skill.")
            .expect("inside alias");
        assert!(inside.join("SKILL.md").is_file());

        let stolen = outside.path().join("stolen.md");
        std::fs::write(&stolen, "secret\n").expect("stolen");
        let skill = inside.join("SKILL.md");
        std::fs::remove_file(&skill).expect("unlink skill");
        std::os::unix::fs::symlink(&stolen, &skill).expect("file symlink");
        let reported = proj.path().join("alias").join("SKILL.md");
        let err = write_skill_package_with(
            proj.path(),
            "alias",
            &SkillPackageWrite {
                description: "next",
                body: Some("new body"),
                user_invocable: None,
                replace: true,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect_err("file escape");
        assert!(
            err.contains("package directory escapes collection root:")
                && err.contains(&reported.display().to_string()),
            "{err}"
        );
        assert_eq!(
            std::fs::read_to_string(&stolen).expect("stolen stays"),
            "secret\n"
        );
    }

    #[test]
    fn rewrite_frontmatter_field_is_public_and_keeps_other_keys() {
        let content = "---\nname: demo\ndescription: old\nlicense: MIT\n---\nbody\n";
        let updated = rewrite_frontmatter_field(content, "description", "new").expect("rewrite");
        assert!(updated.contains("description: new"), "{updated}");
        assert!(updated.contains("license: MIT"), "{updated}");
        assert!(updated.contains("body"), "{updated}");
        let skill = parse_skill(&updated).expect("parse");
        assert_eq!(skill.description, "new");
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.content.trim(), "body");
        assert_eq!(
            content,
            "---\nname: demo\ndescription: old\nlicense: MIT\n---\nbody\n"
        );
    }

    #[test]
    fn rewrite_metadata_key_sets_origin_on_a_string() {
        let content = "---\nname: demo\ndescription: old\nlicense: MIT\n---\nbody\n";
        let updated = rewrite_metadata_key(content, "origin", "community").expect("origin");
        let skill = parse_skill(&updated).expect("parse");
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("community")
        );
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.description, "old");
        assert_eq!(skill.content.trim(), "body");
    }

    #[test]
    fn empty_scalar_round_trip_matches_parse_skill() {
        let input = "\
---
name: demo
description: first
---

Keep this body.
";
        let err = rewrite_frontmatter_field(input, "description", "").expect_err("empty");
        assert_eq!(err, "description value is empty");
        let license = rewrite_frontmatter_field(input, "license", "").expect("license");
        assert!(
            license.contains("license: \n") || license.contains("license: \r\n"),
            "{license}"
        );
        let licensed = parse_skill(&license).expect("license parses");
        assert_eq!(licensed.license, None);

        let root = tempfile::tempdir().expect("root");
        let pkg = root.path().join("demo");
        std::fs::create_dir_all(&pkg).expect("mkdir");
        let path = pkg.join("SKILL.md");
        std::fs::write(&path, input).expect("write");
        let before = std::fs::read(&path).expect("bytes");
        let disk =
            set_skill_frontmatter_field(root.path(), "demo", "description", "").expect_err("disk");
        assert_eq!(disk, "description value is empty");
        assert_eq!(std::fs::read(&path).expect("unchanged"), before);
        let created = write_skill_package_with(
            root.path(),
            "fresh",
            &SkillPackageWrite {
                description: "",
                body: None,
                user_invocable: None,
                replace: false,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect_err("create");
        assert_eq!(created, "description value is empty");
        assert!(!root.path().join("fresh").exists());

        let meta = "\
---
name: demo
description: first
metadata:
  origin: community
---

Keep this body.
";
        let updated = rewrite_metadata_key(meta, "origin", "").expect("meta");
        assert!(updated.contains("origin: \"\""), "{updated}");
        let skill = parse_skill(&updated).expect("quoted empty metadata");
        assert_eq!(skill.metadata.get("origin").map(String::as_str), Some(""));

        let flow = "\
---
name: demo
description: first
metadata: {origin: community}
---

Keep this body.
";
        let flowed = rewrite_metadata_key(flow, "origin", "").expect("flow");
        assert!(flowed.contains("origin: \"\""), "{flowed}");
        let skill = parse_skill(&flowed).expect("flow empty");
        assert_eq!(skill.metadata.get("origin").map(String::as_str), Some(""));
    }

    #[test]
    fn rewrite_metadata_key_updates_every_top_level_map() {
        let input = "\
---
name: demo
description: first
metadata:
  origin: old
  version: \"1\"
metadata:
  origin: later
---

Keep this body.
";
        let updated = rewrite_metadata_key(input, "origin", "new").expect("maps");
        assert_eq!(updated.matches("origin: new").count(), 2, "{updated}");
        assert!(updated.contains("version: \"1\""), "{updated}");
        let skill = parse_skill(&updated).expect("parse");
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("new")
        );
        assert_eq!(skill.metadata.get("version").map(String::as_str), Some("1"));
        assert_eq!(skill.description, "first");
        assert!(skill.content.contains("Keep this body."));

        let mixed = "\
---
name: demo
description: first
metadata:
  origin: old
metadata: {origin: later, version: \"1\"}
---

Keep this body.
";
        let updated = rewrite_metadata_key(mixed, "origin", "new").expect("mixed");
        assert_eq!(updated.matches("origin: new").count(), 2, "{updated}");
        let skill = parse_skill(&updated).expect("mixed parse");
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("new")
        );
        assert_eq!(skill.metadata.get("version").map(String::as_str), Some("1"));
    }

    #[test]
    fn rewrite_triggers_is_public_and_keeps_other_keys() {
        let content = "\
---
name: demo
description: old
license: MIT
triggers:
  - git
---
body
";
        let updated = rewrite_triggers(content, &["ship", ""]).expect("triggers");
        assert!(!content.contains("ship"));
        let skill = parse_skill(&updated).expect("parse");
        assert_eq!(skill.triggers, vec!["ship".to_owned(), "".to_owned()]);
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert_eq!(skill.content.trim(), "body");
    }

    #[test]
    fn rewrite_package_replace_keeps_unset_fields() {
        let content = "\
---
name: demo
description: old
license: MIT
user-invocable: false
---
body
";
        let updated = rewrite_package_replace(
            content,
            "demo",
            &SkillPackageWrite {
                description: "new",
                body: None,
                user_invocable: None,
                replace: true,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("replace");
        let skill = parse_skill(&updated).expect("parse");
        assert_eq!(skill.description, "new");
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert!(!skill.user_invocable);
        assert_eq!(skill.content.trim(), "body");
        let open = "---\nname: demo\ndescription: old\n";
        let err = rewrite_package_replace(
            open,
            "demo",
            &SkillPackageWrite {
                description: "new",
                body: None,
                user_invocable: None,
                replace: true,
                triggers: None,
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect_err("missing close");
        assert_eq!(err, "missing YAML frontmatter");
    }

    fn sample_package<'a>(
        description: &'a str,
        body: Option<&'a str>,
        replace: bool,
        triggers: Option<&'a [&'a str]>,
        metadata: Option<&'a [(&'a str, &'a str)]>,
    ) -> SkillPackageWrite<'a> {
        SkillPackageWrite {
            description,
            body,
            user_invocable: None,
            replace,
            triggers,
            license: Some("Apache-2.0"),
            compatibility: Some("rustc 1.85"),
            metadata,
            allowed_tools: Some("Read"),
            argument_hint: Some("[file]"),
            when_to_use: Some("audits"),
            disable_model_invocation: Some(true),
        }
    }

    #[test]
    fn replace_sets_optional_fields_when_the_caller_passes_them() {
        let root = tempfile::tempdir().expect("root");
        let pkg = root.path().join("demo");
        std::fs::create_dir_all(&pkg).expect("mkdir");
        std::fs::write(
            pkg.join("SKILL.md"),
            "---\nname: demo\ndescription: first\ntriggers:\n  - git\nlicense: MIT\n---\n\nOld body.\n",
        )
        .expect("seed");
        let triggers = ["review"];
        let metadata = [("origin", "community")];
        let written = write_skill_package_with(
            root.path(),
            "demo",
            &sample_package(
                "second",
                Some("New body."),
                true,
                Some(&triggers),
                Some(&metadata),
            ),
        )
        .expect("replace");
        let skill = parse_skill(&std::fs::read_to_string(&written).expect("read")).expect("parse");
        assert_eq!(skill.description, "second");
        assert_eq!(skill.triggers, vec!["review".to_owned()]);
        assert_eq!(skill.license.as_deref(), Some("Apache-2.0"));
        assert_eq!(skill.compatibility.as_deref(), Some("rustc 1.85"));
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("community")
        );
        assert_eq!(skill.allowed_tools.as_deref(), Some("Read"));
        assert_eq!(skill.argument_hint.as_deref(), Some("[file]"));
        assert_eq!(skill.when_to_use.as_deref(), Some("audits"));
        assert!(skill.disable_model_invocation);
        assert!(skill.user_invocable);
        assert_eq!(skill.content.trim(), "New body.");
        assert_eq!(skill.source, crate::SkillSource::Community);
    }

    #[test]
    fn create_writes_optional_fields_when_the_caller_passes_them() {
        let root = tempfile::tempdir().expect("root");
        let triggers = ["review"];
        let metadata = [("origin", "community")];
        let written = write_skill_package_with(
            root.path(),
            "demo",
            &sample_package(
                "second",
                Some("New body."),
                false,
                Some(&triggers),
                Some(&metadata),
            ),
        )
        .expect("create");
        let text = std::fs::read_to_string(&written).expect("read");
        let skill = parse_skill(&text).expect("parse");
        assert_eq!(skill.triggers, vec!["review".to_owned()]);
        assert_eq!(skill.license.as_deref(), Some("Apache-2.0"));
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("community")
        );
        assert!(skill.disable_model_invocation);
        assert_eq!(skill.content.trim(), "New body.");
        let omitted = write_skill_package(root.path(), "plain", "first").expect("plain");
        let plain = parse_skill(&std::fs::read_to_string(&omitted).expect("read")).expect("parse");
        assert!(plain.triggers.is_empty());
        assert!(plain.license.is_none());
        assert!(plain.metadata.is_empty());
        assert!(!plain.disable_model_invocation);
        let cleared = ["gone"];
        let _ = write_skill_package_with(
            root.path(),
            "cleared",
            &SkillPackageWrite {
                description: "first",
                body: Some("body"),
                user_invocable: None,
                replace: false,
                triggers: Some(&cleared),
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("seed triggers");
        let empty: &[&str] = &[];
        let updated = write_skill_package_with(
            root.path(),
            "cleared",
            &SkillPackageWrite {
                description: "first",
                body: None,
                user_invocable: None,
                replace: true,
                triggers: Some(empty),
                license: None,
                compatibility: None,
                metadata: None,
                allowed_tools: None,
                argument_hint: None,
                when_to_use: None,
                disable_model_invocation: None,
            },
        )
        .expect("clear");
        let skill = parse_skill(&std::fs::read_to_string(&updated).expect("read")).expect("parse");
        assert!(skill.triggers.is_empty(), "{skill:?}");
    }

    #[test]
    fn field_rewrite_uses_the_parsed_document() {
        let content = "\
---
name: demo
description: |
  block line
# keep me
license: MIT
metadata: {version: \"1\"}
---
body
";
        let before = parse_skill(content).expect("before");
        let updated = rewrite_frontmatter_field(content, "license", "Apache-2.0").expect("license");
        let skill = parse_skill(&updated).expect("after");
        assert_eq!(skill.license.as_deref(), Some("Apache-2.0"));
        assert_eq!(skill.description, before.description);
        assert_eq!(skill.description, "block line");
        assert!(updated.contains("# keep me"), "{updated}");
        assert_eq!(skill.metadata.get("version").map(String::as_str), Some("1"));
        let src = include_str!("write_skill.rs");
        let gone = ["fn rewrite_frontmatter", "_lines"].join("");
        assert!(
            !src.contains(&gone),
            "rewrite_frontmatter_lines must not stay a second fence scanner"
        );
    }

    #[test]
    fn quote_plain_scalars_repairs_every_boolean_field() {
        let content = "\
---
name: off
description: kept
license: yes
compatibility: null
allowed-tools: on
when-to-use: ~
---
body
";
        let updated = quote_plain_scalars(content).expect("quote");
        let skill = parse_skill(&updated).expect("parse");
        assert_eq!(skill.name, "off");
        assert_eq!(skill.description, "kept");
        assert_eq!(skill.license.as_deref(), Some("yes"));
        assert_eq!(skill.compatibility.as_deref(), Some("null"));
        assert_eq!(skill.allowed_tools.as_deref(), Some("on"));
        assert_eq!(skill.when_to_use.as_deref(), Some("~"));
        assert_eq!(skill.content.trim(), "body");

        let meta = "\
---
name: demo
description: kept
metadata:
  origin: yes
  version: 1
---
body
";
        let quoted = quote_plain_scalars(meta).expect("meta");
        let skill = parse_skill(&quoted).expect("parse meta");
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("yes")
        );
        assert_eq!(skill.metadata.get("version").map(String::as_str), Some("1"));

        let already = "---\nname: demo\ndescription: \"yes\"\n---\nbody\n";
        assert_eq!(quote_plain_scalars(already).expect("already"), already);

        let open = "---\nname: demo\ndescription: yes\n";
        let err = quote_plain_scalars(open).expect_err("open");
        assert_eq!(err.to_string(), "missing YAML frontmatter");

        let triggers = "---\nname: demo\ndescription: kept\ntriggers: yes\n---\nbody\n";
        assert_eq!(quote_plain_scalars(triggers).expect("triggers"), triggers);
        let skill = parse_skill(triggers).expect("triggers stay one item");
        assert_eq!(skill.triggers, vec!["yes".to_owned()]);
    }

    #[test]
    fn metadata_block_body_is_not_a_key() {
        let content = "\
---
name: demo
description: kept
metadata:
  notes: |
    origin: community
---
body
";
        let updated = rewrite_metadata_key(content, "origin", "stamped").expect("origin");
        assert!(
            updated.contains("    origin: community"),
            "block text must stay: {updated}"
        );
        let skill = parse_skill(&updated).expect("parse");
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("stamped")
        );
        assert_eq!(
            skill.metadata.get("notes").map(String::as_str),
            Some("origin: community")
        );

        let quoted = "\
---
name: demo
description: kept
metadata:
  notes: |
    status: yes
---
body
";
        assert_eq!(quote_plain_scalars(quoted).expect("quote block"), quoted);

        let next_header = "\
---
name: demo
description: kept
metadata:
  notes:
    |
    origin: community
---
body
";
        let updated = rewrite_metadata_key(next_header, "origin", "stamped").expect("next header");
        assert!(
            updated.contains("    origin: community"),
            "next-line block text must stay: {updated}"
        );
        let skill = parse_skill(&updated).expect("parse next header");
        assert_eq!(
            skill.metadata.get("notes").map(String::as_str),
            Some("origin: community")
        );
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("stamped")
        );
        let next_bool = "\
---
name: demo
description: kept
metadata:
  notes:
    |
    status: yes
---
body
";
        assert_eq!(
            quote_plain_scalars(next_bool).expect("quote next header"),
            next_bool
        );
    }

    #[test]
    fn flow_metadata_keeps_an_inline_comment() {
        let content = "\
---
name: demo
description: kept
metadata: {version: \"1\"} # note
---
body
";
        let updated = rewrite_metadata_key(content, "origin", "community").expect("origin");
        assert!(
            updated.lines().any(|line| {
                line.trim() == "metadata: {version: \"1\", origin: community} # note"
            }),
            "comment must stay on the flow map line: {updated}"
        );
        let skill = parse_skill(&updated).expect("parse");
        assert_eq!(skill.metadata.get("version").map(String::as_str), Some("1"));
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("community")
        );
        assert_eq!(quote_plain_scalars(content).expect("unchanged"), content);
    }

    #[test]
    fn quote_plain_scalar_keeps_the_inline_comment() {
        let content = "---\nname: demo\ndescription: kept\nlicense: yes # spdx\n---\nbody\n";
        let updated = quote_plain_scalars(content).expect("quote");
        assert!(updated.contains("license: \"yes\" # spdx"), "{updated}");
        let skill = parse_skill(&updated).expect("parse");
        assert_eq!(skill.license.as_deref(), Some("yes"));

        let meta = "\
---
name: demo
description: kept
metadata:
  origin: yes # src
---
body
";
        let quoted = quote_plain_scalars(meta).expect("quote origin");
        assert!(
            quoted
                .lines()
                .any(|line| line.trim() == "origin: \"yes\" # src"),
            "{quoted}"
        );
        let skill = parse_skill(&quoted).expect("parse origin");
        assert_eq!(
            skill.metadata.get("origin").map(String::as_str),
            Some("yes")
        );
    }

    #[test]
    fn rewrite_quotes_a_unicode_line_break() {
        let value = "before\u{2028}allowed-tools: Read";
        let content = "---\nname: demo\ndescription: old\n---\nbody\n";
        let updated = rewrite_frontmatter_field(content, "description", value).expect("rewrite");
        let field = updated
            .lines()
            .find(|line| line.starts_with("description:"))
            .expect("description");
        assert!(field.starts_with("description: \""), "{field}");
        assert!(field.contains("\\u2028"), "{field}");
        let skill = parse_skill(&updated).expect("parse");
        assert_eq!(skill.description, value);
        assert!(skill.allowed_tools.is_none(), "{skill:?}");
    }

    #[test]
    fn quote_boolean_description_scalar_makes_parse_skill_succeed() {
        let input = "---\nname: demo\ndescription: yes\n---\nbody\n";
        assert!(parse_skill(input).is_err());
        let updated = quote_plain_scalars(input).expect("quote");
        assert!(updated.contains("description: \"yes\""), "{updated}");
        let skill = parse_skill(&updated).expect("parse");
        assert_eq!(skill.description, "yes");
        let empty = "---\nname: demo\ndescription:\n---\nbody\n";
        let still = quote_plain_scalars(empty).expect("empty stays");
        assert!(parse_skill(&still).is_err());
    }
}
