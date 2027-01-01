# Craftbag

Discover, list, load, and explain Agent Skills (`SKILL.md`) for CLI and MCP hosts.

[![CI](https://github.com/craftbag/craftbag/actions/workflows/ci.yml/badge.svg)](https://github.com/craftbag/craftbag/actions/workflows/ci.yml)
[![Security](https://github.com/craftbag/craftbag/actions/workflows/security.yml/badge.svg)](https://github.com/craftbag/craftbag/actions/workflows/security.yml)
[![crates.io](https://img.shields.io/crates/v/craftbag?logo=rust)](https://crates.io/crates/craftbag)
[![docs.rs](https://img.shields.io/docsrs/craftbag?logo=docs.rs)](https://docs.rs/craftbag)
[![License](https://img.shields.io/badge/license-Apache--2.0%20OR%20MIT-blue.svg)](LICENSE)

[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/14274/badge)](https://www.bestpractices.dev/projects/14274)
[![OpenSSF Scorecard](https://api.securityscorecards.dev/projects/github.com/craftbag/craftbag/badge)](https://securityscorecards.dev/viewer/?uri=github.com/craftbag/craftbag)
[![FOSSA Status](https://app.fossa.com/api/projects/custom%2B62586%2Fgithub.com%2Fcraftbag%2Fcraftbag.svg?type=shield&issueType=license)](https://app.fossa.com/projects/custom%2B62586%2Fgithub.com%2Fcraftbag%2Fcraftbag?ref=badge_shield&issueType=license)
[![Release](https://img.shields.io/github/v/release/craftbag/craftbag?logo=github&sort=semver)](https://github.com/craftbag/craftbag/releases/latest)

## What it does

Craftbag walks project and home skill trees (`.agents`, plus optional vendor trees for Claude, Cursor, Grok, and Bline). It reads the skill folders already on disk. A registry is how you download a skill. Craftbag is how you list, check, and explain that copy. It then:

- catalogs skills (`list`)
- prints one skill body (`load`), or heading keys / one heading (`load --outline`, `load --section KEY`)
- explains why a skill would activate (`why`)
- checks a package (`validate`)

The same operations exist over MCP stdio (`skills_list`, `skills_load`, `skills_why`, `skills_validate`). Hosts can filter, rank, and load skills without taking a dependency on any one agent product.

`.agents/skills` is the shared folder. Claude Code reads `.claude/skills` and does not read `.agents/skills`. Cursor also has `.cursor/skills`. Grok has `.grok/skills`. Bline has `.bline/skills`. Those four stay out of the walk until you pass `--vendor`.

## Install

macOS and Linux (Homebrew):

```bash
brew install craftbag/tap/craftbag
```

Windows (Scoop):

```powershell
scoop bucket add craftbag https://github.com/craftbag/scoop-bucket
scoop install craftbag/craftbag
```

Both commands install `craftbag` and `craftbag-mcp`. The MCP host then runs `craftbag-mcp` (on macOS GUI apps, use the full path if `PATH` is empty: `/opt/homebrew/bin/craftbag-mcp`).

From a Rust toolchain (crates.io):

```bash
cargo install --locked craftbag-cli
cargo install --locked craftbag-mcp
```

The library dependency and an install from the git tip are in [Library](#library).

## Getting started

Default `list` walks cwd-to-git `.agents/skills` and `$HOME/.agents/skills`. In a project that already has skills there:

```bash
craftbag list --catalog
craftbag load NAME
craftbag why sql-format --context "format this SQL"
craftbag validate ./path/to/my-skill
```

A skill in that folder with no `triggers` is always active. For one named `sql-format` whose description is "Formats SQL queries", that `why` command prints a `loaded` row (the name and the path), then:

```
activation	sql-format	injected	selected for auto-inject; description shares no words with the context
```

That is the usual reason Claude Code never picks the skill: it chooses from the description, and the description says what the skill does but not when to use it.

`user-invocable: false` only hides the slash command. The skill can still be selected. The activation detail says so.

`validate` takes the package directory that contains `SKILL.md`. `validate --strict` rejects unknown frontmatter keys. Without that flag, unknown keys stay so a host extension still loads. An underscore alias still validates, and the next line names the hyphen key Claude Code reads. `skill.md` still validates, and the next line names the file Claude Code looks for. The first line stays `ok` plus the name. For a package named `demo` whose file is `skill.md` and whose key is `allowed_tools`, that command prints:

```
ok	demo
key allowed_tools is accepted here; Claude Code reads allowed-tools
loaded skill.md; Claude Code looks for SKILL.md
```

Claude, Cursor, Grok, or Bline trees are opt-in. The same three commands with the flag:

```bash
craftbag list --vendor claude --catalog
craftbag load NAME --vendor claude
craftbag why NAME --vendor claude --context "format this SQL"
```

A Claude, Cursor, or Grok skill with no triggers is not injected. For one named `sql-format` whose description is "Formats SQL queries", that `why` command prints:

```
activation	sql-format	vendor_empty_triggers	vendor source with empty triggers is not always-active; description shares no words with the context
```

When `.cursor/skills` (or the matching directory for another vendor) is present and that vendor is off, an empty `list` prints `hint: .cursor/skills is present; pass --vendor cursor`. An unknown `why` or `load` name prints the same hint.

This clone has no project `.agents`. When the `.agents` directories are absent, `craftbag list` exits 0 and says no skills were found. `craftbag new NAME` writes `.agents/skills/NAME/SKILL.md` with a matching name and a placeholder description. Point `--path` at the demo tree (same catalog as the demo GIF):

```bash
git clone https://github.com/craftbag/craftbag
cd craftbag
craftbag list --no-implicit-roots --path demo/workspace/.agents/skills --catalog
craftbag load review-pr --no-implicit-roots --path demo/workspace/.agents/skills
craftbag load review-pr --no-implicit-roots --path demo/workspace/.agents/skills --outline
craftbag load review-pr --no-implicit-roots --path demo/workspace/.agents/skills --section review-a-pull-request
craftbag why review-pr --no-implicit-roots --path demo/workspace/.agents/skills --context review
craftbag why review-pr --no-implicit-roots --path demo/workspace/.agents/skills --context "write a poem"
craftbag validate demo/workspace/.agents/skills/review-pr
```

`review-pr` lists triggers `review` and `pull request`. Each `why` command prints a `loaded` row, then one activation line. `--context review` prints:

```
activation	review-pr	injected	selected for auto-inject
```

`--context "write a poem"` prints:

```
activation	review-pr	no_trigger_match	no trigger matched the context
```

`--section review-a-pull-request` passes the outline key. `--outline` prints that key before the heading `Review a pull request`. `validate` on `demo/workspace/.agents/skills/review-pr` checks that package and prints `ok	review-pr`. The collection folder `demo/workspace/.agents/skills` has no `SKILL.md` of its own, so `validate` on it exits 1 with `directory is not a skill package (no SKILL.md)`. `list --path` on that folder still lists the packages inside it.

`--path`, `--user-dir`, `--ignore`, and `validate` expand `~/` and `~\` themselves, because MCP and a quoted command have no shell. `~//name` and `~\\name` stay under your home directory, the same as `~/name`. A remainder that would replace your home directory is refused. That is an absolute path, a Windows drive written with a backslash such as `C:\Windows`, or a `..` that climbs past home (`~/../../Windows`). A parent that stays inside home still loads. A path that is not there is an unreadable skip and says the path does not exist. A symlink whose target is gone says dangling symlink. Explicit `/` and `/..` are roots you named. A padded `..` that collapses to `/`, such as `/tmp/ ..`, is refused.

If `craftbag` is not on `PATH` yet, `cargo build -p craftbag-cli --locked` and use `./target/debug/craftbag` in those commands.

## Demo

![Craftbag catalog and load](demo/demo.gif)

## MCP

`craftbag-mcp` speaks JSON-RPC on stdio. Tools: `skills_list`, `skills_load`, `skills_why`, `skills_validate`. `prompts/list` and `prompts/get` expose skills whose `user_invocable` is true (the default) as MCP prompts. `prompts/get` returns the same text envelope as `load`. After `brew install` or `scoop install`, `craftbag-mcp --help` names the tools. A request with `"id": null` is answered with that id. A message that omits `id` is a notification and gets no response.

Claude Desktop (`claude_desktop_config.json`) and other hosts that take a stdio command:

```json
{
  "mcpServers": {
    "craftbag": {
      "command": "craftbag-mcp",
      "args": ["--vendor", "claude"]
    }
  }
}
```

Launch `--path`, `--vendor`, `--user-dir`, and `--no-implicit-roots` are the walk when a tool call omits that field. The host cwd is still the implicit walk root unless you pass `--no-implicit-roots`. `skills_load` accepts `outline` and `section` (same as `load --outline` / `--section KEY`).

## Library

```bash
cargo add craftbag
```

`cargo add` writes the current crates.io release into `Cargo.toml`.

From git (unreleased tip):

```bash
cargo install --locked --git https://github.com/craftbag/craftbag craftbag-cli
cargo install --locked --git https://github.com/craftbag/craftbag craftbag-mcp
```

MSRV is 1.85.

```rust
use craftbag::{discover, DiscoveryOptions};

fn main() -> std::io::Result<()> {
    let cwd = std::env::current_dir()?;
    let report = discover(&cwd, &DiscoveryOptions::default());
    for skill in &report.skills {
        println!("{} {}", skill.name, skill.description);
    }
    Ok(())
}
```

`implicit_roots` is on by default (cwd-to-git `.agents` and `$HOME/.agents`). Set it to `false` and put collection roots in `paths` for leftover-only hosts. `format_load_view` can print an outline or one heading instead of the whole body. `parse_skill` sets `SkillSource::Community` when `metadata.origin` is `community` in any ASCII case. `write_skill_package_with` writes the other frontmatter fields. `None` keeps the previous value on replace. The field list is on [docs.rs](https://docs.rs/craftbag).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security reports go to [SECURITY.md](SECURITY.md). Roadmap and governance are in [ROADMAP.md](ROADMAP.md) and [GOVERNANCE.md](GOVERNANCE.md).

## License

Apache-2.0 or MIT. You may choose either. See `LICENSE` and `LICENSE-APACHE`.
