---
title: CLI reference
sidebar_position: 4
---

# CLI reference

This page mirrors the public Clap surface in
[`cli.rs`](https://github.com/Daio-io/wax/blob/main/engine/crates/wax-cli/src/cli.rs).
Run `wax --help` or `wax <command> --help` for the installed version. Commands
write their primary result to stdout and diagnostics/progress to stderr so JSON
output remains scriptable. Invalid arguments and operational failures return a
nonzero exit status.

```text
wax
├── init
├── registry {find,install,discover,add,refresh,list,show,update,delete}
├── discover
├── search
├── component
├── token
├── scan
├── sync
├── validate
├── language {list,install,uninstall,update,doctor}
└── uninstall
```

## `wax init`

Create `.wax/wax.config.json`, `.wax/wax.lock.json`, registry scaffolds, and
generated-output ignore rules.

```text
wax init [--non-interactive] [--language ID]... [--no-install]
         [--pack-index URL] [--repo-root PATH] [--target TRIPLE]
         [--no-scaffold-registries] [--design-system REMEMBERED_ID]
```

`--repo-root` defaults to `.`. Interactive mode requires a TTY. Non-interactive
mode requires at least one repeatable `--language`. `--design-system` requires
`--non-interactive` and selects a remembered registry bundle; every requested
language must be present. `--no-install` writes config
and lock data without downloading packs. Pack-index precedence is
`--pack-index`, then `WAX_PACK_INDEX`, then the built-in index. Initialization
does not discover registries or scan. See the [setup guide](../getting-started/initialize.md).

## `wax registry`

Manage publisher discovery and globally remembered registry sources.

### `wax registry discover`

```text
wax registry discover --language ID [--root PATH]... [--dry-run] [--force]
  [--design-system ID] [--name NAME] [--repo-root PATH]
```

`--language` is required; `--root` is repeatable; `--repo-root` defaults to `.`.
`--dry-run` prints merged registry JSON without writing. `--force` is retained
to replace the discovered component set; symbols no longer returned are pruned while matched authored fields are preserved.

Compose discovery reports the path of each file that exceeds its two-second
parsing budget and continues with the remaining files. If either discovery
pass reports a file timeout, `--force` fails before writing repository files.

### `wax registry add`

```text
wax registry add <design-system-id> <source>
  [--name NAME] [--language ID] [--tag TAG_OR_COMMIT]
```

`source` may be a local path, HTTP URL, or Git source. The display name defaults
to the id. Use `--language` when JSON/source context cannot identify it and
`--tag` for a Git selector.

### `wax registry refresh`

```text
wax registry refresh <design-system-id>
```

Refetch a remembered source and update its selected cached snapshots.

### `wax registry list`

```text
wax registry list
```

Print all remembered design systems.

### `wax registry find`

```text
wax registry find [query] [--language ID] [--offline] [--format text|json]
  [--repo-root PATH]
```

Discover the built-in public catalogue alongside configured and remembered
systems. Empty query lists all compatible systems. Every online find refreshes
the index; offline uses selected cached metadata. Public failures return local
rows and incomplete `public_status` with exit 0. Invalid local config/state is
fatal. Cold offline discovery explicitly reports `offline_cache_miss`.

### `wax registry install`

```text
wax registry install <public-id> --version <positive-revision> [--offline]
```

Install the whole bundle (all languages) at one catalogue commit. `--version`
is required; there is no implicit latest or partial-language install. The
remembered slug is `public-<id>-r<revision>`. Exact repeats preserve the original
commit; conflicting sources/artifacts fail without overwrite. Only global
state/cache changes. Offline installation requires cached index and Git objects.
See the [registry reference](registry.md) for details.

### `wax registry show`

```text
wax registry show <design-system-id>
```

Print one remembered system and its source details, including bundle commit,
revision, and languages for public installs.

### `wax registry update`

```text
wax registry update <design-system-id> --repo-root PATH
```

Change the remembered repository root for a design system.

### `wax registry delete`

```text
wax registry delete <design-system-id>
```

Delete one remembered design system from global state.

## `wax discover`

`wax discover` is the compatibility alias for `wax registry discover` and
accepts the same arguments. New scripts should prefer the namespaced command.

## `wax search`

Fuzzy-search or list registry components and tokens.

```text
wax search <query>... [--design-system ID_OR_SOURCE] [--language ID]
  [--offline] [--format text|json] [--tag TAG_OR_COMMIT]
  [--repo-root PATH] [--kind component|token] [--limit N] [--compact]
  [--details]
wax search --all --compact [--kind component|token] [--category CATEGORY]
  [--design-system ID_OR_SOURCE] [--language ID] [--offline]
  [--tag TAG_OR_COMMIT] [--repo-root PATH] [--limit N]
```

The output `--format` is `text` (default) or `json`. `--kind` accepts exactly
`component` or `token`. Use `--limit N` to cap query results (default: 20).
`--repo-root` defaults to `.`. `--design-system` selects a remembered id, publisher id, or
explicit path/URL. `public:<id>@<revision>` resolves an uninstalled public
bundle without remembering it; exact snapshot detail survives catalogue
refresh. Bare selectors preserve app/remembered precedence. Add `--tag` for explicit Git selectors and `--offline` to
forbid fetching. JSON failures use the typed lookup-error envelope. See the
[search guide](../guides/search.md).

When `--design-system` or `--language` is absent, `wax search`,
`wax component`, and `wax token` read `WAX_DESIGN_SYSTEM` and `WAX_LANGUAGE`.
A flag always wins over its variable. Set them once per shell or agent session
instead of repeating selectors; an exported but empty variable is an error, so
unset it instead. `wax scan` ignores these variables, so a CI environment
cannot switch a configured-app scan to a configless one.

`--compact` emits a terse text shortlist for agents: `results=N`, then a
`snapshot` line (`language` and `digest`, plus `source` when results come from
more than one source) for each run of results from one snapshot, then one
`kind<TAB>id<TAB>label` line per result. Pass the snapshot's `digest` to
`wax component` or `wax token` with the same selectors. It conflicts with an
explicit `--format`; default text and JSON output remain unchanged.

With `--compact`, pass several queries to search them in one call; each block
starts with a `query=<q>` line, and a single query prints no such line. Text and
JSON output accept one query. `--details` (requires `--compact`) adds, after
each query's results, a `detail<TAB><id>` line followed by the compact detail
lines of that query's top result, read from the same snapshot.

Use `--all --compact` to list entries grouped by snapshot, with one snapshot
line per group and entries ordered by ID within each group. `--limit N` takes
the first N matching entries by ID across all snapshots before grouping.
`--all` conflicts with positional queries and `--details`.

With `--all`, `--category CATEGORY` selects tokens in an exact registry
category, as in `--all --kind token --category color --compact`. The supported
categories are `color`, `spacing`, `typography`, `radius`, `elevation`,
`aspect_ratio`, and `unknown`. Use `--category` with `--kind token` or omit
`--kind`.

An empty compact result prints `results=0` followed by one tab-separated
inventory line for the selected snapshots. Counts cover the whole inventory,
including entries excluded by kind, category, or limit. The category list
contains only categories present and is ordered by category name.

```text
results=0
inventory	components=342	tokens=27	token_categories=color:20,radius:4,typography:3
```

## `wax component`

Fetch one exact component id, optionally pinned to the immutable digest returned
by search.

```text
wax component <id> [--snapshot DIGEST] [--design-system ID_OR_SOURCE]
  [--language ID] [--offline] [--format text|json]
  [--tag TAG_OR_COMMIT] [--repo-root PATH] [--compact]
```

Text is the default stdout mode; JSON emits one schema-valid detail envelope.

`--compact` emits only the facts needed to use the entry: a
`kind<TAB>id<TAB>label` line, then one `name: value` line per present fact
(`package`, `aliases`, `summary`, `status`, `doc`, `deprecated`, `param`,
`practice`, `gap`, `sibling`, and an `attachments` count). `status` appears
only when extraction was not complete. Each `param` line reads
`name?: Type(allowed|values) = default (from package) - description`, where
`?` marks a parameter recorded as optional. Each `sibling` line lists a
component declared in the same source file with the same import, with its
parameters, for example `sibling ds.card-title CardTitle: props: ...`; a
`[deprecated: ...]` suffix carries the sibling's deprecation and replacement,
and `[partial]` marks incomplete extraction. Up to 12 siblings are listed.
Types, defaults, and token values keep quoted literal contents exactly; only
whitespace outside literals is collapsed. A value whose literal contains a
line break or tab prints as `<multi-line literal: use --format json>`.
Source evidence, attachments, and the raw signature text (when parameters
exist) are omitted; use `--format json` for the lossless entry. It conflicts
with an explicit `--format`.

## `wax token`

Fetch one exact token id. It accepts the same common selectors and
`--snapshot DIGEST` behavior as `wax component`.

```text
wax token <id> [--snapshot DIGEST] [--design-system ID_OR_SOURCE]
  [--language ID] [--offline] [--format text|json]
  [--tag TAG_OR_COMMIT] [--repo-root PATH] [--compact]
```

`--compact` prints the token's `value`, `category`, `package`, `aliases`,
`variants`, and `summary` when present.

## `wax scan`

Run all enabled language packs and write merged scan facts.

```text
wax scan [--repo-root PATH] [--strict] [--no-auto-install]
  [--concurrency N] [--root-group ID]
  [--design-system ID_OR_SOURCE] [--language ID] [--root PATH]...
  [--tag TAG_OR_COMMIT] [--offline]
  [--format summary|quiet|json-summary|markdown]
  [--compact]
  [--output FORMAT=PATH]... [--allow-absolute-output]
  [--baseline PATH]
```

`--repo-root` defaults to `.`; concurrency must be at least one. Stdout
`--format` accepts exactly `summary` (default), `quiet`, `json-summary`, or
`markdown`. `--output FORMAT=PATH` is repeatable and unions with config
`outputs[]`; artifact formats are `json-summary`, `graph-data`, `markdown`, and
`html`. Absolute artifact paths require `--allow-absolute-output`.

Without `.wax/wax.config.json`, pass a complete configless selection together:
`--design-system` (remembered id or explicit local/HTTP/`git+` source),
`--language`, and at least one repo-relative `--root`. `--tag` refines an
explicit Git selector. `--offline` resolves only an already cached immutable
snapshot. Configless runs write operational cache and `.wax/out/` only; use
`wax init` for reproducible saved setup. `--root-group` conflicts with the
configless flag group.

`--compact` emits one agent-oriented text record with the merged path, ordered
language statuses, headline counts, failures, artifacts, and ephemeral marker.
It conflicts with an explicit `--format`; use the merged JSON artifact for full
analytics.

The default is best effort. `--strict` returns nonzero when a language is
partial or failed, after artifacts and the summary are written.
`--no-auto-install` fails rather than download a missing pack. `--baseline`
accepts a prior JSON summary or merged scan. See the [scan guide](../guides/scan.md).

## `wax sync`

```text
wax sync [--repo-root PATH] [--upgrade | --design-system REMEMBERED_ID]
```

Refresh app registry inputs from remembered systems. `--repo-root` defaults to
`.`. Root Git sources reuse locked commits unless `--upgrade` advances selected tags.
Nested bundle revisions remain pinned.

For public bundles, `wax sync --design-system REMEMBERED_ID` explicitly adopts
a same-system revision from the same repository across all bound languages.
The update verifies inputs before persistence and rolls back config on lock
failure. Other systems stay unchanged. See [registry adoption](../guides/registries.md#explicit-public-revision-adoption).

## `wax validate`

```text
wax validate [--repo-root PATH]
```

Validate repository-local config, lock pins, registries, and output settings.
The root defaults to `.`. Validation is CI-friendly and does not require
pre-existing global install state.

## `wax language`

Manage global language-pack installations.

### `wax language list`

```text
wax language list [--pack-index URL]
```

List installed packs. `--pack-index`/`WAX_PACK_INDEX` is a deprecated
compatibility flag for this installed-state listing and is ignored.

### `wax language install`

```text
wax language install <id>@<version> [--pack-index URL] [--target TRIPLE]
```

The version suffix is optional; without it, Wax installs the latest indexed
version. Pack-index precedence is flag, `WAX_PACK_INDEX`, then built-in default.

### `wax language uninstall`

```text
wax language uninstall <language-id> [--version VERSION]
```

Remove one version, or every installed version of the language when
`--version` is omitted.

### `wax language update`

```text
wax language update <language-id> [--pack-index URL] [--target TRIPLE]
  [--repo-root PATH]
wax language update --all [--pack-index URL] [--target TRIPLE]
  [--repo-root PATH]
```

Provide one language id or `--all`; the selectors conflict. Update installs the
latest indexed version and removes older local versions. The repository root
defaults to `.` so lock/config references can be checked.

### `wax language doctor`

```text
wax language doctor [--repo-root PATH]
```

Check repository language configuration, lock pins, and installed binaries.
The root defaults to `.`.

## `wax uninstall`

```text
wax uninstall --full
```

`--full` is required. Without it, `wax uninstall` errors with
`` `wax uninstall` requires `--full` `` and makes no changes. With `--full`, the
command removes the complete `~/.wax` global directory and best-effort binary
install paths together. Repository-local `.wax/` directories are not global
uninstall state.

Implementation details and command-specific errors are in the
[`commands` modules](https://github.com/Daio-io/wax/tree/main/engine/crates/wax-cli/src/commands).
