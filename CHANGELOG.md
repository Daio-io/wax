# Changelog

## Unreleased

### Breaking

- **Tighter compact lookup output** — `wax search --compact` prints each
  snapshot's `language` and `digest` once on a `snapshot` line (with `source`
  only when results span several sources), followed by
  `kind<TAB>id<TAB>label` result lines, instead of repeating the snapshot on
  every line. Update scripts that parsed `id=`/`label=` or `source=` fields.

- **Aspect-ratio tokens / scan schema v5** — Tailwind `--aspect-*` tokens
  use the `aspect_ratio` category. React, Compose, and Swift report literal
  aspect ratios and suggest exact replacements after four-decimal normalization.
  Per-language and merged scan output use schema v5. Regenerate older baselines
  before comparing them with the `wax-scan` insights extractor.

- **Registry entry details** — Registry enrichment moved from the published
  `extracted` field to `details`. Legacy `extracted` input remains readable
  and is rewritten as `details`.

- **Grouped roots / scan schema v4** — `SourceLocation` now carries optional
  `root_group`; merged scans expose deterministic root-group metadata and
  per-group/language summaries with raw status, origin, and invocation-adoption
  counters. Configure groups on each language's `roots` map and select one with
  `wax scan --root-group <id>`. Existing array-form roots retain full-scan
  behavior.

- **Adoption Metrics v2 / scan facts v4** — Legacy `adoption_coverage_ratio` and flat v1 count fields are replaced by grouped `counts` (`raw_invocations`, `definitions`, `adoption`, `registry`, `parent_scopes`, `invocation_origins`), `metrics.invocation_adoption_ratio`, `metrics.registry_resolution_ratio`, and merged `symbol_usage_summary[]`. Every `usage_sites[]` row now carries `callee_origin` and `resolution_evidence`, including observed package/module evidence for mismatches. Parser-backed packs emit local and unresolved UI invocations with optional parent-scope attribution.

### Fixed

- `wax search` matches multi-word queries word by word when an entry does not
  match the whole query, so `"empty state"` finds `Empty`. Entries matching more
  words rank higher, and all of them rank below whole-query matches.

### Added

- `wax search --all --compact` lists registry entries in id order, with
  optional kind and token category filters. Empty compact results show
  component and token counts and the available token categories. The
  `wax-search` skill searches both kinds together and lists tokens once
  when a task needs them.

- `wax search --compact` accepts several queries in one call, and `--details`
  prints each query's top result as compact detail from the same snapshot, so
  agents can search and inspect components in one round trip. The `wax-search`
  skill uses it by default.

- `wax search`, `wax component`, and `wax token` default `--design-system` and
  `--language` from `WAX_DESIGN_SYSTEM` and `WAX_LANGUAGE`. Flags take
  precedence, and `wax scan` ignores the variables.

- `wax component --compact` and `wax token --compact` print only the facts an
  agent needs to use an entry: import package, parameters with allowed values
  and defaults, guidance, extraction gaps, and sibling components declared in
  the same file (such as `CardHeader` for `Card`) with their parameters.
- The `wax-search` skill tells agents to write Wax flags inline instead of in a
  shell variable, which zsh passes as one argument, and to batch searches and
  detail lookups into one command each.
- The `wax-search` skill tells agents to read source only when a missing fact
  blocks the task, not for every reported `gap`, and to find tokens with
  `wax search --kind token` instead of reading theme files.
- The `wax-search` skill is about a third of its previous length and uses
  compact search and detail by default. Failure handling and public-bundle
  adoption moved to `skills/wax-search/reference.md`.

### Docs

- Add the agent lookup benchmark: a manual harness in `benchmarks/agent-lookup/`
  that compares coding-agent tokens, time, and correctness when building UI
  with Wax search versus reading design-system code, with a methodology page at
  `website/docs/benchmarks.md` and generated README results.

- Expand the root README for registry search: product pitch, Get Started search
  workflow (configured apps, remembered ids, URL/`git+` sources, snapshot-pinned
  detail, typed failures), CLI lookup commands, and links to the search ADR and
  `wax-search` skill examples.

### Features

- Add the `wax-refine-docs` agent skill for improving KDoc, Swift doc comments,
  and JSDoc/TSDoc so `wax registry discover` extracts richer component
  details. It includes per-language references, golden examples whose
  extracted details are checked by each language pack's tests, and a
  `docs-coverage.sh` audit of discover dry-run output.

- Add scriptable `wax init --non-interactive --design-system <remembered-id>`
  while retaining the interactive remembered-system menu. Bundle languages are
  checked before app files are written; language-pack installation remains
  independent and `--no-install` keeps its existing behavior.
- Add `wax sync --design-system <remembered-id>` for explicit same-system,
  same-publisher bundle adoption. Every bound language is verified and updated
  together; failed lock writes restore exact original config bytes. Revision
  directories and commits appear before/after in sync output. Ordinary sync,
  nested `sync --upgrade`, scans, refresh and global installation keep app pins.
- Warm app-local bundle caches during init and sync. Offline app lookup and
  warmed scans no longer require global remembered registry state. Configless
  public scans retain exact digest checks and `--no-auto-install` behavior.

- Pin Git design-system bundles published from a repository subfolder.
  `languages.*.registry` gains optional `subdir` and `system` fields: `system`
  selects one `design_systems[system]` entry from
  `<subdir>/.wax/wax.config.json`, and every language registry it declares
  resolves together at the one commit `tag` pins. `wax.lock.json` moves to
  schema version 3, adding optional `subdir`/`definition` registry lock
  fields while continuing to read schema 1 and 2 unchanged. Root Git sources
  (no `subdir`) keep their existing fixed-path behavior.
- Support one-shot configless `wax scan` runs with one `--language`, repeatable
  repo-relative `--root` values, and `--design-system` selecting a remembered
  id or local, HTTP, or Git registry. `--tag` refines Git selectors and
  `--offline` reuses an immutable cached snapshot without source I/O.
- Add the `wax-search` agent workflow for source-backed component and token
  selection. Tested examples cover configured apps, remembered systems, offline
  caches, refresh-safe snapshot detail, ambiguity, no matches, and unavailable
  facts. Direct URL and Git examples include snapshot-pinned detail handoff.
  The existing registry-authoring and scan skills now document their separate
  publication and analytics boundaries.
- Add `wax scan --strict` for CI: partial or failed language results return a
  nonzero exit after writing the merged scan artifact and human-readable
  summary. The default `wax scan` behavior remains best effort.
- Add config-v2 Git/tag registry sources using the conventional
  `.wax/registries/<language-id>.json` path.
- Materialize Git registries at locked commits with registry SHA-256 digests;
  add `wax sync --upgrade` for deliberate tag refreshes.
- Make Git-mode `wax validate` offline by checking committed config and lock
  metadata without remote or cache access.

### Release

- Cut releases from the Release workflow's `workflow_dispatch` with a `version` input. The workflow now creates and pushes the `v<version>` tag itself after build and asset verification, then publishes the GitHub Release, pack index, and npm package. Pushing a `v*` tag no longer starts a release; `dry_run` keeps the build-and-verify-only path.
- Promote `wax-lang-react` into alpha release artifacts and generated pack indexes alongside `compose` and `basic` (16 archives + checksums per tag). The default `gh-pages/index.json` updates when the next alpha tag publishes.

### wax-cli

- Show TTY progress spinners on stderr for `wax scan`, `wax validate`, and `wax language install`; suppressed when stderr is piped (CI and scripts).

### wax-lang-compose

- **Behavior change** — Report each literal argument to `RoundedCornerShape`,
  `CutCornerShape`, `AbsoluteRoundedCornerShape`, `AbsoluteCutCornerShape`, and
  `CornerSize` as a separate radius observation. Site locations and IDs use the
  literal's position.
- Resolve registry enum values from top-level declarations across discovery
  files. Enums imported from packages within the roots keep their package metadata.
- Stop treating `when` arm bodies of the form `-> if (cond) …` as when-guards. The false-positive mask was introducing `parse_failed` diagnostics on valid Kotlin.
- Join wrapped KDoc `@guidance` into one best practice and skip continuation
  lines on ignored tags during registry discovery.

### wax-lang-react

- Match registry `package` values that name npm export subpaths, preserve the
  observed import specifier in resolution evidence, and validate root imports
  against configured package exports.
- Derive React default subpath imports from exact and single-wildcard
  `package.json` exports when discovery proves they reach an existing public
  component. Rediscovery refreshes generated routes, preserves creator supplied
  imports, and retains prior evidence while package manifests are damaged.
- Detect hard-coded radius values in physical and logical per-corner properties
  in JSX inline styles.
- **Behavior change** — Imports into files owned by configured package exports
  use the owning package for registry matching. Owned files no longer emit
  usages, local component definitions, token references, or hard-coded styles.
- Discover components that return Base UI's `useRender` and report app-authored
  components of that shape in scans. Discover public aliases of third-party
  primitives with partial details and source evidence.
- Extract props from inline intersections and local intersection aliases.
  Discover literal `cva` and `tv` variants and defaults, with field gaps for
  unresolved intersection members.
- Discover React props from constant definition objects, including relative
  imports and spreads within the discovery roots, with field gaps for
  unresolved entries and spreads.
- Discover Tailwind v4 theme declarations in CSS under React discovery roots
  as searchable `var(--name)` tokens with resolved values and source evidence.
- Count registered Tailwind v4 token references in React class attributes and
  class-helper calls.
- **Behavior change** — React scans report supported Tailwind arbitrary values
  as hard-coded style observations, including scans with no registered tokens.

- Resolve registry enum values from exported literal-union aliases and
  TypeScript enums imported from relative modules within the discovery roots.
  Resolved relative imports omit `package` in parameter details.
- Publish decoded strings in registry `allowed_values` for literal unions.
  Single-quoted literals now appear as `x` instead of `'x'`. React discovery
  also extracts values from same-file literal-union aliases and TypeScript enums.
- Join wrapped JSDoc `@guidance`, skip continuation lines on ignored tags, and
  strip code fences from `@example` attachments during registry discovery.
- Ignore JSDoc lookalike tags such as `@guidanceExtra`, `@deprecatedSince`,
  and `@exampleExtra` during registry discovery.
- Read discovery sources by their full path when a root is outside the parse
  root prefix, instead of falling back to the bare file name.

### wax-lang-swift

- Detect hard-coded per-corner radius values in `UnevenRoundedRectangle` and
  radius arguments to the implicit `.rect(...)` shape.
- Resolve registry enum values across discovery files in the same Swift module
  or an imported module within the roots.
- Stop reading an initializer body as the last parameter's default. A trailing
  parameter without a default, such as `action: @escaping () -> Void`, is now
  reported as required with no `default`.
- Include body text after a closed `Example:` fence in registry documentation.
- Keep DocC directives inside fenced examples as literal attachment text and
  confine unterminated example fences to their own documentation comments.

### wax-core

- Fix `wax registry discover` with roots taken from `languages.<id>.roots` in
  `.wax/wax.config.json`. Configured roots were sent to language packs as
  absolute canonical paths, so the React pack failed with `read React source
  <file>: No such file or directory`. Configured roots and absolute `--root`
  values inside the repository are now sent repo-relative.
- Scan auto-install now reuses an existing language pack directory that matches the lockfile and restores its missing global state entry. `wax language install` and `wax language update` use the same pack store.
- Raise the default language-pack scan timeout from 120s to 10 minutes and honor `WAX_SCAN_TIMEOUT_SECS`, matching the language-pack distribution spec.
- Add shared `registry_lock::verify_registry_lock` used by validate and scan.
- `validate_repo` reports `RegistrySourceDrift` when a locked registry source no longer matches config (aligned with scan).
- Remove unused pre-registry `ValidateError` variants (`MissingDesignSystemRegistry`, `InvalidDesignSystemRegistryPath`, `RegistryPathEscapesRepo`).

## 0.1.0-alpha.1

- Align publishable workspace crates on the `0.1.0-alpha.1` prerelease version.
- Ensure generated `wax.lock.json` files record the matching engine version.
- Publish the optional npm wrapper as `@waxhq/wax`, with alpha installs using the `alpha` dist-tag.
