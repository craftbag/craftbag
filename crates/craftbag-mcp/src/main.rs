//! MCP stdio server: `skills_list`, `skills_load`, `skills_why`, `skills_validate`,
//! plus `prompts/list` and `prompts/get` for user-invocable skills.
//!
//! Official `rmcp` 1.0+ uses let-chains and does not compile on MSRV 1.85.
//! This binary speaks MCP JSON-RPC over stdio and wraps the same library
//! the CLI uses.
//!
//! A message with no `id` is a notification and gets no response.
//! `"id": null` is a request and is answered with `"id": null`.

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use craftbag::{
    DiscoveryOptions, FormatOptions, ListFormat, LoadView, SkillMiss, SkillSource, SkillSummary,
    discover, find_skill_by_name, format_available_skills_xml, format_catalog, format_load_view,
    format_skip_tsv, format_watch_dirs, format_why_text, parse_list_format, progressive_budgets,
    unknown_or_skipped_skill_named, validate_path_with_options, watch_dirs, watch_host_skips, why,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
struct RpcRequest {
    jsonrpc: Option<String>,
    /// Missing stays [`None`] (notification). JSON `null` is
    /// [`Some`]`(Null)` so the request is answered.
    #[serde(default, deserialize_with = "deserialize_present_id")]
    id: Option<Value>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
}

/// `Option<Value>` maps JSON `null` to missing. Keep a present null.
fn deserialize_present_id<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(Value::deserialize(deserializer)?))
}

/// Present JSON `null` is a type error. Missing fields still default.
fn present_non_null<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Debug, Default, Deserialize)]
struct DiscoveryArgs {
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    vendor: Vec<String>,
    #[serde(default, deserialize_with = "present_non_null")]
    user_dir: Option<String>,
    /// Reject names outside `a-z0-9-`. Omitted uses the launch default.
    #[serde(default, deserialize_with = "present_non_null")]
    ascii_names: Option<bool>,
    /// Walk cwd-to-git .agents / vendor trees and HOME/.agents / vendor trees. Omitted is true.
    #[serde(default, deserialize_with = "present_non_null")]
    implicit_roots: Option<bool>,
    /// Skill names never loaded (silent; no skip row). Same NFKC identity as load / why.
    #[serde(default)]
    disabled: Vec<String>,
    /// Path prefixes never loaded (silent; no skip row). `~/`, `~\`, and `~//` stay under home. A tilde with unset home, or a remainder that would leave home, is an unreadable skip that starts with `--ignore:`. Relative prefixes join cwd.
    #[serde(default)]
    ignore: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct DiscoverArgs {
    #[serde(flatten)]
    discovery: DiscoveryArgs,
    #[serde(default, deserialize_with = "present_non_null")]
    format: Option<String>,
    /// Catalog ranking text (`format=catalog`). JSON, XML, and watch ignore this.
    #[serde(default, deserialize_with = "present_non_null")]
    context: Option<String>,
    /// Model context window size for catalog listing (`format=catalog`). Omitted is 8000.
    #[serde(default, deserialize_with = "present_non_null")]
    context_tokens: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct LoadArgs {
    name: String,
    #[serde(default, deserialize_with = "present_non_null")]
    args: Option<String>,
    /// Print heading keys and token costs instead of the body. Omitted is false.
    #[serde(default, deserialize_with = "present_non_null")]
    outline: Option<bool>,
    /// Print one heading section. Key comes from outline.
    #[serde(default, deserialize_with = "present_non_null")]
    section: Option<String>,
    #[serde(flatten)]
    discovery: DiscoveryArgs,
}

#[derive(Debug, Default, Deserialize)]
struct WhyArgs {
    #[serde(default, deserialize_with = "present_non_null")]
    name: Option<String>,
    #[serde(default, deserialize_with = "present_non_null")]
    context: Option<String>,
    #[serde(default, deserialize_with = "present_non_null")]
    context_tokens: Option<usize>,
    #[serde(flatten)]
    discovery: DiscoveryArgs,
    /// json (default WhyReport) or text (same rows as CLI why).
    #[serde(default, deserialize_with = "present_non_null")]
    format: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ValidateArgs {
    path: String,
    /// Reject unknown frontmatter keys. Omitted is false (host extensions pass).
    #[serde(default)]
    strict: bool,
}

#[derive(Debug, Deserialize)]
struct CallParams {
    name: String,
    #[serde(default)]
    arguments: Value,
}

fn opts_from(discovery: DiscoveryArgs) -> Result<DiscoveryOptions, String> {
    let merged = apply_launch_defaults(discovery);
    let paths = merged.paths;
    let vendor = merged.vendor;
    let user_dir = merged.user_dir;
    let ascii_names = merged.ascii_names;
    let implicit_roots = merged.implicit_roots;
    let disabled = merged.disabled;
    let ignore = merged.ignore;
    // CLI clap rejects `--user-dir` with no value. Present empty or
    // whitespace is the same miss, not discover-cwd as User.
    if let Some(d) = user_dir.as_deref() {
        if d.trim().is_empty() {
            return Err("user_dir must be a non-empty string".to_owned());
        }
    }
    Ok(DiscoveryOptions {
        paths,
        ignore,
        disabled,
        vendor_roots: SkillSource::parse_vendor_roots(vendor)?,
        user_skills_dir: user_dir.map(PathBuf::from),
        ascii_names,
        implicit_roots: implicit_roots.unwrap_or(true),
    })
}

fn list_json(args: DiscoverArgs) -> Result<String, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let opts = opts_from(args.discovery)?;
    let format = args.format.as_deref().unwrap_or("json");
    let format = parse_list_format(format)?;
    if format == ListFormat::Watch {
        return Ok(with_skip_tsv(
            format_watch_dirs(&watch_dirs(&cwd, &opts)),
            &watch_host_skips(&cwd, &opts),
        ));
    }
    let report = discover(&cwd, &opts);
    if format == ListFormat::Xml {
        return Ok(with_skip_tsv(
            format_available_skills_xml(&report.skills),
            &report.skips,
        ));
    }
    if format == ListFormat::Catalog {
        return Ok(with_skip_tsv(
            format_catalog(
                &report.skills,
                args.context.as_deref().unwrap_or(""),
                progressive_budgets(args.context_tokens.unwrap_or(8_000)),
                FormatOptions::default(),
            ),
            &report.skips,
        ));
    }
    serde_json::to_string_pretty(&json!({
        "skills": report.skills.iter().map(SkillSummary::from).collect::<Vec<_>>(),
        "skips": report.skips,
    }))
    .map_err(|e| e.to_string())
}

/// Append `skip\tkind\tpath\tdetail` after the prompt fragment.
/// CLI list catalog/xml prints those rows on stderr; MCP stdio has no
/// stderr, so the skip TSV stays in the tool text.
fn with_skip_tsv(mut out: String, skips: &[craftbag::SkillSkip]) -> String {
    if skips.is_empty() {
        return out;
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format_skip_tsv(skips));
    out
}

struct ToolError {
    message: String,
    // SkillMiss holds PathBuf. On Windows that value is at least 128
    // bytes, which is clippy's result_large_err limit. Linux stays under it.
    miss: Option<Box<SkillMiss>>,
}

impl From<String> for ToolError {
    fn from(message: String) -> Self {
        Self {
            message,
            miss: None,
        }
    }
}

impl From<SkillMiss> for ToolError {
    fn from(miss: SkillMiss) -> Self {
        Self {
            message: miss.error.clone(),
            miss: Some(Box::new(miss)),
        }
    }
}

fn load_view_miss(error_kind: &'static str, error: String) -> ToolError {
    SkillMiss {
        error_kind,
        error,
        path: None,
        winner_path: None,
    }
    .into()
}

fn load_text(args: LoadArgs) -> Result<String, ToolError> {
    if args.outline == Some(true) && args.section.is_some() {
        return Err(load_view_miss(
            "invalid_arguments",
            "outline and section cannot both be set".to_owned(),
        ));
    }
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let report = discover(&cwd, &opts_from(args.discovery)?);
    match find_skill_by_name(&report.skills, &args.name) {
        Some(skill) => {
            let view = if args.outline == Some(true) {
                LoadView::Outline
            } else if let Some(key) = args.section.as_deref() {
                LoadView::Section(key)
            } else {
                LoadView::Body
            };
            format_load_view(
                skill,
                args.args.as_deref().unwrap_or(""),
                FormatOptions::default(),
                view,
            )
            .map_err(|e| load_view_miss("unknown_section", e))
        }
        None => Err(unknown_or_skipped_skill_named(
            &args.name,
            &report.skips,
            report.skills.iter().map(|s| s.name.as_str()),
        )
        .into()),
    }
}

/// MCP `skills_why` format. Default is JSON (WhyReport). `text` is
/// [`format_why_text`] (same rows as CLI why).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WhyFormat {
    Json,
    Text,
}

/// Parse `skills_why` format. Surrounding whitespace is ignored.
/// Tokens stay lowercase. A case-only miss is an error with a hint.
fn parse_why_format(raw: &str) -> Result<WhyFormat, String> {
    let trimmed = raw.trim();
    if trimmed == "json" {
        return Ok(WhyFormat::Json);
    }
    if trimmed == "text" {
        return Ok(WhyFormat::Text);
    }
    if trimmed.is_empty() {
        return Err("unknown format: empty (use json or text)".to_owned());
    }
    let shown = craftbag::sanitize_error_token(trimmed);
    let lower = trimmed.to_ascii_lowercase();
    if lower == "json" || lower == "text" {
        return Err(format!("unknown format: {shown} (did you mean {lower}?)"));
    }
    Err(format!("unknown format: {shown} (use json or text)"))
}

fn unknown_tool_message(name: &str) -> String {
    let shown = craftbag::sanitize_error_token(name);
    format!("unknown tool: {shown} (use skills_list, skills_load, skills_why, or skills_validate)")
}

fn unknown_option_message(raw: &str) -> String {
    let shown = craftbag::sanitize_error_token(raw);
    match option_suggestion(raw) {
        Some(flag) => format!("unknown option: {shown} (did you mean {flag}?)"),
        None => format!("unknown option: {shown}"),
    }
}

fn option_suggestion(raw: &str) -> Option<&'static str> {
    match raw {
        "--paths" => Some("--path"),
        "--user_dir" => Some("--user-dir"),
        other => known_launch_flag(&other.replace('_', "-")),
    }
}

fn known_launch_flag(flag: &str) -> Option<&'static str> {
    match flag {
        "--path" => Some("--path"),
        "--vendor" => Some("--vendor"),
        "--user-dir" => Some("--user-dir"),
        "--ascii-names" => Some("--ascii-names"),
        "--no-implicit-roots" => Some("--no-implicit-roots"),
        "--disabled" => Some("--disabled"),
        "--ignore" => Some("--ignore"),
        "--help" => Some("--help"),
        "--version" => Some("--version"),
        _ => None,
    }
}

fn why_json(args: WhyArgs) -> Result<String, ToolError> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let format = parse_why_format(args.format.as_deref().unwrap_or("json"))?;
    let report = discover(&cwd, &opts_from(args.discovery)?);
    let budgets = progressive_budgets(args.context_tokens.unwrap_or(8_000));
    let why = why(
        &report,
        args.name.as_deref(),
        args.context.as_deref(),
        Some(budgets),
    );
    if let Some(miss) = why.unknown_skill_miss() {
        return Err(miss.into());
    }
    match format {
        WhyFormat::Text => Ok(format_why_text(&why)),
        WhyFormat::Json => Ok(serde_json::to_string_pretty(&why).map_err(|e| e.to_string())?),
    }
}

fn validate_text(args: ValidateArgs) -> Result<String, ToolError> {
    if args.path.trim().is_empty() {
        return Err("path must be a non-empty string".to_owned().into());
    }
    let report = validate_path_with_options(Path::new(&args.path), args.strict);
    if report.ok {
        return Ok(serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    }
    if let Some(miss) = report.miss() {
        return Err(miss.into());
    }
    Err(report
        .errors
        .first()
        .cloned()
        .unwrap_or_else(|| "validation failed".to_owned())
        .into())
}

fn tool_fail(err: ToolError) -> (String, bool, Option<SkillMiss>) {
    (err.message, true, err.miss.map(|miss| *miss))
}

#[cfg(test)]
mod tool_error_size {
    use super::ToolError;

    #[test]
    fn tool_error_stays_under_clippy_result_large_err() {
        let size = std::mem::size_of::<ToolError>();
        assert!(
            size < 128,
            "ToolError is {size} bytes; keep SkillMiss boxed"
        );
    }
}

/// Copy `{ error_kind, error }`, optional `path`, and `winner_path` on
/// `name_collision` from [`SkillMiss`] so MCP cannot drop a peel key
/// that CLI `why --json` / `validate --json` already serialize.
///
/// CLI maps SkillMiss serde errors. A miss must not crash the stdio
/// server; if serde fails, still peel the known wire keys.
fn merge_skill_miss(result: &mut Value, miss: &SkillMiss) {
    match serde_json::to_value(miss) {
        Ok(Value::Object(obj)) => {
            for (key, value) in obj {
                result[key] = value;
            }
        }
        _ => {
            result["error_kind"] = json!(miss.error_kind);
            result["error"] = json!(&miss.error);
            if let Some(path) = &miss.path {
                result["path"] = json!(path);
            }
            if let Some(winner) = &miss.winner_path {
                result["winner_path"] = json!(winner);
            }
        }
    }
}

fn discover_properties() -> Value {
    let vendor_tokens = SkillSource::VENDOR_TOKENS;
    let vendor_listed = vendor_tokens.join(", ");
    json!({
        "paths": {"type": "array", "items": {"type": "string"}, "description": "Extra SKILL.md package or collection roots. Refuses a line separator or a token that collapses after whitespace (` /..`, `/tmp/ ..`). `~/`, `~\\`, and `~//` stay under home. Explicit `/` and `/..` stay host-chosen roots. A missing path is reported as unreadable. A dangling symlink says dangling symlink. Example: [\"./my-skill\"]."},
        "vendor": {
            "type": "array",
            "items": {"type": "string", "enum": SkillSource::vendor_schema_tokens()},
            "description": format!(
                "Opt-in vendor trees: {vendor_listed}. The schema also lists each name with a leading dot (`.claude`). Other ASCII case is folded by the server. Example: [\"claude\"]."
            )
        },
        "user_dir": {"type": "string", "description": "User skills root (child dirs are packages). A child directory symlink still loads when the target stays under home. Refuses a line separator or a token that collapses after whitespace (` /..`, `/tmp/ ..`). `~/`, `~\\`, and `~//` stay under home. Explicit `/` and `/..` stay host-chosen roots. A missing path is reported as unreadable. A dangling symlink says dangling symlink. Example: \"~/myskills\"."},
        "ascii_names": {"type": "boolean", "description": "Reject names outside a-z0-9-. Default still allows Unicode / NFKC."},
        "implicit_roots": {"type": "boolean", "description": "Walk cwd-to-git .agents / vendor trees and HOME/.agents / vendor trees. Omitted is true. False is collection-only (extra paths and user_dir still load)."},
        "disabled": {"type": "array", "items": {"type": "string"}, "description": "Skill names never loaded (silent; no skip row). Same NFKC identity as load / why. Example: [\"secret\"]."},
        "ignore": {"type": "array", "items": {"type": "string"}, "description": "Path prefixes never loaded (silent; no skip row). `~/`, `~\\`, and `~//` stay under home. A tilde with unset home, or a remainder that would leave home, is an unreadable skip that starts with `--ignore:`. Relative prefixes join cwd. Example: [\"./secret\"]."}
    })
}

fn tools() -> Value {
    let mut list_props = discover_properties();
    list_props["format"] = json!({
        "type": "string",
        "enum": ListFormat::schema_tokens(),
        "description": format!(
            "json (default `{{ skills, skips }}`), xml (skills-ref <available_skills> inventory; includes disable_model_invocation), catalog (markdown name + description; omits disable_model_invocation), or watch (notify-watch roots; does not load SKILL.md). xml, catalog, and watch also emit `skip\\tkind\\tpath\\tdetail` after the prompt fragment (CLI prints those rows on stderr). {} are the same walk as watch.",
            ListFormat::ALIAS_TOKENS.join(" and ")
        )
    });
    list_props["context"] = json!({
        "type": "string",
        "description": "Catalog ranking text (format=catalog). JSON, XML, and watch ignore this. Example: \"rebase\"."
    });
    list_props["context_tokens"] = json!({
        "type": "integer",
        "description": "Model context window size for catalog listing (format=catalog; default 8000). JSON, XML, and watch ignore this."
    });
    let mut load_props = discover_properties();
    load_props["name"] = json!({
        "type": "string",
        "description": "Frontmatter skill name (not a package path). Discover with paths, then pass that name."
    });
    load_props["args"] = json!({
        "type": "string",
        "description": "Optional arguments copied into the envelope as User arguments. Matches SKILL.md argument-hint when set."
    });
    load_props["outline"] = json!({
        "type": "boolean",
        "description": "Print SKILL.md heading keys and token costs instead of the body. Omitted is false. Present null is a type error. Cannot be set with section."
    });
    load_props["section"] = json!({
        "type": "string",
        "description": "Print one SKILL.md heading section (key from outline). Present null is a type error. Cannot be set with outline. Does not dump scripts/ or references/ file bodies."
    });
    let mut why_props = discover_properties();
    why_props["name"] = json!({
        "type": "string",
        "description": "Optional frontmatter skill name filter (not a package path)."
    });
    why_props["context"] = json!({"type": "string", "description": "Activation context text."});
    why_props["context_tokens"] = json!({"type": "integer", "description": "Model context window size for activation (default 8000)."});
    why_props["format"] = json!({
        "type": "string",
        "enum": ["json", "text"],
        "description": "json (default `{ loaded, skips, activation }`) or text (`loaded\\tname\\tpath`, skip TSV, then `activation\\tname\\treason\\tdetail`; same as CLI why). Paths sanitized like skip TSV."
    });
    json!([
        {
            "name": "skills_list",
            "description": "List discovered skills. format is json (default `{ skills, skips }`), xml (skills-ref <available_skills> inventory), catalog (omits disable_model_invocation), or watch.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": list_props
            }
        },
        {
            "name": "skills_load",
            "description": "Load one skill body and package envelope (includes argument-hint, when-to-use, triggers, allowed-tools, license, compatibility, and metadata when set). outline lists heading keys; section fetches one heading. Does not dump scripts/ or references/ file bodies. A miss sets isError and peels SkillMiss.error_kind plus error, and path when a skip is known. When the winner stayed loaded, load returns that skill. A SkillMiss name_collision peels winner_path.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "required": ["name"],
                "properties": load_props
            }
        },
        {
            "name": "skills_why",
            "description": "Explain loaded, skipped, and activation decisions. format is json (default `{ loaded, skips, activation }`) or text (same rows as CLI why). A name miss sets isError and peels SkillMiss.error_kind plus error, and path when a skip is known. A collision whose winner stayed loaded stays that report; the skip field is winnerPath. A SkillMiss name_collision peels winner_path.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": why_props
            }
        },
        {
            "name": "skills_validate",
            "description": "Validate one SKILL.md file or package directory (joins SKILL.md / skill.md). strict rejects unknown frontmatter keys (skills-ref default; omitted is false). Success is ValidationReport (no error_kind). A miss sets isError and peels SkillMiss.error_kind plus error, and path when a skip is known. One file is not a name_collision peel, so success omits winner_path.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "required": ["path"],
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "SKILL.md file, or a package directory that contains SKILL.md / skill.md. Refuses a line separator or a token that collapses after whitespace (` /..`, `/tmp/ ..`). `~/`, `~\\`, and `~//` stay under home. Explicit `/` and `/..` stay host-chosen roots. A missing path is reported as unreadable. Example: \"./my-skill\"."
                    },
                    "strict": {
                        "type": "boolean",
                        "description": "Reject unknown frontmatter keys (skills-ref default). Omitted is false so host extensions still pass."
                    }
                }
            }
        }
    ])
}

/// Decode tool arguments. Null/omitted is the empty object; a type
/// mismatch against `inputSchema` is an error (not a silent default).
/// Present `null` on a typed property is a type error, same as a
/// wrong JSON type. Omitted properties still use the field default.
///
/// Unknown keys are rejected here. `#[serde(deny_unknown_fields)]`
/// cannot see them: `DiscoveryArgs` is flattened into list, load,
/// and why, and a flattened map consumes every extra key.
fn tool_args<T>(value: Value) -> Result<T, String>
where
    T: Default + serde::de::DeserializeOwned,
{
    if value.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(value).map_err(|e| e.to_string())
}

const LIST_ARG_KEYS: &[&str] = &[
    "paths",
    "vendor",
    "user_dir",
    "ascii_names",
    "implicit_roots",
    "disabled",
    "ignore",
    "format",
    "context",
    "context_tokens",
];

const LOAD_ARG_KEYS: &[&str] = &[
    "paths",
    "vendor",
    "user_dir",
    "ascii_names",
    "implicit_roots",
    "disabled",
    "ignore",
    "name",
    "args",
    "outline",
    "section",
];

const WHY_ARG_KEYS: &[&str] = &[
    "paths",
    "vendor",
    "user_dir",
    "ascii_names",
    "implicit_roots",
    "disabled",
    "ignore",
    "name",
    "context",
    "context_tokens",
    "format",
];

const VALIDATE_ARG_KEYS: &[&str] = &["path", "strict"];

fn decode_tool_args<T>(value: Value, allowed: &[&str]) -> Result<T, String>
where
    T: Default + serde::de::DeserializeOwned,
{
    reject_unknown_arguments(&value, allowed)?;
    tool_args(value)
}

fn decode_required_args<T>(value: Value, allowed: &[&str]) -> Result<T, String>
where
    T: serde::de::DeserializeOwned,
{
    reject_unknown_arguments(&value, allowed)?;
    serde_json::from_value(value).map_err(|e| e.to_string())
}

fn reject_unknown_arguments(value: &Value, allowed: &[&str]) -> Result<(), String> {
    let Some(obj) = value.as_object() else {
        return Ok(());
    };
    for key in obj.keys() {
        if allowed.iter().any(|name| *name == key.as_str()) {
            continue;
        }
        let shown = craftbag::sanitize_error_token(key);
        let message = match argument_suggestion(key, allowed) {
            Some(hint) => format!("unknown argument: {shown} (did you mean {hint}?)"),
            None => format!("unknown argument: {shown}"),
        };
        return Err(message);
    }
    Ok(())
}

fn argument_suggestion<'a>(raw: &str, allowed: &'a [&str]) -> Option<&'a str> {
    let folded = raw.to_ascii_lowercase().replace('-', "_");
    let mut found: Option<&str> = None;
    for key in allowed {
        let same = folded == key.to_ascii_lowercase();
        if !same && !edit_distance_is_one(&folded, key) {
            continue;
        }
        if let Some(prev) = found {
            if prev != *key {
                return None;
            }
        } else {
            found = Some(*key);
        }
    }
    found
}

/// One Unicode-scalar insert, delete, or substitution.
fn edit_distance_is_one(a: &str, b: &str) -> bool {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (short, long) = if a.len() <= b.len() {
        (&a[..], &b[..])
    } else {
        (&b[..], &a[..])
    };
    let diff = long.len() - short.len();
    if diff > 1 {
        return false;
    }
    if diff == 0 {
        let mut mismatches = 0usize;
        for (left, right) in short.iter().zip(long.iter()) {
            if left != right {
                mismatches += 1;
                if mismatches > 1 {
                    return false;
                }
            }
        }
        return mismatches == 1;
    }
    let mut i = 0usize;
    let mut skipped = false;
    for ch in long {
        if i < short.len() && *ch == short[i] {
            i += 1;
        } else if !skipped {
            skipped = true;
        } else {
            return false;
        }
    }
    true
}

fn ok(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn err(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

const PROMPT_LIST_KEYS: &[&str] = &[
    "paths",
    "vendor",
    "user_dir",
    "ascii_names",
    "implicit_roots",
    "disabled",
    "ignore",
    "cursor",
];

const PROMPT_GET_KEYS: &[&str] = &[
    "paths",
    "vendor",
    "user_dir",
    "ascii_names",
    "implicit_roots",
    "disabled",
    "ignore",
    "name",
    "arguments",
];

fn check_prompt_params(params: &Value, allowed: &[&str]) -> Result<(), String> {
    if params.is_null() {
        return Ok(());
    }
    reject_unknown_arguments(params, allowed)?;
    match params.get("cursor") {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) if text.is_empty() => {}
        Some(_) => return Err("prompts cursor is not supported".to_owned()),
    }
    Ok(())
}

fn discovery_from_params(params: &Value) -> Result<DiscoveryArgs, String> {
    if params.is_null() {
        return Ok(DiscoveryArgs::default());
    }
    DiscoveryArgs::deserialize(params).map_err(|e| e.to_string())
}

fn prompt_args_text(params: &Value) -> Result<String, String> {
    match params.get("arguments") {
        None => Ok(String::new()),
        Some(Value::Object(map)) => {
            for key in map.keys() {
                if key != "args" {
                    return Err(format!(
                        "unknown argument: {}",
                        craftbag::sanitize_error_token(key)
                    ));
                }
            }
            match map.get("args") {
                None => Ok(String::new()),
                Some(Value::String(text)) => Ok(text.clone()),
                Some(_) => Err("arguments.args must be a string".to_owned()),
            }
        }
        Some(_) => Err("arguments must be an object".to_owned()),
    }
}

fn prompts_list(params: &Value) -> Result<Value, String> {
    check_prompt_params(params, PROMPT_LIST_KEYS)?;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let opts = opts_from(discovery_from_params(params)?)?;
    let report = discover(&cwd, &opts);
    let mut prompts = Vec::new();
    for skill in &report.skills {
        if !skill.user_invocable {
            continue;
        }
        let hint = match skill.argument_hint.as_deref() {
            Some(text) => text.to_owned(),
            None => "Optional text copied into the envelope as User arguments.".to_owned(),
        };
        prompts.push(json!({
            "name": skill.name,
            "description": skill.description,
            "arguments": [{
                "name": "args",
                "description": hint,
                "required": false
            }]
        }));
    }
    Ok(json!({"prompts": prompts}))
}

fn prompts_get(params: &Value) -> Result<Value, String> {
    check_prompt_params(params, PROMPT_GET_KEYS)?;
    let name = match params.get("name").and_then(Value::as_str) {
        Some(name) => name,
        None => return Err("name is required".to_owned()),
    };
    let args_text = prompt_args_text(params)?;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let opts = opts_from(discovery_from_params(params)?)?;
    let report = discover(&cwd, &opts);
    match find_skill_by_name(&report.skills, name) {
        Some(skill) if skill.user_invocable => {
            let text =
                format_load_view(skill, &args_text, FormatOptions::default(), LoadView::Body)?;
            Ok(json!({
                "description": skill.description,
                "messages": [{
                    "role": "user",
                    "content": {"type": "text", "text": text}
                }]
            }))
        }
        Some(skill) => Err(format!(
            "skill is not user-invocable: {}",
            craftbag::sanitize_error_token(&skill.name)
        )),
        None => {
            let miss = unknown_or_skipped_skill_named(
                name,
                &report.skips,
                report.skills.iter().map(|s| s.name.as_str()),
            );
            Err(miss.error)
        }
    }
}

fn handle(req: RpcRequest) -> Option<Value> {
    let method = req.method.unwrap_or_default();
    let id = req.id?;
    if req.jsonrpc.as_deref() != Some("2.0") && req.jsonrpc.is_some() {
        return Some(err(id, -32600, "invalid jsonrpc"));
    }
    match method.as_str() {
        "initialize" => Some(ok(
            id,
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {"tools": {}, "prompts": {}},
                "serverInfo": {"name": "craftbag", "version": env!("CARGO_PKG_VERSION")}
            }),
        )),
        "ping" => Some(ok(id, json!({}))),
        "tools/list" => Some(ok(id, json!({"tools": tools()}))),
        "tools/call" => {
            let params: CallParams = match serde_json::from_value(req.params) {
                Ok(p) => p,
                Err(e) => return Some(err(id, -32602, &e.to_string())),
            };
            let (text, is_err, miss) = match params.name.as_str() {
                "skills_list" => match decode_tool_args(params.arguments, LIST_ARG_KEYS) {
                    Ok(args) => match list_json(args) {
                        Ok(s) => (s, false, None),
                        Err(e) => tool_fail(e.into()),
                    },
                    Err(e) => tool_fail(e.into()),
                },
                "skills_load" => {
                    match decode_required_args::<LoadArgs>(params.arguments, LOAD_ARG_KEYS) {
                        Ok(args) => match load_text(args) {
                            Ok(s) => (s, false, None),
                            Err(e) => tool_fail(e),
                        },
                        Err(e) => tool_fail(e.into()),
                    }
                }
                "skills_why" => match decode_tool_args(params.arguments, WHY_ARG_KEYS) {
                    Ok(args) => match why_json(args) {
                        Ok(s) => (s, false, None),
                        Err(e) => tool_fail(e),
                    },
                    Err(e) => tool_fail(e.into()),
                },
                "skills_validate" => {
                    match decode_required_args::<ValidateArgs>(params.arguments, VALIDATE_ARG_KEYS)
                    {
                        Ok(args) => match validate_text(args) {
                            Ok(s) => (s, false, None),
                            Err(e) => tool_fail(e),
                        },
                        Err(e) => tool_fail(e.into()),
                    }
                }
                other => {
                    return Some(err(id, -32601, &unknown_tool_message(other)));
                }
            };
            let mut result = json!({
                "content": [{"type": "text", "text": text}],
                "isError": is_err
            });
            if let Some(miss) = miss {
                merge_skill_miss(&mut result, &miss);
            }
            Some(ok(id, result))
        }
        "prompts/list" => match prompts_list(&req.params) {
            Ok(result) => Some(ok(id, result)),
            Err(message) => Some(err(id, -32602, &message)),
        },
        "prompts/get" => match prompts_get(&req.params) {
            Ok(result) => Some(ok(id, result)),
            Err(message) => Some(err(id, -32602, &message)),
        },
        other => Some(err(
            id,
            -32601,
            &format!(
                "method not found: {}",
                craftbag::sanitize_error_token(other)
            ),
        )),
    }
}

const HELP: &str = "\
craftbag-mcp

MCP stdio server for Agent Skills. JSON-RPC on stdin/stdout.

Tools:
  skills_list      catalog discovered skills
  skills_load      print one skill body plus package envelope; outline lists heading keys, section fetches one heading
  skills_why       explain loaded, skipped, and activation
  skills_validate  check one SKILL.md or package directory

Prompts (user_invocable skills only; default is true):
  prompts/list     name, description, and optional args
  prompts/get      load envelope as one user message

Launch defaults (used when a tool or prompt call omits that field):
  --path PATH              Extra package or collection root (repeatable). ~/, ~\\, and ~// stay under home
  --vendor VENDOR          Opt-in vendor trees: bline, claude, cursor, grok
  --user-dir DIR           User skills root. ~/, ~\\, and ~// stay under home
  --ascii-names            Reject names outside a-z0-9-
  --no-implicit-roots      Skip cwd-to-git and $HOME .agents / vendor walks
  --disabled NAME          Skill name never loaded (repeatable)
  --ignore PATH            Path prefix never loaded (repeatable). ~/, ~\\, and ~// stay under home

Options:
  -h, --help     Print this message
  -V, --version  Print version

The process stays on stdio until stdin closes. Point your host command
at this binary. Host config args pin the walk so each tools/call does
not have to repeat paths or vendor.
";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct LaunchDefaults {
    paths: Vec<String>,
    vendor: Vec<String>,
    user_dir: Option<String>,
    ascii_names: bool,
    implicit_roots: Option<bool>,
    disabled: Vec<String>,
    ignore: Vec<String>,
}

static LAUNCH: OnceLock<LaunchDefaults> = OnceLock::new();

fn launch_defaults() -> LaunchDefaults {
    LAUNCH.get().cloned().unwrap_or_default()
}

fn apply_launch_defaults(discovery: DiscoveryArgs) -> LaunchDefaults {
    merge_launch(discovery, &launch_defaults())
}

fn merge_launch(discovery: DiscoveryArgs, launch: &LaunchDefaults) -> LaunchDefaults {
    let paths = if discovery.paths.is_empty() {
        launch.paths.clone()
    } else {
        discovery.paths
    };
    let vendor = if discovery.vendor.is_empty() {
        launch.vendor.clone()
    } else {
        discovery.vendor
    };
    let user_dir = match discovery.user_dir {
        Some(d) => Some(d),
        None => launch.user_dir.clone(),
    };
    let ascii_names = match discovery.ascii_names {
        Some(v) => v,
        None => launch.ascii_names,
    };
    let implicit_roots = match discovery.implicit_roots {
        Some(v) => Some(v),
        None => launch.implicit_roots,
    };
    let disabled = if discovery.disabled.is_empty() {
        launch.disabled.clone()
    } else {
        discovery.disabled
    };
    let ignore = if discovery.ignore.is_empty() {
        launch.ignore.clone()
    } else {
        discovery.ignore
    };
    LaunchDefaults {
        paths,
        vendor,
        user_dir,
        ascii_names,
        implicit_roots,
        disabled,
        ignore,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ParsedCli {
    Help,
    Version,
    Stdio(LaunchDefaults),
}

fn take_value(
    args: &mut std::iter::Peekable<impl Iterator<Item = String>>,
    flag: &str,
) -> Result<String, String> {
    match args.next() {
        Some(v) if !v.starts_with('-') => Ok(v),
        Some(v) => Err(format!(
            "{flag} needs a value, not {}",
            craftbag::sanitize_error_token(&v)
        )),
        None => Err(format!("{flag} needs a value")),
    }
}

fn parse_cli_os_args<I>(args: I) -> Result<ParsedCli, String>
where
    I: IntoIterator<Item = std::ffi::OsString>,
{
    let mut utf8 = Vec::new();
    for arg in args {
        match arg.into_string() {
            Ok(text) => utf8.push(text),
            Err(_) => return Err("argument is not valid Unicode".to_owned()),
        }
    }
    parse_cli_args(utf8)
}

fn parse_cli_args<I>(args: I) -> Result<ParsedCli, String>
where
    I: IntoIterator<Item = String>,
{
    let mut args = args.into_iter().peekable();
    let mut launch = LaunchDefaults::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(ParsedCli::Help),
            "-V" | "--version" => return Ok(ParsedCli::Version),
            "--ascii-names" => launch.ascii_names = true,
            "--no-implicit-roots" => launch.implicit_roots = Some(false),
            "--path" => launch.paths.push(take_value(&mut args, "--path")?),
            "--vendor" => {
                let raw = take_value(&mut args, "--vendor")?;
                for part in raw.split(',') {
                    let part = part.trim();
                    if !part.is_empty() {
                        launch.vendor.push(part.to_owned());
                    }
                }
            }
            "--user-dir" => launch.user_dir = Some(take_value(&mut args, "--user-dir")?),
            "--disabled" => launch.disabled.push(take_value(&mut args, "--disabled")?),
            "--ignore" => launch.ignore.push(take_value(&mut args, "--ignore")?),
            other => return Err(unknown_option_message(other)),
        }
    }
    Ok(ParsedCli::Stdio(launch))
}

/// `print!` panics on a closed pipe. `BrokenPipe` is a clean stop,
/// same as the CLI.
fn write_stdout(text: &str) -> Result<(), String> {
    write_all_ignore_broken_pipe(&mut io::stdout(), text)
}

fn write_all_ignore_broken_pipe(out: &mut impl Write, text: &str) -> Result<(), String> {
    match out.write_all(text.as_bytes()).and_then(|_| out.flush()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

fn main() {
    match parse_cli_os_args(std::env::args_os().skip(1)) {
        Ok(ParsedCli::Help) => {
            if let Err(e) = write_stdout(HELP) {
                let _ = writeln!(io::stderr(), "{e}");
                std::process::exit(1);
            }
            return;
        }
        Ok(ParsedCli::Version) => {
            if let Err(e) = write_stdout(&format!("{}\n", env!("CARGO_PKG_VERSION"))) {
                let _ = writeln!(io::stderr(), "{e}");
                std::process::exit(1);
            }
            return;
        }
        Ok(ParsedCli::Stdio(launch)) => {
            let _ = LAUNCH.set(launch);
        }
        Err(e) => {
            let _ = writeln!(io::stderr(), "{e}");
            std::process::exit(2);
        }
    }
    let stdin = io::stdin();
    let mut stdin = stdin.lock();
    let mut stdout = io::stdout();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match stdin.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                let _ = writeln!(io::stderr(), "stdin read error: {e}");
                std::process::exit(1);
            }
        }
        let line = match std::str::from_utf8(&buf) {
            Ok(s) => s.trim_end_matches(['\n', '\r']),
            Err(e) => {
                let _ = writeln!(
                    stdout,
                    "{}",
                    err(Value::Null, -32700, &format!("invalid utf-8: {e}"))
                );
                let _ = stdout.flush();
                continue;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let req: RpcRequest = match serde_json::from_str(line) {
            Ok(r) => r,
            Err(e) => {
                let _ = writeln!(stdout, "{}", err(Value::Null, -32700, &e.to_string()));
                let _ = stdout.flush();
                continue;
            }
        };
        if let Some(resp) = handle(req) {
            let _ = writeln!(stdout, "{resp}");
            let _ = stdout.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::parse_cli_os_args;
    use super::{
        DiscoverArgs, DiscoveryArgs, LaunchDefaults, ParsedCli, RpcRequest, handle, list_json,
        merge_launch, parse_cli_args, write_all_ignore_broken_pipe,
    };
    use serde_json::json;
    use std::fs;
    use std::io;
    use std::path::PathBuf;

    fn corpus_pkg() -> String {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/corpus/agentskills/minimal-valid")
            .to_string_lossy()
            .into_owned()
    }

    fn corpus_claude_user() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/incumbent/claude-user")
    }

    fn corpus_cursor_user() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/incumbent/cursor-user")
    }

    fn corpus_grok_user() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/incumbent/grok-user")
    }

    fn call(id: i64, name: &str, arguments: serde_json::Value) -> serde_json::Value {
        handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(id)),
            method: Some("tools/call".into()),
            params: json!({"name": name, "arguments": arguments}),
        })
        .expect("resp")
    }

    fn call_text(resp: &serde_json::Value) -> &str {
        resp["result"]["content"][0]["text"].as_str().expect("text")
    }

    fn empty_home<T>(f: impl FnOnce() -> T) -> T {
        let home = tempfile::tempdir().expect("home");
        craftbag::with_home_override(Some(home.path().to_path_buf()), f)
    }

    #[test]
    fn help_and_version_flags_skip_stdio() {
        assert_eq!(
            parse_cli_args(["--help".to_string()]).expect("help"),
            ParsedCli::Help
        );
        assert_eq!(
            parse_cli_args(["-h".to_string()]).expect("h"),
            ParsedCli::Help
        );
        assert_eq!(
            parse_cli_args(["-V".to_string()]).expect("version"),
            ParsedCli::Version
        );
        assert!(matches!(
            parse_cli_args(Vec::<String>::new()).expect("empty"),
            ParsedCli::Stdio(_)
        ));
    }

    #[test]
    fn parse_launch_path_and_vendor() {
        let parsed = parse_cli_args([
            "--no-implicit-roots".to_string(),
            "--path".to_string(),
            "/tmp/skills".to_string(),
            "--vendor".to_string(),
            "claude,cursor".to_string(),
        ])
        .expect("args");
        match parsed {
            ParsedCli::Stdio(d) => {
                assert_eq!(d.paths, vec!["/tmp/skills"]);
                assert_eq!(d.vendor, vec!["claude", "cursor"]);
                assert_eq!(d.implicit_roots, Some(false));
            }
            other => panic!("expected stdio, got {other:?}"),
        }
    }

    #[test]
    fn parse_unknown_option_is_error() {
        let err = parse_cli_args(["--nope".to_string()]).expect_err("unknown");
        assert!(
            err.contains("unknown option") && err.contains("--nope"),
            "{err}"
        );
        assert!(
            !err.contains("did you mean"),
            "unknown --nope must not invent a flag: {err}"
        );
    }

    #[test]
    fn parse_paths_alias_suggests_path() {
        let err = parse_cli_args(["--paths".to_string(), "x".to_string()]).expect_err("alias");
        assert!(
            err.contains("unknown option: --paths") && err.contains("did you mean --path?"),
            "{err}"
        );
        assert_eq!(err.lines().count(), 1, "{err:?}");
    }

    #[test]
    fn parse_user_dir_alias_suggests_hyphen_flag() {
        let err = parse_cli_args(["--user_dir".to_string(), "x".to_string()]).expect_err("alias");
        assert!(
            err.contains("unknown option: --user_dir") && err.contains("did you mean --user-dir?"),
            "{err}"
        );
    }

    #[test]
    fn unknown_tool_list_names_skills_list() {
        let resp = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(1)),
            method: Some("tools/call".into()),
            params: json!({"name": "list", "arguments": {}}),
        })
        .expect("resp");
        let msg = resp["error"]["message"].as_str().expect("message");
        assert!(
            msg.contains("unknown tool: list") && msg.contains("skills_list"),
            "{msg}"
        );
        assert!(
            msg.contains("skills_load")
                && msg.contains("skills_why")
                && msg.contains("skills_validate"),
            "{msg}"
        );
        assert_eq!(msg.lines().count(), 1, "{msg:?}");
    }

    #[test]
    fn unknown_tool_hostile_name_stays_one_line() {
        let resp = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(2)),
            method: Some("tools/call".into()),
            params: json!({"name": "list\u{2028}load", "arguments": {}}),
        })
        .expect("resp");
        let msg = resp["error"]["message"].as_str().expect("message");
        assert_eq!(msg.lines().count(), 1, "{msg:?}");
        assert!(!msg.contains('\u{2028}'), "{msg:?}");
        assert!(msg.contains("unknown tool: list?load"), "{msg}");
    }

    #[test]
    fn initialize_advertises_tools() {
        let req = RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(1)),
            method: Some("initialize".into()),
            params: json!({}),
        };
        let resp = handle(req).expect("resp");
        assert_eq!(resp["result"]["capabilities"]["tools"], json!({}));
        assert_eq!(resp["result"]["capabilities"]["prompts"], json!({}));
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(2)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        let got: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            got,
            [
                "skills_list",
                "skills_load",
                "skills_why",
                "skills_validate"
            ]
        );
        assert!(
            tools[1]["inputSchema"]["required"]
                .as_array()
                .expect("req")
                .iter()
                .any(|v| v == "name")
        );
    }

    #[test]
    fn prompts_list_omits_user_invocable_false_and_get_returns_envelope() {
        let extra = tempfile::tempdir().expect("extra");
        let hidden = extra.path().join("hidden-slash");
        std::fs::create_dir_all(&hidden).expect("mkdir");
        std::fs::write(
            hidden.join("SKILL.md"),
            "---\nname: hidden-slash\ndescription: model only\nuser_invocable: false\n---\nHIDDEN\n",
        )
        .expect("write");
        let slash = extra.path().join("slash-hint");
        std::fs::create_dir_all(&slash).expect("mkdir");
        std::fs::write(
            slash.join("SKILL.md"),
            "---\nname: slash-hint\ndescription: user only\nargument_hint: [name]\n---\nBODY\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        let listed = empty_home(|| {
            handle(RpcRequest {
                jsonrpc: Some("2.0".into()),
                id: Some(json!(70)),
                method: Some("prompts/list".into()),
                params: json!({"paths": [path.clone()], "implicit_roots": false}),
            })
            .expect("list")
        });
        assert!(listed.get("error").is_none(), "{listed}");
        let prompts = listed["result"]["prompts"].as_array().expect("prompts");
        assert!(
            prompts.iter().all(|p| p["name"] != "hidden-slash"),
            "user_invocable false must stay off the prompt list: {listed}"
        );
        let hint = prompts
            .iter()
            .find(|p| p["name"] == "slash-hint")
            .expect("slash-hint");
        assert_eq!(hint["description"], "user only");
        assert_eq!(hint["arguments"][0]["name"], "args");
        assert_eq!(hint["arguments"][0]["description"], "[name]");
        assert_eq!(hint["arguments"][0]["required"], false);
        let got = empty_home(|| {
            handle(RpcRequest {
                jsonrpc: Some("2.0".into()),
                id: Some(json!(71)),
                method: Some("prompts/get".into()),
                params: json!({
                    "name": "slash-hint",
                    "arguments": {"args": "demo"},
                    "paths": [path.clone()],
                    "implicit_roots": false
                }),
            })
            .expect("get")
        });
        assert!(got.get("error").is_none(), "{got}");
        let text = got["result"]["messages"][0]["content"]["text"]
            .as_str()
            .expect("text");
        assert!(
            text.contains("[Activated skill: slash-hint]") && text.contains("BODY"),
            "prompts/get must return the load envelope: {text}"
        );
        assert!(
            text.contains("User arguments: demo") || text.contains("demo"),
            "prompts/get must copy arguments.args into the envelope: {text}"
        );
        let hidden_get = empty_home(|| {
            handle(RpcRequest {
                jsonrpc: Some("2.0".into()),
                id: Some(json!(72)),
                method: Some("prompts/get".into()),
                params: json!({"name": "hidden-slash", "paths": [path.clone()], "implicit_roots": false}),
            })
            .expect("hidden")
        });
        let message = hidden_get["error"]["message"].as_str().unwrap_or("");
        assert!(
            message.contains("not user-invocable"),
            "prompts/get must refuse a hidden skill: {hidden_get}"
        );
        let typo = empty_home(|| {
            handle(RpcRequest {
                jsonrpc: Some("2.0".into()),
                id: Some(json!(73)),
                method: Some("prompts/list".into()),
                params: json!({"pathz": [path.clone()]}),
            })
            .expect("typo")
        });
        let typo_message = typo["error"]["message"].as_str().unwrap_or("");
        assert!(
            typo_message.contains("unknown argument: pathz"),
            "a mistyped discovery field must not fall through: {typo}"
        );
        let null_args = empty_home(|| {
            handle(RpcRequest {
                jsonrpc: Some("2.0".into()),
                id: Some(json!(74)),
                method: Some("prompts/get".into()),
                params: json!({
                    "name": "slash-hint",
                    "arguments": {"args": null},
                    "paths": [path],
                    "implicit_roots": false
                }),
            })
            .expect("null args")
        });
        let null_message = null_args["error"]["message"].as_str().unwrap_or("");
        assert!(
            null_message.contains("arguments.args must be a string"),
            "present null args must not load an empty envelope: {null_args}"
        );
        assert!(null_args.get("result").is_none(), "{null_args}");
    }

    #[test]
    fn skills_validate_corpus_ok() {
        empty_home(|| {
            let resp = call(70, "skills_validate", json!({"path": corpus_pkg()}));
            assert_eq!(
                resp["result"]["isError"],
                false,
                "MCP must expose CLI validate: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            let v: serde_json::Value = serde_json::from_str(text).expect("validate json");
            assert_eq!(v["ok"], true, "{text}");
            assert_eq!(v["name"], "minimal-valid", "{text}");
            assert!(
                v.get("error_kind").is_none(),
                "ok validate must not peel a miss: {text}"
            );
            let path = v["path"].as_str().expect("path");
            assert!(
                path.ends_with("minimal-valid/SKILL.md")
                    || path.ends_with("minimal-valid\\SKILL.md"),
                "package dir success path must be the joined SKILL.md like CLI validate --json: {text}"
            );
        });
    }

    #[test]
    fn skills_validate_unknown_key_passes_default_and_fails_strict() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let pkg = tmp.path().join("demo");
            fs::create_dir_all(&pkg).expect("mkdir");
            fs::write(
                pkg.join("SKILL.md"),
                "---\nname: demo\ndescription: d\nmade_up_field: x\n---\nbody\n",
            )
            .expect("write");
            let skill = pkg.join("SKILL.md").to_string_lossy().into_owned();
            let lenient = call(71, "skills_validate", json!({"path": skill.clone()}));
            assert_eq!(
                lenient["result"]["isError"],
                false,
                "default validate must ignore host keys: {}",
                call_text(&lenient)
            );
            let strict = call(
                72,
                "skills_validate",
                json!({"path": skill, "strict": true}),
            );
            assert_eq!(
                strict["result"]["isError"],
                true,
                "strict must reject unknown keys like CLI validate --strict: {}",
                call_text(&strict)
            );
            assert_eq!(
                strict["result"]["error_kind"], "parse_error",
                "strict miss must peel like CLI validate --json: {strict}"
            );
            let text = call_text(&strict);
            assert!(
                text.contains("made_up_field"),
                "strict must name the unknown key: {text}"
            );
            assert!(
                text.contains("unknown frontmatter key: made_up_field"),
                "strict must name the unknown key: {text}"
            );
            assert!(
                text.contains("omit --strict / strict"),
                "strict must name the flag: {text}"
            );
            assert!(
                !text.contains("invalid YAML"),
                "parsed extra key is not invalid YAML: {text}"
            );
            assert_eq!(
                strict["result"]["error"], text,
                "strict must peel SkillMiss.error like load/why: {strict}"
            );
            let path = strict["result"]["path"].as_str().expect("path");
            assert!(
                path.ends_with("demo/SKILL.md") || path.ends_with("demo\\SKILL.md"),
                "strict miss must peel SkillMiss.path: {strict}"
            );
        });
    }

    #[test]
    fn skills_validate_missing_path_is_error() {
        empty_home(|| {
            let resp = call(73, "skills_validate", json!({}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "path is required like skills_load name: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("missing field") && text.contains("path"),
                "error must name the missing path: {text}"
            );
        });
    }

    #[test]
    fn skills_validate_empty_path_is_error() {
        empty_home(|| {
            let resp = call(74, "skills_validate", json!({"path": "   "}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "whitespace path must not validate cwd: {}",
                call_text(&resp)
            );
            assert_eq!(
                call_text(&resp),
                "path must be a non-empty string",
                "{}",
                call_text(&resp)
            );
        });
    }

    #[test]
    fn skills_validate_null_strict_is_error_not_lenient() {
        empty_home(|| {
            let resp = call(
                75,
                "skills_validate",
                json!({"path": corpus_pkg(), "strict": null}),
            );
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says strict is boolean; null must not mean omitted: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("\"ok\""),
                "must not return ValidationReport for null strict: {text}"
            );
        });
    }

    #[test]
    fn skills_validate_invalid_name_peels_parse_error() {
        empty_home(|| {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/corpus/agentskills/invalid-name/Bad_Name/SKILL.md")
                .to_string_lossy()
                .into_owned();
            let resp = call(76, "skills_validate", json!({"path": path}));
            assert_eq!(resp["result"]["isError"], true);
            assert_eq!(
                resp["result"]["error_kind"], "parse_error",
                "invalid name must peel like CLI validate --json: {resp}"
            );
            let text = call_text(&resp);
            assert_eq!(
                resp["result"]["error"], text,
                "validate miss must peel SkillMiss.error: {resp}"
            );
            let peeled = resp["result"]["path"].as_str().expect("path");
            assert!(
                peeled.ends_with("Bad_Name/SKILL.md") || peeled.ends_with("Bad_Name\\SKILL.md"),
                "validate miss must peel SkillMiss.path: {resp}"
            );
        });
    }

    #[test]
    fn tools_list_validate_describes_strict_and_peel() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(77)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        let tool = tools
            .iter()
            .find(|t| t["name"] == "skills_validate")
            .expect("skills_validate");
        let desc = tool["description"].as_str().unwrap_or("");
        assert!(
            desc.contains("package directory") && desc.contains("SKILL.md"),
            "skills_validate must name package dir like CLI validate --help: {desc}"
        );
        assert!(
            desc.contains("ValidationReport") && desc.contains("no error_kind"),
            "skills_validate must name success JSON like CLI validate --json: {desc}"
        );
        let props = &tool["inputSchema"]["properties"];
        assert_eq!(props["path"]["type"], "string", "{props}");
        assert_eq!(props["strict"]["type"], "boolean", "{props}");
        let required = tool["inputSchema"]["required"]
            .as_array()
            .expect("required");
        assert!(
            required.iter().any(|v| v == "path"),
            "skills_validate path is required: {tool}"
        );
        assert!(
            props.get("vendor").is_none() && props.get("ascii_names").is_none(),
            "validate is one path, not a discover walk: {props}"
        );
    }

    fn assert_schema_names_path_token_refuse(desc: &str, label: &str) {
        assert!(
            desc.contains("line separator"),
            "{label} must name the line-separator refuse: {desc}"
        );
        assert!(
            desc.contains("collapses") && desc.contains("/.."),
            "{label} must name the whitespace-collapse refuse (` /..`): {desc}"
        );
        assert!(
            desc.contains("missing") && desc.contains("unreadable"),
            "{label} must say a missing path is reported as unreadable: {desc}"
        );
    }

    #[test]
    fn tools_list_names_frontmatter_name_not_path() {
        // CLI load/why NAME is the frontmatter name. tools/list must
        // say that before a host passes a package path as name.
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(388)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        for (tool_name, label) in [
            ("skills_load", "skills_load name"),
            ("skills_why", "skills_why name"),
        ] {
            let tool = tools
                .iter()
                .find(|t| t["name"] == tool_name)
                .unwrap_or_else(|| panic!("{tool_name}"));
            let desc = tool["inputSchema"]["properties"]["name"]["description"]
                .as_str()
                .unwrap_or("");
            let lower = desc.to_ascii_lowercase();
            assert!(
                lower.contains("frontmatter") && lower.contains("not a package path"),
                "{label} must name frontmatter, not a package path: {desc}"
            );
        }
    }

    #[test]
    fn tools_list_names_path_token_refuse() {
        // CLI --help sibling. Schema must say what to change before a
        // first-time host hits unreadable on paths / user_dir / path.
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(275)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        for tool in tools {
            let name = tool["name"].as_str().unwrap_or("");
            let props = &tool["inputSchema"]["properties"];
            if is_discover_tool(Some(name)) {
                assert_schema_names_path_token_refuse(
                    props["paths"]["description"].as_str().unwrap_or(""),
                    &format!("{name} paths"),
                );
                assert_schema_names_path_token_refuse(
                    props["user_dir"]["description"].as_str().unwrap_or(""),
                    &format!("{name} user_dir"),
                );
                for field in ["paths", "user_dir"] {
                    let desc = props[field]["description"].as_str().unwrap_or("");
                    assert!(
                        desc.contains("dangling symlink")
                            && desc.contains("~//")
                            && desc.contains("~\\"),
                        "{name} {field} must name dangling symlink, ~//, and ~\\: {desc}"
                    );
                }
            }
            if name == "skills_validate" {
                assert_schema_names_path_token_refuse(
                    props["path"]["description"].as_str().unwrap_or(""),
                    "skills_validate path",
                );
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn skills_validate_package_dir_skill_md_symlink_escape_is_error() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let outside = tempfile::tempdir().expect("out");
            fs::write(
                outside.path().join("secret.md"),
                "---\nname: wanted\ndescription: leaked\n---\nSECRET_BODY\n",
            )
            .expect("write");
            let pkg = tmp.path().join("wanted");
            fs::create_dir_all(&pkg).expect("mkdir");
            std::os::unix::fs::symlink(outside.path().join("secret.md"), pkg.join("SKILL.md"))
                .expect("symlink");
            let resp = call(
                78,
                "skills_validate",
                json!({"path": pkg.to_string_lossy()}),
            );
            assert_eq!(
                resp["result"]["isError"],
                true,
                "MCP must refuse a package-dir SKILL.md symlink escape like lib validate: {}",
                call_text(&resp)
            );
            assert_eq!(
                resp["result"]["error_kind"], "unreadable",
                "escape must peel unreadable: {resp}"
            );
            let text = call_text(&resp);
            assert!(
                !text.contains("SECRET_BODY") && !text.contains("wanted"),
                "must not peek escaped SKILL.md: {text}"
            );
            assert!(
                text.contains("escapes"),
                "MCP must name the escape like CLI validate --json: {text}"
            );
        });
    }

    #[cfg(unix)]
    #[test]
    fn skills_validate_package_dir_newline_component_is_error() {
        empty_home(|| {
            let parent = tempfile::tempdir().expect("parent");
            let pkg = parent.path().join("evil\nroot").join("demo");
            fs::create_dir_all(&pkg).expect("mkdir");
            fs::write(
                pkg.join("SKILL.md"),
                "---\nname: demo\ndescription: d\n---\nSECRET_BODY\n",
            )
            .expect("write");
            let resp = call(
                82,
                "skills_validate",
                json!({"path": pkg.to_string_lossy()}),
            );
            assert_eq!(
                resp["result"]["isError"],
                true,
                "MCP must refuse a newline package dir like extra-path: {}",
                call_text(&resp)
            );
            assert_eq!(
                resp["result"]["error_kind"], "unreadable",
                "newline package must peel unreadable: {resp}"
            );
            let text = call_text(&resp);
            assert!(
                !text.contains("SECRET_BODY"),
                "must not peek newline-path SKILL.md: {text}"
            );
            assert!(
                text.contains("line separator") || text.contains("path"),
                "MCP must name the refuse: {text}"
            );
            if let Some(p) = resp["result"]["path"].as_str() {
                assert!(
                    !p.contains('\n') && !p.contains('\u{2028}'),
                    "peeled path must not echo a raw line separator: {p:?}"
                );
            }
        });
    }

    #[test]
    fn skills_validate_line_separator_dotdot_is_error() {
        empty_home(|| {
            for raw in ["/..\n", "/..\r", "/..\u{2028}", "/..\u{2029}"] {
                let resp = call(79, "skills_validate", json!({"path": raw}));
                assert_eq!(
                    resp["result"]["isError"],
                    true,
                    "MCP must refuse line-separator /.. token {raw:?}: {}",
                    call_text(&resp)
                );
                assert_eq!(
                    resp["result"]["error_kind"], "unreadable",
                    "collapsed root token must peel unreadable: {resp}"
                );
                let text = call_text(&resp);
                assert!(
                    !text.contains("SECRET_BODY"),
                    "must not peek a collapsed root: {text}"
                );
                if let Some(p) = resp["result"]["path"].as_str() {
                    for banned in ["/", "/..", "/SKILL.md", "/../SKILL.md"] {
                        assert_ne!(p, banned, "must not peel path={banned} for {raw:?}: {resp}");
                    }
                    assert!(
                        !p.contains('\n')
                            && !p.contains('\r')
                            && !p.contains('\u{2028}')
                            && !p.contains('\u{2029}'),
                        "peeled path must not echo a raw line separator: {p:?}"
                    );
                }
                assert!(
                    text.contains("validate") && text.contains("skills_validate"),
                    "MCP must name validate / skills_validate: {text}"
                );
                assert!(
                    text.contains("line separator") || text.contains("collapses"),
                    "MCP must name the refuse like extra-path: {text}"
                );
            }
        });
    }

    #[test]
    fn skills_validate_whitespace_collapse_dotdot_is_error() {
        empty_home(|| {
            for raw in [" /..", "\t/..", "\u{85}/..", "\u{00a0}/..", "/\t.."] {
                let resp = call(81, "skills_validate", json!({"path": raw}));
                assert_eq!(
                    resp["result"]["isError"],
                    true,
                    "MCP must refuse whitespace-collapse /.. token {raw:?}: {}",
                    call_text(&resp)
                );
                if let Some(kind) = resp["result"]["error_kind"].as_str() {
                    assert_eq!(
                        kind, "unreadable",
                        "collapsed token must peel unreadable: {resp}"
                    );
                }
                let text = call_text(&resp);
                assert!(
                    text.contains("validate") && text.contains("skills_validate"),
                    "MCP must name validate / skills_validate: {text}"
                );
                assert!(
                    text.contains("collapses") || text.contains("line separator"),
                    "MCP must name the refuse like extra-path: {text}"
                );
                if let Some(p) = resp["result"]["path"].as_str() {
                    for banned in ["/", "/..", "/SKILL.md", "/../SKILL.md"] {
                        assert_ne!(p, banned, "must not peel path={banned} for {raw:?}: {resp}");
                    }
                }
            }
        });
    }

    #[test]
    fn notification_has_no_response() {
        let resp = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: None,
            method: Some("notifications/initialized".into()),
            params: json!({}),
        });
        assert!(resp.is_none());
    }

    #[test]
    fn missing_id_json_is_a_notification() {
        let req: RpcRequest =
            serde_json::from_str(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
                .expect("parse");
        assert!(handle(req).is_none());
    }

    #[test]
    fn null_id_json_is_answered() {
        let req: RpcRequest =
            serde_json::from_str(r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#).expect("parse");
        let resp = handle(req).expect("null id is a request");
        assert!(resp["id"].is_null(), "{resp}");
        assert!(resp.get("result").is_some(), "{resp}");
        assert!(resp.get("error").is_none(), "{resp}");
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_arg_is_a_usage_error() {
        use std::os::unix::ffi::OsStringExt;
        let err = parse_cli_os_args([std::ffi::OsString::from_vec(vec![0xff])]).unwrap_err();
        assert!(
            err.contains("not valid Unicode"),
            "non-Unicode argv must be a usage error, not a panic: {err}"
        );
    }

    #[test]
    fn write_all_broken_pipe_is_ok() {
        struct Closed;
        impl io::Write for Closed {
            fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        write_all_ignore_broken_pipe(&mut Closed, "help\n")
            .expect("broken pipe on help text is success");
    }

    #[test]
    fn list_json_shape() {
        let out = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![corpus_pkg()],
                    ..DiscoveryArgs::default()
                },
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        let v: serde_json::Value = serde_json::from_str(&out).expect("json");
        assert!(v.get("skills").is_some(), "{out}");
        assert!(v.get("skips").is_some(), "{out}");
        assert!(out.contains("minimal-valid"), "{out}");
        assert_eq!(
            v["skills"][0]["user_invocable"], true,
            "omitted user_invocable defaults true: {out}"
        );
        assert_eq!(
            v["skills"][0]["disable_model_invocation"], false,
            "omitted disable_model_invocation defaults false: {out}"
        );
        assert_eq!(
            v["skills"][0]["source"], "extra",
            "list JSON source must match list XML extra, not serde extraPath: {out}"
        );
    }

    #[test]
    fn list_catalog_prints_markdown_names() {
        let out = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![corpus_pkg()],
                    ..DiscoveryArgs::default()
                },
                format: Some("catalog".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        assert!(out.contains("## Skills"), "{out}");
        assert!(out.contains("minimal-valid"), "{out}");
        assert!(
            out.contains("Use the host activate command"),
            "catalog must stay host-neutral: {out}"
        );
    }

    fn two_trigger_skill_root() -> tempfile::TempDir {
        let extra = tempfile::tempdir().expect("extra");
        let other = extra.path().join("aaa-other");
        std::fs::create_dir_all(&other).expect("mkdir other");
        std::fs::write(
            other.join("SKILL.md"),
            "---\nname: aaa-other\ndescription: other helper\ntriggers: other\n---\nbody\n",
        )
        .expect("write other");
        let debug = extra.path().join("zzz-debug");
        std::fs::create_dir_all(&debug).expect("mkdir debug");
        std::fs::write(
            debug.join("SKILL.md"),
            "---\nname: zzz-debug\ndescription: debug helper\ntriggers: debug\n---\nbody\n",
        )
        .expect("write debug");
        extra
    }

    fn catalog_name_order(out: &str) -> Vec<&str> {
        out.lines()
            .filter_map(|line| {
                line.strip_prefix("- **")
                    .and_then(|rest| rest.split("**:").next())
            })
            .collect()
    }

    #[test]
    fn list_catalog_context_ranks_matching_trigger_first() {
        let extra = two_trigger_skill_root();
        let path = extra.path().to_string_lossy().into_owned();
        let bare = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![path.clone()],
                    ..DiscoveryArgs::default()
                },
                format: Some("catalog".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect("catalog")
        });
        assert_eq!(
            catalog_name_order(&bare),
            ["aaa-other", "zzz-debug"],
            "empty context stays name order: {bare}"
        );
        let ranked = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![path],
                    ..DiscoveryArgs::default()
                },
                format: Some("catalog".to_owned()),
                context: Some("debug".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect("ranked catalog")
        });
        assert_eq!(
            catalog_name_order(&ranked),
            ["zzz-debug", "aaa-other"],
            "skills_list format=catalog context must rank like format_catalog: {ranked}"
        );
    }

    #[test]
    fn list_catalog_omits_disable_model_invocation() {
        let extra = tempfile::tempdir().expect("extra");
        let hidden = extra.path().join("hidden-slash");
        std::fs::create_dir_all(&hidden).expect("mkdir hidden");
        std::fs::write(
            hidden.join("SKILL.md"),
            "---\nname: hidden-slash\ndescription: model only\nuser_invocable: false\n---\nbody\n",
        )
        .expect("write hidden");
        let slash = extra.path().join("slash-only");
        std::fs::create_dir_all(&slash).expect("mkdir slash");
        std::fs::write(
            slash.join("SKILL.md"),
            "---\nname: slash-only\ndescription: user only\ndisable-model-invocation: true\n---\nbody\n",
        )
        .expect("write slash");
        let path = extra.path().to_string_lossy().into_owned();
        let cat = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![path],
                    ..DiscoveryArgs::default()
                },
                format: Some("catalog".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect("catalog")
        });
        assert_eq!(
            catalog_name_order(&cat),
            ["hidden-slash"],
            "skills_list format=catalog must omit disable_model_invocation: {cat}"
        );
    }

    #[test]
    fn list_json_context_does_not_reorder() {
        let extra = two_trigger_skill_root();
        let path = extra.path().to_string_lossy().into_owned();
        let names = |context: Option<String>| {
            let out = empty_home(|| {
                list_json(DiscoverArgs {
                    discovery: DiscoveryArgs {
                        paths: vec![path.clone()],
                        ..DiscoveryArgs::default()
                    },
                    context,
                    ..DiscoverArgs::default()
                })
                .expect("json")
            });
            let v: serde_json::Value = serde_json::from_str(&out).expect("json");
            v["skills"]
                .as_array()
                .expect("skills")
                .iter()
                .map(|s| s["name"].as_str().unwrap_or("").to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(None),
            names(Some("debug".to_owned())),
            "skills_list json must stay discover order; only format=catalog ranks"
        );
    }

    #[test]
    fn list_watch_prints_extra_collection_dirs() {
        let extra = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/corpus/incumbent/vercel-npx");
        let extra_s = extra.display().to_string();
        let skills = extra.join("skills");
        let out = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![extra_s],
                    ..DiscoveryArgs::default()
                },
                format: Some("watch".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        assert!(
            out.lines()
                .any(|l| std::path::Path::new(l) == extra.as_path()),
            "must watch the extra-path collection root: {out}"
        );
        assert!(
            out.lines()
                .any(|l| std::path::Path::new(l) == skills.as_path()),
            "must watch extra/skills when discover walks it: {out}"
        );
        assert!(
            !out.contains("deploy-hint") && !out.contains("## Skills"),
            "watch format must not load SKILL.md: {out}"
        );
    }

    #[test]
    fn list_watch_dirs_format_matches_watch() {
        let extra = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/corpus/incumbent/vercel-npx");
        let extra_s = extra.display().to_string();
        let skills = extra.join("skills");
        let out = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![extra_s],
                    ..DiscoveryArgs::default()
                },
                format: Some("watch-dirs".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        assert!(
            out.lines()
                .any(|l| std::path::Path::new(l) == extra.as_path()),
            "watch-dirs must watch the extra-path collection root: {out}"
        );
        assert!(
            out.lines()
                .any(|l| std::path::Path::new(l) == skills.as_path()),
            "watch-dirs must watch extra/skills when discover walks it: {out}"
        );
        assert!(
            !out.contains("deploy-hint") && !out.contains("## Skills"),
            "watch-dirs format must not load SKILL.md: {out}"
        );
    }

    #[test]
    fn list_watch_prints_extra_path_skill_md_file() {
        let tmp = tempfile::tempdir().expect("tmp");
        let pkg = tmp.path().join("wanted");
        std::fs::create_dir_all(&pkg).expect("mkdir");
        let skill = pkg.join("SKILL.md");
        std::fs::write(&skill, "---\nname: wanted\ndescription: d\n---\nbody\n").expect("write");
        let skill_s = skill.display().to_string();
        let out = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![skill_s],
                    ..DiscoveryArgs::default()
                },
                format: Some("watch".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        assert!(
            out.lines()
                .any(|l| std::path::Path::new(l) == skill.as_path()),
            "must watch an extra-path SKILL.md file: {out}"
        );
        assert!(
            !out.contains("## Skills"),
            "watch format must not load SKILL.md: {out}"
        );
    }

    #[test]
    fn list_watch_vendor_claude_lists_user_home() {
        let home = corpus_claude_user();
        let want = home.join(".claude").join("skills");
        let out = craftbag::with_home_override(Some(home), || {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    vendor: vec!["claude".to_owned()],
                    ..DiscoveryArgs::default()
                },
                format: Some("watch".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        assert!(
            out.lines()
                .any(|l| std::path::Path::new(l) == want.as_path()),
            "must watch HOME/.claude/skills when vendor claude is on: {out}"
        );
    }

    #[test]
    fn list_json_vendor_claude_loads_user_home_layout() {
        let home = corpus_claude_user();
        let off = craftbag::with_home_override(Some(home.clone()), || {
            list_json(DiscoverArgs::default()).expect("list")
        });
        assert!(
            !off.contains("home-note"),
            "claude vendor is opt-in at HOME too: {off}"
        );
        let on = craftbag::with_home_override(Some(home), || {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    vendor: vec!["claude".to_owned()],
                    ..DiscoveryArgs::default()
                },
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        assert!(
            on.contains("home-note"),
            "MCP list must find HOME/.claude/skills when vendor claude is on: {on}"
        );
    }

    #[test]
    fn list_watch_vendor_cursor_lists_user_home() {
        let home = corpus_cursor_user();
        let want = home.join(".cursor").join("skills");
        let out = craftbag::with_home_override(Some(home), || {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    vendor: vec!["cursor".to_owned()],
                    ..DiscoveryArgs::default()
                },
                format: Some("watch".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        assert!(
            out.lines()
                .any(|l| std::path::Path::new(l) == want.as_path()),
            "must watch HOME/.cursor/skills when vendor cursor is on: {out}"
        );
    }

    #[test]
    fn list_json_vendor_cursor_loads_user_home_layout() {
        let home = corpus_cursor_user();
        let off = craftbag::with_home_override(Some(home.clone()), || {
            list_json(DiscoverArgs::default()).expect("list")
        });
        assert!(
            !off.contains("home-rule"),
            "cursor vendor is opt-in at HOME too: {off}"
        );
        let on = craftbag::with_home_override(Some(home), || {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    vendor: vec!["cursor".to_owned()],
                    ..DiscoveryArgs::default()
                },
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        assert!(
            on.contains("home-rule"),
            "MCP list must find HOME/.cursor/skills when vendor cursor is on: {on}"
        );
    }

    #[test]
    fn list_watch_vendor_grok_lists_user_home() {
        let home = corpus_grok_user();
        let want = home.join(".grok").join("skills");
        let out = craftbag::with_home_override(Some(home), || {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    vendor: vec!["grok".to_owned()],
                    ..DiscoveryArgs::default()
                },
                format: Some("watch".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        assert!(
            out.lines()
                .any(|l| std::path::Path::new(l) == want.as_path()),
            "must watch HOME/.grok/skills when vendor grok is on: {out}"
        );
    }

    #[test]
    fn list_json_vendor_grok_loads_user_home_layout() {
        let home = corpus_grok_user();
        let off = craftbag::with_home_override(Some(home.clone()), || {
            list_json(DiscoverArgs::default()).expect("list")
        });
        assert!(
            !off.contains("home-grok"),
            "grok vendor is opt-in at HOME too: {off}"
        );
        let on = craftbag::with_home_override(Some(home), || {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    vendor: vec!["grok".to_owned()],
                    ..DiscoveryArgs::default()
                },
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        assert!(
            on.contains("home-grok"),
            "MCP list must find HOME/.grok/skills when vendor grok is on: {on}"
        );
    }

    #[test]
    fn list_json_includes_invocation_flags() {
        let extra = tempfile::tempdir().expect("extra");
        let hidden = extra.path().join("hidden-slash");
        std::fs::create_dir_all(&hidden).expect("mkdir");
        std::fs::write(
            hidden.join("SKILL.md"),
            "---\nname: hidden-slash\ndescription: model only\nuser_invocable: false\n---\nbody\n",
        )
        .expect("write");
        let slash = extra.path().join("slash-only");
        std::fs::create_dir_all(&slash).expect("mkdir");
        std::fs::write(
            slash.join("SKILL.md"),
            "---\nname: slash-only\ndescription: user only\ndisable-model-invocation: true\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        let out = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![path],
                    ..DiscoveryArgs::default()
                },
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        let v: serde_json::Value = serde_json::from_str(&out).expect("json");
        let skills = v["skills"].as_array().expect("skills");
        let hidden_row = skills
            .iter()
            .find(|s| s["name"] == "hidden-slash")
            .expect("hidden-slash");
        assert_eq!(
            hidden_row["user_invocable"], false,
            "MCP list must carry user_invocable for slash palettes: {out}"
        );
        assert_eq!(hidden_row["disable_model_invocation"], false, "{out}");
        let slash_row = skills
            .iter()
            .find(|s| s["name"] == "slash-only")
            .expect("slash-only");
        assert_eq!(slash_row["user_invocable"], true, "{out}");
        assert_eq!(slash_row["disable_model_invocation"], true, "{out}");
    }

    #[test]
    fn why_json_includes_invocation_flags() {
        let extra = tempfile::tempdir().expect("extra");
        let hidden = extra.path().join("hidden-slash");
        std::fs::create_dir_all(&hidden).expect("mkdir");
        std::fs::write(
            hidden.join("SKILL.md"),
            "---\nname: hidden-slash\ndescription: model only\nuser_invocable: false\n---\nbody\n",
        )
        .expect("write");
        let slash = extra.path().join("slash-only");
        std::fs::create_dir_all(&slash).expect("mkdir");
        std::fs::write(
            slash.join("SKILL.md"),
            "---\nname: slash-only\ndescription: user only\ndisable-model-invocation: true\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        let why_text = empty_home(|| {
            let why = call(40, "skills_why", json!({"paths": [path]}));
            assert_eq!(why["result"]["isError"], false, "{}", call_text(&why));
            call_text(&why).to_owned()
        });
        let v: serde_json::Value = serde_json::from_str(&why_text).expect("why json");
        let loaded = v["loaded"].as_array().expect("loaded");
        let hidden_row = loaded
            .iter()
            .find(|s| s["name"] == "hidden-slash")
            .expect("hidden-slash");
        assert_eq!(
            hidden_row["user_invocable"], false,
            "MCP why must carry user_invocable like list JSON/XML: {why_text}"
        );
        assert_eq!(hidden_row["disable_model_invocation"], false, "{why_text}");
        assert!(
            hidden_row.get("userInvocable").is_none(),
            "why JSON flags must match list snake_case, not Skill camelCase: {why_text}"
        );
        let slash_row = loaded
            .iter()
            .find(|s| s["name"] == "slash-only")
            .expect("slash-only");
        assert_eq!(slash_row["user_invocable"], true, "{why_text}");
        assert_eq!(slash_row["disable_model_invocation"], true, "{why_text}");
        assert_eq!(
            hidden_row["description"], "model only",
            "why JSON must carry description like list JSON/XML: {why_text}"
        );
        assert_eq!(slash_row["description"], "user only", "{why_text}");
    }

    #[test]
    fn list_json_includes_when_to_use() {
        let extra = tempfile::tempdir().expect("extra");
        let hinted = extra.path().join("ranked");
        std::fs::create_dir_all(&hinted).expect("mkdir");
        std::fs::write(
            hinted.join("SKILL.md"),
            "---\nname: ranked\ndescription: hinted\nwhen-to-use: after rebase\n---\nbody\n",
        )
        .expect("write");
        let bare = extra.path().join("no-when");
        std::fs::create_dir_all(&bare).expect("mkdir");
        std::fs::write(
            bare.join("SKILL.md"),
            "---\nname: no-when\ndescription: bare\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        let out = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![path],
                    ..DiscoveryArgs::default()
                },
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        let v: serde_json::Value = serde_json::from_str(&out).expect("json");
        let skills = v["skills"].as_array().expect("skills");
        let hinted_row = skills
            .iter()
            .find(|s| s["name"] == "ranked")
            .expect("ranked");
        assert_eq!(
            hinted_row["when_to_use"], "after rebase",
            "MCP list must carry when_to_use for catalogs: {out}"
        );
        assert!(
            hinted_row.get("whenToUse").is_none(),
            "list JSON when_to_use must stay snake_case: {out}"
        );
        let bare_row = skills
            .iter()
            .find(|s| s["name"] == "no-when")
            .expect("no-when");
        assert!(
            bare_row["when_to_use"].is_null(),
            "omitted when_to_use is null on MCP list JSON: {out}"
        );
    }

    #[test]
    fn list_json_includes_argument_hint() {
        let extra = tempfile::tempdir().expect("extra");
        let hinted = extra.path().join("slash-hint");
        std::fs::create_dir_all(&hinted).expect("mkdir");
        std::fs::write(
            hinted.join("SKILL.md"),
            "---\nname: slash-hint\ndescription: hinted\nargument-hint: [name]\n---\nbody\n",
        )
        .expect("write");
        let bare = extra.path().join("no-hint");
        std::fs::create_dir_all(&bare).expect("mkdir");
        std::fs::write(
            bare.join("SKILL.md"),
            "---\nname: no-hint\ndescription: bare\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        let out = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![path],
                    ..DiscoveryArgs::default()
                },
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        let v: serde_json::Value = serde_json::from_str(&out).expect("json");
        let skills = v["skills"].as_array().expect("skills");
        let hinted_row = skills
            .iter()
            .find(|s| s["name"] == "slash-hint")
            .expect("slash-hint");
        assert_eq!(
            hinted_row["argument_hint"], "[name]",
            "MCP list must carry argument_hint for slash palettes: {out}"
        );
        assert!(
            hinted_row.get("argumentHint").is_none(),
            "list JSON argument_hint must stay snake_case: {out}"
        );
        let bare_row = skills
            .iter()
            .find(|s| s["name"] == "no-hint")
            .expect("no-hint");
        assert!(
            bare_row["argument_hint"].is_null(),
            "omitted argument_hint is null on MCP list JSON: {out}"
        );
    }

    #[test]
    fn list_json_includes_allowed_tools() {
        let extra = tempfile::tempdir().expect("extra");
        let hinted = extra.path().join("tools-ok");
        std::fs::create_dir_all(&hinted).expect("mkdir");
        std::fs::write(
            hinted.join("SKILL.md"),
            "---\nname: tools-ok\ndescription: hinted\nallowed-tools: Read Bash(git:*)\n---\nbody\n",
        )
        .expect("write");
        let bare = extra.path().join("no-tools");
        std::fs::create_dir_all(&bare).expect("mkdir");
        std::fs::write(
            bare.join("SKILL.md"),
            "---\nname: no-tools\ndescription: bare\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        let out = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![path],
                    ..DiscoveryArgs::default()
                },
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        let v: serde_json::Value = serde_json::from_str(&out).expect("json");
        let skills = v["skills"].as_array().expect("skills");
        let hinted_row = skills
            .iter()
            .find(|s| s["name"] == "tools-ok")
            .expect("tools-ok");
        assert_eq!(
            hinted_row["allowed_tools"], "Read Bash(git:*)",
            "MCP list must carry allowed_tools: {out}"
        );
        assert!(
            hinted_row.get("allowedTools").is_none(),
            "list JSON allowed_tools must stay snake_case: {out}"
        );
        let bare_row = skills
            .iter()
            .find(|s| s["name"] == "no-tools")
            .expect("no-tools");
        assert!(
            bare_row["allowed_tools"].is_null(),
            "omitted allowed_tools is null on MCP list JSON: {out}"
        );
    }

    #[test]
    fn list_json_includes_metadata() {
        let extra = tempfile::tempdir().expect("extra");
        let hinted = extra.path().join("annotated");
        std::fs::create_dir_all(&hinted).expect("mkdir");
        std::fs::write(
            hinted.join("SKILL.md"),
            "---\nname: annotated\ndescription: hinted\nmetadata:\n  author: A & B\n  version: \"1.0\"\n---\nbody\n",
        )
        .expect("write");
        let bare = extra.path().join("no-metadata");
        std::fs::create_dir_all(&bare).expect("mkdir");
        std::fs::write(
            bare.join("SKILL.md"),
            "---\nname: no-metadata\ndescription: bare\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        let out = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![path],
                    ..DiscoveryArgs::default()
                },
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        let v: serde_json::Value = serde_json::from_str(&out).expect("json");
        let skills = v["skills"].as_array().expect("skills");
        let hinted_row = skills
            .iter()
            .find(|s| s["name"] == "annotated")
            .expect("annotated");
        assert_eq!(
            hinted_row["metadata"],
            serde_json::json!({"author": "A & B", "version": "1.0"}),
            "MCP list must carry metadata: {out}"
        );
        let bare_row = skills
            .iter()
            .find(|s| s["name"] == "no-metadata")
            .expect("no-metadata");
        assert_eq!(
            bare_row["metadata"],
            serde_json::json!({}),
            "empty metadata is {{}} on MCP list JSON, not omitted: {out}"
        );
    }

    #[test]
    fn why_json_includes_when_to_use() {
        let extra = tempfile::tempdir().expect("extra");
        let hinted = extra.path().join("ranked");
        std::fs::create_dir_all(&hinted).expect("mkdir");
        std::fs::write(
            hinted.join("SKILL.md"),
            "---\nname: ranked\ndescription: hinted\nwhen_to_use: after rebase\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        let why_text = empty_home(|| {
            let why = call(42, "skills_why", json!({"paths": [path]}));
            assert_eq!(why["result"]["isError"], false, "{}", call_text(&why));
            call_text(&why).to_owned()
        });
        let v: serde_json::Value = serde_json::from_str(&why_text).expect("why json");
        let loaded = v["loaded"].as_array().expect("loaded");
        let hinted_row = loaded
            .iter()
            .find(|s| s["name"] == "ranked")
            .expect("ranked");
        assert_eq!(
            hinted_row["when_to_use"], "after rebase",
            "MCP why must carry when_to_use like list JSON/XML: {why_text}"
        );
    }

    #[test]
    fn why_json_includes_argument_hint() {
        let extra = tempfile::tempdir().expect("extra");
        let hinted = extra.path().join("slash-hint");
        std::fs::create_dir_all(&hinted).expect("mkdir");
        std::fs::write(
            hinted.join("SKILL.md"),
            "---\nname: slash-hint\ndescription: hinted\nargument_hint: [name]\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        let why_text = empty_home(|| {
            let why = call(41, "skills_why", json!({"paths": [path]}));
            assert_eq!(why["result"]["isError"], false, "{}", call_text(&why));
            call_text(&why).to_owned()
        });
        let v: serde_json::Value = serde_json::from_str(&why_text).expect("why json");
        let loaded = v["loaded"].as_array().expect("loaded");
        let hinted_row = loaded
            .iter()
            .find(|s| s["name"] == "slash-hint")
            .expect("slash-hint");
        assert_eq!(
            hinted_row["argument_hint"], "[name]",
            "MCP why must carry argument_hint like list JSON/XML: {why_text}"
        );
    }

    #[test]
    fn why_json_includes_allowed_tools() {
        let extra = tempfile::tempdir().expect("extra");
        let hinted = extra.path().join("tools-ok");
        std::fs::create_dir_all(&hinted).expect("mkdir");
        std::fs::write(
            hinted.join("SKILL.md"),
            "---\nname: tools-ok\ndescription: hinted\nallowed_tools: Read Bash(git:*)\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        let why_text = empty_home(|| {
            let why = call(43, "skills_why", json!({"paths": [path]}));
            assert_eq!(why["result"]["isError"], false, "{}", call_text(&why));
            call_text(&why).to_owned()
        });
        let v: serde_json::Value = serde_json::from_str(&why_text).expect("why json");
        let loaded = v["loaded"].as_array().expect("loaded");
        let hinted_row = loaded
            .iter()
            .find(|s| s["name"] == "tools-ok")
            .expect("tools-ok");
        assert_eq!(
            hinted_row["allowed_tools"], "Read Bash(git:*)",
            "MCP why must carry allowed_tools like list JSON/XML: {why_text}"
        );
    }

    #[test]
    fn why_json_includes_metadata() {
        let extra = tempfile::tempdir().expect("extra");
        let hinted = extra.path().join("annotated");
        std::fs::create_dir_all(&hinted).expect("mkdir");
        std::fs::write(
            hinted.join("SKILL.md"),
            "---\nname: annotated\ndescription: hinted\nmetadata:\n  author: A & B\n  version: \"1.0\"\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        let why_text = empty_home(|| {
            let why = call(44, "skills_why", json!({"paths": [path]}));
            assert_eq!(why["result"]["isError"], false, "{}", call_text(&why));
            call_text(&why).to_owned()
        });
        let v: serde_json::Value = serde_json::from_str(&why_text).expect("why json");
        let loaded = v["loaded"].as_array().expect("loaded");
        let hinted_row = loaded
            .iter()
            .find(|s| s["name"] == "annotated")
            .expect("annotated");
        assert_eq!(
            hinted_row["metadata"],
            serde_json::json!({"author": "A & B", "version": "1.0"}),
            "MCP why must carry metadata like list JSON/XML: {why_text}"
        );
    }

    #[test]
    fn skills_load_outline_and_section() {
        let extra = tempfile::tempdir().expect("extra");
        let pkg = extra.path().join("split-ok");
        std::fs::create_dir_all(&pkg).expect("mkdir");
        std::fs::write(
            pkg.join("SKILL.md"),
            "---\nname: split-ok\ndescription: sectioned\n---\nLead-in.\n\n# Setup\nInstall.\n\n## Details\nNested.\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        empty_home(|| {
            let outline = call(
                80,
                "skills_load",
                json!({"name": "split-ok", "paths": [path.clone()], "outline": true}),
            );
            assert_eq!(
                outline["result"]["isError"],
                false,
                "{}",
                call_text(&outline)
            );
            let text = call_text(&outline);
            assert!(text.contains("preamble"), "{text}");
            assert!(text.contains("setup"), "{text}");
            assert!(text.contains("details"), "{text}");
            assert!(
                !text.contains("Install."),
                "outline must not dump bodies: {text}"
            );
            let setup = call(
                81,
                "skills_load",
                json!({"name": "split-ok", "paths": [path.clone()], "section": "setup"}),
            );
            assert_eq!(setup["result"]["isError"], false, "{}", call_text(&setup));
            let setup_text = call_text(&setup);
            assert!(setup_text.contains("Install."), "{setup_text}");
            assert!(
                !setup_text.contains("Nested."),
                "parent must exclude child: {setup_text}"
            );
            let miss = call(
                82,
                "skills_load",
                json!({"name": "split-ok", "paths": [path.clone()], "section": "missing"}),
            );
            assert_eq!(miss["result"]["isError"], true, "{}", call_text(&miss));
            let miss_text = call_text(&miss);
            assert!(
                miss_text.contains("unknown section: missing"),
                "{miss_text}"
            );
            assert_eq!(
                miss["result"]["error_kind"], "unknown_section",
                "section miss must peel error_kind: {miss}"
            );
            let both = call(
                83,
                "skills_load",
                json!({
                    "name": "split-ok",
                    "paths": [path.clone()],
                    "outline": true,
                    "section": "setup"
                }),
            );
            assert_eq!(both["result"]["isError"], true, "{}", call_text(&both));
            assert!(
                call_text(&both).contains("outline and section cannot both be set"),
                "{}",
                call_text(&both)
            );
            assert_eq!(
                both["result"]["error_kind"], "invalid_arguments",
                "outline+section must peel before discover: {both}"
            );
            let both_unknown = call(
                183,
                "skills_load",
                json!({
                    "name": "no-such-skill",
                    "paths": [path.clone()],
                    "outline": true,
                    "section": "setup"
                }),
            );
            assert_eq!(
                both_unknown["result"]["error_kind"], "invalid_arguments",
                "outline+section on a missing name is still the argument conflict: {both_unknown}"
            );
            assert_ne!(
                both_unknown["result"]["error_kind"], "unknown_skill",
                "{both_unknown}"
            );
        });
    }

    #[test]
    fn skills_load_present_null_outline_and_section_are_type_errors() {
        empty_home(|| {
            let outline = call(
                84,
                "skills_load",
                json!({"name": "minimal-valid", "outline": null}),
            );
            assert_eq!(
                outline["result"]["isError"],
                true,
                "present null outline is a type error: {}",
                call_text(&outline)
            );
            let text = call_text(&outline);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "{text}"
            );
            let section = call(
                85,
                "skills_load",
                json!({"name": "minimal-valid", "section": null}),
            );
            assert_eq!(
                section["result"]["isError"],
                true,
                "present null section is a type error: {}",
                call_text(&section)
            );
            let stext = call_text(&section);
            assert!(
                stext.contains("invalid type") || stext.contains("expected"),
                "{stext}"
            );
        });
    }

    #[test]
    fn skills_load_includes_when_to_use() {
        let extra = tempfile::tempdir().expect("extra");
        let hinted = extra.path().join("ranked");
        std::fs::create_dir_all(&hinted).expect("mkdir");
        std::fs::write(
            hinted.join("SKILL.md"),
            "---\nname: ranked\ndescription: hinted\nwhen-to-use: after rebase\n---\nbody\n",
        )
        .expect("write");
        let bare = extra.path().join("no-when");
        std::fs::create_dir_all(&bare).expect("mkdir");
        std::fs::write(
            bare.join("SKILL.md"),
            "---\nname: no-when\ndescription: bare\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        empty_home(|| {
            let hinted_load = call(
                52,
                "skills_load",
                json!({"name": "ranked", "paths": [path.clone()]}),
            );
            assert_eq!(
                hinted_load["result"]["isError"],
                false,
                "{}",
                call_text(&hinted_load)
            );
            let hinted_text = call_text(&hinted_load);
            assert!(
                hinted_text.contains("When to use: after rebase"),
                "MCP load must carry when_to_use like list JSON/XML: {hinted_text}"
            );
            let bare_load = call(
                53,
                "skills_load",
                json!({"name": "no-when", "paths": [path]}),
            );
            assert_eq!(
                bare_load["result"]["isError"],
                false,
                "{}",
                call_text(&bare_load)
            );
            let bare_text = call_text(&bare_load);
            assert!(
                !bare_text.contains("When to use:"),
                "omitted when_to_use must not add a load line: {bare_text}"
            );
        });
    }

    #[test]
    fn skills_load_includes_triggers() {
        let extra = tempfile::tempdir().expect("extra");
        let hinted = extra.path().join("triggered");
        std::fs::create_dir_all(&hinted).expect("mkdir");
        std::fs::write(
            hinted.join("SKILL.md"),
            "---\nname: triggered\ndescription: hinted\ntriggers: git, A & B\n---\nbody\n",
        )
        .expect("write");
        let bare = extra.path().join("no-triggers");
        std::fs::create_dir_all(&bare).expect("mkdir");
        std::fs::write(
            bare.join("SKILL.md"),
            "---\nname: no-triggers\ndescription: bare\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        empty_home(|| {
            let hinted_load = call(
                56,
                "skills_load",
                json!({"name": "triggered", "paths": [path.clone()]}),
            );
            assert_eq!(
                hinted_load["result"]["isError"],
                false,
                "{}",
                call_text(&hinted_load)
            );
            let hinted_text = call_text(&hinted_load);
            assert!(
                hinted_text.contains("Triggers: git, A & B"),
                "MCP load must carry triggers like list JSON/XML: {hinted_text}"
            );
            let bare_load = call(
                57,
                "skills_load",
                json!({"name": "no-triggers", "paths": [path]}),
            );
            assert_eq!(
                bare_load["result"]["isError"],
                false,
                "{}",
                call_text(&bare_load)
            );
            let bare_text = call_text(&bare_load);
            assert!(
                !bare_text.contains("Triggers:"),
                "empty triggers must not add a load line: {bare_text}"
            );
        });
    }

    #[test]
    fn skills_load_includes_metadata() {
        let extra = tempfile::tempdir().expect("extra");
        let hinted = extra.path().join("annotated");
        std::fs::create_dir_all(&hinted).expect("mkdir");
        std::fs::write(
            hinted.join("SKILL.md"),
            "---\nname: annotated\ndescription: hinted\nmetadata:\n  author: craftbag\n  version: \"1.0\"\n---\nbody\n",
        )
        .expect("write");
        let bare = extra.path().join("no-metadata");
        std::fs::create_dir_all(&bare).expect("mkdir");
        std::fs::write(
            bare.join("SKILL.md"),
            "---\nname: no-metadata\ndescription: bare\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        empty_home(|| {
            let hinted_load = call(
                58,
                "skills_load",
                json!({"name": "annotated", "paths": [path.clone()]}),
            );
            assert_eq!(
                hinted_load["result"]["isError"],
                false,
                "{}",
                call_text(&hinted_load)
            );
            let hinted_text = call_text(&hinted_load);
            assert!(
                hinted_text.contains("Metadata: author=craftbag, version=1.0"),
                "MCP load must carry metadata like list JSON/XML: {hinted_text}"
            );
            let bare_load = call(
                59,
                "skills_load",
                json!({"name": "no-metadata", "paths": [path]}),
            );
            assert_eq!(
                bare_load["result"]["isError"],
                false,
                "{}",
                call_text(&bare_load)
            );
            let bare_text = call_text(&bare_load);
            assert!(
                !bare_text.contains("Metadata:"),
                "empty metadata must not add a load line: {bare_text}"
            );
        });
    }

    #[test]
    fn skills_load_includes_argument_hint() {
        let extra = tempfile::tempdir().expect("extra");
        let hinted = extra.path().join("slash-hint");
        std::fs::create_dir_all(&hinted).expect("mkdir");
        std::fs::write(
            hinted.join("SKILL.md"),
            "---\nname: slash-hint\ndescription: hinted\nargument-hint: [name]\n---\nbody\n",
        )
        .expect("write");
        let bare = extra.path().join("no-hint");
        std::fs::create_dir_all(&bare).expect("mkdir");
        std::fs::write(
            bare.join("SKILL.md"),
            "---\nname: no-hint\ndescription: bare\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        empty_home(|| {
            let hinted_load = call(
                50,
                "skills_load",
                json!({"name": "slash-hint", "args": "alice", "paths": [path.clone()]}),
            );
            assert_eq!(
                hinted_load["result"]["isError"],
                false,
                "{}",
                call_text(&hinted_load)
            );
            let hinted_text = call_text(&hinted_load);
            assert!(
                hinted_text.contains("Argument hint: [name]"),
                "MCP load must carry argument_hint like list JSON/XML: {hinted_text}"
            );
            assert!(
                hinted_text.contains("User arguments: alice"),
                "args still follow the hint: {hinted_text}"
            );
            let bare_load = call(
                51,
                "skills_load",
                json!({"name": "no-hint", "paths": [path]}),
            );
            assert_eq!(
                bare_load["result"]["isError"],
                false,
                "{}",
                call_text(&bare_load)
            );
            let bare_text = call_text(&bare_load);
            assert!(
                !bare_text.contains("Argument hint:"),
                "omitted argument_hint must not add a load line: {bare_text}"
            );
        });
    }

    #[test]
    fn skills_load_includes_allowed_tools() {
        let extra = tempfile::tempdir().expect("extra");
        let hinted = extra.path().join("tools-ok");
        std::fs::create_dir_all(&hinted).expect("mkdir");
        std::fs::write(
            hinted.join("SKILL.md"),
            "---\nname: tools-ok\ndescription: hinted\nallowed-tools: Read Bash(git:*)\n---\nbody\n",
        )
        .expect("write");
        let bare = extra.path().join("no-tools");
        std::fs::create_dir_all(&bare).expect("mkdir");
        std::fs::write(
            bare.join("SKILL.md"),
            "---\nname: no-tools\ndescription: bare\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        empty_home(|| {
            let hinted_load = call(
                54,
                "skills_load",
                json!({"name": "tools-ok", "paths": [path.clone()]}),
            );
            assert_eq!(
                hinted_load["result"]["isError"],
                false,
                "{}",
                call_text(&hinted_load)
            );
            let hinted_text = call_text(&hinted_load);
            assert!(
                hinted_text.contains("Allowed tools: Read Bash(git:*)"),
                "MCP load must carry allowed_tools like list JSON/XML: {hinted_text}"
            );
            let bare_load = call(
                55,
                "skills_load",
                json!({"name": "no-tools", "paths": [path]}),
            );
            assert_eq!(
                bare_load["result"]["isError"],
                false,
                "{}",
                call_text(&bare_load)
            );
            let bare_text = call_text(&bare_load);
            assert!(
                !bare_text.contains("Allowed tools:"),
                "omitted allowed_tools must not add a load line: {bare_text}"
            );
        });
    }

    #[test]
    fn list_empty_format_names_valid_tokens() {
        empty_home(|| {
            let err = list_json(DiscoverArgs {
                format: Some("   ".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect_err("format");
            assert!(err.contains("unknown format: empty"), "{err}");
            assert!(
                err.contains("json")
                    && err.contains("xml")
                    && err.contains("catalog")
                    && err.contains("watch"),
                "must name valid formats: {err}"
            );
        });
    }

    #[test]
    fn list_unknown_format_names_json_and_xml() {
        empty_home(|| {
            let err = list_json(DiscoverArgs {
                format: Some("yaml".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect_err("format");
            assert!(err.contains("unknown format: yaml"), "{err}");
            assert!(
                err.contains("json")
                    && err.contains("xml")
                    && err.contains("catalog")
                    && err.contains("watch"),
                "must name valid formats: {err}"
            );
        });
    }

    #[test]
    fn list_uppercase_format_suggests_lowercase() {
        empty_home(|| {
            let err = list_json(DiscoverArgs {
                format: Some("JSON".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect_err("format");
            assert!(
                err.contains("unknown format: JSON") && err.contains("did you mean json?"),
                "must point at the lowercase token: {err}"
            );
        });
    }

    #[test]
    fn list_padded_format_is_json() {
        empty_home(|| {
            let text = list_json(DiscoverArgs {
                format: Some(" json ".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect("padded json");
            assert!(
                text.contains("\"skills\""),
                "spaces around json must still emit JSON: {text}"
            );
        });
    }

    #[test]
    fn skills_list_unknown_vendor_is_error() {
        empty_home(|| {
            let resp = call(49, "skills_list", json!({"vendor": ["nope"]}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "unknown vendor must not look like an empty catalog: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(text.contains("unknown vendor: nope"), "{text}");
            assert!(text.contains("claude"), "{text}");
        });
    }

    #[test]
    fn list_xml_shape() {
        let out = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![corpus_pkg()],
                    ..DiscoveryArgs::default()
                },
                format: Some("xml".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        assert!(out.contains("<available_skills>"), "{out}");
        assert!(out.contains("<name>minimal-valid</name>"), "{out}");
        assert!(
            out.contains("<source>extra</source>"),
            "list XML must carry source like list JSON: {out}"
        );
        assert!(
            out.contains("<user_invocable>true</user_invocable>"),
            "omitted user_invocable defaults true: {out}"
        );
        assert!(
            out.contains("<disable_model_invocation>false</disable_model_invocation>"),
            "omitted disable_model_invocation defaults false: {out}"
        );
    }

    #[test]
    fn list_xml_includes_invocation_flags() {
        let extra = tempfile::tempdir().expect("extra");
        let hidden = extra.path().join("hidden-slash");
        std::fs::create_dir_all(&hidden).expect("mkdir");
        std::fs::write(
            hidden.join("SKILL.md"),
            "---\nname: hidden-slash\ndescription: model only\nuser_invocable: false\n---\nbody\n",
        )
        .expect("write");
        let path = extra.path().to_string_lossy().into_owned();
        let out = empty_home(|| {
            list_json(DiscoverArgs {
                discovery: DiscoveryArgs {
                    paths: vec![path],
                    ..DiscoveryArgs::default()
                },
                format: Some("xml".to_owned()),
                ..DiscoverArgs::default()
            })
            .expect("list")
        });
        assert!(out.contains("<name>hidden-slash</name>"), "{out}");
        assert!(
            out.contains("<user_invocable>false</user_invocable>"),
            "MCP list XML must carry user_invocable for slash palettes: {out}"
        );
        assert!(
            out.contains("<disable_model_invocation>false</disable_model_invocation>"),
            "MCP list XML must carry disable_model_invocation: {out}"
        );
    }

    #[test]
    fn skills_list_and_load_and_why() {
        empty_home(|| {
            let pkg = corpus_pkg();
            let list = call(3, "skills_list", json!({"paths": [pkg.clone()]}));
            assert_eq!(list["result"]["isError"], false);
            assert!(call_text(&list).contains("minimal-valid"));

            let load = call(
                4,
                "skills_load",
                json!({"name": "minimal-valid", "paths": [pkg.clone()]}),
            );
            assert_eq!(load["result"]["isError"], false);
            let load_text = call_text(&load);
            assert!(
                load_text.contains("[Activated skill: minimal-valid]"),
                "{load_text}"
            );

            let why = call(5, "skills_why", json!({"paths": [pkg]}));
            assert_eq!(why["result"]["isError"], false);
            let why_text = call_text(&why);
            let why_v: serde_json::Value = serde_json::from_str(why_text).expect("why json");
            assert!(why_v.get("loaded").is_some(), "{why_text}");
            assert!(why_v.get("skips").is_some(), "{why_text}");
            assert!(why_v.get("activation").is_some(), "{why_text}");
        });
    }

    #[test]
    fn skills_load_typo_suggests_hyphen_name() {
        empty_home(|| {
            let extra = tempfile::tempdir().expect("extra");
            fs::create_dir_all(extra.path().join("review-pr")).expect("mkdir");
            fs::write(
                extra.path().join("review-pr").join("SKILL.md"),
                "---\nname: review-pr\ndescription: review a pr\n---\nbody\n",
            )
            .expect("write");
            let resp = call(
                201,
                "skills_load",
                json!({
                    "name": "reviewpr",
                    "paths": [extra.path().display().to_string()],
                    "implicit_roots": false
                }),
            );
            let text = call_text(&resp);
            assert_eq!(resp["result"]["isError"], true, "{resp}");
            assert!(
                text.contains("did you mean review-pr"),
                "skills_load must share the CLI load hint: {text}"
            );
            assert_eq!(text.lines().count(), 1, "{text:?}");

            let why = call(
                202,
                "skills_why",
                json!({
                    "name": "review_pr",
                    "paths": [extra.path().display().to_string()],
                    "implicit_roots": false
                }),
            );
            let why_text = call_text(&why);
            assert_eq!(why["result"]["isError"], true, "{why}");
            assert!(
                why_text.contains("did you mean review-pr"),
                "skills_why must share the load hint: {why_text}"
            );
        });
    }

    #[test]
    fn skills_load_unknown_is_error() {
        empty_home(|| {
            let resp = call(6, "skills_load", json!({"name": "no-such-skill"}));
            assert_eq!(resp["result"]["isError"], true);
            assert_eq!(
                resp["result"]["error_kind"], "unknown_skill",
                "hosts must branch without scraping Display: {resp}"
            );
            let text = call_text(&resp);
            assert_eq!(text, "unknown skill: no-such-skill", "{text}");
            assert!(!text.contains("skipped skill"), "{text}");
        });
    }

    #[test]
    fn skills_load_why_miss_peels_skill_miss_keys() {
        use craftbag::unknown_or_skipped_skill;

        // One table so MCP cannot keep hand-copying error_kind and drop a
        // new SkillMiss field the way CLI why --json already serializes.
        let unknown = unknown_or_skipped_skill("no-such-skill", &[]);
        let cases = [
            (
                60,
                "skills_load",
                json!({"name": "no-such-skill"}),
                &unknown,
            ),
            (61, "skills_why", json!({"name": "no-such-skill"}), &unknown),
        ];
        empty_home(|| {
            for (id, tool, args, miss) in cases {
                let peel = serde_json::to_value(miss).expect("skill miss serde");
                let peel_obj = peel.as_object().expect("object");
                assert!(
                    peel_obj.contains_key("error_kind") && peel_obj.contains_key("error"),
                    "SkillMiss peel is {{ error_kind, error }}: {peel}"
                );
                let resp = call(id, tool, args);
                assert_eq!(resp["result"]["isError"], true, "tool={tool} resp={resp}");
                for (key, value) in peel_obj {
                    assert_eq!(
                        &resp["result"][key], value,
                        "MCP {tool} must peel SkillMiss.{key} like CLI why --json: {resp}"
                    );
                }
                assert_eq!(
                    call_text(&resp),
                    miss.error,
                    "content[0].text stays the one-line miss: tool={tool}"
                );
                assert!(
                    resp["result"].get("path").is_none(),
                    "MCP {tool} unknown_skill omits path like CLI why --json: {resp}"
                );
                assert!(
                    resp["result"].get("winner_path").is_none(),
                    "MCP {tool} unknown_skill omits winner_path: {resp}"
                );
            }
        });
    }

    #[test]
    fn merge_skill_miss_peels_collision_winner_path() {
        use craftbag::{SkillSkip, SkipKind, unknown_or_skipped_skill};
        use std::path::PathBuf;

        let skip = SkillSkip {
            path: PathBuf::from("/tmp/b/foo/SKILL.md"),
            name: Some("foo".to_owned()),
            kind: SkipKind::NameCollision,
            detail: "lost to /tmp/a/foo/SKILL.md".to_owned(),
            winner_path: Some(PathBuf::from("/tmp/a/foo/SKILL.md")),
            ..SkillSkip::default()
        };
        let miss = unknown_or_skipped_skill("foo", std::slice::from_ref(&skip));
        let mut result = json!({"isError": true});
        super::merge_skill_miss(&mut result, &miss);
        assert_eq!(result["error_kind"], "name_collision", "{result}");
        assert_eq!(
            result["path"].as_str().map(std::path::Path::new),
            Some(skip.path.as_path()),
            "{result}"
        );
        assert_eq!(
            result["winner_path"].as_str().map(std::path::Path::new),
            Some(std::path::Path::new("/tmp/a/foo/SKILL.md")),
            "MCP must peel SkillMiss.winner_path, not scrape lost to: {result}"
        );
    }

    /// CLI `why --json` / `load --json` maps SkillMiss serde errors.
    /// MCP must not panic on the same peel (a miss must not crash the
    /// stdio server).
    #[test]
    fn merge_skill_miss_maps_known_keys_without_panic() {
        use std::path::PathBuf;

        use craftbag::{SkillSkip, SkipKind, unknown_or_skipped_skill};

        let unknown = unknown_or_skipped_skill("no-such", &[]);
        let mut result = json!({"isError": true});
        super::merge_skill_miss(&mut result, &unknown);
        assert_eq!(result["error_kind"], "unknown_skill", "{result}");
        assert_eq!(result["error"], unknown.error, "{result}");
        assert!(result.get("path").is_none(), "{result}");

        let skip = SkillSkip {
            path: PathBuf::from("/tmp/b/foo/SKILL.md"),
            name: Some("foo".to_owned()),
            kind: SkipKind::NameCollision,
            detail: "lost to /tmp/a/foo/SKILL.md".to_owned(),
            winner_path: Some(PathBuf::from("/tmp/a/foo/SKILL.md")),
            ..SkillSkip::default()
        };
        let miss = unknown_or_skipped_skill("foo", std::slice::from_ref(&skip));
        let mut result = json!({"isError": true});
        super::merge_skill_miss(&mut result, &miss);
        assert_eq!(result["error_kind"], "name_collision", "{result}");
        assert_eq!(result["winner_path"], "/tmp/a/foo/SKILL.md", "{result}");
    }

    #[test]
    fn skills_load_parse_error_skip_is_not_unknown() {
        empty_home(|| {
            let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/corpus/agentskills/invalid-name")
                .to_string_lossy()
                .into_owned();
            let resp = call(
                8,
                "skills_load",
                json!({"name": "Bad_Name", "paths": [parent]}),
            );
            assert_eq!(resp["result"]["isError"], true);
            assert_eq!(
                resp["result"]["error_kind"], "parse_error",
                "skipped load must reuse skip code, not Display: {resp}"
            );
            let text = call_text(&resp);
            assert_eq!(
                resp["result"]["error"], text,
                "parse skip must peel SkillMiss.error like CLI why --json: {resp}"
            );
            assert!(
                text.contains("skipped skill: Bad_Name"),
                "load must name the skipped skill: {text}"
            );
            assert!(text.contains("parse_error"), "{text}");
            assert!(
                !text.contains("unknown skill"),
                "skipped parse error must not look missing: {text}"
            );
            let path = resp["result"]["path"].as_str().expect("path");
            assert!(
                path.ends_with("Bad_Name/SKILL.md") || path.ends_with("Bad_Name\\SKILL.md"),
                "MCP load skip must peel SkillMiss.path next to isError: {resp}"
            );
        });
    }

    #[test]
    fn skills_load_present_null_user_invocable_peels_parse_error() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let pkg = tmp.path().join("demo");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: demo\ndescription: d\nuser_invocable: null\n---\nbody\n",
            )
            .expect("write");
            let parent = tmp.path().to_string_lossy().into_owned();
            let resp = call(
                88,
                "skills_load",
                json!({"name": "demo", "paths": [parent]}),
            );
            assert_eq!(resp["result"]["isError"], true);
            assert_eq!(
                resp["result"]["error_kind"], "parse_error",
                "present-null bool must reuse parse_error, not unknown_skill: {resp}"
            );
            let text = call_text(&resp);
            assert_eq!(
                resp["result"]["error"], text,
                "present-null must peel SkillMiss.error: {resp}"
            );
            assert!(
                text.contains("skipped skill: demo") && text.contains("parse_error"),
                "load must name the skipped package: {text}"
            );
            assert!(
                !text.contains("unknown skill"),
                "present-null must not look missing: {text}"
            );
            let path = resp["result"]["path"].as_str().expect("path");
            assert!(
                path.ends_with("demo/SKILL.md") || path.ends_with("demo\\SKILL.md"),
                "MCP load skip must peel SkillMiss.path: {resp}"
            );
        });
    }

    #[test]
    fn skills_load_present_null_disable_model_invocation_peels_parse_error() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let pkg = tmp.path().join("demo");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: demo\ndescription: d\ndisable_model_invocation: null\n---\nbody\n",
            )
            .expect("write");
            let parent = tmp.path().to_string_lossy().into_owned();
            let resp = call(
                89,
                "skills_load",
                json!({"name": "demo", "paths": [parent]}),
            );
            assert_eq!(resp["result"]["isError"], true);
            assert_eq!(
                resp["result"]["error_kind"], "parse_error",
                "present-null bool must reuse parse_error, not unknown_skill: {resp}"
            );
            let text = call_text(&resp);
            assert_eq!(
                resp["result"]["error"], text,
                "present-null must peel SkillMiss.error: {resp}"
            );
            assert!(
                text.contains("skipped skill: demo") && text.contains("parse_error"),
                "load must name the skipped package: {text}"
            );
            assert!(
                !text.contains("unknown skill"),
                "present-null must not look missing: {text}"
            );
            let path = resp["result"]["path"].as_str().expect("path");
            assert!(
                path.ends_with("demo/SKILL.md") || path.ends_with("demo\\SKILL.md"),
                "MCP load skip must peel SkillMiss.path: {resp}"
            );
        });
    }

    #[test]
    fn skills_load_parse_skip_without_frontmatter_name_is_not_unknown() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let pkg = tmp.path().join("demo");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\ndescription: no name\n---\nbody\n",
            )
            .expect("write");
            let parent = tmp.path().to_string_lossy().into_owned();
            let resp = call(9, "skills_load", json!({"name": "demo", "paths": [parent]}));
            assert_eq!(resp["result"]["isError"], true);
            let text = call_text(&resp);
            assert!(
                text.contains("skipped skill: demo"),
                "load must use the package dir when peek name is missing: {text}"
            );
            assert!(text.contains("parse_error"), "{text}");
            assert!(
                !text.contains("unknown skill"),
                "nameless parse skip must not look missing: {text}"
            );
        });
    }

    #[test]
    fn skills_load_named_root_file_skip_is_not_unknown() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let skills = tmp.path().join("skills");
            std::fs::create_dir_all(&skills).expect("mkdir");
            std::fs::write(
                skills.join("SKILL.md"),
                "---\nname: loose\ndescription: loose\n---\nbody\n",
            )
            .expect("write");
            let resp = call(
                17,
                "skills_load",
                json!({"name": "loose", "paths": [tmp.path()]}),
            );
            assert_eq!(resp["result"]["isError"], true);
            let text = call_text(&resp);
            assert!(
                text.contains("skipped skill: loose"),
                "load must name the root-file skip: {text}"
            );
            assert!(text.contains("root_file"), "{text}");
            assert!(
                !text.contains("unknown skill"),
                "named root-file skip must not look missing: {text}"
            );
        });
    }

    #[test]
    fn skills_why_named_root_file_skip_is_not_unknown() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let skills = tmp.path().join("skills");
            std::fs::create_dir_all(&skills).expect("mkdir");
            std::fs::write(
                skills.join("SKILL.md"),
                "---\nname: loose\ndescription: loose\n---\nbody\n",
            )
            .expect("write");
            let why = call(
                18,
                "skills_why",
                json!({"name": "loose", "paths": [tmp.path()]}),
            );
            assert_eq!(why["result"]["isError"], false, "{}", call_text(&why));
            let why_text = call_text(&why);
            let why_v: serde_json::Value = serde_json::from_str(why_text).expect("why json");
            assert_eq!(why_v["skips"][0]["name"], "loose", "{why_text}");
            assert_eq!(why_v["skips"][0]["kind"], "root_file", "{why_text}");
        });
    }

    #[test]
    fn skills_load_extra_path_root_file_does_not_hide_package() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            std::fs::write(
                tmp.path().join("SKILL.md"),
                "---\nname: demo\ndescription: loose\n---\nloose\n",
            )
            .expect("write");
            let pkg = tmp.path().join("demo");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: demo\ndescription: package\n---\npackage body\n",
            )
            .expect("write");
            let resp = call(
                19,
                "skills_load",
                json!({"name": "demo", "paths": [tmp.path()]}),
            );
            assert_eq!(resp["result"]["isError"], false, "{}", call_text(&resp));
            let text = call_text(&resp);
            assert!(
                text.contains("[Activated skill: demo]"),
                "package must load: {text}"
            );
            assert!(
                text.contains("package body"),
                "must load the named package, not the loose file: {text}"
            );
        });
    }

    #[test]
    fn skills_why_extra_path_root_file_and_package_agree_with_load() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            std::fs::write(
                tmp.path().join("SKILL.md"),
                "---\nname: demo\ndescription: loose\n---\nloose\n",
            )
            .expect("write");
            let pkg = tmp.path().join("demo");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: demo\ndescription: package\n---\npackage body\n",
            )
            .expect("write");
            let why = call(
                20,
                "skills_why",
                json!({"name": "demo", "paths": [tmp.path()]}),
            );
            assert_eq!(why["result"]["isError"], false, "{}", call_text(&why));
            let why_text = call_text(&why);
            let why_v: serde_json::Value = serde_json::from_str(why_text).expect("why json");
            assert_eq!(why_v["loaded"][0]["name"], "demo", "{why_text}");
            assert_eq!(why_v["skips"][0]["name"], "demo", "{why_text}");
            assert_eq!(why_v["skips"][0]["kind"], "root_file", "{why_text}");
        });
    }

    #[test]
    fn skills_why_unknown_is_error() {
        empty_home(|| {
            let resp = call(10, "skills_why", json!({"name": "no-such-skill"}));
            assert_eq!(resp["result"]["isError"], true);
            assert_eq!(
                resp["result"]["error_kind"], "unknown_skill",
                "why miss must peel like load: {resp}"
            );
            let text = call_text(&resp);
            assert_eq!(text, "unknown skill: no-such-skill", "{text}");
        });
    }

    #[test]
    fn skills_why_whitespace_name_is_error_not_empty_json() {
        empty_home(|| {
            let resp = call(12, "skills_why", json!({"name": "   "}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "whitespace name must not return empty why JSON: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("unknown skill"),
                "whitespace name is unknown, not an omitted filter: {text}"
            );
        });
    }

    #[test]
    fn skills_why_parse_skip_without_frontmatter_name_is_not_unknown() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let pkg = tmp.path().join("demo");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\ndescription: no name\n---\nbody\n",
            )
            .expect("write");
            let parent = tmp.path().to_string_lossy().into_owned();
            let why = call(11, "skills_why", json!({"name": "demo", "paths": [parent]}));
            assert_eq!(why["result"]["isError"], false, "{}", call_text(&why));
            let why_text = call_text(&why);
            let why_v: serde_json::Value = serde_json::from_str(why_text).expect("why json");
            assert_eq!(why_v["skips"][0]["kind"], "parse_error", "{why_text}");
            assert_eq!(why_v["skips"][0]["code"], "parse_error", "{why_text}");
            assert!(
                why_text.contains("demo"),
                "why JSON must keep the package path: {why_text}"
            );
        });
    }

    #[test]
    fn skills_why_parse_error_keeps_name() {
        empty_home(|| {
            let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/corpus/agentskills/invalid-name")
                .to_string_lossy()
                .into_owned();
            let why = call(
                7,
                "skills_why",
                json!({"name": "Bad_Name", "paths": [parent]}),
            );
            assert_eq!(why["result"]["isError"], false);
            let why_text = call_text(&why);
            let why_v: serde_json::Value = serde_json::from_str(why_text).expect("why json");
            assert_eq!(why_v["skips"][0]["name"], "Bad_Name", "{why_text}");
            assert_eq!(why_v["skips"][0]["kind"], "parse_error", "{why_text}");
        });
    }

    #[test]
    fn skills_list_invalid_paths_type_is_error_not_default_catalog() {
        empty_home(|| {
            let resp = call(13, "skills_list", json!({"paths": "/not/an/array"}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says paths is string[]; must not list cwd: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("\"skills\""),
                "must not return a default catalog JSON: {text}"
            );
        });
    }

    #[test]
    fn skills_why_invalid_context_tokens_type_is_error_not_default_report() {
        empty_home(|| {
            let resp = call(
                14,
                "skills_why",
                json!({"name": "demo", "context_tokens": "8000"}),
            );
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says context_tokens is integer; must not run default why: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("\"loaded\""),
                "must not return default why JSON: {text}"
            );
        });
    }

    #[test]
    fn skills_why_invalid_name_type_is_error() {
        empty_home(|| {
            let resp = call(15, "skills_why", json!({"name": 123}));
            assert_eq!(resp["result"]["isError"], true, "{}", call_text(&resp));
            let text = call_text(&resp);
            assert!(
                !text.contains("\"activation\""),
                "must not return why JSON for a non-string name: {text}"
            );
        });
    }

    #[test]
    fn skills_list_null_arguments_still_lists() {
        empty_home(|| {
            let resp = call(16, "skills_list", serde_json::Value::Null);
            assert_eq!(
                resp["result"]["isError"],
                false,
                "omitted arguments are the empty object: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            let v: serde_json::Value = serde_json::from_str(text).expect("list json");
            assert!(v.get("skills").is_some(), "{text}");
            assert!(v.get("skips").is_some(), "{text}");
        });
    }

    #[test]
    fn skills_why_null_name_is_error_not_unfiltered_report() {
        empty_home(|| {
            let resp = call(21, "skills_why", json!({"name": null}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says name is string; null must not mean omit-filter: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("\"loaded\""),
                "must not return default why JSON for null name: {text}"
            );
        });
    }

    #[test]
    fn skills_list_null_context_tokens_is_error_not_default_catalog() {
        empty_home(|| {
            let resp = call(
                23,
                "skills_list",
                json!({"format": "catalog", "context_tokens": null}),
            );
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says context_tokens is integer; null must not default catalog: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("## Skills"),
                "must not return default catalog for null context_tokens: {text}"
            );
        });
    }

    #[test]
    fn skills_list_null_context_is_error_not_unranked_catalog() {
        empty_home(|| {
            let resp = call(
                25,
                "skills_list",
                json!({"format": "catalog", "context": null}),
            );
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says context is string; null must not mean omitted: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("## Skills"),
                "must not return default catalog for null context: {text}"
            );
        });
    }

    #[test]
    fn skills_why_null_context_tokens_is_error_not_default_budget() {
        empty_home(|| {
            let resp = call(22, "skills_why", json!({"context_tokens": null}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says context_tokens is integer; null must not default: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("\"loaded\""),
                "must not return default why JSON for null context_tokens: {text}"
            );
        });
    }

    #[test]
    fn skills_why_null_context_is_error_not_no_activation() {
        empty_home(|| {
            let resp = call(24, "skills_why", json!({"context": null}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says context is string; null must not mean omitted: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("\"activation\""),
                "must not return why JSON for null context: {text}"
            );
        });
    }

    #[test]
    fn tool_schemas_reject_additional_properties() {
        let tools = super::tools();
        let listed = tools.as_array().expect("tools");
        assert_eq!(listed.len(), 4, "{tools}");
        for tool in listed {
            assert_eq!(
                tool["inputSchema"]["additionalProperties"],
                json!(false),
                "{}",
                tool["name"]
            );
        }
    }

    #[test]
    fn unknown_tool_arguments_do_not_drop_context() {
        empty_home(|| {
            let root = tempfile::tempdir().expect("root");
            let pkg = root.path().join("review-pr");
            fs::create_dir_all(&pkg).expect("mkdir");
            fs::write(
                pkg.join("SKILL.md"),
                "---\nname: review-pr\ndescription: Review a pull request\ntriggers:\n  - pull request\n---\n# Review\nbody\n",
            )
            .expect("write");
            let path = root.path().display().to_string();
            let spelled = call(
                80,
                "skills_why",
                json!({
                    "name": "review-pr",
                    "context": "pull request",
                    "paths": [path.clone()],
                    "implicit_roots": false
                }),
            );
            assert_eq!(spelled["result"]["isError"], false, "{spelled}");
            let spelled_body: serde_json::Value =
                serde_json::from_str(call_text(&spelled)).expect("why json");
            assert_eq!(
                spelled_body["activation"][0]["reason"], "injected",
                "spelled context must inject before the typo is meaningful: {spelled_body}"
            );

            let cases = [
                (
                    81,
                    "skills_why",
                    json!({
                        "name": "review-pr",
                        "contex": "pull request",
                        "paths": [path.clone()],
                        "implicit_roots": false
                    }),
                    "unknown argument: contex (did you mean context?)",
                ),
                (
                    82,
                    "skills_why",
                    json!({
                        "name": "review-pr",
                        "context": "pull request",
                        "paths": [path.clone()],
                        "implicit_roots": false,
                        "nope": 1
                    }),
                    "unknown argument: nope",
                ),
                (
                    83,
                    "skills_list",
                    json!({
                        "paths": [path.clone()],
                        "implicit_roots": false,
                        "formatt": "json"
                    }),
                    "unknown argument: formatt (did you mean format?)",
                ),
                (
                    84,
                    "skills_load",
                    json!({
                        "name": "review-pr",
                        "paths": [path.clone()],
                        "implicit_roots": false,
                        "secton": "review"
                    }),
                    "unknown argument: secton (did you mean section?)",
                ),
                (
                    85,
                    "skills_validate",
                    json!({"path": pkg.display().to_string(), "stric": true}),
                    "unknown argument: stric (did you mean strict?)",
                ),
                (
                    88,
                    "skills_why",
                    json!({
                        "name": "review-pr",
                        "context-tokens": 8000,
                        "paths": [path.clone()],
                        "implicit_roots": false
                    }),
                    "unknown argument: context-tokens (did you mean context_tokens?)",
                ),
                (
                    89,
                    "skills_why",
                    json!({
                        "name": "review-pr",
                        "Context": "pull request",
                        "paths": [path.clone()],
                        "implicit_roots": false
                    }),
                    "unknown argument: Context (did you mean context?)",
                ),
            ];
            for (id, tool, args, expect) in cases {
                let resp = call(id, tool, args);
                assert_eq!(resp["result"]["isError"], true, "{tool}: {resp}");
                let text = call_text(&resp);
                assert_eq!(text, expect, "{tool}");
                assert_eq!(text.lines().count(), 1, "{text:?}");
                assert!(
                    !text.contains("injected") && !text.contains("\"loaded\""),
                    "{tool} must not return a successful report: {text}"
                );
            }

            let broken = call(
                86,
                "skills_why",
                json!({
                    "name": "review-pr",
                    "paths": [path],
                    "implicit_roots": false,
                    "contex\n": "pull request"
                }),
            );
            let broken_text = call_text(&broken);
            assert_eq!(broken["result"]["isError"], true, "{broken}");
            assert_eq!(broken_text.lines().count(), 1, "{broken_text:?}");
            assert!(
                broken_text.contains("unknown argument: contex?"),
                "{broken_text}"
            );

            let array = call(87, "skills_why", json!([]));
            let array_text = call_text(&array);
            assert_eq!(array["result"]["isError"], true, "{array}");
            assert!(
                !array_text.contains("unknown argument"),
                "a non-object stays a type error: {array_text}"
            );
        });
    }

    #[test]
    fn skills_load_null_args_is_error_not_empty_args() {
        empty_home(|| {
            let pkg = corpus_pkg();
            let resp = call(
                25,
                "skills_load",
                json!({"name": "minimal-valid", "paths": [pkg], "args": null}),
            );
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says args is string; null must not mean empty: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("[Activated skill:"),
                "must not load with default empty args: {text}"
            );
        });
    }

    #[test]
    fn skills_list_user_dir_tilde_expands() {
        let home = tempfile::tempdir().expect("home");
        let pkg = home.path().join("myskills").join("mine");
        std::fs::create_dir_all(&pkg).expect("mkdir");
        std::fs::write(
            pkg.join("SKILL.md"),
            "---\nname: mine\ndescription: from-home\n---\nfrom-home\n",
        )
        .expect("write");
        craftbag::with_home_override(Some(home.path().to_path_buf()), || {
            let resp = call(27, "skills_list", json!({"user_dir": "~/myskills"}));
            assert_eq!(
                resp["result"]["isError"],
                false,
                "user_dir ~/myskills must expand like paths: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("mine"),
                "MCP user_dir tilde must load the home skill: {text}"
            );
        });
    }

    #[test]
    fn skills_list_null_user_dir_is_error() {
        empty_home(|| {
            let resp = call(26, "skills_list", json!({"user_dir": null}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says user_dir is string; null must not mean omitted: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("\"skills\""),
                "must not return default catalog for null user_dir: {text}"
            );
        });
    }

    #[test]
    fn skills_list_null_format_is_error_not_json_default() {
        empty_home(|| {
            let resp = call(23, "skills_list", json!({"format": null}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says format is string; null must not default to json: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("\"skills\""),
                "must not return default catalog JSON for null format: {text}"
            );
        });
    }

    #[test]
    fn skills_why_null_format_is_error_not_json_default() {
        empty_home(|| {
            let resp = call(82, "skills_why", json!({"format": null}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says format is string; null must not default to json: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("\"activation\""),
                "must not return default WhyReport JSON for null format: {text}"
            );
        });
    }

    #[test]
    fn skills_why_empty_format_names_json_and_text() {
        empty_home(|| {
            let resp = call(83, "skills_why", json!({"format": "   "}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "empty format must not default to json: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("unknown format: empty"),
                "error must name the empty token: {text}"
            );
            assert!(
                text.contains("json") && text.contains("text"),
                "must name valid formats: {text}"
            );
        });
    }

    #[test]
    fn skills_why_uppercase_format_suggests_lowercase() {
        empty_home(|| {
            let resp = call(84, "skills_why", json!({"format": "JSON"}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "uppercase format must not default to json: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("unknown format: JSON") && text.contains("did you mean json?"),
                "must point at the lowercase token: {text}"
            );
            assert!(
                !text.contains("\"activation\""),
                "must not return WhyReport JSON for uppercase format: {text}"
            );
        });
    }

    #[test]
    fn skills_why_newline_format_stays_one_line() {
        empty_home(|| {
            let resp = call(85, "skills_why", json!({"format": "json\nxml"}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "newline format must not default to json: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(!text.contains('\n'), "error must stay one line: {text:?}");
            assert!(
                text.contains("json?xml"),
                "newline must be sanitized in the token: {text}"
            );
        });
    }

    #[test]
    fn skills_list_empty_user_dir_is_error_not_cwd() {
        empty_home(|| {
            let resp = call(40, "skills_list", json!({"user_dir": ""}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "empty user_dir must not scan cwd: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("user_dir"),
                "error must name user_dir: {text}"
            );
            assert!(
                !text.contains("\"skills\""),
                "must not return a catalog for empty user_dir: {text}"
            );
        });
    }

    #[test]
    fn skills_list_whitespace_user_dir_is_error_not_cwd() {
        empty_home(|| {
            let resp = call(41, "skills_list", json!({"user_dir": "   "}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "whitespace user_dir must not scan cwd: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("user_dir"),
                "error must name user_dir: {text}"
            );
            assert!(
                !text.contains("\"skills\""),
                "must not return a catalog for whitespace user_dir: {text}"
            );
        });
    }

    #[test]
    fn skills_load_extra_path_root_skill_md_does_not_hide_skills_subdir() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            std::fs::write(
                tmp.path().join("SKILL.md"),
                "---\nname: loose\ndescription: leftover\n---\nloose\n",
            )
            .expect("write");
            let pkg = tmp.path().join("skills").join("public");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: public\ndescription: from-skills\n---\nfrom-skills\n",
            )
            .expect("write");
            let resp = call(
                28,
                "skills_load",
                json!({"name": "public", "paths": [tmp.path()]}),
            );
            assert_eq!(resp["result"]["isError"], false, "{}", call_text(&resp));
            let text = call_text(&resp);
            assert!(
                text.contains("[Activated skill: public]"),
                "MCP load must find skills/public behind a leftover extra-path SKILL.md: {text}"
            );
            assert!(
                text.contains("from-skills"),
                "must load the skills/ package, not the leftover root file: {text}"
            );
        });
    }

    #[cfg(unix)]
    #[test]
    fn skills_load_escaped_extra_path_root_does_not_hide_sibling() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let outside = tempfile::tempdir().expect("out");
            std::fs::write(
                outside.path().join("secret.md"),
                "---\nname: stolen\ndescription: leaked\n---\nSECRET_BODY\n",
            )
            .expect("write");
            std::os::unix::fs::symlink(
                outside.path().join("secret.md"),
                tmp.path().join("SKILL.md"),
            )
            .expect("symlink");
            let pkg = tmp.path().join("public");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: public\ndescription: sibling\n---\nfrom-sibling\n",
            )
            .expect("write");
            let resp = call(
                29,
                "skills_load",
                json!({"name": "public", "paths": [tmp.path()]}),
            );
            assert_eq!(resp["result"]["isError"], false, "{}", call_text(&resp));
            let text = call_text(&resp);
            assert!(
                text.contains("[Activated skill: public]"),
                "MCP load must find sibling public behind an escaped extra-path SKILL.md: {text}"
            );
            assert!(
                text.contains("from-sibling"),
                "must load the sibling package, not the escaped root file: {text}"
            );
            assert!(
                !text.contains("SECRET_BODY"),
                "must not load the escaped SKILL.md body: {text}"
            );
        });
    }

    #[cfg(unix)]
    #[test]
    fn skills_load_escaped_extra_path_skills_does_not_hide_sibling() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let outside = tempfile::tempdir().expect("out");
            std::fs::create_dir_all(outside.path().join("stolen")).expect("mkdir");
            std::fs::write(
                outside.path().join("stolen").join("SKILL.md"),
                "---\nname: stolen\ndescription: leaked\n---\nSECRET_BODY\n",
            )
            .expect("write");
            std::os::unix::fs::symlink(outside.path(), tmp.path().join("skills")).expect("symlink");
            let pkg = tmp.path().join("public");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: public\ndescription: sibling\n---\nfrom-sibling\n",
            )
            .expect("write");
            let resp = call(
                30,
                "skills_load",
                json!({"name": "public", "paths": [tmp.path()]}),
            );
            assert_eq!(resp["result"]["isError"], false, "{}", call_text(&resp));
            let text = call_text(&resp);
            assert!(
                text.contains("[Activated skill: public]"),
                "MCP load must find sibling public when extra/skills/ escapes: {text}"
            );
            assert!(
                text.contains("from-sibling"),
                "must load the sibling package, not the escaped skills/ tree: {text}"
            );
            assert!(
                !text.contains("SECRET_BODY"),
                "must not load the escaped skills/ body: {text}"
            );
        });
    }

    #[cfg(unix)]
    #[test]
    fn skills_load_unreadable_extra_path_skills_does_not_hide_sibling() {
        use std::os::unix::fs::PermissionsExt;
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let skills = tmp.path().join("skills");
            std::fs::create_dir_all(skills.join("hidden")).expect("mkdir");
            std::fs::write(
                skills.join("hidden").join("SKILL.md"),
                "---\nname: hidden\ndescription: locked\n---\nlocked\n",
            )
            .expect("write");
            let pkg = tmp.path().join("public");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: public\ndescription: sibling\n---\nfrom-sibling\n",
            )
            .expect("write");
            let original = std::fs::metadata(&skills).expect("meta").permissions();
            struct Restore<'a>(&'a std::path::Path, std::fs::Permissions);
            impl Drop for Restore<'_> {
                fn drop(&mut self) {
                    let _ = std::fs::set_permissions(self.0, self.1.clone());
                }
            }
            let _restore = Restore(&skills, original.clone());
            let mut locked = original.clone();
            locked.set_mode(0o000);
            std::fs::set_permissions(&skills, locked).expect("chmod");
            if std::fs::read_dir(&skills).is_ok() {
                return;
            }
            let resp = call(
                31,
                "skills_load",
                json!({"name": "public", "paths": [tmp.path()]}),
            );
            assert_eq!(resp["result"]["isError"], false, "{}", call_text(&resp));
            let text = call_text(&resp);
            assert!(
                text.contains("[Activated skill: public]"),
                "MCP load must find sibling public when extra/skills/ is unreadable: {text}"
            );
            assert!(
                text.contains("from-sibling"),
                "must load the sibling package, not the locked skills/ tree: {text}"
            );
        });
    }

    #[cfg(unix)]
    fn mkfifo(path: &std::path::Path) {
        let status = std::process::Command::new("mkfifo")
            .arg(path)
            .status()
            .expect("run mkfifo");
        assert!(status.success(), "mkfifo {path:?} failed: {status}");
    }

    #[cfg(unix)]
    #[test]
    fn skills_load_fifo_leftover_extra_path_skill_md_does_not_hide_skills_subdir() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            mkfifo(&tmp.path().join("SKILL.md"));
            let pkg = tmp.path().join("skills").join("public");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: public\ndescription: from-skills\n---\nfrom-skills\n",
            )
            .expect("write");
            let resp = call(
                32,
                "skills_load",
                json!({"name": "public", "paths": [tmp.path()]}),
            );
            assert_eq!(resp["result"]["isError"], false, "{}", call_text(&resp));
            let text = call_text(&resp);
            assert!(
                text.contains("[Activated skill: public]"),
                "MCP load must find skills/public behind a leftover extra-path FIFO SKILL.md: {text}"
            );
            assert!(
                text.contains("from-skills"),
                "must load the skills/ package, not the leftover FIFO: {text}"
            );
        });
    }

    #[cfg(unix)]
    #[test]
    fn skills_load_fifo_leftover_and_skills_file_does_not_hide_sibling() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            mkfifo(&tmp.path().join("SKILL.md"));
            std::fs::write(tmp.path().join("skills"), "not-a-dir").expect("skills file");
            let pkg = tmp.path().join("public");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: public\ndescription: sibling\n---\nfrom-sibling\n",
            )
            .expect("write");
            let resp = call(
                33,
                "skills_load",
                json!({"name": "public", "paths": [tmp.path()]}),
            );
            assert_eq!(resp["result"]["isError"], false, "{}", call_text(&resp));
            let text = call_text(&resp);
            assert!(
                text.contains("[Activated skill: public]"),
                "MCP load must find sibling public when leftover extra/SKILL.md is a FIFO and extra/skills is a file: {text}"
            );
            assert!(
                text.contains("from-sibling"),
                "must load the sibling package, not the leftover FIFO: {text}"
            );
        });
    }

    #[test]
    fn skills_load_nameless_leftover_and_skills_file_does_not_hide_sibling() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            std::fs::write(
                tmp.path().join("SKILL.md"),
                "---\ndescription: leftover without name\n---\nloose\n",
            )
            .expect("write");
            std::fs::write(tmp.path().join("skills"), "not-a-dir").expect("skills file");
            let pkg = tmp.path().join("public");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: public\ndescription: sibling\n---\nfrom-sibling\n",
            )
            .expect("write");
            let resp = call(
                34,
                "skills_load",
                json!({"name": "public", "paths": [tmp.path()]}),
            );
            assert_eq!(resp["result"]["isError"], false, "{}", call_text(&resp));
            let text = call_text(&resp);
            assert!(
                text.contains("[Activated skill: public]"),
                "MCP load must find sibling public when leftover extra/SKILL.md has no name and extra/skills is a file: {text}"
            );
            assert!(
                text.contains("from-sibling"),
                "must load the sibling package, not the nameless leftover: {text}"
            );
        });
    }

    #[test]
    fn skills_load_blank_peek_leftover_and_skills_file_does_not_hide_sibling() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            std::fs::write(
                tmp.path().join("SKILL.md"),
                "---\nname: \"   \"\ndescription: leftover blank name\n---\nloose\n",
            )
            .expect("write");
            std::fs::write(tmp.path().join("skills"), "not-a-dir").expect("skills file");
            let pkg = tmp.path().join("public");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: public\ndescription: sibling\n---\nfrom-sibling\n",
            )
            .expect("write");
            let resp = call(
                35,
                "skills_load",
                json!({"name": "public", "paths": [tmp.path()]}),
            );
            assert_eq!(resp["result"]["isError"], false, "{}", call_text(&resp));
            let text = call_text(&resp);
            assert!(
                text.contains("[Activated skill: public]"),
                "MCP load must find sibling public when leftover extra/SKILL.md peeks a blank name and extra/skills is a file: {text}"
            );
            assert!(
                text.contains("from-sibling"),
                "must load the sibling package, not the blank-peek leftover: {text}"
            );
        });
    }

    #[test]
    fn skills_load_invalid_matching_peek_leftover_and_skills_dir_does_not_hide_collection() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let extra = tmp.path().join("demo");
            std::fs::create_dir_all(&extra).expect("mkdir extra");
            std::fs::write(
                extra.join("SKILL.md"),
                "---\nname: DEMO\ndescription: leftover invalid name\n---\nloose\n",
            )
            .expect("write");
            let pkg = extra.join("skills").join("public");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: public\ndescription: collection\n---\nfrom-collection\n",
            )
            .expect("write");
            let resp = call(
                36,
                "skills_load",
                json!({"name": "public", "paths": [extra]}),
            );
            assert_eq!(resp["result"]["isError"], false, "{}", call_text(&resp));
            let text = call_text(&resp);
            assert!(
                text.contains("[Activated skill: public]"),
                "MCP load must find skills/public when leftover extra/SKILL.md peeks DEMO matching extra dir: {text}"
            );
            assert!(
                text.contains("from-collection"),
                "must load the skills/ package, not the invalid-matching leftover: {text}"
            );
        });
    }

    #[test]
    fn skills_load_unparseable_matching_peek_leftover_and_skills_dir_does_not_hide_collection() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let extra = tmp.path().join("demo");
            std::fs::create_dir_all(&extra).expect("mkdir extra");
            std::fs::write(extra.join("SKILL.md"), "---\nname: demo\n---\nloose\n").expect("write");
            let pkg = extra.join("skills").join("public");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: public\ndescription: collection\n---\nfrom-collection\n",
            )
            .expect("write");
            let resp = call(
                38,
                "skills_load",
                json!({"name": "public", "paths": [extra]}),
            );
            assert_eq!(resp["result"]["isError"], false, "{}", call_text(&resp));
            let text = call_text(&resp);
            assert!(
                text.contains("[Activated skill: public]"),
                "MCP load must find skills/public when leftover extra/SKILL.md peeks demo matching extra dir but cannot parse: {text}"
            );
            assert!(
                text.contains("from-collection"),
                "must load the skills/ package, not the unparseable leftover: {text}"
            );
        });
    }

    #[test]
    fn skills_load_path_component_peek_leftover_and_skills_dir_does_not_hide_collection() {
        empty_home(|| {
            let tmp = tempfile::tempdir().expect("tmp");
            let extra = tmp.path().join("wanted");
            std::fs::create_dir_all(&extra).expect("mkdir extra");
            std::fs::write(
                extra.join("SKILL.md"),
                "---\nname: .\ndescription: leftover path-like name\n---\nloose\n",
            )
            .expect("write");
            let pkg = extra.join("skills").join("public");
            std::fs::create_dir_all(&pkg).expect("mkdir");
            std::fs::write(
                pkg.join("SKILL.md"),
                "---\nname: public\ndescription: collection\n---\nfrom-collection\n",
            )
            .expect("write");
            let resp = call(
                37,
                "skills_load",
                json!({"name": "public", "paths": [extra]}),
            );
            assert_eq!(resp["result"]["isError"], false, "{}", call_text(&resp));
            let text = call_text(&resp);
            assert!(
                text.contains("[Activated skill: public]"),
                "MCP load must find skills/public when leftover extra/SKILL.md peeks `.`: {text}"
            );
            assert!(
                text.contains("from-collection"),
                "must load the skills/ package, not the path-component leftover: {text}"
            );
        });
    }

    fn write_cafe_extra() -> tempfile::TempDir {
        let extra = tempfile::tempdir().expect("extra");
        let pkg = extra.path().join("café");
        std::fs::create_dir_all(&pkg).expect("mkdir");
        std::fs::write(
            pkg.join("SKILL.md"),
            "---\nname: café\ndescription: coffee\n---\nbody\n",
        )
        .expect("write");
        extra
    }

    #[test]
    fn skills_list_load_why_ascii_names_skips_unicode_like_cli() {
        empty_home(|| {
            let extra = write_cafe_extra();
            let path = extra.path();

            let listed = call(42, "skills_list", json!({"paths": [path]}));
            assert_eq!(listed["result"]["isError"], false, "{}", call_text(&listed));
            let listed_text = call_text(&listed);
            assert!(
                listed_text.contains("café"),
                "omitted ascii_names must still load café like CLI default: {listed_text}"
            );

            let load_ok = call(43, "skills_load", json!({"name": "café", "paths": [path]}));
            assert_eq!(
                load_ok["result"]["isError"],
                false,
                "{}",
                call_text(&load_ok)
            );
            assert!(
                call_text(&load_ok).contains("[Activated skill: café]"),
                "omitted ascii_names must load café: {}",
                call_text(&load_ok)
            );

            let listed_ascii = call(
                44,
                "skills_list",
                json!({"paths": [path], "ascii_names": true}),
            );
            assert_eq!(
                listed_ascii["result"]["isError"],
                false,
                "{}",
                call_text(&listed_ascii)
            );
            let listed_ascii_text = call_text(&listed_ascii);
            let listed_v: serde_json::Value =
                serde_json::from_str(listed_ascii_text).expect("list json");
            assert!(
                listed_v["skills"].as_array().is_some_and(|s| s.is_empty()),
                "ascii_names must not list café: {listed_ascii_text}"
            );
            assert_eq!(
                listed_v["skips"][0]["kind"], "parse_error",
                "ascii_names must skip café as parse_error: {listed_ascii_text}"
            );
            assert_eq!(listed_v["skips"][0]["name"], "café", "{listed_ascii_text}");
            let skip_detail = listed_v["skips"][0]["detail"].as_str().unwrap_or("");
            assert!(
                skip_detail.contains("ascii_names"),
                "ascii_names skip must name ascii_names so the host can omit it: {listed_ascii_text}"
            );
            assert!(
                !skip_detail.contains("invalid YAML"),
                "ascii_names skip must not claim invalid YAML: {listed_ascii_text}"
            );

            let load_ascii = call(
                45,
                "skills_load",
                json!({"name": "café", "paths": [path], "ascii_names": true}),
            );
            assert_eq!(
                load_ascii["result"]["isError"],
                true,
                "ascii_names load must not return café: {}",
                call_text(&load_ascii)
            );
            let load_text = call_text(&load_ascii);
            assert!(
                load_text.contains("skipped skill: café"),
                "ascii_names load must name the skip: {load_text}"
            );
            assert!(
                load_text.contains("parse_error"),
                "ascii_names load must be parse_error like CLI --ascii-names: {load_text}"
            );
            assert!(
                !load_text.contains("unknown skill"),
                "ascii_names skip must not look missing: {load_text}"
            );

            let why_ascii = call(
                46,
                "skills_why",
                json!({"name": "café", "paths": [path], "ascii_names": true}),
            );
            assert_eq!(
                why_ascii["result"]["isError"],
                false,
                "ascii_names why must report the skip, not unknown: {}",
                call_text(&why_ascii)
            );
            let why_text = call_text(&why_ascii);
            let why_v: serde_json::Value = serde_json::from_str(why_text).expect("why json");
            assert!(why_v["loaded"].as_array().is_some_and(|s| s.is_empty()));
            assert_eq!(why_v["skips"][0]["kind"], "parse_error", "{why_text}");
            assert_eq!(why_v["skips"][0]["name"], "café", "{why_text}");
        });
    }

    #[test]
    fn merge_launch_ascii_names_false_overrides_launch_flag() {
        let launch = LaunchDefaults {
            ascii_names: true,
            ..LaunchDefaults::default()
        };
        let omitted = merge_launch(DiscoveryArgs::default(), &launch);
        assert!(
            omitted.ascii_names,
            "omitted per-call must keep launch --ascii-names"
        );
        let off = merge_launch(
            DiscoveryArgs {
                ascii_names: Some(false),
                ..DiscoveryArgs::default()
            },
            &launch,
        );
        assert!(
            !off.ascii_names,
            "ascii_names: false must override launch --ascii-names"
        );
        let on = merge_launch(
            DiscoveryArgs {
                ascii_names: Some(true),
                ..DiscoveryArgs::default()
            },
            &LaunchDefaults::default(),
        );
        assert!(on.ascii_names);
    }

    #[test]
    fn skills_list_null_ascii_names_is_error() {
        empty_home(|| {
            let resp = call(47, "skills_list", json!({"ascii_names": null}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says ascii_names is boolean; null must not mean omitted: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("\"skills\""),
                "must not return default catalog for null ascii_names: {text}"
            );
        });
    }

    #[test]
    fn tools_list_load_why_describe_error_kind() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(52)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        for name in ["skills_load", "skills_why", "skills_validate"] {
            let tool = tools.iter().find(|t| t["name"] == name).expect(name);
            let desc = tool["description"].as_str().unwrap_or("");
            assert!(
                desc.contains("error_kind plus error"),
                "{name} must name SkillMiss.error as its own key, not a substring of error_kind: {desc}"
            );
            assert!(
                desc.contains("winner_path") && desc.contains("name_collision"),
                "{name} must name SkillMiss.winner_path on name_collision so hosts do not scrape lost to: {desc}"
            );
            assert!(
                desc.contains("path when a skip"),
                "{name} must name SkillMiss.path when a skip is known like CLI why --json: {desc}"
            );
        }
        let load = tools
            .iter()
            .find(|t| t["name"] == "skills_load")
            .expect("skills_load");
        let load_desc = load["description"].as_str().unwrap_or("");
        for field in [
            "argument-hint",
            "when-to-use",
            "triggers",
            "allowed-tools",
            "license",
            "compatibility",
            "metadata",
        ] {
            assert!(
                load_desc.contains(field),
                "skills_load must name envelope field {field} like CLI load --help: {load_desc}"
            );
        }
        assert!(
            load_desc.contains("outline") && load_desc.contains("section"),
            "skills_load must name outline and section like CLI load --help: {load_desc}"
        );
        let props = &load["inputSchema"]["properties"];
        assert_eq!(props["outline"]["type"], "boolean", "{props}");
        assert_eq!(props["section"]["type"], "string", "{props}");
        let outline_desc = props["outline"]["description"].as_str().unwrap_or("");
        assert!(
            outline_desc.contains("heading") && outline_desc.contains("Present null"),
            "outline schema must name heading keys and present-null: {outline_desc}"
        );
        let section_desc = props["section"]["description"].as_str().unwrap_or("");
        assert!(
            section_desc.contains("heading") && section_desc.contains("Does not dump"),
            "section schema must stay envelope-only: {section_desc}"
        );
    }

    #[test]
    fn tools_list_describes_format_and_json_keys() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(54)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        let list = tools
            .iter()
            .find(|t| t["name"] == "skills_list")
            .expect("skills_list");
        let desc = list["description"].as_str().unwrap_or("");
        assert!(
            desc.contains("format") && desc.contains("{ skills, skips }"),
            "skills_list must name format and default json keys like CLI list --json: {desc}"
        );
    }

    #[test]
    fn tools_why_describes_success_keys() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(57)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        let why = tools
            .iter()
            .find(|t| t["name"] == "skills_why")
            .expect("skills_why");
        let desc = why["description"].as_str().unwrap_or("");
        assert!(
            desc.contains("{ loaded, skips, activation }"),
            "skills_why must name WhyReport keys like CLI why --json / list {{ skills, skips }}: {desc}"
        );
        assert!(
            desc.contains("format") && desc.contains("text"),
            "skills_why must name format=text like CLI why (not --json): {desc}"
        );
        let format = &why["inputSchema"]["properties"]["format"];
        assert_eq!(format["type"], "string", "{format}");
        let tokens: Vec<&str> = format["enum"]
            .as_array()
            .expect("enum")
            .iter()
            .map(|v| v.as_str().expect("token"))
            .collect();
        assert_eq!(tokens, ["json", "text"], "{format}");
    }

    #[test]
    fn tools_list_advertises_catalog_context() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(58)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        let list = tools
            .iter()
            .find(|t| t["name"] == "skills_list")
            .expect("skills_list");
        let props = &list["inputSchema"]["properties"];
        let context = &props["context"];
        assert_eq!(context["type"], "string", "{context}");
        let desc = context["description"].as_str().unwrap_or("");
        assert!(
            desc.contains("catalog") && desc.contains("format=catalog"),
            "skills_list context must say it ranks format=catalog like CLI list --context: {desc}"
        );
        let tokens = &props["context_tokens"];
        assert_eq!(tokens["type"], "integer", "{tokens}");
        let tokens_desc = tokens["description"].as_str().unwrap_or("");
        assert!(
            tokens_desc.contains("catalog") && tokens_desc.contains("8000"),
            "skills_list context_tokens must name catalog use and the default: {tokens_desc}"
        );
        // The integer is the model window passed to progressive_budgets.
        // Default 8000 becomes a 300-token body budget and a 250-token
        // catalog budget, not an 8000-token budget.
        assert!(
            tokens_desc.contains("context window"),
            "context_tokens is the model window, not the catalog budget: {tokens_desc}"
        );
        assert!(
            !tokens_desc.to_ascii_lowercase().contains("token budget"),
            "do not call the window a token budget: {tokens_desc}"
        );
        let why = tools
            .iter()
            .find(|t| t["name"] == "skills_why")
            .expect("skills_why");
        let why_tokens = why["inputSchema"]["properties"]["context_tokens"]["description"]
            .as_str()
            .unwrap_or("");
        assert!(
            why_tokens.contains("context window") && why_tokens.contains("8000"),
            "skills_why context_tokens is the same window: {why_tokens}"
        );
        assert!(
            !why_tokens.to_ascii_lowercase().contains("token budget"),
            "do not call the why window a token budget: {why_tokens}"
        );
        let load = tools
            .iter()
            .find(|t| t["name"] == "skills_load")
            .expect("skills_load");
        assert!(
            load["inputSchema"]["properties"].get("context").is_none(),
            "context ranks catalog only; do not advertise it on load: {}",
            load["inputSchema"]["properties"]
        );
    }

    #[test]
    fn tools_list_format_describes_watch_dirs_alias() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(53)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        let list = tools
            .iter()
            .find(|t| t["name"] == "skills_list")
            .expect("skills_list");
        let desc = list["inputSchema"]["properties"]["format"]["description"]
            .as_str()
            .unwrap_or("");
        assert!(
            desc.contains("watch-dirs") && desc.contains("watch_dirs"),
            "skills_list format must name live watch-dirs aliases: {desc}"
        );
    }

    #[test]
    fn tools_list_names_xml_available_skills() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(56)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        let list = tools
            .iter()
            .find(|t| t["name"] == "skills_list")
            .expect("skills_list");
        let desc = list["description"].as_str().unwrap_or("");
        assert!(
            desc.contains("<available_skills>"),
            "skills_list must name xml <available_skills> like json {{ skills, skips }}: {desc}"
        );
    }

    #[test]
    fn tools_list_format_names_json_skills_skips() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(55)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        let list = tools
            .iter()
            .find(|t| t["name"] == "skills_list")
            .expect("skills_list");
        let desc = list["inputSchema"]["properties"]["format"]["description"]
            .as_str()
            .unwrap_or("");
        assert!(
            desc.contains("{ skills, skips }"),
            "skills_list format json must name default keys like CLI list --json; xml already names <available_skills>: {desc}"
        );
        assert!(
            desc.contains("skip\\tkind\\tpath\\tdetail"),
            "skills_list format catalog/xml must name skip TSV like CLI list --format: {desc}"
        );
    }

    #[test]
    fn tools_list_format_names_catalog_omits_disable_model_invocation() {
        // PR 296 filters catalog. tools/list must say so before a host
        // injects format=catalog as a full inventory.
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(59)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        let list = tools
            .iter()
            .find(|t| t["name"] == "skills_list")
            .expect("skills_list");
        let desc = list["inputSchema"]["properties"]["format"]["description"]
            .as_str()
            .unwrap_or("");
        assert!(
            desc.contains("disable_model_invocation") && desc.contains("omits"),
            "skills_list format catalog must name the official client-guide omit like CLI list --format: {desc}"
        );
        let tool_desc = list["description"].as_str().unwrap_or("");
        assert!(
            tool_desc.contains("disable_model_invocation"),
            "skills_list must name the catalog omit so tools/list cannot drift from --help: {tool_desc}"
        );
    }

    #[test]
    fn tools_list_advertises_format_enum() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(50)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        let list = tools
            .iter()
            .find(|t| t["name"] == "skills_list")
            .expect("skills_list");
        let format = &list["inputSchema"]["properties"]["format"];
        assert_eq!(format["type"], "string", "{format}");
        let tokens: Vec<&str> = format["enum"]
            .as_array()
            .expect("enum")
            .iter()
            .map(|v| v.as_str().expect("tok"))
            .collect();
        assert_eq!(
            tokens,
            craftbag::ListFormat::schema_tokens(),
            "skills_list format enum must list canonical tokens and watch aliases: {format}"
        );
        for alias in craftbag::ListFormat::ALIAS_TOKENS {
            assert!(
                tokens.contains(alias),
                "schema enum must accept the alias the description names: {alias} {format}"
            );
        }
    }

    #[test]
    fn tools_list_advertises_vendor_enum() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(51)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        for tool in tools {
            if !is_discover_tool(tool["name"].as_str()) {
                continue;
            }
            let vendor = &tool["inputSchema"]["properties"]["vendor"];
            let tokens: Vec<&str> = vendor["items"]["enum"]
                .as_array()
                .expect("enum")
                .iter()
                .filter_map(|v| v.as_str())
                .collect();
            let expected = craftbag::SkillSource::vendor_schema_tokens();
            assert_eq!(
                tokens,
                expected.iter().map(String::as_str).collect::<Vec<_>>(),
                "{} vendor enum must list lowercase tokens and the leading-dot form: {vendor}",
                tool["name"]
            );
            let desc = vendor["description"].as_str().unwrap_or("");
            for example in json_array_examples(desc) {
                assert!(
                    tokens.contains(&example.as_str()),
                    "{} vendor description example {example:?} must be a schema enum token ({tokens:?}): {desc}",
                    tool["name"]
                );
            }
        }
    }

    fn is_discover_tool(name: Option<&str>) -> bool {
        matches!(name, Some("skills_list" | "skills_load" | "skills_why"))
    }

    /// JSON string arrays in help text (`["claude"]`). Prose aliases stay out.
    fn json_array_examples(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = text;
        while let Some(start) = rest.find('[') {
            let after = &rest[start..];
            let Some(end) = after.find(']') else {
                break;
            };
            let slice = &after[..=end];
            if let Ok(arr) = serde_json::from_str::<Vec<String>>(slice) {
                out.extend(arr);
            }
            rest = &after[end + 1..];
        }
        out
    }

    #[test]
    fn tools_list_advertises_ascii_names() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(48)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        for tool in tools {
            if !is_discover_tool(tool["name"].as_str()) {
                continue;
            }
            let props = &tool["inputSchema"]["properties"];
            assert!(
                props.get("ascii_names").is_some(),
                "{} must advertise ascii_names like CLI --ascii-names: {props}",
                tool["name"]
            );
            assert_eq!(
                props["ascii_names"]["type"], "boolean",
                "{} ascii_names type: {props}",
                tool["name"]
            );
        }
    }

    #[test]
    fn tools_list_advertises_implicit_roots() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(141)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        for tool in tools {
            if !is_discover_tool(tool["name"].as_str()) {
                continue;
            }
            let props = &tool["inputSchema"]["properties"];
            assert!(
                props.get("implicit_roots").is_some(),
                "{} must advertise implicit_roots like CLI --no-implicit-roots: {props}",
                tool["name"]
            );
            assert_eq!(
                props["implicit_roots"]["type"], "boolean",
                "{} implicit_roots type: {props}",
                tool["name"]
            );
            let desc = props["implicit_roots"]["description"]
                .as_str()
                .unwrap_or("");
            assert!(
                desc.contains("Omitted is true"),
                "{} implicit_roots schema must name omitted default true: {desc}",
                tool["name"]
            );
            assert!(
                desc.contains("cwd-to-git .agents"),
                "{} implicit_roots schema must attach .agents to cwd-to-git: {desc}",
                tool["name"]
            );
            // `paths` / `user_dir` also appear as their own properties, so
            // a lone contains would pass if implicit_roots said they do
            // not load.
            assert!(
                desc.contains("extra paths and user_dir still load"),
                "{} implicit_roots schema must say extra paths / user_dir still load (not an inverted sentence): {desc}",
                tool["name"]
            );
        }
    }

    #[test]
    fn skills_list_null_implicit_roots_is_error() {
        empty_home(|| {
            let resp = call(142, "skills_list", json!({"implicit_roots": null}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says implicit_roots is boolean; null must not mean omitted: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("\"skills\""),
                "must not return default catalog for null implicit_roots: {text}"
            );
        });
    }

    #[test]
    fn skills_list_missing_paths_is_unreadable() {
        empty_home(|| {
            let root = tempfile::tempdir().expect("root");
            let missing = root.path().join("no-such-extra");
            let listed = call(
                326,
                "skills_list",
                json!({
                    "paths": [missing.display().to_string()],
                    "implicit_roots": false
                }),
            );
            assert_eq!(
                listed["result"]["isError"],
                false,
                "missing paths is a skip, not a tool error: {}",
                call_text(&listed)
            );
            let text = call_text(&listed);
            let v: serde_json::Value = serde_json::from_str(text).expect("list json");
            assert!(
                v["skills"].as_array().is_some_and(|s| s.is_empty()),
                "missing extra-path must load zero skills: {text}"
            );
            let skips = v["skips"].as_array().expect("skips");
            assert_eq!(
                skips.len(),
                1,
                "missing extra-path must be one skip: {text}"
            );
            assert_eq!(
                skips[0]["kind"], "unreadable",
                "missing extra-path must be unreadable: {text}"
            );
            let detail = skips[0]["detail"].as_str().unwrap_or("");
            assert!(
                detail.contains("path does not exist:"),
                "must name the hole: {detail}"
            );
        });
    }

    #[test]
    fn skills_list_implicit_roots_false_skips_home() {
        let extra = tempfile::tempdir().expect("extra");
        let wanted = extra.path().join("wanted");
        fs::create_dir_all(&wanted).expect("wanted");
        fs::write(
            wanted.join("SKILL.md"),
            "---\nname: wanted\ndescription: from-extra\n---\nFROM_EXTRA\n",
        )
        .expect("write wanted");
        let home = tempfile::tempdir().expect("home");
        let homeskill = home.path().join(".agents").join("skills").join("homeskill");
        fs::create_dir_all(&homeskill).expect("homeskill");
        fs::write(
            homeskill.join("SKILL.md"),
            "---\nname: homeskill\ndescription: from-home\n---\nFROM_HOME\n",
        )
        .expect("write homeskill");
        let listed = craftbag::with_home_override(Some(home.path().to_path_buf()), || {
            call(
                143,
                "skills_list",
                json!({
                    "paths": [extra.path().display().to_string()],
                    "implicit_roots": false
                }),
            )
        });
        let text = call_text(&listed);
        assert!(
            text.contains("wanted"),
            "collection-only list must include extra wanted: {text}"
        );
        assert!(
            !text.contains("homeskill"),
            "collection-only list must omit HOME .agents: {text}"
        );
        let defaulted = craftbag::with_home_override(Some(home.path().to_path_buf()), || {
            call(
                144,
                "skills_list",
                json!({"paths": [extra.path().display().to_string()]}),
            )
        });
        let default_text = call_text(&defaulted);
        assert!(
            default_text.contains("homeskill"),
            "omitted implicit_roots must still load HOME .agents: {default_text}"
        );
    }

    #[test]
    fn tools_list_advertises_disabled() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(145)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        for tool in tools {
            if !is_discover_tool(tool["name"].as_str()) {
                continue;
            }
            let props = &tool["inputSchema"]["properties"];
            assert!(
                props.get("disabled").is_some(),
                "{} must advertise disabled like CLI --disabled: {props}",
                tool["name"]
            );
            assert_eq!(
                props["disabled"]["type"], "array",
                "{} disabled type: {props}",
                tool["name"]
            );
            assert_eq!(
                props["disabled"]["items"]["type"], "string",
                "{} disabled items: {props}",
                tool["name"]
            );
        }
    }

    #[test]
    fn skills_list_null_disabled_is_error() {
        empty_home(|| {
            let resp = call(146, "skills_list", json!({"disabled": null}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says disabled is string array; null must not mean omitted: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("\"skills\""),
                "must not return default catalog for null disabled: {text}"
            );
        });
    }

    #[test]
    fn skills_list_disabled_omits_named_skill() {
        let extra = tempfile::tempdir().expect("extra");
        let keep = extra.path().join("keep");
        fs::create_dir_all(&keep).expect("keep");
        fs::write(
            keep.join("SKILL.md"),
            "---\nname: keep\ndescription: stay\n---\nKEEP\n",
        )
        .expect("write keep");
        let hidden = extra.path().join("hidden");
        fs::create_dir_all(&hidden).expect("hidden");
        fs::write(
            hidden.join("SKILL.md"),
            "---\nname: hidden\ndescription: hide\n---\nHIDDEN\n",
        )
        .expect("write hidden");
        let listed = empty_home(|| {
            call(
                147,
                "skills_list",
                json!({
                    "paths": [extra.path().display().to_string()],
                    "implicit_roots": false,
                    "disabled": ["HIDDEN"]
                }),
            )
        });
        let text = call_text(&listed);
        assert!(
            text.contains("keep"),
            "disabled list must still include keep: {text}"
        );
        assert!(
            !text.contains("hidden"),
            "disabled HIDDEN must hide hidden: {text}"
        );
        let defaulted = empty_home(|| {
            call(
                148,
                "skills_list",
                json!({
                    "paths": [extra.path().display().to_string()],
                    "implicit_roots": false
                }),
            )
        });
        let default_text = call_text(&defaulted);
        assert!(
            default_text.contains("hidden") && default_text.contains("keep"),
            "omitted disabled must still load hidden: {default_text}"
        );
    }

    #[test]
    fn skills_load_disabled_is_unknown() {
        let extra = tempfile::tempdir().expect("extra");
        let hidden = extra.path().join("hidden");
        fs::create_dir_all(&hidden).expect("hidden");
        fs::write(
            hidden.join("SKILL.md"),
            "---\nname: hidden\ndescription: hide\n---\nHIDDEN\n",
        )
        .expect("write hidden");
        let resp = empty_home(|| {
            call(
                149,
                "skills_load",
                json!({
                    "name": "hidden",
                    "paths": [extra.path().display().to_string()],
                    "implicit_roots": false,
                    "disabled": ["hidden"]
                }),
            )
        });
        assert_eq!(resp["result"]["isError"], true, "{}", call_text(&resp));
        assert_eq!(
            resp["result"]["error_kind"],
            "unknown_skill",
            "disabled load must be unknown, not a skip peel: {}",
            call_text(&resp)
        );
    }

    #[test]
    fn tools_list_advertises_ignore() {
        let names = handle(RpcRequest {
            jsonrpc: Some("2.0".into()),
            id: Some(json!(150)),
            method: Some("tools/list".into()),
            params: json!({}),
        })
        .expect("list");
        let tools = names["result"]["tools"].as_array().expect("tools");
        for tool in tools {
            if !is_discover_tool(tool["name"].as_str()) {
                continue;
            }
            let props = &tool["inputSchema"]["properties"];
            assert!(
                props.get("ignore").is_some(),
                "{} must advertise ignore like CLI --ignore: {props}",
                tool["name"]
            );
            assert_eq!(
                props["ignore"]["type"], "array",
                "{} ignore type: {props}",
                tool["name"]
            );
            assert_eq!(
                props["ignore"]["items"]["type"], "string",
                "{} ignore items: {props}",
                tool["name"]
            );
        }
    }

    #[test]
    fn skills_list_null_ignore_is_error() {
        empty_home(|| {
            let resp = call(151, "skills_list", json!({"ignore": null}));
            assert_eq!(
                resp["result"]["isError"],
                true,
                "schema says ignore is string array; null must not mean omitted: {}",
                call_text(&resp)
            );
            let text = call_text(&resp);
            assert!(
                text.contains("invalid type") || text.contains("expected"),
                "error must name the type mismatch: {text}"
            );
            assert!(
                !text.contains("\"skills\""),
                "must not return default catalog for null ignore: {text}"
            );
        });
    }

    #[test]
    fn skills_list_ignore_omits_prefix() {
        let extra = tempfile::tempdir().expect("extra");
        let keep = extra.path().join("keep");
        std::fs::create_dir_all(&keep).expect("keep");
        std::fs::write(
            keep.join("SKILL.md"),
            "---\nname: keep\ndescription: stay\n---\nKEEP\n",
        )
        .expect("write keep");
        let secret = extra.path().join("secret");
        std::fs::create_dir_all(&secret).expect("secret");
        std::fs::write(
            secret.join("SKILL.md"),
            "---\nname: secret\ndescription: hide\n---\nSECRET\n",
        )
        .expect("write secret");
        let listed = empty_home(|| {
            call(
                152,
                "skills_list",
                json!({
                    "paths": [extra.path().display().to_string()],
                    "implicit_roots": false,
                    "ignore": [secret.display().to_string()]
                }),
            )
        });
        let text = call_text(&listed);
        assert!(
            text.contains("keep"),
            "ignore list must still include keep: {text}"
        );
        assert!(
            !text.contains("secret"),
            "ignored prefix must hide secret: {text}"
        );
        let defaulted = empty_home(|| {
            call(
                153,
                "skills_list",
                json!({
                    "paths": [extra.path().display().to_string()],
                    "implicit_roots": false
                }),
            )
        });
        let default_text = call_text(&defaulted);
        assert!(
            default_text.contains("secret") && default_text.contains("keep"),
            "omitted ignore must still load secret: {default_text}"
        );
    }

    #[test]
    fn skills_load_ignore_is_unknown() {
        let extra = tempfile::tempdir().expect("extra");
        let secret = extra.path().join("secret");
        std::fs::create_dir_all(&secret).expect("secret");
        std::fs::write(
            secret.join("SKILL.md"),
            "---\nname: secret\ndescription: hide\n---\nSECRET\n",
        )
        .expect("write secret");
        let resp = empty_home(|| {
            call(
                154,
                "skills_load",
                json!({
                    "name": "secret",
                    "paths": [extra.path().display().to_string()],
                    "implicit_roots": false,
                    "ignore": [secret.display().to_string()]
                }),
            )
        });
        assert_eq!(resp["result"]["isError"], true, "{}", call_text(&resp));
        assert_eq!(
            resp["result"]["error_kind"],
            "unknown_skill",
            "ignored load must be unknown, not a skip peel: {}",
            call_text(&resp)
        );
    }
}
