<p align="center">
  <img src="./docs/assets/wax-full-logo.png" alt="Wax" width="320" />
</p>

# Wax

[![Nice](https://api.nice.sbs/badge/n_c1qWdL8brn1s.svg?theme=rich)](https://nice.sbs/button?id=n_c1qWdL8brn1s)
[![Release](https://img.shields.io/github/v/release/Daio-io/wax?include_prereleases&label=release)](https://github.com/Daio-io/wax/releases)
[![CI](https://github.com/Daio-io/wax/actions/workflows/build_engine.yml/badge.svg?branch=main)](https://github.com/Daio-io/wax/actions/workflows/build_engine.yml)

Wax helps you find a design-system component before writing UI and see how
often apps use shared components. It searches design-system registries and
scans React, Jetpack Compose, and SwiftUI source code from the command line.

> [!NOTE]
> 🚧 **Wax is in alpha and under active development.**
> Try it on macOS or Linux. Follow the [changelog](CHANGELOG.md) for changes to
> commands, configuration, and scan reports.

## What you can do with Wax

- **Find the component you need.** Adding a Save button? Try searching for
  "primary action," then check the import path and any documented props or
  examples. Coding agents can fetch the same entry as JSON.
- **See what's left in a migration.** Find local components and hard-coded
  styles by file and line. Wax compares literal values with registered tokens
  to suggest replacements. Compare scans in CI to see how a pull request
  changes adoption.
- **Share a registry with app teams.** Discover entries from your library's
  source and review them before publishing. App teams can pin the version
  they use for searches and scans.

A registry is a JSON file that lists the design system's components and tokens.
Wax uses it to look up entries and to match component calls and token references
in app source.

```mermaid
flowchart TD
  Library["Design-system source"] -->|Discover| Registry["Registry"]
  Registry -->|Search| Details["Component and token details"]
  Registry --> Scan["Scan"]
  App["App source"] --> Scan
  Scan --> Report["Adoption report"]
```

## Get started

In this walkthrough, a React library called `@acme/design-system` exports
`Button` and a separate app imports it. Both repositories are on the same
machine. If your app already uses shadcn/ui, install Wax and then
[use its public registry](#use-a-public-registry).

### 1. Install Wax

```bash
brew tap Daio-io/wax
brew install wax
wax --version
```

[Install with curl, npm, Bun, or a source build](website/docs/getting-started/installation.md).

### 2. Create a registry

Start in the **design-system repository**. If `wax language list` doesn't show
a React pack, run `wax language install react` first. Preview discovery with
`--dry-run` and replace `src` with your component source directory.

```bash
wax registry discover --language react --root src --dry-run
```

Check that the preview includes the components you want app teams to use.
Run discovery again to write the registry and remember it as `acme`.

```bash
wax registry discover --language react --root src \
  --design-system acme --name "Acme Design System"
```

Wax writes `.wax/registries/react.json` in the design-system repository. For a
small design system, you can [write a registry by hand](website/docs/getting-started/initialize.md#use-a-local-registry).

### 3. Set up the app and scan for adoption

Switch to the **app repository** and point Wax at the registry you just created.

```bash
wax init --non-interactive --language react --design-system acme
```

Wax creates `.wax/wax.config.json` and `.wax/wax.lock.json`. In the config,
set `languages.react.roots` to the app source paths, such as `["src"]`. Then
validate the setup and run the scan.

```bash
wax validate
wax scan --output html=.wax/out/report.html
```

The terminal summary for an app with one registered `Button` call and one
`LocalButton` call includes these lines.

```text
adoption metrics:
  UI invocation adoption: 50.0%
  Registry resolution: 50.0%
  Raw DS invocations: 1 resolved, 0 candidate
  Local invocations: 1
```

**UI invocation adoption** is the share of eligible component calls in source
that match the registry. Both calls count here. Wax reports candidate matches,
framework calls, and external calls separately by default.
[See what counts toward adoption](docs/specs/2026-06-20-adoption-metrics-v2-design.md#match-status).

- Open `.wax/out/report.html` in your browser for the adoption summary.
- Read `.wax/out/scan-merged.json` for the source locations of component
  usages, token references, and hard-coded styles.

Commit the config, lockfile, and app-local registry files. `wax init` adds the
generated cache and output directories to `.gitignore`.

### 4. Search the app's registry

When you're ready to add a Button, look it up from the same app repository.
Wax searches the registry pinned in the app's lockfile.

```bash
wax search Button --kind component --compact --limit 1
```

The search result gives you an entry ID and a digest for the registry snapshot.
Use both to fetch details from that snapshot. Replace `DIGEST_FROM_SEARCH`
with the value from your `ds.button` result.

```bash
wax component ds.button --snapshot DIGEST_FROM_SEARCH
```

The entry includes the import path and any documented props or examples.
For tokens, search with `--kind token` and fetch details with `wax token`.

## Use a public registry

For a React app that uses shadcn/ui, install revision 1 and select it during
setup. Run both commands from the app root.

```bash
wax registry install shadcn --version 1
wax init --non-interactive --language react --design-system public-shadcn-r1
```

Set the app's source roots, then [validate and scan](#3-set-up-the-app-and-scan-for-adoption).

To try search before setting up an app, point Wax at the public revision.

```bash
wax search Button --design-system public:shadcn@1 --language react \
  --kind component --compact --limit 1
```

This returns `ds.button`. The exact entry lists `@/components/ui/button` as
its import path. [Fetch the exact public entry](website/docs/guides/search.md#try-a-public-registry).

## Agent benchmark: Wax vs. reading the code

How much does Wax save a coding agent that builds UI with a design system? The
[agent lookup benchmark](website/docs/benchmarks.md) gives an agent the same
small UI tasks twice: once reading the design system's code, and once looking
components up with Wax.

<!-- agent-lookup-benchmark:start -->
No benchmark results are published yet. See
[how the benchmark works](website/docs/benchmarks.md) and run it with the
[benchmark skill](benchmarks/agent-lookup/SKILL.md).
<!-- agent-lookup-benchmark:end -->

## Usage guides

- [Search components and tokens](website/docs/guides/search.md) and fetch exact entry details.
- [Create or refresh a registry](website/docs/guides/registries.md) for your design system.
- [Scan a repository](website/docs/guides/scan.md) and generate an HTML report.
- [Run Wax in CI](website/docs/guides/ci.md) with locked language packs.

Coding agents can use the [registry search skill](skills/wax-search/SKILL.md)
to look up components and tokens and the [docs refinement skill](skills/wax-refine-docs/SKILL.md)
to improve component documentation at the source.

[Docs website](https://daio-io.github.io/wax/) · [CLI reference](website/docs/reference/cli.md) · [Agent skills](website/docs/skills/index.md) · [Contributing](CONTRIBUTING.md)
