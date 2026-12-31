# Bline consumer spike

Handoff only. This file does not change Bline. Do not open a Bline
issue from this tree. Do not write under findbug or durable `~/bline`.

## Goal

A later Bline change can path-depend on this crate, compare skip
kinds on one tree, then (if wanted) re-export `Skill` / `SkipKind`.

`load`, `why`, and `validate` already exist here (`craftbag` CLI and
`craftbag-mcp`).

`load` / `why` misses carry a stable `error_kind` so a host can branch
without scraping Display. Unknown is `unknown_skill`. A matching skip
reuses that row's `code` (`parse_error`, `root_file`, …). CLI `why --json` and CLI `load --json`
print `{ "error_kind", "error" }` on stdout and keep the same one-line
text on stderr. A matching skip also peels `path` (the `SKILL.md`).
Unknown omits `path`. A refused `--path` / `paths` or `--user-dir` /
`user_dir` token (whitespace collapse or line separator) peels as
`unreadable` with `path` and a detail that names that flag.
A `name_collision` whose winner stayed loaded is not that miss.
`why --json` stays `{ loaded, skips, activation }` and the skip
field is camelCase `winnerPath`. A SkillMiss peels snake_case
`winner_path` only when it is a miss. `validate` of one file is
not a collision peel. SkillSkip deserialize accepts snake
`winner_path` (serialize still emits `winnerPath`). MCP `skills_load` /
`skills_why` merge a SkillMiss next to `isError` when the call is
a miss (`error_kind`, `error`, `path` when known, and `winner_path`
on that miss) and leave `content[0].text` unchanged (same text as `error`).
`skills_why` default is WhyReport JSON. `format=text` is
`format_why_text` (same rows as CLI why).
Call `unknown_or_skipped_skill` / `WhyReport::unknown_skill_miss` (and
`SkillMiss::is_not_found`) from a path-dep. Do not parse
`unknown skill:` / `skipped skill:`.

CLI `validate` accepts a SKILL.md file or a package directory (joins
`SKILL.md` / `skill.md`, same as extra-path). A collection root with
no package file is unreadable (`directory is not a skill package`),
not a child walk. A package directory that exists but whose
`SKILL.md` cannot be stat'd reports that IO error. It is not
`no SKILL.md`. `validate --json` uses the same peel on a failed
path. A refused validate path (whitespace collapse, line separator, unset
home, or a tilde remainder that would leave home) peels as
`unreadable` with a detail that names `validate` /
`skills_validate`. `~/`, `~\`, and `~//` stay under home, the same
as `--path`. `error_kind` is the skip code (`parse_error`,
`unreadable`, `name_directory_mismatch`). Success prints the
`ValidationReport` (no `error_kind`). Call `ValidationReport::miss`.
Echoed keys and names go through `sanitize_error_token` so stderr
stays one line.
MCP `skills_validate` is the same path plus `strict` (omitted is
false). Success `content[0].text` is that `ValidationReport`. A miss
sets `isError` and peels the same `SkillMiss` next to it.

| Host surface | Miss peel |
|--------------|-----------|
| CLI `why --json` | stdout `{ loaded, skips, activation }` on success; `{ error_kind, error }` on unknown (no `path`); skip rows stay in `skips`; stderr one-line `error` |
| CLI `validate --json` | same peel on failure (`path` is the SKILL.md); success is `ValidationReport` (no `error_kind`) |
| CLI `load --json` | stdout `{ error_kind, error }` on a miss (no `path` on unknown); skip peels `path`; `winner_path` on `name_collision`; stderr one-line `error`; success is `{ name, path, source, text }` and `text` is the envelope |
| MCP `skills_load` / `skills_why` | `SkillMiss.error`, `SkillMiss.error_kind`, and `SkillMiss.path` (when known) next to `isError`; `winner_path` on `name_collision`; `content[0].text` is `error` |
| MCP `skills_validate` | same peel as CLI `validate --json` next to `isError`; success `content[0].text` is `ValidationReport` (no `error_kind`) |

## Path-dep (separate worktree)

Use a Bline worktree that is not findbug and not the durable
`~/bline` install. Example Cargo.toml fragment in that worktree:

```toml
# package name is craftbag; path is a clone of this repo
bline-skills = { path = "/path/to/craftbag", package = "craftbag" }
```

Published crate line is `craftbag = "0.3"`. `craftbag = "0.2"` stays
on 0.2.3. `craftbag = "0.1"` stays on 0.1.2. 0.2.0 is when `discover`
started returning `DiscoveryReport` with no `Result`, and when leftover
`user_dir/skills/SKILL.md` became `root_file`. Path-dep remains valid
for unreleased pins.

## Intended shim

Bline owns host paths. craftbag stays host-neutral.

| Bline input | craftbag `DiscoveryOptions` |
|-------------|-----------------------------|
| `config_dir()/bline/skills` | `user_skills_dir` (`SkillSource::User`) |
| opt-in `.bline/skills` | `vendor_roots` includes `"bline"` |
| extra roots | `paths` (`SkillSource::ExtraPath`) |
| leftover-only collection (`discover_skills(project_dir, dummy_user)`) | `paths = [project_dir]`, `implicit_roots = false` |
| repo `.agents/skills` | walked from cwd when `implicit_roots` is true (no `Project` variant) |

There is no `SkillSource::Project` in v1. Repo-local `.agents/skills`
is `Agents`.

A thin Bline module can re-export `Skill`, `SkipKind`, `DiscoveryReport`,
and `WhyReport` if wire names stay aligned (`camelCase` structs,
`snake_case` skip kinds). Do not require Bline types in this crate.

`SkillSource::as_str()` for extra-path is `extra`. Lib serde still emits
`extraPath`. CLI/MCP list JSON and why JSON `source` use the wire token
(`extra`, `claude`) so they match list XML/TSV. Use
`SkillSource::wire_name()` for a stable display token
and `SkillSource::from_host_token` to accept Bline list / TUI tokens
(`user`, `agents`, `extra` / `extraPath` / `extra_path` / `config`, plus vendor names
`bline` / `claude` / `cursor` / `grok`, or the on-disk form `.claude`).
Vendor spellings match `parse_vendor_roots` (`.Claude` / `Claude` are
`claude`). `project` has no v1 variant. `metadata.origin: community`
loads as `SkillSource::Community` in any ASCII case, from `parse_skill`
and from discover. Hosts do not remap that enum.

CLI `--vendor` and MCP `vendor` reject unknown tokens
(`SkillSource::parse_vendor_roots`). A typo is an error, not an empty
catalog. `extra` is `--path` / `paths`, not a vendor name.

CLI `list --format` uses the same tokens as MCP `skills_list`
(`json`, `xml`, `catalog`, `watch`). `watch-dirs` and `watch_dirs`
are the `--watch-dirs` flag name (same walk). The MCP `format` enum
lists those four tokens and both aliases, so a host that checks
`inputSchema` can send the spellings the description names. The MCP
`vendor` enum lists `bline`, `claude`, `cursor`, `grok` and the
leading-dot forms (`.claude`). Other ASCII case is still folded when
the host does not pre-validate. The older `--json` /
`--xml` / `--catalog` / `--watch-dirs` flags stay. CLI `list --json` / `list --xml`,
MCP `skills_list` (json or xml), and
`why` JSON `loaded` rows include
`description` plus `user_invocable`, `disable_model_invocation`,
`argument_hint`, `when_to_use`, `triggers`, `allowed_tools`, `license`,
`compatibility`, and `metadata` so a host can
build a slash palette, prompt catalog, preview activation triggers, apply
pre-approved tools,
or check license / environment / metadata without re-parsing SKILL.md. Omitted
`argument_hint`, `when_to_use`, `allowed_tools`, `license`, and
`compatibility` are JSON `null` and empty XML tags. Empty `triggers` is
JSON `[]` and an empty XML tag. Empty `metadata` is JSON `{}` and an
empty XML tag. List and why
JSON both serialize `SkillSummary` so those keys cannot drift. A new
`SkillSummary` field must land on list JSON, why JSON, and list XML
(`skill_summary_json_keys_have_list_xml_siblings`). Catalog stays cheap
(name + description, plus `Use when:` when set) and omits
`disable_model_invocation` (official client-guide catalog filter).
JSON, XML, and TSV still list those rows for a slash palette.
CLI `list --catalog` / `--format` help and MCP `skills_list` format
name that omit so a host does not inject catalog as a full inventory.
CLI `list --catalog` /
`--format catalog` and MCP `skills_list` `format=catalog` pass
`--context` / `context` and `--context-tokens` / `context_tokens`
(default 8000) into `format_catalog` so a matching trigger ranks first.
JSON, XML, TSV, and watch stay discover order. CLI `list --catalog` and
`list --xml` print the same `skip\tkind\tpath\tdetail` stderr rows as
default list. Prompt stdout stays skip-free. MCP `skills_list`
`format=catalog` / `format=xml` append those same skip rows after the
prompt fragment (stdio has no stderr). `list --json` keeps skips
in the object. CLI `load` /
MCP `skills_load` is the text envelope, not that JSON object. MCP
`prompts/list` lists the same discovered skills when `user_invocable`
is true (omitted defaults true) and omits `user_invocable: false`.
Each prompt has an optional `args` argument. `prompts/get` returns
one user message whose text is that load envelope. `arguments.args`
is the User arguments string. A non-invocable name is an error.
CLI
`load --help` and MCP `skills_load` name `argument-hint`, `when-to-use`,
`triggers`, `allowed-tools`, `license`, `compatibility`, and `metadata`.
CLI `load` and MCP `skills_load` print `Argument hint: …`,
`When to use: …`, `Triggers: …`, `Allowed tools: …`, `License: …`,
`Compatibility: …`, and `Metadata: …` in the envelope when those frontmatter fields
are set (same text as list/why JSON). Empty `triggers` add no line.
Empty `metadata` adds no line.
Omitted fields add no line. Description, When to use, Triggers, License, Compatibility,
Metadata, Allowed tools, Argument hint, User arguments, and Activate hint fold
Unicode whitespace to spaces so each stays one envelope
line. Leftover implicit package paths in the load envelope (`Skill
package root` and `scripts/` / `references/` / `assets/` dir listings),
list XML `<location>`, and CLI `list --watch-dirs` / MCP
`skills_list format=watch` (`format_watch_dirs`) go through
`sanitize_error_token` like leftover TSV (`evil?root`, em dash to ASCII).
`watch_dirs` PathBufs stay raw for notify. File names still fold Unicode
whitespace so a newline cannot inject a header field. A `scripts/`,
`references/`, or `assets/` directory that exists but cannot be listed
says `(unreadable: …)` and is not called `(empty)`. A path that is a
file, a dangling symbolic link, or a symbolic link loop is not called
`(not present)`. The skill body after `---` keeps
its newlines. Catalog markdown is one list item per skill:
newlines in a literal `|` or folded `>` description or
`when-to-use` become spaces (JSON and XML keep the raw frontmatter; location is sanitized). When `when-to-use` is set, the catalog line appends
`Use when: …`. List XML also emits `<source>` (`agents`, `user`, `extra`,
or the vendor token), matching `SkillSource::as_str`. Keys stay snake_case on those wires (same as frontmatter),
not Skill's camelCase serialize. Skill deserialize also accepts those
snake_case keys so a list/why row is not silently defaulted, and
list/why `source` tokens (`extra`, `claude`) so the row is not
rejected. List/why `path` populates `source_path` (serialize still
omits it). Skill serialize stays `extraPath` / `{vendor:{name}}`.
Omitted flags on old why JSON keep the
pre-90 defaults (`user_invocable` true, `disable_model_invocation`
false). `filter_skills` and `why.activation` share
`SkillSource::empty_triggers_not_always_active` so a new vendor
token cannot inject in one path and report `vendor_empty_triggers`
in the other. Compat vendors (`claude`, `cursor`, `grok`;
`COMPAT_VENDOR_TOKENS`) with empty `triggers` are not
always-active. `bline` vendor, `user`, `agents`, and `extra` still
auto-inject when `triggers` is empty. `disable_model_invocation`
never auto-injects. `user_invocable` is slash-palette only.

Set `DiscoveryOptions.ascii_names` (CLI `--ascii-names`, MCP
`ascii_names`) until Bline chooses Unicode / NFKC as product policy.
Default discover still loads `café` / `перевод`. With the option those
names are a `parse_error` skip (`lowercase alphanumeric and hyphens
only`; the detail names `--ascii-names` / `ascii_names` so a host can
omit the flag). They do not appear in `skills`. The skip is not
`invalid YAML`.

Set `DiscoveryOptions.implicit_roots` to `false` (CLI
`--no-implicit-roots`, MCP `implicit_roots: false`) for leftover
`discover_skills(project_dir, dummy_user)` callers (curator / skill
learn). Extra `paths` and optional `user_skills_dir` still load.
Cwd-to-git `.agents` / vendor trees and `$HOME/.agents` / vendor
trees do not. Omitted MCP `implicit_roots` stays true. Do not fake
an empty `HOME` for that freeze; `with_home_override` does not turn
off the cwd walk. `watch_dirs` uses the same switch.

Set `DiscoveryOptions.disabled` (CLI `--disabled NAME`, MCP
`disabled: ["NAME"]`) to hide skill names without a skip row.
Identity is the same NFKC fold as load / why (`OFF` hides `off`).
Omitted MCP `disabled` is empty. Present `null` is a type error.

Set `DiscoveryOptions.ignore` (CLI `--ignore PATH`, MCP
`ignore: ["PATH"]`) to hide path prefixes without a skip row.
A tilde with unset home, or a remainder that would leave home,
is an unreadable skip whose detail starts with `--ignore:`.
Empty or whitespace-only items are ignored (not cwd). Relative
prefixes join discover cwd (`~` expanded). Omitted MCP `ignore`
is empty. Present `null` is a type error. `watch_dirs` omits the same prefixes
(hosts must not notify-watch a tree discover will not load).

CLI `list --watch-dirs` and MCP `skills_list format=watch` print that
same list (one path per line, leftover implicit roots sanitized like
leftover TSV) without loading SKILL.md. A missing or refused `--path`
or `--user-dir` (not a directory, collapsed token, line separator, or
`~` with `HOME` unset) is not a watch root. The CLI prints that
`skip\tunreadable` row on stderr. MCP appends the same
`skip\tkind\tpath\tdetail` row after the roots. A bad `SKILL.md` inside
a directory that is a watch root is not in those skips, because watch
does not load the file. Implicit missing `.agents/skills` stays silent.
An extra-path
that is a SKILL.md file is listed; a FIFO or other non-file is omitted.
Project, home, vendor, and `user_dir` roots are listed only when they
are directories. A FIFO, socket, device, or regular file at
`.agents/skills` (or the matching vendor / user path) is omitted.
An escaped project or home skills root (symlink out of that walk
root) is omitted, same as discover.

Hot reload should watch `watch_dirs(cwd, opts)`, not a copy of
`walk_cwd_to_git_root`. That list is the same user dir, vendor
`.{name}/skills` trees, cwd-to-git `.agents/skills` roots, and extra
paths that `discover` walks: a named extra-path package is the package
dir only; a collection is `dir` plus `dir/skills`. An extra-path
`SKILL.md` file is listed only when it is a regular file (or a symlink
to one). A FIFO, socket, or device is omitted, same as discover.
Escaped project or home `.agents/skills` / `.{name}/skills` is omitted
(discover does not walk that tree). Escaped or unreadable extra
`skills/` is omitted (discover falls back to `dir/`).

## Compare on one tree

On the same fixture tree (this repo `tests/corpus/` first):

1. `craftbag why --json --path <tree>` (and `--user-dir` / `--vendor`
   as needed).
2. Bline doctor output for the same tree (whatever Bline calls that
   command today).
3. Diff skip `kind` + `winnerPath` + path.

Activation (`why.activation`) is a craftbag doctor. Bline may not have
the same field. Compare skip rows first.

## Skip-kind parity

craftbag v1 `SkipKind` (frozen). Wire names match Bline
`SkillSkipKind` as extracted:

| craftbag | Wire | Bline parity |
|----------|------|--------------|
| `Unreadable` | `unreadable` | IO / symlink escape |
| `ParseError` | `parse_error` | Frontmatter / name rules |
| `NameDirectoryMismatch` | `name_directory_mismatch` | `name` != parent dir |
| `NameCollision` | `name_collision` | first name wins; `winnerPath` set |
| `RootFile` | `root_file` | loose `SKILL.md` in a skills root |

Not skip kinds in v1 (silent or activation-only):

| Name | Where it lives |
|------|----------------|
| `BudgetOmitted` | `why.activation` / `filter_skills` only |
| `Disabled` | `DiscoveryOptions.disabled` (CLI `--disabled`, MCP `disabled`; no skip row) |
| `Ignored` | `DiscoveryOptions.ignore` (CLI `--ignore`, MCP `ignore`; no skip row) |
| `VendorDenylist` | Cursor list is silent |
| `InvocationOff` | `disable_model_invocation` is activation, not a skip |
| `VendorEmptyTriggers` | `why.activation` / `filter_skills` only (`vendor_empty_triggers`) |

Do not add those six as `SkipKind` variants until they have corpus
fixtures.

## Corpus skip-row compare (2026-08-24)

Issue [#54](https://github.com/craftbag/craftbag/issues/54). Isolated
`HOME`. Corpus copied to `/tmp/prove-corpus` so a Bline cwd walk does
not climb the craftbag git root. craftbag: `craftbag why --json`.
Bline: `discover_skills_for_cwd_report` (the doctor skip source).
`bline skills list --json` does not emit skip rows.

| Tree | How | craftbag | Bline | Class |
|------|-----|----------|-------|-------|
| `lowercase-skill-md` | cwd (`.agents/skills`) | load `lc-pack` | load `lc-pack` | match |
| `agentskills/minimal-valid` | extra path | load `minimal-valid` | load `minimal-valid` | match |
| `agentskills/package-full` | extra path | load `package-full` | load `package-full` | match |
| `agentskills/name-mismatch` | extra path | skip `name_directory_mismatch` `good-name` | same kind, name, path | match |
| `agentskills/invalid-name` | extra path | skip `parse_error` name `Bad_Name` | same kind; `name` is null; detail is ASCII-only | expected (peek + name policy wording) |
| `root-file` | extra path as package dir | skip `name_directory_mismatch` `loose` | same | expected (this extra path is a package, not a skills-root loose file) |
| `collision/a` + `collision/b` | two extra paths | load `a/foo`; skip `name_collision` `b/foo` `winnerPath`=`a/foo` | same | match |
| `incumbent/claude-project` | cwd + `--vendor claude` | load `pdf-helper` source vendor claude | load `pdf-helper` | expected (source wire: vendor vs Claude) |
| `incumbent/claude-user` | `HOME` + `--vendor claude` | load `home-note` from `~/.claude/skills` | load `home-note` | expected (source wire: vendor vs Claude) |
| `incumbent/vercel-npx` | extra path | load `deploy-hint` via `skills/` | load `deploy-hint` via `skills/` | match |
| `incumbent/vercel-npx/skills` | extra path is the `skills/` collection | load `deploy-hint` | load `deploy-hint` | match |
| `incumbent/cursor-project` | cwd + `--vendor cursor` | load `create-rule` source vendor cursor | not compared | craftbag prove |
| `incumbent/cursor-user` | `HOME` + `--vendor cursor` | load `home-rule` from `~/.cursor/skills` | not compared | craftbag prove |
| `incumbent/grok-project` | cwd + `--vendor grok` | load `project-grok` source vendor grok | not compared | craftbag prove |
| `incumbent/grok-user` | `HOME` + `--vendor grok` | load `home-grok` from `~/.grok/skills` | not compared | craftbag prove |
| `incumbent/bline-project` | cwd + `--vendor bline` | load `project-bline` source vendor bline | not compared (Bline walks `.bline` always) | craftbag prove |
| `leftover/empty-nested-skills` | extra path + `--no-implicit-roots` | load `wanted` next to empty `skills/` | not compared | leftover analog of #223 |
| `leftover/skills-named-package` | extra path + `--no-implicit-roots` | load `skills` and `wanted`; omit nested `evil` | not compared | leftover analog of #229 |

`--path` on a project root (`lowercase-skill-md`) does not walk
`.agents/skills` (extra-path package/collection rules). Bline cwd
walk does. The compare used cwd for that tree.

Unexpected skip-kind or `winnerPath` mismatches: none.

## Out of scope here

- Editing Bline source.
- Bline path-dep (blineai/bline issue 3497).
- crates.io publish.
- MCP Registry / Smithery listings.
