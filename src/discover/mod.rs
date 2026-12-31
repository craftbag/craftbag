//! Multi-root SKILL.md discovery. First name wins.

mod extra_path;
mod host_token;
mod load;
mod path;
mod walk;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

/// Cursor vendor-shipped skill names never injected from `.cursor` roots.
/// Silent in v1 (no skip row).
pub const CURSOR_VENDOR_DENYLIST: &[&str] = &["shell", "canvas", "statusline"];

/// Options for multi-root skill discovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryOptions {
    /// Extra paths (`~` / `~/` / `~\` / `~//` expanded when home is set).
    /// `~//name` and `~\\name` stay under home, the same as `~/name`.
    /// A remainder that would replace home is refused: an absolute
    /// path, a backslash drive such as `C:\Windows`, or a `..` that
    /// climbs past home (`~/../../Windows`). A parent that stays
    /// inside home still loads. Relative paths
    /// join the discover `cwd`. Empty or whitespace-only items are ignored
    /// (not cwd). A `~`, `~/`, or `~\` token with unset or blank home is an
    /// unreadable skip, not a cwd join. A missing path says it does not
    /// exist. A symlink whose target is gone says dangling symlink.
    pub paths: Vec<String>,
    /// Path prefixes to ignore (`~` / `~/` / `~\` / `~//` expanded when home is set).
    /// `~//name` and `~\\name` stay under home, the same as `~/name`. A
    /// remainder that would replace home is refused (an absolute path,
    /// a backslash drive such as `C:\Windows`, or a `..` that climbs
    /// past home). A parent that stays inside home still loads.
    /// Relative prefixes join `cwd`. Empty or whitespace-only items are
    /// ignored (not cwd). A `~`, `~/`, or `~\` token with unset or blank home
    /// is an unreadable skip and is not installed as a prefix.
    /// A prefix whose component contains a line separator is dropped
    /// (same refuse as extra-path / user_dir). Lexical `evil\n/..`
    /// must not collapse to cwd and hide the walk. A token that
    /// collapses after whitespace trim (` /..`, `/ ..`, `evil /..`) is
    /// dropped the same way.
    pub ignore: Vec<String>,
    /// Skill names never returned (still skipped at load, no skip row).
    /// Same NFKC + case-fold identity as [`find_skill_by_name`] / `why`.
    pub disabled: Vec<String>,
    /// Host names: `bline`, `claude`, `cursor`, `grok`.
    pub vendor_roots: Vec<String>,
    /// Host-supplied user skills dir (`~` / `~/` / `~\` / `~//` expanded when home is
    /// set, relative paths join the discover `cwd`, same as `paths`).
    /// `~//name` and `~\\name` stay under home. A remainder that would
    /// replace home is refused (an absolute path, a backslash drive
    /// such as `C:\Windows`, or a `..` that climbs past home).
    /// A parent that stays inside home still loads.
    /// A missing directory says it does not exist. A symlink whose target
    /// is gone says dangling symlink.
    /// Empty or whitespace-only is ignored. A `~`, `~/`, or `~\` token with
    /// unset or blank home is an unreadable skip, not a cwd join. A
    /// token that collapses after whitespace trim (` /..`, `/ ..`) is
    /// an unreadable skip (same refuse as extra-path).
    /// A child package directory that is a symlink still loads when the
    /// target stays under home (Grok `skills/` aliases into `bundled/`).
    /// A project `.agents` package symlink that leaves that walk root
    /// stays unreadable.
    pub user_skills_dir: Option<PathBuf>,
    /// When true, names outside `a-z0-9-` are a `parse_error` skip.
    /// Default is off: Unicode / NFKC names still load.
    pub ascii_names: bool,
    /// Walk cwd-to-git `.agents` / vendor trees and `$HOME/.agents` /
    /// vendor trees. Default is true. Unset or blank home omits the
    /// home trees instead of joining a relative `.agents`. When false,
    /// extra `paths` and optional `user_skills_dir` still load
    /// (collection-only). Empty `paths` plus no user dir returns an
    /// empty report, not an error.
    pub implicit_roots: bool,
}

impl Default for DiscoveryOptions {
    fn default() -> Self {
        Self {
            paths: Vec::new(),
            ignore: Vec::new(),
            disabled: Vec::new(),
            vendor_roots: Vec::new(),
            user_skills_dir: None,
            ascii_names: false,
            implicit_roots: true,
        }
    }
}

pub use path::{walk_cwd_to_git_root, with_home_override};
pub use walk::{
    ValidationReport, discover, find_skill_by_name, format_watch_dirs, present_disabled_vendors,
    validate_path, validate_path_with_options, watch_dirs, watch_host_skips,
};

#[cfg(test)]
use crate::miss::{
    unknown_or_skipped_skill, unknown_or_skipped_skill_message, unknown_or_skipped_skill_named,
};
#[cfg(test)]
use extra_path::{
    ExtraPathMd, classify_extra_path_md, extra_path_is_loose_collection,
    load_classified_extra_path_package,
};
#[cfg(test)]
use host_token::{
    host_token_collapses_after_whitespace, path_has_line_separator, str_has_line_separator,
};
#[cfg(test)]
use load::take_read_skill_md_paths;
#[cfg(test)]
use path::home_dir;
