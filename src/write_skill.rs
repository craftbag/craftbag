//! Write one skill package directory and a quoted `SKILL.md`.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::ParseError;
use crate::parse::{
    normalize_skill_name, skill_names_equal, validate_skill_name, yaml_plain_scalar_needs_quotes,
};

/// Write `root/name/SKILL.md`.
///
/// `name` is always a double-quoted scalar, so `on` and `null` load as
/// text. `description` is quoted when the bare word would be a YAML
/// boolean or null, or when it contains `#`, a quote, or a newline.
/// Any other description stays plain, which is how `craftbag new demo`
/// writes its placeholder. An IO error names the path.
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
        },
    )
}

/// Markdown body and `user-invocable` for one new package.
///
/// `body: None` is the placeholder heading and
/// `Instructions for the agent.` `user_invocable: None` omits the key,
/// which parses as true. `Some` writes `user-invocable`.
pub struct SkillPackageWrite<'a> {
    pub description: &'a str,
    pub body: Option<&'a str>,
    pub user_invocable: Option<bool>,
}

/// Write `root/name/SKILL.md` with a host body and invocation flag.
///
/// Quoting, the name check, and the NFKC sibling refusal match
/// [`write_skill_package`].
pub fn write_skill_package_with(
    root: &Path,
    name: &str,
    spec: &SkillPackageWrite<'_>,
) -> Result<PathBuf, String> {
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
    let skill_md = package.join("SKILL.md");
    let skill_md_lower = package.join("skill.md");
    if skill_md.exists() || skill_md_lower.exists() {
        let shown = if skill_md.exists() {
            skill_md
        } else {
            skill_md_lower
        };
        return Err(format!("skill already exists: {}", show_path(&shown)));
    }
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

fn description_needs_quotes(description: &str) -> bool {
    yaml_plain_scalar_needs_quotes(description)
        || description
            .chars()
            .any(|c| matches!(c, '#' | '"' | '\'' | '\n' | '\r'))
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
    let meta = std::fs::symlink_metadata(package).ok()?;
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
        SkillPackageWrite, commit_new_file, write_skill_package, write_skill_package_with,
    };
    use crate::parse_skill;
    use std::io::Write;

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
    }
}
