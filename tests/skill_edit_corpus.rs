//! One corpus for every skill edit.
//!
//! Shapes: an indented opening fence and a leading BOM; a `#` comment that
//! matches a later heading title, inside a closed fence; `|` and `>` block
//! scalars, including a header on the next line; a flow map on `metadata`
//! and a flow sequence on `triggers`; unquoted `y`, `n`, `yes`, `no`, `on`,
//! `off`, `true`, `false`, `null`, `~` on a description that the writer then
//! replaces with a plain word; an empty quoted trigger; unknown keys left in
//! place; a heading inside a code fence and a real `## Notes` after it; a
//! missing close fence; a description longer than 1024 characters and a
//! compatibility longer than 500.

use std::fs;
use std::path::{Path, PathBuf};

use craftbag::{
    ParseError, Skill, SkillPackageWrite, add_bullet, parse_skill, replace_section,
    set_skill_frontmatter_field, set_skill_metadata_field, set_skill_triggers, split_sections,
    write_skill_package_with,
};

struct Fixture {
    name: &'static str,
    text: String,
    prefix: &'static str,
    unknown: Option<&'static str>,
}

#[test]
fn every_skill_edit_round_trips_the_corpus() {
    for fixture in accepted_fixtures() {
        let before = parse_skill(&fixture.text).unwrap_or_else(|err| {
            panic!("{} did not parse: {err}\n{}", fixture.name, fixture.text)
        });
        if fixture.name == "trigger list item block" {
            assert_eq!(
                before.triggers,
                vec!["ship it\ntoday".to_owned()],
                "{}",
                fixture.name
            );
        }
        let described = edit_description(&fixture);
        assert_frontmatter(&fixture, &before, &described, "description");
        assert_eq!(described.description, "round trip description");

        let meta = edit_metadata(&fixture);
        assert_frontmatter(&fixture, &before, &meta, "metadata");
        assert_eq!(
            meta.metadata.get("origin").map(String::as_str),
            Some("stamped")
        );
        let mut expected_meta = before.metadata.clone();
        expected_meta.insert("origin".to_owned(), "stamped".to_owned());
        assert_eq!(meta.metadata, expected_meta);

        let triggered = edit_triggers(&fixture);
        assert_frontmatter(&fixture, &before, &triggered, "triggers");
        assert_eq!(triggered.triggers, vec!["round".to_owned()]);

        let replaced = edit_package(&fixture);
        assert_frontmatter(&fixture, &before, &replaced, "package");
        assert_eq!(replaced.description, "package replace description");
        assert_eq!(replaced.user_invocable, before.user_invocable);
        assert_eq!(replaced.content, before.content);

        let sectioned = edit_section(&fixture);
        assert_same_frontmatter(&before, &sectioned);
        assert_ne!(sectioned.content, before.content);
        let bulleted = edit_bullet(&fixture);
        assert_same_frontmatter(&before, &bulleted);
    }
    for token in [
        "y", "n", "yes", "no", "on", "off", "true", "false", "null", "~",
    ] {
        replace_unquoted_description(token);
    }
    refuse_missing_close();
    refuse_overlong();
    refuse_empty_description();
}

fn accepted_fixtures() -> Vec<Fixture> {
    vec![
        fixture(
            "indented opening fence",
            "   ",
            "\
---
name: demo
description: kept
license: MIT
---

## Notes

real
",
            None,
        ),
        fixture(
            "leading BOM",
            "\u{feff}",
            "\
---
name: demo
description: kept
license: MIT
---

## Notes

real
",
            None,
        ),
        fixture(
            "frontmatter comment matching a heading",
            "",
            "\
---
name: demo
description: kept
# Notes
license: MIT
---

## Notes

real
",
            None,
        ),
        fixture(
            "block scalars",
            "",
            "\
---
name: demo
description: |
  literal line
compatibility: >
  folded line
when-to-use:
  >
  next header
license: MIT
---

## Notes

real
",
            None,
        ),
        fixture(
            "flow metadata and flow triggers",
            "",
            "\
---
name: demo
description: kept
metadata: {version: \"1\", origin: local}
triggers: [git, ship]
---

## Notes

real
",
            None,
        ),
        fixture(
            "empty quoted trigger and unknown key",
            "",
            "\
---
name: demo
description: kept
author: Ada
triggers:
  - \"\"
license: MIT
user-invocable: false
---

## Notes

real
",
            Some("author: Ada"),
        ),
        fixture(
            "two metadata maps",
            "",
            "\
---
name: demo
description: kept
metadata:
  origin: later
  version: \"1\"
metadata:
  origin: old
---

## Notes

real
",
            None,
        ),
        fixture(
            "trigger list item block",
            "",
            "\
---
name: demo
description: kept
triggers:
  - |
    ship it
    today
---

## Notes

real
",
            None,
        ),
        fixture(
            "preamble lead-in",
            "",
            "\
---
name: demo
description: kept
license: MIT
---

Lead in.

## Notes

real
",
            None,
        ),
        fixture(
            "heading inside a code fence",
            "",
            "\
---
name: demo
description: kept
---

```
## Notes
FENCED
```

## Notes

REAL
",
            None,
        ),
    ]
}

fn fixture(
    name: &'static str,
    prefix: &'static str,
    body: &str,
    unknown: Option<&'static str>,
) -> Fixture {
    Fixture {
        name,
        text: format!("{prefix}{body}"),
        prefix,
        unknown,
    }
}

fn edit_description(fixture: &Fixture) -> Skill {
    let text = rewrite_disk(fixture, |root| {
        set_skill_frontmatter_field(root, "demo", "description", "round trip description")
            .expect(fixture.name)
    });
    parse_ok(fixture, &text)
}

fn edit_metadata(fixture: &Fixture) -> Skill {
    let text = rewrite_disk(fixture, |root| {
        set_skill_metadata_field(root, "demo", "origin", "stamped").expect(fixture.name)
    });
    if fixture.name == "two metadata maps" {
        assert_eq!(text.matches("origin: stamped").count(), 2, "{text}");
        assert!(text.contains("version: \"1\""), "{text}");
    }
    parse_ok(fixture, &text)
}

fn edit_triggers(fixture: &Fixture) -> Skill {
    let text = rewrite_disk(fixture, |root| {
        set_skill_triggers(root, "demo", &["round"]).expect(fixture.name)
    });
    parse_ok(fixture, &text)
}

fn edit_package(fixture: &Fixture) -> Skill {
    let text = rewrite_disk(fixture, |root| {
        write_skill_package_with(
            root,
            "demo",
            &SkillPackageWrite {
                description: "package replace description",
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
        .expect(fixture.name)
    });
    parse_ok(fixture, &text)
}

fn edit_section(fixture: &Fixture) -> Skill {
    let text = replace_section(&fixture.text, "Notes", "next\n")
        .unwrap_or_else(|err| panic!("{} replace_section: {err}", fixture.name));
    let notes = split_sections(&text)
        .into_iter()
        .find(|section| section.title == "Notes")
        .unwrap_or_else(|| panic!("{} missing Notes\n{text}", fixture.name));
    assert!(
        notes.body.contains("next"),
        "{} notes body: {}",
        fixture.name,
        notes.body
    );
    assert!(
        !notes.body.lines().any(|line| line.trim() == "real"),
        "{} still has real: {}",
        fixture.name,
        notes.body
    );
    if fixture.name == "heading inside a code fence" {
        assert!(text.contains("FENCED"), "{text}");
        assert!(!notes.body.contains("REAL"), "{}", notes.body);
        assert!(!notes.body.contains("FENCED"), "{}", notes.body);
    }
    if fixture.name == "preamble lead-in" {
        let preamble = replace_section(&fixture.text, "preamble", "Hello.\n")
            .unwrap_or_else(|err| panic!("{} preamble: {err}", fixture.name));
        assert!(preamble.contains("name: demo"), "{preamble}");
        assert!(preamble.contains("license: MIT"), "{preamble}");
        assert!(preamble.contains("Hello."), "{preamble}");
        assert!(!preamble.contains("Lead in."), "{preamble}");
        let parsed = parse_skill(&preamble).expect("preamble parses");
        assert_eq!(parsed.name, "demo");
    }
    parse_ok(fixture, &text)
}

fn edit_bullet(fixture: &Fixture) -> Skill {
    let text = add_bullet(&fixture.text, "Notes", "one")
        .unwrap_or_else(|err| panic!("{} add_bullet: {err}", fixture.name));
    let bullet = text.find("- one").unwrap_or_else(|| panic!("{text}"));
    let close = closing_fence_end(&text);
    assert!(
        bullet > close,
        "{} bullet is inside frontmatter: {text}",
        fixture.name
    );
    if fixture.name == "heading inside a code fence" {
        let open = text.find("```").expect("open fence");
        let fence_close = text[open + 3..]
            .find("```")
            .map(|index| open + 3 + index)
            .expect("close fence");
        let notes = text.rfind("## Notes").expect("real notes");
        assert!(bullet > fence_close, "{text}");
        assert!(bullet > notes, "{text}");
        assert!(text.contains("FENCED"), "{text}");
        assert!(text.contains("REAL"), "{text}");
    }
    parse_ok(fixture, &text)
}

fn closing_fence_end(text: &str) -> usize {
    let mut offset = 0;
    let mut seen_open = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim().trim_start_matches('\u{feff}');
        if trimmed.starts_with("---") {
            if seen_open {
                return offset + line.trim_end_matches(['\n', '\r']).len();
            }
            seen_open = true;
        }
        offset += line.len();
    }
    0
}

fn assert_frontmatter(fixture: &Fixture, before: &Skill, after: &Skill, editor: &str) {
    assert_eq!(after.name, before.name, "{} {editor}", fixture.name);
    assert_eq!(after.license, before.license, "{} {editor}", fixture.name);
    assert_eq!(
        after.compatibility, before.compatibility,
        "{} {editor}",
        fixture.name
    );
    assert_eq!(
        after.allowed_tools, before.allowed_tools,
        "{} {editor}",
        fixture.name
    );
    assert_eq!(
        after.argument_hint, before.argument_hint,
        "{} {editor}",
        fixture.name
    );
    assert_eq!(
        after.when_to_use, before.when_to_use,
        "{} {editor}",
        fixture.name
    );
    assert_eq!(
        after.disable_model_invocation, before.disable_model_invocation,
        "{} {editor}",
        fixture.name
    );
    assert_eq!(after.content, before.content, "{} {editor}", fixture.name);
    match editor {
        "description" | "package" => {}
        "metadata" => {
            assert_eq!(after.description, before.description, "{}", fixture.name);
            assert_eq!(after.triggers, before.triggers, "{}", fixture.name);
            assert_eq!(
                after.user_invocable, before.user_invocable,
                "{}",
                fixture.name
            );
        }
        "triggers" => {
            assert_eq!(after.description, before.description, "{}", fixture.name);
            assert_eq!(after.metadata, before.metadata, "{}", fixture.name);
            assert_eq!(
                after.user_invocable, before.user_invocable,
                "{}",
                fixture.name
            );
        }
        _ => panic!("unknown editor {editor}"),
    }
    if editor == "description" {
        assert_eq!(after.triggers, before.triggers, "{}", fixture.name);
        assert_eq!(after.metadata, before.metadata, "{}", fixture.name);
        assert_eq!(
            after.user_invocable, before.user_invocable,
            "{}",
            fixture.name
        );
    }
    if editor == "package" {
        assert_eq!(after.triggers, before.triggers, "{}", fixture.name);
        assert_eq!(after.metadata, before.metadata, "{}", fixture.name);
    }
}

fn assert_same_frontmatter(before: &Skill, after: &Skill) {
    assert_eq!(after.name, before.name);
    assert_eq!(after.description, before.description);
    assert_eq!(after.triggers, before.triggers);
    assert_eq!(after.license, before.license);
    assert_eq!(after.compatibility, before.compatibility);
    assert_eq!(after.metadata, before.metadata);
    assert_eq!(after.allowed_tools, before.allowed_tools);
    assert_eq!(after.user_invocable, before.user_invocable);
    assert_eq!(
        after.disable_model_invocation,
        before.disable_model_invocation
    );
    assert_eq!(after.argument_hint, before.argument_hint);
    assert_eq!(after.when_to_use, before.when_to_use);
}

fn parse_ok(fixture: &Fixture, text: &str) -> Skill {
    if !fixture.prefix.is_empty() {
        assert!(
            text.starts_with(fixture.prefix),
            "{} dropped the opening prefix: {text}",
            fixture.name
        );
    }
    if let Some(unknown) = fixture.unknown {
        assert!(
            frontmatter_lines(text)
                .iter()
                .any(|line| line.trim() == unknown),
            "{} dropped {unknown} from frontmatter: {text}",
            fixture.name
        );
    }
    if fixture.name == "frontmatter comment matching a heading" {
        assert!(
            frontmatter_lines(text)
                .iter()
                .any(|line| line.trim() == "# Notes"),
            "frontmatter comment missing: {text}"
        );
    }
    parse_skill(text).unwrap_or_else(|err| panic!("{}: {err}\n{text}", fixture.name))
}

fn rewrite_disk(fixture: &Fixture, edit: impl FnOnce(&Path) -> PathBuf) -> String {
    let root = tempfile::tempdir().expect("root");
    let pkg = root.path().join("demo");
    fs::create_dir_all(&pkg).expect("mkdir");
    fs::write(pkg.join("SKILL.md"), &fixture.text).expect("write");
    let path = edit(root.path());
    fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", fixture.name))
}

fn replace_unquoted_description(token: &str) {
    let text = format!("---\nname: demo\ndescription: {token}\nlicense: MIT\n---\nbody\n");
    assert!(parse_skill(&text).is_err(), "{token}");
    let root = tempfile::tempdir().expect("root");
    let pkg = root.path().join("demo");
    fs::create_dir_all(&pkg).expect("mkdir");
    let path = pkg.join("SKILL.md");
    fs::write(&path, &text).expect("write");
    set_skill_frontmatter_field(root.path(), "demo", "description", "plain word").expect(token);
    let updated = fs::read_to_string(&path).expect("read");
    let skill = parse_skill(&updated).unwrap_or_else(|err| panic!("{token}: {err}\n{updated}"));
    assert_eq!(skill.description, "plain word", "{token}");
    assert_eq!(skill.name, "demo", "{token}");
    assert_eq!(skill.license.as_deref(), Some("MIT"), "{token}");
    assert_eq!(skill.content.trim(), "body", "{token}");
}

fn frontmatter_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let trimmed = line.trim().trim_start_matches('\u{feff}');
        if trimmed.starts_with("---") {
            if inside {
                break;
            }
            inside = true;
            continue;
        }
        if inside {
            lines.push(line);
        }
    }
    lines
}

fn refuse_missing_close() {
    let text = "\
---
name: demo
description: first
# Notes
license: MIT

## Notes

real
";
    let parsed = parse_skill(text).expect_err("missing close");
    assert_eq!(parsed, ParseError::MissingFrontmatter);
    assert_editors_leave_bytes(text, &parsed.to_string());
}

fn refuse_empty_description() {
    let text = "\
---
name: demo
description: kept
---

## Notes

real
";
    let root = tempfile::tempdir().expect("root");
    let pkg = root.path().join("demo");
    fs::create_dir_all(&pkg).expect("mkdir");
    let path = pkg.join("SKILL.md");
    fs::write(&path, text).expect("write");
    let original = fs::read(&path).expect("bytes");
    let err = set_skill_frontmatter_field(root.path(), "demo", "description", "")
        .expect_err("empty description");
    assert_eq!(err, "description value is empty");
    assert_eq!(fs::read(&path).expect("read"), original);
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
}

fn refuse_overlong() {
    let long_description = "d".repeat(1025);
    let description_doc =
        format!("---\nname: demo\ndescription: {long_description}\nlicense: MIT\n---\nbody\n");
    let description_err = parse_skill(&description_doc).expect_err("long description");
    assert_editors_leave_bytes(&description_doc, &description_err.to_string());

    let long_compatibility = "c".repeat(501);
    let compatibility_doc = format!(
        "---\nname: demo\ndescription: kept\ncompatibility: {long_compatibility}\n---\nbody\n"
    );
    let compatibility_err = parse_skill(&compatibility_doc).expect_err("long compatibility");
    assert_editors_leave_bytes(&compatibility_doc, &compatibility_err.to_string());
}

fn assert_editors_leave_bytes(text: &str, class: &str) {
    let root = tempfile::tempdir().expect("root");
    let pkg = root.path().join("demo");
    fs::create_dir_all(&pkg).expect("mkdir");
    let path = pkg.join("SKILL.md");
    fs::write(&path, text).expect("write");
    let original = fs::read(&path).expect("bytes");
    let errors = [
        set_skill_frontmatter_field(root.path(), "demo", "description", "plain")
            .expect_err("description"),
        set_skill_metadata_field(root.path(), "demo", "origin", "community").expect_err("metadata"),
        set_skill_triggers(root.path(), "demo", &["round"]).expect_err("triggers"),
        write_skill_package_with(
            root.path(),
            "demo",
            &SkillPackageWrite {
                description: "plain",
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
        .expect_err("replace"),
    ];
    for err in errors {
        assert_eq!(err, class, "{err}");
        assert_eq!(fs::read(&path).expect("read"), original);
    }
    assert_eq!(
        replace_section(text, "Notes", "next\n").expect_err("section"),
        class
    );
    assert_eq!(add_bullet(text, "Notes", "one").expect_err("bullet"), class);
}
