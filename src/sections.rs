//! Split a SKILL.md body into flat, addressable heading sections.
//!
//! Matching agentskills-core: slug keys, `-2` / `-3` on collision, preamble
//! before the first heading, and a parent does not include child headings.
//! Token estimate is 4 characters per token. Below
//! [`WHOLE_BODY_CHEAPER_TOKENS`] the whole body is cheaper than outline
//! then section. Does not read `scripts/` / `references/` / `assets/`.
//! An opening fence with no close makes `replace_section` and `add_bullet`
//! return `missing YAML frontmatter`, and `split_sections` returns no headings.

use crate::parse::frontmatter_body_offset;
use crate::sanitize_error_token;

/// Cheap heuristic used by agentskills-core `estimate_tokens`.
pub const CHARS_PER_TOKEN: usize = 4;
/// Below this, outline-then-section costs more than the whole body.
pub const WHOLE_BODY_CHEAPER_TOKENS: usize = 1000;

/// One heading (or the preamble) plus the text until the next heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillSection {
    /// Slug key (`setup`, `setup-2`, `preamble`).
    pub key: String,
    /// Heading text without `#`, or `Preamble`.
    pub title: String,
    /// 0 for preamble, 1-6 for ATX headings.
    pub level: u8,
    /// Heading line plus body, or preamble text only.
    pub body: String,
}

/// Section keys and token costs for a SKILL.md body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillOutline {
    pub sections: Vec<SkillSectionMeta>,
    pub whole_tokens: usize,
    pub whole_body_is_cheaper: bool,
}

/// One outline row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillSectionMeta {
    pub key: String,
    pub title: String,
    pub tokens: usize,
}

/// `ceil(chars / 4)`. Empty text is 0.
pub fn estimate_tokens(text: &str) -> usize {
    let n = text.chars().count();
    if n == 0 {
        0
    } else {
        n.div_ceil(CHARS_PER_TOKEN)
    }
}

/// Split `content` into flat sections. Parent text stops at the next
/// heading of any level. ATX lines inside a fenced ` ``` ` / `~~~ `
/// block are not headings. A section replace and a bullet insert use
/// this fence rule, so a heading inside a fence is not a section boundary.
/// A `#` line between the frontmatter fences is not a heading either,
/// including one with up to three leading spaces. An opening fence with
/// no close makes `replace_section` and `add_bullet` return
/// `missing YAML frontmatter`, and `split_sections` returns no headings.
pub fn split_sections(content: &str) -> Vec<SkillSection> {
    if crate::parse::frontmatter_unclosed(content) {
        return Vec::new();
    }
    let headings = atx_offsets(content);
    let mut out = Vec::new();
    let mut used: Vec<String> = Vec::new();

    if headings.is_empty() {
        let body = content.trim();
        if !body.is_empty() {
            out.push(SkillSection {
                key: unique_key("preamble", &mut used),
                title: "Preamble".to_owned(),
                level: 0,
                body: body.to_owned(),
            });
        }
        return out;
    }

    let first_at = headings[0].start;
    let preamble = content[..first_at].trim();
    if !preamble.is_empty() {
        out.push(SkillSection {
            key: unique_key("preamble", &mut used),
            title: "Preamble".to_owned(),
            level: 0,
            body: preamble.to_owned(),
        });
    }

    for (i, heading) in headings.iter().enumerate() {
        let end = headings
            .get(i + 1)
            .map(|next| next.start)
            .unwrap_or(content.len());
        let body = content[heading.start..end].trim_end().to_owned();
        let slug = slugify(&heading.title);
        out.push(SkillSection {
            key: unique_key(&slug, &mut used),
            title: heading.title.clone(),
            level: heading.level,
            body,
        });
    }
    out
}

/// Replace the body of the section named `key`.
///
/// `key` matches the slug or the heading title. The heading line stays.
/// A heading inside a fence is not the end of the section.
/// When no matching heading exists, a `## {key}` heading is appended to
/// the body and then given `body`.
pub fn replace_section(content: &str, key: &str, body: &str) -> Result<String, String> {
    if crate::parse::frontmatter_unclosed(content) {
        return Err("missing YAML frontmatter".to_owned());
    }
    if let Some(err) = crate::parse::rejected_overlong_scalar(content) {
        return Err(err);
    }
    let (content, span) = with_section(content, key)?;
    let mut section = String::new();
    if span.heading {
        let heading = first_line(&content[span.start..span.end]);
        section.push_str(heading);
        if !heading.ends_with('\n') {
            section.push('\n');
        }
        section.push('\n');
    }
    section.push_str(body);
    if !body.ends_with('\n') {
        section.push('\n');
    }
    let mut out = String::new();
    out.push_str(&content[..span.start]);
    out.push_str(&section);
    out.push_str(&content[span.end..]);
    Ok(out)
}

/// Insert one bullet at the end of the section named `key`.
///
/// The bullet is `- {text}` unless `text` already starts with `- `.
/// A heading inside a fence is not the end of the section.
/// When no matching heading exists, a `## {key}` heading is appended to
/// the body and the bullet is inserted under it.
pub fn add_bullet(content: &str, key: &str, text: &str) -> Result<String, String> {
    if crate::parse::frontmatter_unclosed(content) {
        return Err("missing YAML frontmatter".to_owned());
    }
    if let Some(err) = crate::parse::rejected_overlong_scalar(content) {
        return Err(err);
    }
    let (content, span) = with_section(content, key)?;
    let section = &content[span.start..span.end];
    let kept = section.trim_end().len();
    let item = if text.starts_with("- ") {
        text.to_owned()
    } else {
        format!("- {text}")
    };
    let mut out = String::new();
    out.push_str(&content[..span.start]);
    out.push_str(&section[..kept]);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&item);
    if !item.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&section[kept..]);
    out.push_str(&content[span.end..]);
    Ok(out)
}

struct AtxAt {
    start: usize,
    level: u8,
    title: String,
}

struct SectionSpan {
    start: usize,
    end: usize,
    heading: bool,
}

fn atx_offsets(content: &str) -> Vec<AtxAt> {
    let mut headings = Vec::new();
    let mut offset = 0;
    let mut fence: Option<(u8, usize)> = None;
    let body_at = frontmatter_body_offset(content);
    for line in content.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        if line_start < body_at {
            continue;
        }
        if let Some((ch, n)) = fence {
            if closes_fence(line, ch, n) {
                fence = None;
            }
        } else if let Some(open) = opening_fence(line) {
            fence = Some(open);
        } else if let Some((level, title)) = atx_heading(line) {
            headings.push(AtxAt {
                start: line_start,
                level,
                title,
            });
        }
    }
    headings
}

fn with_section(content: &str, key: &str) -> Result<(String, SectionSpan), String> {
    if let Ok(span) = section_span(content, key) {
        return Ok((content.to_owned(), span));
    }
    let created = append_missing_heading(content, key);
    let span = section_span(&created, key)?;
    Ok((created, span))
}

fn append_missing_heading(content: &str, key: &str) -> String {
    let mut out = content.to_owned();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.ends_with("\n\n") {
        out.push('\n');
    }
    out.push_str("## ");
    out.push_str(key);
    out.push('\n');
    out.push('\n');
    out
}

fn section_span(content: &str, key: &str) -> Result<SectionSpan, String> {
    let headings = atx_offsets(content);
    let mut used = Vec::new();
    let body_at = frontmatter_body_offset(content);
    let preamble_end = headings
        .first()
        .map(|heading| heading.start)
        .unwrap_or(content.len());
    if !content[..preamble_end].trim().is_empty() {
        let slug = unique_key("preamble", &mut used);
        if key == slug {
            let start = body_at.min(preamble_end);
            return Ok(SectionSpan {
                start,
                end: preamble_end,
                heading: false,
            });
        }
    }
    for (i, heading) in headings.iter().enumerate() {
        let slug = unique_key(&slugify(&heading.title), &mut used);
        let matches =
            key == slug || key == heading.title || key.eq_ignore_ascii_case(&heading.title);
        if matches {
            let end = headings
                .get(i + 1)
                .map(|next| next.start)
                .unwrap_or(content.len());
            return Ok(SectionSpan {
                start: heading.start,
                end,
                heading: true,
            });
        }
    }
    Err(unknown_section_message(key, &split_sections(content)))
}

fn first_line(section: &str) -> &str {
    match section.find('\n') {
        Some(index) => &section[..=index],
        None => section,
    }
}

/// Outline rows plus the cheaper-than-section hint.
pub fn outline_of(content: &str) -> SkillOutline {
    let sections = split_sections(content);
    let whole_tokens = estimate_tokens(content.trim());
    SkillOutline {
        sections: sections
            .iter()
            .map(|s| SkillSectionMeta {
                key: s.key.clone(),
                title: s.title.clone(),
                tokens: estimate_tokens(&s.body),
            })
            .collect(),
        whole_tokens,
        whole_body_is_cheaper: whole_tokens < WHOLE_BODY_CHEAPER_TOKENS,
    }
}

/// Body for `key`, or an error that lists the keys that exist.
pub fn skill_section(content: &str, key: &str) -> Result<SkillSection, String> {
    let sections = split_sections(content);
    match sections.iter().find(|s| s.key == key) {
        Some(found) => Ok(found.clone()),
        None => Err(unknown_section_message(key, &sections)),
    }
}

/// One-line miss. `key` is sanitized like other host-echoed tokens.
pub fn unknown_section_message(key: &str, sections: &[SkillSection]) -> String {
    let shown = sanitize_error_token(key);
    if sections.is_empty() {
        return format!("unknown section: {shown} (no headings)");
    }
    let keys: Vec<String> = sections
        .iter()
        .map(|s| sanitize_error_token(&s.key))
        .collect();
    format!("unknown section: {shown} (available: {})", keys.join(", "))
}

/// CommonMark opening fence: 0-3 spaces, then 3+ backticks or tildes.
fn opening_fence(line: &str) -> Option<(u8, usize)> {
    let rest = trim_line_end(line);
    let rest = skip_atx_indent(rest)?;
    let bytes = rest.as_bytes();
    let first = *bytes.first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let n = bytes.iter().take_while(|&&b| b == first).count();
    if n < 3 {
        return None;
    }
    Some((first, n))
}

/// Close only on the same fence character, at least as long, then blanks.
fn closes_fence(line: &str, ch: u8, n: usize) -> bool {
    let rest = trim_line_end(line);
    let Some(rest) = skip_atx_indent(rest) else {
        return false;
    };
    let bytes = rest.as_bytes();
    if bytes.first().copied() != Some(ch) {
        return false;
    }
    let m = bytes.iter().take_while(|&&b| b == ch).count();
    if m < n {
        return false;
    }
    rest[m..].trim().is_empty()
}

fn trim_line_end(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r'])
}

/// Up to 3 leading spaces, like ATX. Four spaces is indented code, not a fence.
fn skip_atx_indent(line: &str) -> Option<&str> {
    let bytes = line.as_bytes();
    let mut spaces = 0;
    while spaces < 3 && spaces < bytes.len() && bytes[spaces] == b' ' {
        spaces += 1;
    }
    if spaces == 3 && spaces < bytes.len() && bytes[spaces] == b' ' {
        return None;
    }
    Some(&line[spaces..])
}

fn atx_heading(line: &str) -> Option<(u8, String)> {
    let rest = skip_atx_indent(trim_line_end(line))?;
    let hashes = rest.bytes().take_while(|b| *b == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let after = &rest[hashes..];
    if after.is_empty() || !after.starts_with([' ', '\t']) {
        return None;
    }
    let mut title = after.trim().to_owned();
    while title.ends_with('#') {
        let stripped = title.trim_end_matches('#');
        if stripped.ends_with(' ') || stripped.ends_with('\t') || stripped.is_empty() {
            title = stripped.trim_end().to_owned();
        } else {
            break;
        }
    }
    Some((hashes as u8, title))
}

fn slugify(title: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in title.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let out = out.trim_end_matches('-').to_owned();
    if out.is_empty() {
        "section".to_owned()
    } else {
        out
    }
}

fn unique_key(slug: &str, used: &mut Vec<String>) -> String {
    if !used.iter().any(|k| k == slug) {
        used.push(slug.to_owned());
        return slug.to_owned();
    }
    let mut n = 2;
    loop {
        let candidate = format!("{slug}-{n}");
        if !used.iter().any(|k| k == &candidate) {
            used.push(candidate.clone());
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CHARS_PER_TOKEN, WHOLE_BODY_CHEAPER_TOKENS, add_bullet, estimate_tokens, outline_of,
        replace_section, skill_section, slugify, split_sections,
    };

    const SAMPLE: &str = "\
Lead-in paragraph.

# Setup
Install the tool.

## Details
Nested steps.

# Setup
Second setup.

# Roles
On-call owns the page.
";

    #[test]
    fn estimate_tokens_is_four_chars() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("abcde"), 2);
        assert_eq!(CHARS_PER_TOKEN, 4);
        assert_eq!(WHOLE_BODY_CHEAPER_TOKENS, 1000);
    }

    #[test]
    fn preamble_and_flat_parent_exclude_children() {
        let sections = split_sections(SAMPLE);
        let keys: Vec<&str> = sections.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["preamble", "setup", "details", "setup-2", "roles"]);
        assert_eq!(sections[0].title, "Preamble");
        assert_eq!(sections[0].level, 0);
        assert!(sections[0].body.contains("Lead-in"));
        assert!(!sections[1].body.contains("Nested steps"));
        assert!(sections[2].body.contains("Nested steps"));
        assert_eq!(sections[3].title, "Setup");
        assert!(sections[3].body.contains("Second setup"));
    }

    #[test]
    fn no_headings_is_preamble() {
        let sections = split_sections("just text\n");
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].key, "preamble");
        assert_eq!(sections[0].body, "just text");
    }

    #[test]
    fn empty_body_has_no_sections() {
        assert!(split_sections("").is_empty());
        assert!(split_sections("   \n").is_empty());
    }

    #[test]
    fn heading_preamble_collision_gets_dash_two() {
        let sections = split_sections("# Preamble\nbody\n");
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].key, "preamble");
        let both = split_sections("intro\n\n# Preamble\nbody\n");
        let keys: Vec<&str> = both.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["preamble", "preamble-2"]);
    }

    #[test]
    fn punctuation_heading_slug_is_section() {
        assert_eq!(slugify("!!!"), "section");
        assert_eq!(slugify("Set Up"), "set-up");
        assert_eq!(slugify("Rôles"), "rôles");
    }

    #[test]
    fn outline_marks_small_body_cheaper() {
        let outline = outline_of(SAMPLE);
        assert!(outline.whole_body_is_cheaper);
        assert_eq!(outline.sections.len(), 5);
        assert_eq!(outline.sections[1].key, "setup");
        assert!(outline.sections[1].tokens > 0);
    }

    #[test]
    fn outline_marks_large_body_not_cheaper() {
        let long = format!("# Big\n{}\n", "word ".repeat(1200));
        let outline = outline_of(&long);
        assert!(outline.whole_tokens >= WHOLE_BODY_CHEAPER_TOKENS);
        assert!(!outline.whole_body_is_cheaper);
    }

    #[test]
    fn skill_section_returns_body_or_lists_keys() {
        let setup = skill_section(SAMPLE, "setup").expect("setup");
        assert!(setup.body.starts_with("# Setup"));
        assert!(!setup.body.contains("Nested steps"));
        let err = skill_section(SAMPLE, "missing").expect_err("miss");
        assert!(err.contains("unknown section: missing"));
        assert!(err.contains("preamble, setup, details, setup-2, roles"));
        let hostile = skill_section(SAMPLE, "bad\nkey").expect_err("nl");
        assert!(!hostile.contains('\n'));
        assert!(hostile.contains("bad?key"));
    }

    #[test]
    fn atx_needs_space_and_strips_closing_hashes() {
        let hash_run = split_sections("#Not a heading\n# Real ##\n");
        assert_eq!(hash_run.len(), 2);
        assert_eq!(hash_run[0].key, "preamble");
        assert!(hash_run[0].body.contains("#Not a heading"));
        assert_eq!(hash_run[1].title, "Real");
        assert_eq!(hash_run[1].key, "real");
    }

    #[test]
    fn fenced_hash_comments_are_not_headings() {
        let body = "\
# Setup

Run the installer.

```bash
# Install deps
npm install
# Build
npm run build
```

More setup prose that belongs to Setup.

# Usage

Use it.
";
        let sections = split_sections(body);
        let keys: Vec<&str> = sections.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["setup", "usage"], "keys={keys:?}");
        assert!(
            sections[0].body.contains("More setup prose"),
            "parent must keep post-fence prose: {}",
            sections[0].body
        );
        assert!(
            sections[0].body.contains("# Install deps"),
            "fence body stays in Setup: {}",
            sections[0].body
        );
        let setup = skill_section(body, "setup").expect("setup");
        assert!(setup.body.contains("More setup prose"), "{}", setup.body);
        assert!(skill_section(body, "install-deps").is_err());
        assert!(skill_section(body, "build").is_err());
    }

    #[test]
    fn replace_section_ignores_a_fenced_heading() {
        let content = concat!(
            "---\nname: demo\ndescription: d\n---\n\n",
            "## Notes\n\nintro\n\n",
            "```markdown\n## Not a heading\n```\n\n",
            "still notes\n\n## Later\n\nlater\n",
        );
        let updated = replace_section(content, "Notes", "replaced").expect("replace");
        assert!(updated.contains("name: demo"), "{updated}");
        assert!(updated.contains("description: d"), "{updated}");
        assert!(updated.contains("## Later"), "{updated}");
        assert!(updated.contains("later"), "{updated}");
        assert!(!updated.contains("intro"), "{updated}");
        assert!(!updated.contains("still notes"), "{updated}");
        assert!(!updated.contains("## Not a heading"), "{updated}");
        let notes = split_sections(&updated)
            .into_iter()
            .find(|section| section.key == "notes")
            .expect("notes");
        assert!(notes.body.contains("replaced"), "{}", notes.body);
        assert!(!notes.body.contains("intro"), "{}", notes.body);
    }

    #[test]
    fn add_bullet_ignores_a_fenced_heading() {
        let content = concat!(
            "---\nname: demo\ndescription: d\n---\n\n",
            "## Notes\n\nintro\n\n",
            "```markdown\n## Not a heading\n```\n\n",
            "still notes\n\n## Later\n\nlater\n",
        );
        let updated = add_bullet(content, "Notes", "one more").expect("bullet");
        assert!(updated.contains("name: demo"), "{updated}");
        assert!(updated.contains("description: d"), "{updated}");
        let fence = updated.find("## Not a heading").expect("fenced heading");
        let close = updated[fence..]
            .find("```")
            .map(|index| fence + index)
            .expect("close");
        let bullet = updated.find("- one more").expect("bullet");
        let later = updated.find("## Later").expect("later heading");
        assert!(bullet > close && bullet < later, "{updated}");
        assert!(updated.contains("later"), "{updated}");
        assert!(updated.contains("## Not a heading"), "{updated}");
        let after = &updated[later..];
        assert!(after.contains("later"), "{updated}");
        assert!(!after.contains("- one more"), "{updated}");
    }

    #[test]
    fn tilde_fence_and_backtick_close_do_not_cross() {
        let body = "\
# One

~~~
# Not a heading
```
# Still inside tildes
~~~

# Two
";
        let sections = split_sections(body);
        let keys: Vec<&str> = sections.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["one", "two"], "keys={keys:?}");
    }

    #[test]
    fn replace_section_refuses_an_unclosed_frontmatter_comment() {
        let content = "\
---
name: demo
description: first
# Notes
license: MIT

## Notes

real
";
        let replaced = replace_section(content, "Notes", "next\n").expect_err("replace");
        assert_eq!(replaced, "missing YAML frontmatter");
        let bullet = add_bullet(content, "Notes", "one").expect_err("bullet");
        assert_eq!(bullet, "missing YAML frontmatter");
        let sections = split_sections(content);
        let notes = sections
            .iter()
            .filter(|section| section.title == "Notes")
            .count();
        assert_eq!(notes, 0);

        let body = "## Notes\n\nreal\n";
        let edited = replace_section(body, "Notes", "next\n").expect("no fence");
        assert!(edited.contains("## Notes"), "{edited}");
        assert!(edited.contains("next"), "{edited}");
        let bullet = add_bullet(body, "Notes", "one").expect("no fence bullet");
        assert!(bullet.contains("## Notes"), "{bullet}");
        assert!(bullet.contains("- one"), "{bullet}");
    }

    #[test]
    fn replace_section_on_preamble_keeps_frontmatter() {
        let input = "\
---
name: demo
description: first
license: MIT
---

Lead in.

# Setup

Do the thing.
";
        let replaced = replace_section(input, "preamble", "Hello.\n").expect("replace");
        assert!(replaced.contains("name: demo"), "{replaced}");
        assert!(replaced.contains("description: first"), "{replaced}");
        assert!(replaced.contains("license: MIT"), "{replaced}");
        assert!(!replaced.contains("Lead in."), "{replaced}");
        let skill = crate::parse_skill(&replaced).expect("parse");
        assert_eq!(skill.name, "demo");
        assert_eq!(skill.description, "first");
        assert_eq!(skill.license.as_deref(), Some("MIT"));
        assert!(skill.content.contains("Hello."));
        assert!(skill.content.contains("Do the thing."));
        let preamble = split_sections(&replaced)
            .into_iter()
            .find(|section| section.key == "preamble")
            .expect("preamble");
        assert!(preamble.body.contains("license: MIT"), "{}", preamble.body);
        assert!(preamble.body.contains("Hello."), "{}", preamble.body);

        let bullet = add_bullet(input, "preamble", "one").expect("bullet");
        let expected = "\
---
name: demo
description: first
license: MIT
---

Lead in.
- one


# Setup

Do the thing.
";
        assert_eq!(bullet, expected);

        let no_lead = "\
---
name: demo
description: first
---

# Setup

Do the thing.
";
        let inserted = replace_section(no_lead, "preamble", "Hello.\n").expect("insert");
        let hello_at = inserted.find("Hello.").expect("hello");
        let setup_at = inserted.find("# Setup").expect("setup");
        assert!(hello_at < setup_at, "{inserted}");
        assert!(!inserted.contains("## preamble"), "{inserted}");
        assert!(inserted.contains("name: demo"), "{inserted}");
        let skill = crate::parse_skill(&inserted).expect("no lead parses");
        assert_eq!(skill.name, "demo");
        assert_eq!(skill.description, "first");
    }

    #[test]
    fn replace_section_ignores_a_frontmatter_comment() {
        let fixtures = ["# Notes", "  # Notes"];
        for comment in fixtures {
            let content = format!(
                "---\nname: demo\ndescription: first\n{comment}\nlicense: MIT\n---\n\n## Notes\n\nreal\n"
            );
            assert_frontmatter_comment_is_not_a_section(&content, comment);
        }
    }

    fn assert_frontmatter_comment_is_not_a_section(content: &str, comment: &str) {
        let sections = split_sections(content);
        let notes: Vec<_> = sections
            .iter()
            .filter(|section| section.title == "Notes")
            .collect();
        assert_eq!(notes.len(), 1, "{content}");
        assert_eq!(notes[0].level, 2, "{content}");
        let preamble = sections
            .iter()
            .find(|section| section.key == "preamble")
            .expect("preamble");
        assert!(preamble.body.contains("license: MIT"), "{}", preamble.body);
        assert!(
            preamble.body.lines().any(|line| line == comment),
            "comment {comment:?} missing from preamble: {}",
            preamble.body
        );
        let outline = outline_of(content);
        assert_eq!(outline.sections.len(), 2, "{content}");
        assert_eq!(outline.whole_tokens, estimate_tokens(content.trim()));
        let by_slug = skill_section(content, "notes").expect("notes");
        assert_eq!(by_slug.level, 2);
        assert!(skill_section(content, "Notes").is_err());

        let replaced = replace_section(content, "Notes", "replaced").expect("replace");
        assert_frontmatter_lines_stay(&replaced, comment);
        let notes = split_sections(&replaced)
            .into_iter()
            .find(|section| section.title == "Notes")
            .expect("notes");
        assert_eq!(notes.level, 2);
        assert!(notes.body.contains("replaced"), "{}", notes.body);
        assert!(
            !notes.body.lines().any(|line| line == "real"),
            "{}",
            notes.body
        );
        assert!(!notes.body.contains("license: MIT"), "{}", notes.body);

        let updated = add_bullet(content, "Notes", "one more").expect("bullet");
        assert_frontmatter_lines_stay(&updated, comment);
        let heading_at = updated.find("## Notes").expect("heading");
        let bullet_at = updated.find("- one more").expect("bullet");
        assert!(bullet_at > heading_at, "{updated}");
        let notes = split_sections(&updated)
            .into_iter()
            .find(|section| section.title == "Notes")
            .expect("notes");
        assert_eq!(notes.level, 2);
        assert!(
            notes.body.lines().any(|line| line == "real"),
            "{}",
            notes.body
        );
        assert!(notes.body.contains("- one more"), "{}", notes.body);
        assert!(!notes.body.contains("license: MIT"), "{}", notes.body);
        let body_heading = notes.body.find("## Notes").expect("heading");
        let body_bullet = notes.body.find("- one more").expect("bullet");
        assert!(body_bullet > body_heading, "{}", notes.body);
    }

    #[test]
    fn add_bullet_creates_a_missing_heading() {
        let content = "---\nname: demo\ndescription: d\n---\nBody.\n";
        let updated = add_bullet(content, "Notes", "one").expect("create the heading");
        assert!(updated.contains("name: demo"), "{updated}");
        assert!(updated.contains("description: d"), "{updated}");
        assert!(updated.contains("Body."), "{updated}");
        assert!(updated.contains("## Notes"), "{updated}");
        let notes = split_sections(&updated)
            .into_iter()
            .find(|section| section.title == "Notes")
            .expect("notes");
        assert_eq!(notes.level, 2);
        assert!(notes.body.contains("- one"), "{}", notes.body);
        assert!(!notes.body.contains("Body."), "{}", notes.body);
    }

    #[test]
    fn replace_section_creates_a_missing_heading() {
        let content = "---\nname: demo\ndescription: d\n---\nBody.\n";
        let updated = replace_section(content, "Notes", "replaced").expect("create the heading");
        assert!(updated.contains("name: demo"), "{updated}");
        assert!(updated.contains("Body."), "{updated}");
        assert!(updated.contains("## Notes"), "{updated}");
        let notes = split_sections(&updated)
            .into_iter()
            .find(|section| section.title == "Notes")
            .expect("notes");
        assert_eq!(notes.level, 2);
        assert!(notes.body.contains("replaced"), "{}", notes.body);
        assert!(!notes.body.contains("Body."), "{}", notes.body);
    }

    #[test]
    fn add_bullet_creates_a_heading_when_only_a_fenced_heading_exists() {
        let content = concat!(
            "---\nname: demo\ndescription: d\n---\nBody.\n\n",
            "```markdown\n## Notes\n```\n",
        );
        let updated = add_bullet(content, "Notes", "one").expect("create");
        assert!(updated.contains("```markdown\n## Notes\n```"), "{updated}");
        let fence = updated.find("```markdown").expect("fence");
        let close = updated[fence + 3..]
            .find("```")
            .map(|index| fence + 3 + index)
            .expect("close");
        let heading = updated.rfind("## Notes").expect("created heading");
        let bullet = updated.find("- one").expect("bullet");
        assert!(heading > close, "{updated}");
        assert!(bullet > heading, "{updated}");
        let notes = split_sections(&updated)
            .into_iter()
            .find(|section| section.title == "Notes")
            .expect("notes");
        assert!(notes.body.contains("- one"), "{}", notes.body);
    }

    fn assert_frontmatter_lines_stay(text: &str, comment: &str) {
        assert!(text.contains("name: demo"), "{text}");
        assert!(text.contains("description: first"), "{text}");
        assert!(text.contains("license: MIT"), "{text}");
        assert!(text.lines().any(|line| line == comment), "{text}");
        let notes_at = text
            .lines()
            .position(|line| line == "## Notes")
            .expect("heading");
        let before = text
            .lines()
            .take(notes_at)
            .filter(|line| *line == "---")
            .count();
        let after = text
            .lines()
            .skip(notes_at)
            .filter(|line| *line == "---")
            .count();
        assert_eq!(before, 2, "{text}");
        assert_eq!(after, 0, "{text}");
    }
}
