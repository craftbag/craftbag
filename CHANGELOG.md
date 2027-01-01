# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.10.1](https://github.com/craftbag/craftbag/compare/v0.10.0...v0.10.1) (2027-01-01)


### Bug Fixes

* **why:** do not claim auto-inject continued on a blocked row ([#541](https://github.com/craftbag/craftbag/issues/541)) ([c509afa](https://github.com/craftbag/craftbag/commit/c509afa91e6822614521b1c0f000b112474431c4))
* **why:** name a quiet description on a vendor empty-trigger skill ([#539](https://github.com/craftbag/craftbag/issues/539)) ([abd13cc](https://github.com/craftbag/craftbag/commit/abd13ccda1eea3b8da9dcce7e33ffc875e2f5904))

## [0.10.0](https://github.com/craftbag/craftbag/compare/v0.9.0...v0.10.0) (2027-01-01)


### Bug Fixes

* **cli:** hint a disabled vendor when why or load misses a name ([#536](https://github.com/craftbag/craftbag/issues/536)) ([fb2a621](https://github.com/craftbag/craftbag/commit/fb2a621bee2ab6042db6713ce97328e874de6db2))
* **skill:** round-trip writes and explain silent skill misses ([#533](https://github.com/craftbag/craftbag/issues/533)) ([14bac96](https://github.com/craftbag/craftbag/commit/14bac968e15b7a41f6228d68d7af42ccefe244ea))


### Miscellaneous Chores

* release 0.10.0 ([#538](https://github.com/craftbag/craftbag/issues/538)) ([d162674](https://github.com/craftbag/craftbag/commit/d162674b85d68e264e4762e5f07c5fab20b6b0cd))

## [0.9.0](https://github.com/craftbag/craftbag/compare/v0.8.0...v0.9.0) (2026-12-31)


### Features

* **skill:** edit frontmatter from the parsed document ([#523](https://github.com/craftbag/craftbag/issues/523)) ([50e6c42](https://github.com/craftbag/craftbag/commit/50e6c424cf48f3c24bcae3344430da8e94d4e9e1)), refs [#513](https://github.com/craftbag/craftbag/issues/513) [#514](https://github.com/craftbag/craftbag/issues/514) [#515](https://github.com/craftbag/craftbag/issues/515) [#516](https://github.com/craftbag/craftbag/issues/516) [#517](https://github.com/craftbag/craftbag/issues/517) [#518](https://github.com/craftbag/craftbag/issues/518) [#519](https://github.com/craftbag/craftbag/issues/519) [#520](https://github.com/craftbag/craftbag/issues/520) [#521](https://github.com/craftbag/craftbag/issues/521) [#522](https://github.com/craftbag/craftbag/issues/522)


### Bug Fixes

* **skill:** round-trip empty scalars, metadata maps, preamble, and trigger blocks ([#526](https://github.com/craftbag/craftbag/issues/526)) ([572df0e](https://github.com/craftbag/craftbag/commit/572df0e2f4f6e8dff4907cde392fe84c5c61b3c8))

## [0.8.0](https://github.com/craftbag/craftbag/compare/v0.7.0...v0.8.0) (2026-12-31)


### Features

* **skill:** add a missing heading and keep an indented fence ([#508](https://github.com/craftbag/craftbag/issues/508)) ([80f395e](https://github.com/craftbag/craftbag/commit/80f395e251ace5e794c672f30e0dcfffc2ab5db3))


### Bug Fixes

* **discover:** load user-dir aliases that stay under home ([#510](https://github.com/craftbag/craftbag/issues/510)) ([7507c81](https://github.com/craftbag/craftbag/commit/7507c810582ae978f5bd804fe08dfda61c042621))
* **discover:** omit the Windows verbatim prefix on implicit paths ([#511](https://github.com/craftbag/craftbag/issues/511)) ([3b8b58d](https://github.com/craftbag/craftbag/commit/3b8b58dd86405ba96f4ba9682ad545d5cf11d917))
* **write:** keep SKILL.md when a replace cannot read it ([#512](https://github.com/craftbag/craftbag/issues/512)) ([29b9663](https://github.com/craftbag/craftbag/commit/29b96634ec8e922b4f0380769b27722b15e55857))

## [0.7.0](https://github.com/craftbag/craftbag/compare/v0.6.0...v0.7.0) (2026-12-13)


### Features

* **skill:** keep unset replace fields and set invocation flags ([#496](https://github.com/craftbag/craftbag/issues/496)) ([3da4b34](https://github.com/craftbag/craftbag/commit/3da4b341653b624e9de5ed4768caf01ef74d9fcb)), closes [#491](https://github.com/craftbag/craftbag/issues/491) [#492](https://github.com/craftbag/craftbag/issues/492)
* **skill:** limit fields, write triggers, and edit one section ([#498](https://github.com/craftbag/craftbag/issues/498)) ([2defcaf](https://github.com/craftbag/craftbag/commit/2defcafd35040d30715fe1d45910eba903d9b9a8)), closes [#493](https://github.com/craftbag/craftbag/issues/493) [#494](https://github.com/craftbag/craftbag/issues/494) [#495](https://github.com/craftbag/craftbag/issues/495)


### Bug Fixes

* **skill:** quote scalars, keep empty triggers, and honor fences ([#503](https://github.com/craftbag/craftbag/issues/503)) ([cee6d92](https://github.com/craftbag/craftbag/commit/cee6d92f25074744184bf54ded4853b2fd40fa0b)), closes [#499](https://github.com/craftbag/craftbag/issues/499) [#500](https://github.com/craftbag/craftbag/issues/500) [#501](https://github.com/craftbag/craftbag/issues/501) [#502](https://github.com/craftbag/craftbag/issues/502)

## [0.6.0](https://github.com/craftbag/craftbag/compare/v0.5.0...v0.6.0) (2026-12-12)


### Features

* **skill:** replace a package and quote one field ([#487](https://github.com/craftbag/craftbag/issues/487)) ([f898f1d](https://github.com/craftbag/craftbag/commit/f898f1dce4cabeff57be03bcc8e145cf319e1436))
* **skill:** set one key inside a metadata map ([#490](https://github.com/craftbag/craftbag/issues/490)) ([faabfcf](https://github.com/craftbag/craftbag/commit/faabfcf2307c0fbb96103e9292c7a342ccfc1566))

## [0.5.0](https://github.com/craftbag/craftbag/compare/v0.4.0...v0.5.0) (2026-12-11)


### Features

* **skill:** write a host body and refuse an NFKC sibling ([#481](https://github.com/craftbag/craftbag/issues/481)) ([c7d1195](https://github.com/craftbag/craftbag/commit/c7d11950e9a7268596014f989f528361af1ab894))

## [0.4.0](https://github.com/craftbag/craftbag/compare/v0.3.6...v0.4.0) (2026-12-11)


### Features

* **skill:** map titles, quote package writes, and keep YAML and NFKC names ([#475](https://github.com/craftbag/craftbag/issues/475)) ([7eb78dc](https://github.com/craftbag/craftbag/commit/7eb78dc4fb95df83ceb3a49d1482f5e2be4f433f))


### Bug Fixes

* **skill:** refuse an empty NFKC directory and quote cut descriptions ([#477](https://github.com/craftbag/craftbag/issues/477)) ([ab87aed](https://github.com/craftbag/craftbag/commit/ab87aed14a960d272dd66e74e80a115273dab9bb))

## [0.3.6](https://github.com/craftbag/craftbag/compare/v0.3.5...v0.3.6) (2026-12-10)


### Bug Fixes

* keep proptest below 1.12 on the 1.85 MSRV ([#470](https://github.com/craftbag/craftbag/issues/470)) ([aef600f](https://github.com/craftbag/craftbag/commit/aef600f68cf5ff0bb2986fa12483dff8090eb5e7))
* load a metadata block header on the next line ([#466](https://github.com/craftbag/craftbag/issues/466)) ([080f5c4](https://github.com/craftbag/craftbag/commit/080f5c4faa589a8aff0388e668bbf651e83c5575))
* name SKILL.md when craftbag new cannot create it ([#469](https://github.com/craftbag/craftbag/issues/469)) ([ae1c0b0](https://github.com/craftbag/craftbag/commit/ae1c0b0da2cef37b8f4f3acb171959fe74dcdb40))
* name validate targets and hint a close frontmatter key ([#468](https://github.com/craftbag/craftbag/issues/468)) ([e651daf](https://github.com/craftbag/craftbag/commit/e651daf69f0d12b7a0e0e66c79f303e129a1a681))
* upgrade serde_json to 1.0.157 and stop grep -q pipes ([#464](https://github.com/craftbag/craftbag/issues/464)) ([c372e04](https://github.com/craftbag/craftbag/commit/c372e04d86503fdc471576df4f24d3ab13104dfb))

## [0.3.5](https://github.com/craftbag/craftbag/compare/v0.3.4...v0.3.5) (2026-11-25)


### Bug Fixes

* load metadata block scalars as text ([#457](https://github.com/craftbag/craftbag/issues/457)) ([6b995a7](https://github.com/craftbag/craftbag/commit/6b995a74de3a8739e3a6dc4bfd00c76056e3287d))
* reject a block header that shares its line with text ([#459](https://github.com/craftbag/craftbag/issues/459)) ([449363b](https://github.com/craftbag/craftbag/commit/449363bcd97540d86a7aa7987d8ec0320dad02c9))

## [0.3.4](https://github.com/craftbag/craftbag/compare/v0.3.3...v0.3.4) (2026-11-23)


### Bug Fixes

* tell optional string fields to quote a boolean word ([#453](https://github.com/craftbag/craftbag/issues/453)) ([395cc2a](https://github.com/craftbag/craftbag/commit/395cc2a7c532ea204f1ed81487fb320f7e7b8fd3))

## [0.3.3](https://github.com/craftbag/craftbag/compare/v0.3.2...v0.3.3) (2026-11-22)


### Bug Fixes

* pin the library install line at 0.3 ([#451](https://github.com/craftbag/craftbag/issues/451)) ([124cc2a](https://github.com/craftbag/craftbag/commit/124cc2adaed7b783a9192a9c5a94562d37055dfc))
* refuse a tilde parent hidden by a backslash name ([#450](https://github.com/craftbag/craftbag/issues/450)) ([da04071](https://github.com/craftbag/craftbag/commit/da04071d718db859523004e0910463af2d4741e9))
* refuse a tilde path that climbs out of home ([#447](https://github.com/craftbag/craftbag/issues/447)) ([656b3d9](https://github.com/craftbag/craftbag/commit/656b3d99a6b7f6d79792365e5399cf89df9cd2bb)), closes [#446](https://github.com/craftbag/craftbag/issues/446)
* say a tilde parent that climbs past home is refused ([#449](https://github.com/craftbag/craftbag/issues/449)) ([011dbae](https://github.com/craftbag/craftbag/commit/011dbae7263e8fa28d0d9150f05d4b789ad1b1ed))

## [0.3.2](https://github.com/craftbag/craftbag/compare/v0.3.1...v0.3.2) (2026-11-20)


### Bug Fixes

* expand a Windows backslash tilde path ([#442](https://github.com/craftbag/craftbag/issues/442)) ([4d93578](https://github.com/craftbag/craftbag/commit/4d93578034c6a563f4790e28c309e856f446b638)), closes [#435](https://github.com/craftbag/craftbag/issues/435)
* expand validate tilde paths and bump rustix ([#444](https://github.com/craftbag/craftbag/issues/444)) ([4cd5433](https://github.com/craftbag/craftbag/commit/4cd543344dfb7c5f6a1473a174207d1102dbf5c3))

## [0.3.1](https://github.com/craftbag/craftbag/compare/v0.3.0...v0.3.1) (2026-10-21)


### Bug Fixes

* keep host paths and MCP replies on the contract the host named ([#434](https://github.com/craftbag/craftbag/issues/434)) ([137adab](https://github.com/craftbag/craftbag/commit/137adab4da4781ca797f3230aa0b5ea36356d995))
* quote YAML 1.1 boolean letters y and n ([#431](https://github.com/craftbag/craftbag/issues/431)) ([dba5ef3](https://github.com/craftbag/craftbag/commit/dba5ef3498ad891b18a45effaa8bf13746a84c42))

## [0.3.0](https://github.com/craftbag/craftbag/compare/v0.2.3...v0.3.0) (2026-10-18)


### Features

* add a skill scaffold and MCP prompts ([#425](https://github.com/craftbag/craftbag/issues/425)) ([595d6a6](https://github.com/craftbag/craftbag/commit/595d6a6830e8230affe0d484714c719b2620d05c))


### Bug Fixes

* do not call a file or symlink package dir missing ([#428](https://github.com/craftbag/craftbag/issues/428)) ([477637b](https://github.com/craftbag/craftbag/commit/477637b67a77164a155f48918a3a697808472c5e))
* hint --vendor when a vendor skills directory exists ([#423](https://github.com/craftbag/craftbag/issues/423)) ([dcc91d7](https://github.com/craftbag/craftbag/commit/dcc91d79cef410210f5b1eb65587c5ca2744673f))
* name the file that blocks craftbag new ([#427](https://github.com/craftbag/craftbag/issues/427)) ([62af045](https://github.com/craftbag/craftbag/commit/62af0459ec8b6c2342db7c109ad68f75b9c1dc8e))
* refuse craftbag new through an outside package symlink ([#429](https://github.com/craftbag/craftbag/issues/429)) ([926053e](https://github.com/craftbag/craftbag/commit/926053e6ada59c75368971388786bab3f3e7ec08))
* report a missing path from list --watch-dirs ([#422](https://github.com/craftbag/craftbag/issues/422)) ([ad1191b](https://github.com/craftbag/craftbag/commit/ad1191b086095193bd95c2ece2ed5726d61bd2d1))
* say to quote a YAML boolean used as a skill name ([#420](https://github.com/craftbag/craftbag/issues/420)) ([494166d](https://github.com/craftbag/craftbag/commit/494166d75d6aab9e90250a87aa3ace849acfa5e9))
* say when a package directory cannot be read ([#426](https://github.com/craftbag/craftbag/issues/426)) ([11ed2ed](https://github.com/craftbag/craftbag/commit/11ed2ed41279e8ba3abb0811fad6e2ff38cdbe16))

## [0.2.3](https://github.com/craftbag/craftbag/compare/v0.2.2...v0.2.3) (2026-10-05)


### Bug Fixes

* call context_tokens a context window in the MCP schema ([#411](https://github.com/craftbag/craftbag/issues/411)) ([9a1d675](https://github.com/craftbag/craftbag/commit/9a1d675e5fcb0520053174dd16733ec57e136156))
* count skill body tokens in characters ([#410](https://github.com/craftbag/craftbag/issues/410)) ([60c744f](https://github.com/craftbag/craftbag/commit/60c744f22e3d9649b868948905313466d39ac1cb))
* do not report one skill file as a name collision with itself ([#412](https://github.com/craftbag/craftbag/issues/412)) ([63b6731](https://github.com/craftbag/craftbag/commit/63b673175cd8a9a04c2891d48b40face981a1a0e))
* keep HostTokenField compatible with 0.2.2 ([#414](https://github.com/craftbag/craftbag/issues/414)) ([acf510e](https://github.com/craftbag/craftbag/commit/acf510e76ddaf52acbf353f8ce57f9e18361ebda))
* match multi-word triggers across hyphen and underscore ([#413](https://github.com/craftbag/craftbag/issues/413)) ([ac6ac0f](https://github.com/craftbag/craftbag/commit/ac6ac0f685d7610a6545ea7d596527bcd6fa963f))
* rank skill names on word boundaries ([#408](https://github.com/craftbag/craftbag/issues/408)) ([6482c4e](https://github.com/craftbag/craftbag/commit/6482c4ea482d52ad2b5a89c8b75997db5867a51f))
* reject YAML booleans and nested maps on string fields ([#406](https://github.com/craftbag/craftbag/issues/406)) ([737b963](https://github.com/craftbag/craftbag/commit/737b96324d0b0449a8a16ade3c445943188a0b91)), closes [#404](https://github.com/craftbag/craftbag/issues/404) [#405](https://github.com/craftbag/craftbag/issues/405)
* strict unknown keys are not invalid YAML ([#409](https://github.com/craftbag/craftbag/issues/409)) ([238a208](https://github.com/craftbag/craftbag/commit/238a208c9535b352baa50c38f8696acea7937b25))

## [0.2.2](https://github.com/craftbag/craftbag/compare/v0.2.1...v0.2.2) (2026-10-04)


### Bug Fixes

* accept hyphenated load args and report dangling skill links ([#397](https://github.com/craftbag/craftbag/issues/397)) ([aadae68](https://github.com/craftbag/craftbag/commit/aadae6822198074621c0d183deb79a3d0d067eda))
* accept validate . and SKILL.md inside the package ([#399](https://github.com/craftbag/craftbag/issues/399)) ([f3a8ff1](https://github.com/craftbag/craftbag/commit/f3a8ff1b8d0f0859459ff490a25eb8e5fdbe60e8))
* find skills from inside .agents when there is no git repo ([#400](https://github.com/craftbag/craftbag/issues/400)) ([8fcb9da](https://github.com/craftbag/craftbag/commit/8fcb9da13ae33f634729cbe9c58081e383467855))
* keep a comma inside a quoted trigger scalar ([#403](https://github.com/craftbag/craftbag/issues/403)) ([5af30d9](https://github.com/craftbag/craftbag/commit/5af30d959311a3f85315afb7e9b1595f575574da))
* omit unquoted null and reject flow on optional frontmatter ([#396](https://github.com/craftbag/craftbag/issues/396)) ([ea02fc9](https://github.com/craftbag/craftbag/commit/ea02fc997b2017d7529f56a891e955252d913ed5))
* reject a nested flow map stored as metadata text ([#402](https://github.com/craftbag/craftbag/issues/402)) ([a197f7f](https://github.com/craftbag/craftbag/commit/a197f7fb49be95a91cdf554cb61f5f2049a9c0ba))
* reject nested metadata instead of flattening it ([#401](https://github.com/craftbag/craftbag/issues/401)) ([1c27b81](https://github.com/craftbag/craftbag/commit/1c27b81f05c5150be4a0f52f401bdcd7e5ad69f1))
* reject null, flow, and delayed description lists ([#394](https://github.com/craftbag/craftbag/issues/394)) ([9f9195d](https://github.com/craftbag/craftbag/commit/9f9195d886ff0189665a136de63290500af4f6f3))
* treat empty frontmatter fences as a missing name ([#398](https://github.com/craftbag/craftbag/issues/398)) ([25db518](https://github.com/craftbag/craftbag/commit/25db5183edc29395c1a792968afa5a7d694d7d0d))

## [0.2.1](https://github.com/craftbag/craftbag/compare/v0.2.0...v0.2.1) (2026-10-04)


### Bug Fixes

* name a description list item that contains a colon ([#388](https://github.com/craftbag/craftbag/issues/388)) ([529b322](https://github.com/craftbag/craftbag/commit/529b3226b0361a7c84cea0f817400614b8c7524a))
* report a description list as invalid YAML ([#380](https://github.com/craftbag/craftbag/issues/380)) ([e3a1dc5](https://github.com/craftbag/craftbag/commit/e3a1dc5f82cc934ad6c2b50123ffc2da901641ee))

## [Unreleased]

## [0.2.0] - 2026-09-11

`load --json` and `why` misses match the rest of the CLI, leftover
user-dir files no longer look like a skill named `skills`, and library
`discover` returns the report directly.

### Breaking

- **`discover` returns `DiscoveryReport`.** On 0.1.2 it returned
  `Result<DiscoveryReport, Error>`. The walk does not fail that way,
  so drop `?` (or the `Ok` match) and use the report ([#368](https://github.com/craftbag/craftbag/pull/368)).

  ```rust
  let report = craftbag::discover(&cwd, &opts);
  ```

### Fixed

- **`craftbag load --json` printed the envelope, not JSON.** Success
  is now an object with `name`, `path`, `source`, and `text` ([#368](https://github.com/craftbag/craftbag/pull/368)).
- **`why NAME` missed with exit 1.** A missing skill now exits 2,
  same as `load`. Flag and tool errors stay 1 ([#368](https://github.com/craftbag/craftbag/pull/368)).
- **Empty `list` / `why` printed nothing.** Stderr now says which
  roots were watched. Stdout stays empty. Exit stays 0 ([#368](https://github.com/craftbag/craftbag/pull/368)).
- **A refused `--path` looked like a skipped skill of that name.**
  The miss is `unknown skill: NAME; refused --path / paths: ...`
  and still peels `error_kind=unreadable` ([#368](https://github.com/craftbag/craftbag/pull/368)).
- **`---x` opened or closed frontmatter.** Only a line that is
  exactly `---` is a fence. A close of `---x` no longer prepends
  `x` to the body ([#368](https://github.com/craftbag/craftbag/pull/368)).
- **A YAML list under a host key (`tags:`) failed parse.** Those
  lists are ignored. Only `triggers` collects items. A list under
  a known scalar (`license:`) is still invalid YAML ([#368](https://github.com/craftbag/craftbag/pull/368)).
- **MCP `ascii_names: false` kept launch `--ascii-names`.** A
  present false now overrides. Omitted still uses the launch
  default ([#368](https://github.com/craftbag/craftbag/pull/368)).
- **Leftover `user_dir/skills/SKILL.md` looked like a package
  named `skills`.** With no sibling packages it is `root_file`.
  `load` / `why` of `skills` stay `unknown_skill`. Extra-path
  leftover already did this ([#370](https://github.com/craftbag/craftbag/pull/370)).

### Changed

- **Getting started works on a clone of this repo.** The first
  README commands pass `--path demo/workspace/.agents/skills`.
  `list` from the crate root is empty (no project `.agents`). The
  walk-through includes `load --outline` and `load --section`.
  `craftbag-mcp --help` names those fields ([#350](https://github.com/craftbag/craftbag/pull/350)).

### Upgrade

Library hosts that want this cut must move the pin. `craftbag = "0.1"`
stays on 0.1.2:

```toml
craftbag = "0.2"
```

```bash
cargo update -p craftbag
```

CLI and MCP:

```bash
brew upgrade craftbag/tap/craftbag
# or
cargo install --locked craftbag-cli
cargo install --locked craftbag-mcp
```

Compare: https://github.com/craftbag/craftbag/compare/v0.1.2...v0.2.0

## [0.1.2] - 2026-09-03

Hosts can load one SKILL.md heading or an outline of headings instead
of the whole body. Parse and MCP miss peels match real SKILL.md trees
and closed pipes no longer panic the CLI.

### Added

- **Outline and section load.** `craftbag load --outline` lists heading
  keys and token hints. `load --section KEY` prints one heading body.
  MCP `skills_load` has the same `outline` and `section` fields. Does
  not dump `scripts/` or `references/` file bodies
  ([#333](https://github.com/craftbag/craftbag/pull/333)).

### Fixed

- **Fenced code is not a heading.** `#` lines inside fenced blocks no
  longer split outline or section bodies
  ([#347](https://github.com/craftbag/craftbag/pull/347)).
- **YAML quotes and escapes.** Unquoted text that ends in a quote keeps
  that character. Single-quoted `''` and double-quoted `\"` decode as
  YAML ([#347](https://github.com/craftbag/craftbag/pull/347)).
- **Strict validate and colons in triggers.** A zero-indent trigger item
  that contains a colon is no longer rejected as an unknown key
  ([#347](https://github.com/craftbag/craftbag/pull/347)).
- **MCP section misses peel cleanly.** Unknown section sets
  `error_kind`, and `outline` plus `section` together is rejected before
  walking the tree
  ([#347](https://github.com/craftbag/craftbag/pull/347)).
- **Broken pipe and bad stdin.** `craftbag list | head` exits 0.
  `craftbag-mcp` replies `-32700` on a non-UTF-8 stdin line and keeps
  the session ([#347](https://github.com/craftbag/craftbag/pull/347)).
- **Stable sibling order.** Extra-path packages list in file-name order
  ([#347](https://github.com/craftbag/craftbag/pull/347)).
- **Install docs name the CLI crate.** README `cargo install` /
  `cargo build` lines use `craftbag-cli`
  ([#347](https://github.com/craftbag/craftbag/pull/347)).
- **Faster crates.io version bumps.** Publish no longer waits 10 minutes
  between version bumps of crate names that already exist
  ([#332](https://github.com/craftbag/craftbag/pull/332),
  [#347](https://github.com/craftbag/craftbag/pull/347)).

### Upgrade

Library hosts (`craftbag = "0.1"`):

```bash
cargo update -p craftbag
```

CLI and MCP:

```bash
brew upgrade craftbag/tap/craftbag
# or
cargo install --locked craftbag-cli
cargo install --locked craftbag-mcp
```

Compare: https://github.com/craftbag/craftbag/compare/v0.1.1...v0.1.2

## [0.1.1] - 2026-08-28

Hosts that pass a collection directory now load leftover sibling
packages next to a child `skills/` tree, and a tight catalog budget
stays inside its byte limit. You can install both binaries without a
Rust toolchain.

### Added

- **Install without compiling.** `brew install craftbag/tap/craftbag`
  or Scoop (`scoop bucket add craftbag
  https://github.com/craftbag/scoop-bucket` then `scoop install
  craftbag/craftbag`) puts `craftbag` and `craftbag-mcp` on PATH.
  GitHub Release archives ship both binaries for macOS (Apple Silicon
  and Intel), Linux x64, and Windows x64 ([#326](https://github.com/craftbag/craftbag/pull/326)).
- **MCP launch defaults.** `craftbag-mcp --path`, `--vendor`, and
  `--user-dir` apply to every tool call unless the host overrides
  them. `--help` and `--version` work; the binary used to ignore argv ([#320](https://github.com/craftbag/craftbag/pull/320), [#319](https://github.com/craftbag/craftbag/pull/319)).
- **Getting started that actually lists skills.** README now covers
  CLI, vendor trees, MCP host config, and library embedders, plus a
  demo workspace you can run from a clone ([#316](https://github.com/craftbag/craftbag/pull/316), [#318](https://github.com/craftbag/craftbag/pull/318), [#319](https://github.com/craftbag/craftbag/pull/319)).

### Fixed

- **Sibling packages next to `skills/` were hidden.** A host `--path`
  at a collection that had both `skills/` and leftover packages
  (`wanted/`, `other/`) only walked `skills/`. Those siblings now load ([#323](https://github.com/craftbag/craftbag/pull/323)).
- **Catalog hard clamp could exceed `catalog_max_chars` by 2 bytes.**
  The trailing ellipsis now reserves its full UTF-8 width, so a tight
  budget stays inside the limit ([#323](https://github.com/craftbag/craftbag/pull/323)).
- **A missing `--path` or `--user-dir` looked empty.** A host-asked
  directory that does not exist is now an `Unreadable` skip that names
  the flag. Named `load` no longer says unknown skill ([#325](https://github.com/craftbag/craftbag/pull/325)).
- **Miss-path errors name the next step.** Load and validate say what
  to change when the path is missing ([#324](https://github.com/craftbag/craftbag/pull/324)).
- **Published `craftbag` crate no longer ships factory/, demo/, or
  brand/.** The crates.io tarball is compile, license, and docs ([#324](https://github.com/craftbag/craftbag/pull/324)).

### Upgrade

Library hosts (`craftbag = "0.1"`):

```bash
cargo update -p craftbag
```

After this crate you can drop a host walk that only existed to pick
up sibling packages next to `skills/`, and you can stop clipping the
catalog after `format_catalog`. The pin stays `0.1`; Cargo resolves
0.1.1.

CLI and MCP:

```bash
brew upgrade craftbag/tap/craftbag
# or
cargo install --locked craftbag-cli
cargo install --locked craftbag-mcp
```

Compare: https://github.com/craftbag/craftbag/compare/v0.1.0...v0.1.1

## [0.1.0] - 2026-08-28

First public release.

### Added

- Library that discovers and loads Agent Skills (`SKILL.md`) for CLI and MCP hosts
- `craftbag` CLI: `list`, `load`, `why`, and `validate`
- `craftbag-mcp` stdio server with `skills_list`, `skills_load`, `skills_why`, and `skills_validate`
- Dual `Apache-2.0 OR MIT` license
