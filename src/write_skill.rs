//! Write one skill package directory and a quoted `SKILL.md`.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::ParseError;
use crate::parse::{
    normalize_skill_name, opening_fence_prefix, skill_names_equal, unquoted_yaml_flow_collection,
    validate_skill_name, yaml_block_scalar_style, yaml_fence_line_ok,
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
        },
    )
}

/// Markdown body and `user-invocable` for one package.
///
/// On create, `body: None` is still the placeholder (`# {name}` and
/// `Instructions for the agent.`) and `user_invocable: None` still omits
/// the key, which parses as true. `Some` writes `user-invocable`.
/// On replace, a field the caller did not set stays, and `body: None`
/// keeps the existing body. `false` still returns `skill already exists:`.
/// An update of one field uses the same quoting and keeps the other keys.
/// Setting one string key under `metadata` quotes it the same way as a
/// description and leaves the other metadata keys and the body in place.
pub struct SkillPackageWrite<'a> {
    pub description: &'a str,
    pub body: Option<&'a str>,
    pub user_invocable: Option<bool>,
    pub replace: bool,
}

/// Write `root/name/SKILL.md` with a host body and invocation flag.
///
/// Quoting, the name check, and the NFKC sibling refusal match
/// [`write_skill_package`].
/// On replace, a field the caller did not set stays, and `body: None`
/// keeps the existing body. That still holds when the opening `---` has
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
    if let Some(err) = over_long_scalar("description", spec.description) {
        return Err(err);
    }
    if let Some(existing) = existing_skill_file(&package) {
        if !spec.replace {
            return Err(format!("skill already exists: {}", show_path(&existing)));
        }
        if let Some(err) = skill_symlink_refused(root, &existing) {
            return Err(err);
        }
        let text = std::fs::read_to_string(&existing).map_err(|err| io_error(&existing, &err))?;
        let body = apply_replace(&text, &name, spec)?;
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
    let body = render_skill_markdown(&name, spec);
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
pub fn set_skill_frontmatter_field(
    root: &Path,
    name: &str,
    field: &str,
    value: &str,
) -> Result<PathBuf, String> {
    frontmatter_assignment(field, value)?;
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
    let ending = default_ending(&split_kept_lines(&text));
    let block = render_triggers_block(triggers, ending);
    let updated = rewrite_frontmatter_lines(&text, "triggers", ["triggers", "triggers"], |_| {
        block.clone()
    })?;
    write_file_bytes(&path, updated.as_bytes())?;
    Ok(path)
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
    if description_needs_quotes(value) || flow_break || value.trim() != value || value.is_empty() {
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

fn apply_replace(
    content: &str,
    name: &str,
    spec: &SkillPackageWrite<'_>,
) -> Result<String, String> {
    let (prefix, editable) = match opening_fence_prefix(content) {
        Some((prefix, rest)) => (prefix, rest),
        None => ("", content),
    };
    if closing_fence_index(&split_kept_lines(editable)).is_none() {
        return Err("missing YAML frontmatter".to_owned());
    }
    let quoted_name = quote_yaml_double(name);
    let mut text = rewrite_frontmatter_lines(editable, "name", ["name", "name"], |_| {
        format!("name: {quoted_name}")
    })?;
    text = rewrite_frontmatter_field(&text, "description", spec.description)?;
    if let Some(flag) = spec.user_invocable {
        let word = if flag { "true" } else { "false" };
        text = rewrite_frontmatter_field(&text, "user-invocable", word)?;
    }
    if let Some(body) = spec.body {
        text = replace_markdown_body(&text, body)?;
    }
    if prefix.is_empty() {
        return Ok(text);
    }
    let mut out = String::with_capacity(prefix.len() + text.len());
    out.push_str(prefix);
    out.push_str(&text);
    Ok(out)
}

fn render_skill_markdown(name: &str, file: &SkillPackageWrite<'_>) -> String {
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
    out
}

fn description_needs_quotes(value: &str) -> bool {
    yaml_plain_scalar_needs_quotes(value)
        || value
            .chars()
            .any(|c| matches!(c, '#' | '"' | '\'' | '\n' | '\r'))
        || yaml_block_scalar_style(value).is_some()
        || unquoted_yaml_flow_collection(value)
        || value.trim() != value
}

fn quote_yaml_double(raw: &str) -> String {
    let mut out = String::from("\"");
    for c in raw.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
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
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return None;
        }
        Err(err) => return Some(io_error(path, &err)),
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

fn rewrite_frontmatter_field(content: &str, field: &str, value: &str) -> Result<String, String> {
    let (aliases, parsed_flag) = frontmatter_assignment(field, value)?;
    rewrite_frontmatter_lines(content, field, aliases, |key| match parsed_flag {
        Some(flag) => render_bool_line(key, flag),
        None => render_field_line(key, value),
    })
}

fn rewrite_frontmatter_lines(
    content: &str,
    field: &str,
    aliases: [&str; 2],
    line_for: impl Fn(&str) -> String,
) -> Result<String, String> {
    let (prefix, content) = opening_fence_parts(content);
    let lines = split_kept_lines(content);
    let ending = default_ending(&lines);
    let mut out = String::new();
    let mut in_frontmatter = false;
    let mut saw_open = false;
    let mut saw_close = false;
    let mut replaced = false;
    let mut index = 0;
    while index < lines.len() {
        let (text, full) = lines[index];
        if !in_frontmatter {
            out.push_str(full);
            if !saw_open && fence_line(text) {
                saw_open = true;
                in_frontmatter = true;
            }
            index += 1;
            continue;
        }
        if fence_line(text) {
            saw_close = true;
            if !replaced {
                out.push_str(&line_for(insert_field_name(field)));
                out.push_str(ending);
            }
            for (_, full_rest) in lines.iter().skip(index) {
                out.push_str(full_rest);
            }
            break;
        }
        if let Some(key) = top_level_field_key(text) {
            if aliases.contains(&key) {
                out.push_str(&line_for(key));
                out.push_str(line_ending(full, ending));
                replaced = true;
                index = skip_field_tail(&lines, index + 1);
                continue;
            }
        }
        out.push_str(full);
        index += 1;
    }
    if !saw_open || !saw_close {
        return Err("missing YAML frontmatter".to_owned());
    }
    Ok(restore_opening_prefix(prefix, out))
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

fn rewrite_metadata_key(content: &str, key: &str, value: &str) -> Result<String, String> {
    let (prefix, content) = opening_fence_parts(content);
    let lines = split_kept_lines(content);
    let ending = default_ending(&lines);
    let mut out = String::new();
    let mut in_frontmatter = false;
    let mut saw_open = false;
    let mut saw_close = false;
    let mut saw_metadata = false;
    let mut index = 0;
    while index < lines.len() {
        let (text, full) = lines[index];
        if !in_frontmatter {
            out.push_str(full);
            if !saw_open && fence_line(text) {
                saw_open = true;
                in_frontmatter = true;
            }
            index += 1;
            continue;
        }
        if fence_line(text) {
            saw_close = true;
            if !saw_metadata {
                out.push_str("metadata:");
                out.push_str(ending);
                out.push_str("  ");
                out.push_str(&render_field_line(key, value));
                out.push_str(ending);
            }
            for (_, full_rest) in lines.iter().skip(index) {
                out.push_str(full_rest);
            }
            break;
        }
        if top_level_field_key(text) == Some("metadata") {
            let inline = metadata_inline_value(text);
            if inline.is_empty() {
                out.push_str(full);
                let end = metadata_block_end(&lines, index + 1);
                let block = rewrite_metadata_block(&lines[index + 1..end], key, value, ending)?;
                out.push_str(&block);
                saw_metadata = true;
                index = end;
                continue;
            }
            if inline.starts_with('{') {
                let rewritten = rewrite_flow_metadata_line(text, key, value)?;
                out.push_str(&rewritten);
                out.push_str(line_ending(full, ending));
                saw_metadata = true;
                index += 1;
                continue;
            }
            return Err("metadata must be a map".to_owned());
        }
        out.push_str(full);
        index += 1;
    }
    if !saw_open || !saw_close {
        return Err("missing YAML frontmatter".to_owned());
    }
    Ok(restore_opening_prefix(prefix, out))
}

fn opening_fence_parts(content: &str) -> (&str, &str) {
    match opening_fence_prefix(content) {
        Some((prefix, rest)) => (prefix, rest),
        None => ("", content),
    }
}

fn restore_opening_prefix(prefix: &str, text: String) -> String {
    if prefix.is_empty() {
        return text;
    }
    let mut out = String::with_capacity(prefix.len() + text.len());
    out.push_str(prefix);
    out.push_str(&text);
    out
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

fn metadata_block_end(lines: &[(&str, &str)], start: usize) -> usize {
    skip_field_tail(lines, start)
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
    let mut index = 0;
    while index < lines.len() {
        let (text, full) = lines[index];
        if let Some(found) = indented_field_key(text) {
            if plain_metadata_key(found) == key {
                sibling_indent = leading_ws(text).to_owned();
                out.push_str(&sibling_indent);
                out.push_str(&render_field_line(key, value));
                out.push_str(line_ending(full, ending));
                replaced = true;
                index = skip_deeper_than(lines, index + 1, indent_width(text));
                continue;
            }
            sibling_indent = leading_ws(text).to_owned();
        }
        out.push_str(full);
        index += 1;
    }
    if !replaced {
        out.push_str(&sibling_indent);
        out.push_str(&render_field_line(key, value));
        out.push_str(ending);
    }
    Ok(out)
}

fn flow_metadata_value(value: &str) -> String {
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
    let rest = rest.trim();
    let Some(inner) = rest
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
    Ok(format!("metadata: {{{}}}", kept.join(", ")))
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

fn closing_fence_index(lines: &[(&str, &str)]) -> Option<usize> {
    let mut in_frontmatter = false;
    for (index, (text, _)) in lines.iter().enumerate() {
        if !in_frontmatter {
            in_frontmatter = fence_line(text);
            continue;
        }
        if fence_line(text) {
            return Some(index);
        }
    }
    None
}

fn replace_markdown_body(content: &str, body: &str) -> Result<String, String> {
    let lines = split_kept_lines(content);
    let ending = default_ending(&lines);
    let Some(close_at) = closing_fence_index(&lines) else {
        return Err("missing YAML frontmatter".to_owned());
    };
    let mut out = String::new();
    for (_, full) in lines.iter().take(close_at + 1) {
        out.push_str(full);
    }
    if !out.ends_with('\n') {
        out.push_str(ending);
    }
    out.push_str(ending);
    out.push_str(body);
    if !body.ends_with('\n') {
        out.push_str(ending);
    }
    Ok(out)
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

fn default_ending<'a>(lines: &[(&'a str, &'a str)]) -> &'a str {
    for (_, full) in lines {
        if full.ends_with("\r\n") {
            return "\r\n";
        }
        if full.ends_with('\n') {
            return "\n";
        }
    }
    "\n"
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

fn fence_line(text: &str) -> bool {
    if line_is_indented(text) {
        return false;
    }
    yaml_fence_line_ok(text.trim_start_matches('\u{feff}'))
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
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return None;
        }
        Err(err) => return Some(io_error(package, &err)),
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
    use super::{
        SkillPackageWrite, commit_new_file, set_skill_frontmatter_field, set_skill_metadata_field,
        set_skill_triggers, write_skill_package, write_skill_package_with,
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
}
