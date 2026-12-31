//! Skip-kind taxonomy. Frozen after this PR.

use std::fmt::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::skill::Skill;

/// Why a candidate `SKILL.md` was not loaded.
///
/// v1 set is frozen. Additions are a new versioned variant plus a corpus
/// fixture. Do not add `BudgetOmitted`, `Disabled`, `Ignored`,
/// `VendorDenylist`, or `InvocationOff` until they are real skip rows
/// with fixtures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipKind {
    /// File could not be read.
    Unreadable,
    /// Frontmatter/body failed agentskills parse/validation.
    ParseError,
    /// Frontmatter `name` does not match parent directory.
    NameDirectoryMismatch,
    /// Same name already loaded from a higher-priority path (`winner_path` set).
    NameCollision,
    /// Loose `SKILL.md` in a skills root instead of `dir/<name>/SKILL.md`.
    RootFile,
}

impl SkipKind {
    /// Frozen v1 set, in declaration order.
    pub const fn all() -> [Self; 5] {
        [
            Self::Unreadable,
            Self::ParseError,
            Self::NameDirectoryMismatch,
            Self::NameCollision,
            Self::RootFile,
        ]
    }

    /// Wire name (`snake_case`, Bline parity).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unreadable => "unreadable",
            Self::ParseError => "parse_error",
            Self::NameDirectoryMismatch => "name_directory_mismatch",
            Self::NameCollision => "name_collision",
            Self::RootFile => "root_file",
        }
    }
}

impl fmt::Display for SkipKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A skill package that discovery found but did not load.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSkip {
    /// Path to the `SKILL.md` (or unreadable path).
    pub path: PathBuf,
    /// Frontmatter name when parse got far enough; otherwise `None`.
    #[serde(default)]
    pub name: Option<String>,
    pub kind: SkipKind,
    /// Human-readable reason (parse error text, etc.).
    pub detail: String,
    /// Winning path when `kind` is [`SkipKind::NameCollision`].
    ///
    /// Serialize stays `winnerPath`. Deserialize also accepts
    /// `winner_path` so a `SkillMiss` row is not silently winner-less.
    #[serde(default, alias = "winner_path")]
    pub winner_path: Option<PathBuf>,
    /// Set when discover refused a host `--path` / `user_dir` / `--ignore` /
    /// validate token. Not on the wire. Default `None` for constructed test rows.
    #[serde(skip)]
    pub host_token: Option<HostTokenField>,
}

/// Which host field produced a refused token. Recorded at construction
/// so miss peel does not grep error prose.
///
/// [`Self::Ignore`] is a refused `--ignore` flag. The CLI detail still
/// starts with `--ignore:`. The classifier reads this field, not that prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostTokenField {
    ExtraPath,
    UserDir,
    Validate,
    /// Refused `--ignore` prefix.
    Ignore,
}

impl HostTokenField {
    pub(crate) fn flag_name(self) -> &'static str {
        match self {
            Self::ExtraPath => "--path / paths",
            Self::UserDir => "--user-dir / user_dir",
            Self::Validate => "validate / skills_validate",
            Self::Ignore => "--ignore",
        }
    }
}

impl Serialize for SkillSkip {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Wire<'a> {
            path: &'a Path,
            #[serde(skip_serializing_if = "Option::is_none")]
            name: &'a Option<String>,
            kind: SkipKind,
            code: &'a str,
            detail: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            winner_path: &'a Option<PathBuf>,
        }
        Wire {
            path: &self.path,
            name: &self.name,
            kind: self.kind,
            code: self.kind.as_str(),
            detail: &self.detail,
            winner_path: &self.winner_path,
        }
        .serialize(serializer)
    }
}

impl SkillSkip {
    /// Stable machine code (`kind.as_str()`).
    pub fn code(&self) -> &'static str {
        self.kind.as_str()
    }

    /// Whether `load`/`why` should treat this skip as the requested name.
    ///
    /// A non-blank frontmatter `name` is an identity. The `SKILL.md` parent
    /// directory is also an identity for every skip except [`SkipKind::RootFile`]
    /// (that parent is the skills root, not a package). Blank or
    /// whitespace-only peeked names fall through to the package directory.
    pub fn matches_requested_name(&self, want: &str) -> bool {
        let want = want.trim();
        if want.is_empty() {
            return false;
        }
        if crate::parse::is_path_component_skill_name(want) {
            return false;
        }
        if self.name.as_deref().is_some_and(|n| {
            !crate::parse::is_path_component_skill_name(n)
                && crate::parse::skill_names_equal(n, want)
        }) {
            return true;
        }
        if matches!(self.kind, SkipKind::RootFile) {
            return false;
        }
        skill_md_package_name(&self.path).is_some_and(|n| crate::parse::skill_names_equal(n, want))
    }

    /// True when discover refused a host `--path` / `paths`,
    /// `--user-dir` / `user_dir`, `--ignore`, or validate token
    /// (collapse, line separator, missing, not a directory, or
    /// `~` with HOME unset).
    ///
    /// That skip is not a package identity. Named `load` / `why`
    /// still peel it so a host sees WHAT and which flag to change.
    pub(crate) fn is_host_token_refuse(&self) -> bool {
        self.host_token.is_some()
    }

    pub(crate) fn refused_flag_name(&self) -> &'static str {
        self.host_token
            .map(HostTokenField::flag_name)
            .unwrap_or("--path / paths")
    }

    pub(crate) fn host_token_refuse(path: PathBuf, detail: String, field: HostTokenField) -> Self {
        Self {
            path,
            name: None,
            kind: SkipKind::Unreadable,
            detail,
            winner_path: None,
            host_token: Some(field),
        }
    }

    /// Same row as [`Self::host_token_refuse`] for `--ignore`.
    ///
    /// The detail still starts with `--ignore:` so the CLI line is unchanged.
    /// [`Self::is_host_token_refuse`] reads [`HostTokenField::Ignore`], not that prefix.
    pub(crate) fn host_token_refuse_ignore(path: PathBuf, detail: String) -> Self {
        Self {
            path,
            name: None,
            kind: SkipKind::Unreadable,
            detail,
            winner_path: None,
            host_token: Some(HostTokenField::Ignore),
        }
    }
}

impl Default for SkillSkip {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            name: None,
            kind: SkipKind::Unreadable,
            detail: String::new(),
            winner_path: None,
            host_token: None,
        }
    }
}

/// Package identity for a skip path.
///
/// A `SKILL.md` / `skill.md` path uses its parent directory. Discover
/// records an unreadable package as the directory itself, because the
/// file could not be stat'd, so that directory name is the identity.
/// Dot names and `.` / `..` are not.
pub(crate) fn skill_md_package_name(path: &Path) -> Option<&str> {
    let file = path.file_name().and_then(|n| n.to_str())?;
    if file.eq_ignore_ascii_case("SKILL.md") {
        return crate::parse::skill_md_package_dir_name(path);
    }
    if file.starts_with('.') || crate::parse::is_path_component_skill_name(file) {
        return None;
    }
    // `.agents/skills` (and other dot-root `skills` dirs) is a
    // collection, not a skill named skills. A child package
    // `.agents/skills/demo` still uses `demo`.
    if file.eq_ignore_ascii_case("skills") {
        let parent = path
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|name| name.to_str());
        if parent.is_some_and(|name| name.starts_with('.')) {
            return None;
        }
    }
    Some(file)
}

/// Result of multi-root skill discovery, including skips for `why`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryReport {
    pub skills: Vec<Skill>,
    pub skips: Vec<SkillSkip>,
}

/// Default list TSV rows (`name\tsource\tpath`) for CLI `list`.
///
/// Path goes through [`crate::sanitize_error_token`] so a leftover
/// implicit package cannot split the row (U+2028). Extra-path refuse
/// already rejects a line-separator token; leftover implicit paths
/// do not.
pub fn format_list_tsv(skills: &[Skill]) -> String {
    let mut out = String::new();
    for skill in skills {
        let path = skill
            .source_path
            .as_ref()
            .map(|p| crate::sanitize_error_token(&p.display().to_string()))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "{}\t{}\t{}",
            crate::sanitize_error_token(&skill.name),
            skill.source.as_str(),
            path
        );
    }
    out
}

/// TSV skip rows (`skip\tkind\tpath\tdetail`) for CLI list stderr,
/// CLI why stdout, and MCP catalog/xml text (stdio has no stderr).
///
/// Path and detail go through [`crate::sanitize_error_token`] so a
/// leftover SKILL.md skip cannot split the row (U+2028) or leak an
/// em dash. Extra-path refuse already sanitizes `skip.path` at
/// construction; leftover implicit paths do not.
pub fn format_skip_tsv(skips: &[SkillSkip]) -> String {
    let mut out = String::new();
    for skip in skips {
        let _ = writeln!(
            out,
            "skip\t{}\t{}\t{}",
            skip.kind.as_str(),
            crate::sanitize_error_token(&skip.path.display().to_string()),
            crate::sanitize_error_token(&skip.detail)
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use proptest::prelude::*;

    use super::{DiscoveryReport, HostTokenField, SkillSkip, SkipKind};

    #[test]
    fn host_token_field_names_each_refused_flag() {
        let fields = [
            HostTokenField::ExtraPath,
            HostTokenField::UserDir,
            HostTokenField::Validate,
            HostTokenField::Ignore,
        ];
        for field in fields {
            let name = match field {
                HostTokenField::ExtraPath => "--path / paths",
                HostTokenField::UserDir => "--user-dir / user_dir",
                HostTokenField::Validate => "validate / skills_validate",
                HostTokenField::Ignore => "--ignore",
            };
            assert_eq!(field.flag_name(), name);
        }
        let skip = SkillSkip::host_token_refuse_ignore(
            PathBuf::from("~/secret"),
            "--ignore: HOME is unset".to_owned(),
        );
        assert_eq!(skip.detail, "--ignore: HOME is unset");
        assert_eq!(skip.host_token, Some(HostTokenField::Ignore));
        assert_eq!(skip.kind, SkipKind::Unreadable);
        assert!(skip.is_host_token_refuse());
        assert_eq!(skip.refused_flag_name(), "--ignore");
        let leaves = SkillSkip::host_token_refuse_ignore(
            PathBuf::from("~/../x"),
            "--ignore: tilde path would leave home".to_owned(),
        );
        assert_eq!(leaves.detail, "--ignore: tilde path would leave home");
    }

    #[test]
    fn ignore_refusal_is_a_host_token_without_the_detail_prefix() {
        let mut skip = SkillSkip::host_token_refuse_ignore(
            PathBuf::from("~/secret"),
            "--ignore: HOME is unset".to_owned(),
        );
        let json = serde_json::to_value(&skip).expect("ser");
        assert!(json.get("host_token").is_none(), "{json}");
        assert!(json.get("hostToken").is_none(), "{json}");
        assert_eq!(json["kind"], "unreadable");
        assert_eq!(json["code"], "unreadable");
        assert_eq!(json["detail"], "--ignore: HOME is unset");
        skip.detail = "HOME is unset".to_owned();
        assert!(skip.is_host_token_refuse());
        assert_eq!(skip.refused_flag_name(), "--ignore");
        assert_eq!(skip.host_token, Some(HostTokenField::Ignore));
        assert_eq!(skip.kind, SkipKind::Unreadable);
        let src = include_str!("skip.rs");
        let prefix = ["starts", "_with"].join("");
        let flag = ["--", "ignore:"].join("");
        assert!(
            !src.contains(&format!("{prefix}(\"{flag}\")")),
            "classifier must not read the --ignore detail prefix"
        );
    }

    #[test]
    fn as_str_is_snake_case() {
        assert_eq!(SkipKind::Unreadable.as_str(), "unreadable");
        assert_eq!(SkipKind::ParseError.as_str(), "parse_error");
        assert_eq!(
            SkipKind::NameDirectoryMismatch.as_str(),
            "name_directory_mismatch"
        );
        assert_eq!(SkipKind::NameCollision.as_str(), "name_collision");
        assert_eq!(SkipKind::RootFile.as_str(), "root_file");
    }

    #[test]
    fn skill_skip_serializes_code_matching_kind() {
        for kind in SkipKind::all() {
            let skip = SkillSkip {
                path: PathBuf::from("/tmp/x/SKILL.md"),
                name: Some("x".to_owned()),
                kind,
                detail: "d".to_owned(),
                winner_path: None,
                host_token: None,
            };
            assert_eq!(skip.code(), kind.as_str());
            let json = serde_json::to_string(&skip).expect("ser");
            let v: serde_json::Value = serde_json::from_str(&json).expect("json");
            assert_eq!(v["code"].as_str(), Some(kind.as_str()), "json={json}");
            assert_eq!(v["kind"].as_str(), Some(kind.as_str()), "json={json}");
        }
    }

    #[test]
    fn serde_round_trip_and_wire_names() {
        for kind in SkipKind::all() {
            let json = serde_json::to_string(&kind).expect("ser");
            assert_eq!(json, format!("\"{}\"", kind.as_str()));
            let back: SkipKind = serde_json::from_str(&json).expect("de");
            assert_eq!(back, kind);
        }
    }

    #[test]
    fn taxonomy_is_exactly_five_v1_kinds() {
        let kinds = SkipKind::all();
        assert_eq!(kinds.len(), 5);
        // Exhaustive match is the freeze: a new variant fails to compile.
        for kind in kinds {
            match kind {
                SkipKind::Unreadable
                | SkipKind::ParseError
                | SkipKind::NameDirectoryMismatch
                | SkipKind::NameCollision
                | SkipKind::RootFile => {}
            }
        }
    }

    #[test]
    fn deferred_kinds_are_not_in_v1() {
        for wire in [
            "budget_omitted",
            "disabled",
            "ignored",
            "vendor_denylist",
            "invocation_off",
        ] {
            let json = format!("\"{wire}\"");
            assert!(
                serde_json::from_str::<SkipKind>(&json).is_err(),
                "v1 must reject {wire}"
            );
        }
    }

    #[test]
    fn serde_accepts_snake_winner_path() {
        // SkillMiss JSON uses `winner_path`. SkillSkip serialize uses
        // `winnerPath`. A host that feeds a miss row back into SkillSkip
        // must not stay winner-less (PR 213 leftover on skip wire).
        let json = r#"{"path":"/x/SKILL.md","kind":"name_collision","detail":"d","winner_path":"/a/foo/SKILL.md"}"#;
        let skip: SkillSkip = serde_json::from_str(json).expect("snake winner_path");
        assert_eq!(
            skip.winner_path.as_deref(),
            Some(std::path::Path::new("/a/foo/SKILL.md")),
            "snake winner_path must populate SkillSkip, not stay skipped None"
        );
        let out = serde_json::to_string(&skip).expect("ser");
        assert!(
            out.contains("winnerPath"),
            "SkillSkip serialize must still emit winnerPath: {out}"
        );
        assert!(
            !out.contains("winner_path"),
            "SkillSkip serialize must not switch to snake winner_path: {out}"
        );
    }

    /// SkillMiss `winner_path` must populate SkillSkip for any host string,
    /// not only `/a/foo/SKILL.md`. A path segment named `winner_path` would
    /// false-fail a `contains("winner_path")` serialize check.
    fn host_winner_path() -> impl Strategy<Value = String> {
        prop_oneof![
            Just(String::new()),
            Just("/a/foo/SKILL.md".to_owned()),
            Just("/tmp/winner_path/source_path/SKILL.md".to_owned()),
            Just("/home/user/.agents/skills/foo/SKILL.md".to_owned()),
            Just("/tmp/ünicode dir/技能/SKILL.md".to_owned()),
            Just(r"C:\Users\foo\SKILL.md".to_owned()),
            ".{1,64}",
            prop::collection::vec("[A-Za-z0-9._-]{1,10}", 1usize..5)
                .prop_map(|parts| format!("/{}/SKILL.md", parts.join("/"))),
        ]
    }

    proptest! {
        #[test]
        fn serde_snake_winner_path_for_any_host_path(
            winner in host_winner_path(),
            skip_path in host_winner_path(),
        ) {
            let json = serde_json::json!({
                "path": skip_path,
                "kind": "name_collision",
                "detail": "d",
                "winner_path": winner,
            })
            .to_string();
            let skip: SkillSkip = serde_json::from_str(&json).expect("snake winner_path");
            prop_assert_eq!(
                skip.winner_path.as_deref(),
                Some(std::path::Path::new(&winner))
            );
            prop_assert_eq!(skip.path.as_path(), std::path::Path::new(&skip_path));
            let out = serde_json::to_value(&skip).expect("ser");
            prop_assert_eq!(
                out.get("winnerPath").and_then(|v| v.as_str()),
                Some(winner.as_str())
            );
            prop_assert!(
                out.get("winner_path").is_none(),
                "SkillSkip serialize must still emit winnerPath: {out}"
            );
        }
    }

    #[test]
    fn skill_skip_keeps_winner_path() {
        let skip = SkillSkip {
            path: PathBuf::from("/tmp/b/foo/SKILL.md"),
            name: Some("foo".to_owned()),
            kind: SkipKind::NameCollision,
            detail: "already loaded".to_owned(),
            winner_path: Some(PathBuf::from("/tmp/a/foo/SKILL.md")),
            host_token: None,
        };
        let json = serde_json::to_string(&skip).expect("ser");
        assert!(json.contains("winnerPath"), "json={json}");
        assert!(json.contains("nameCollision") || json.contains("name_collision"));
        let back: SkillSkip = serde_json::from_str(&json).expect("de");
        assert_eq!(back, skip);
        assert_eq!(
            back.winner_path.as_deref(),
            Some(std::path::Path::new("/tmp/a/foo/SKILL.md"))
        );
    }

    #[test]
    fn host_token_refuse_is_not_a_package_identity() {
        let collapse = SkillSkip {
            path: PathBuf::from(" /.."),
            name: None,
            kind: SkipKind::Unreadable,
            detail: "--path / paths token collapses after whitespace trim".to_owned(),
            winner_path: None,
            host_token: Some(HostTokenField::ExtraPath),
        };
        assert!(collapse.is_host_token_refuse());
        assert!(
            !collapse.matches_requested_name("demo"),
            "collapse token is not the skill name demo"
        );
        let other = SkillSkip {
            path: PathBuf::from("/tmp/demo/SKILL.md"),
            name: None,
            kind: SkipKind::Unreadable,
            detail: "Is a directory".to_owned(),
            winner_path: None,
            host_token: None,
        };
        assert!(!other.is_host_token_refuse());
        let missing = SkillSkip {
            path: PathBuf::from("/tmp/no-such-extra"),
            name: None,
            kind: SkipKind::Unreadable,
            detail: "path does not exist: /tmp/no-such-extra (pass --path / paths as a SKILL.md file or a package directory that contains SKILL.md)".to_owned(),
            winner_path: None,
            host_token: Some(HostTokenField::ExtraPath),
        };
        assert!(
            missing.is_host_token_refuse(),
            "missing host --path must peel like collapse refuse"
        );
        assert!(
            !missing.matches_requested_name("demo"),
            "missing extra-path is not the skill name demo"
        );
    }

    #[test]
    fn matches_requested_name_uses_package_dir_when_nameless() {
        let parse = SkillSkip {
            path: PathBuf::from("/tmp/demo/SKILL.md"),
            name: None,
            kind: SkipKind::ParseError,
            detail: "missing required field: name".to_owned(),
            winner_path: None,
            host_token: None,
        };
        assert!(parse.matches_requested_name("DEMO"));
        assert!(!parse.matches_requested_name("other"));
        let locked_dir = SkillSkip {
            path: PathBuf::from("/tmp/demo"),
            name: None,
            kind: SkipKind::Unreadable,
            detail: "Permission denied (os error 13)".to_owned(),
            winner_path: None,
            host_token: None,
        };
        assert!(
            locked_dir.matches_requested_name("demo"),
            "an unreadable package directory is that package"
        );
        assert!(!locked_dir.matches_requested_name("tmp"));
        let dot_dir = SkillSkip {
            path: PathBuf::from("/tmp/.agents"),
            name: None,
            kind: SkipKind::Unreadable,
            detail: "Permission denied (os error 13)".to_owned(),
            winner_path: None,
            host_token: None,
        };
        assert!(!dot_dir.matches_requested_name(".agents"));
        let skills_root = SkillSkip {
            path: PathBuf::from("/tmp/.agents/skills"),
            name: None,
            kind: SkipKind::Unreadable,
            detail: "Permission denied (os error 13)".to_owned(),
            winner_path: None,
            host_token: None,
        };
        assert!(
            !skills_root.matches_requested_name("skills"),
            "a dot-root skills directory is a collection, not a skill"
        );
        let root = SkillSkip {
            path: PathBuf::from("/tmp/.agents/skills/SKILL.md"),
            name: None,
            kind: SkipKind::RootFile,
            detail: "put the file in a named subdirectory.".to_owned(),
            winner_path: None,
            host_token: None,
        };
        assert!(!root.matches_requested_name("skills"));
        assert!(!root.matches_requested_name("   "));
        let named_root = SkillSkip {
            path: PathBuf::from("/tmp/.agents/skills/SKILL.md"),
            name: Some("loose".to_owned()),
            kind: SkipKind::RootFile,
            detail: "put the file in a named subdirectory.".to_owned(),
            winner_path: None,
            host_token: None,
        };
        assert!(
            named_root.matches_requested_name("loose"),
            "frontmatter name remains an identity on root_file skips"
        );
        assert!(named_root.matches_requested_name("LOOSE"));
        assert!(!named_root.matches_requested_name("skills"));
    }

    #[test]
    fn matches_requested_name_nfkc_dot_components_in_path() {
        let skip = SkillSkip {
            path: PathBuf::from("/tmp/wanted/evil/‥/SKILL.md"),
            name: None,
            kind: SkipKind::ParseError,
            detail: "missing required field: name".to_owned(),
            winner_path: None,
            host_token: None,
        };
        assert!(
            skip.matches_requested_name("wanted"),
            "package dir must collapse NFKC `..` like extra-path, not treat ‥ as the name"
        );
        assert!(!skip.matches_requested_name("evil"));
        assert!(!skip.matches_requested_name(".."));
        assert!(!skip.matches_requested_name("‥"));
    }

    #[test]
    fn matches_requested_name_nfkc_dot_peek_is_not_identity() {
        let skip = SkillSkip {
            path: PathBuf::from("/tmp/wanted/SKILL.md"),
            name: Some("．".to_owned()),
            kind: SkipKind::ParseError,
            detail: "name must be lowercase alphanumeric and hyphens only".to_owned(),
            winner_path: None,
            host_token: None,
        };
        assert!(
            skip.matches_requested_name("wanted"),
            "package dir remains the identity when the peek is an NFKC path component"
        );
        assert!(
            !skip.matches_requested_name("."),
            "NFKC `.` is a path component, not a skill name"
        );
        assert!(!skip.matches_requested_name("．"));
    }

    #[test]
    fn matches_requested_name_blank_peeked_name_uses_package_dir() {
        let skip = SkillSkip {
            path: PathBuf::from("/tmp/demo/skill.md"),
            name: Some("  ".to_owned()),
            kind: SkipKind::ParseError,
            detail: "name must be lowercase alphanumeric and hyphens only".to_owned(),
            winner_path: None,
            host_token: None,
        };
        assert!(
            skip.matches_requested_name("demo"),
            "whitespace-only peek name is not an identity"
        );
        assert!(skip.matches_requested_name("DEMO"));
        assert!(!skip.matches_requested_name("   "));
    }

    #[test]
    fn matches_requested_name_trims_padded_peeked_name() {
        let skip = SkillSkip {
            path: PathBuf::from("/tmp/other/SKILL.md"),
            name: Some(" foo ".to_owned()),
            kind: SkipKind::ParseError,
            detail: "name must be lowercase alphanumeric and hyphens only".to_owned(),
            winner_path: None,
            host_token: None,
        };
        assert!(skip.matches_requested_name("foo"));
        assert!(
            skip.matches_requested_name("other"),
            "package dir remains an identity when the peeked name is different"
        );
    }

    #[test]
    fn matches_requested_name_named_and_nameless_keep_distinct_identities() {
        let named = SkillSkip {
            path: PathBuf::from("/tmp/other/SKILL.md"),
            name: Some("alpha".to_owned()),
            kind: SkipKind::ParseError,
            detail: "invalid YAML: name must be lowercase alphanumeric and hyphens only".to_owned(),
            winner_path: None,
            host_token: None,
        };
        let nameless = SkillSkip {
            path: PathBuf::from("/tmp/alpha/SKILL.md"),
            name: None,
            kind: SkipKind::ParseError,
            detail: "missing required field: name".to_owned(),
            winner_path: None,
            host_token: None,
        };
        assert!(named.matches_requested_name("alpha"));
        assert!(nameless.matches_requested_name("alpha"));
        assert!(
            named.matches_requested_name("other"),
            "named skip still matches its package dir so why/load do not call it unknown"
        );
        assert!(!nameless.matches_requested_name("other"));
    }

    #[test]
    fn matches_requested_name_parentdir_skill_md_uses_package_dir() {
        let skip = SkillSkip {
            path: PathBuf::from("/tmp/wanted/other/../SKILL.md"),
            name: None,
            kind: SkipKind::ParseError,
            detail: "missing required field: name".to_owned(),
            winner_path: None,
            host_token: None,
        };
        assert!(
            skip.matches_requested_name("wanted"),
            "wanted/other/../SKILL.md must be the wanted package, not other"
        );
        assert!(!skip.matches_requested_name("other"));
    }

    #[test]
    fn discovery_report_default_is_empty() {
        let report = DiscoveryReport::default();
        assert!(report.skills.is_empty());
        assert!(report.skips.is_empty());
        let json = serde_json::to_string(&report).expect("ser");
        let back: DiscoveryReport = serde_json::from_str(&json).expect("de");
        assert_eq!(back, report);
    }

    #[test]
    fn format_skip_tsv_leftover_hostile_detail_stays_one_row() {
        // Leftover analog of extra-path line-sep refuse (skip.path is
        // sanitized at construction). A leftover SKILL.md skip still
        // goes through format_skip_tsv raw. U+2028 / U+2014 in path or
        // detail must not split catalog/xml skip TSV (MCP appends the
        // same rows after the prompt fragment).
        assert_eq!(
            super::format_skip_tsv(&[]),
            "",
            "empty skips must not emit a skip row"
        );
        let skip = SkillSkip {
            path: PathBuf::from("/tmp/evil\u{2028}root/SKILL.md"),
            name: Some("loose".to_owned()),
            kind: SkipKind::RootFile,
            detail: "put the file\u{2028}in a named\u{2014}subdirectory.".to_owned(),
            winner_path: None,
            host_token: None,
        };
        let tsv = super::format_skip_tsv(&[skip]);
        assert!(
            tsv.starts_with("skip\troot_file\t"),
            "leftover skip must stay a TSV row: {tsv:?}"
        );
        assert_eq!(
            tsv.chars().filter(|&c| c == '\n').count(),
            1,
            "leftover skip TSV must stay one row: {tsv:?}"
        );
        assert!(
            !tsv.contains('\u{2028}') && !tsv.contains('\u{2014}'),
            "U+2028 / em dash must not leak into skip TSV: {tsv:?}"
        );
        assert!(
            tsv.contains("evil?root") && tsv.contains("named-subdirectory"),
            "hostile leftover path and detail must be sanitized in place: {tsv:?}"
        );
    }
}
