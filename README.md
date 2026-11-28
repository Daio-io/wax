<p align="center">
  <img src="./docs/assets/wax-full-logo.png" alt="Wax" width="320" />
</p>

# Wax

[![Nice](https://api.nice.sbs/badge/n_c1qWdL8brn1s.svg?theme=rich)](https://nice.sbs/button?id=n_c1qWdL8brn1s)
[![Release](https://img.shields.io/github/v/release/Daio-io/wax?include_prereleases&label=release)](https://github.com/Daio-io/wax/releases)
[![CI](https://github.com/Daio-io/wax/actions/workflows/build_engine.yml/badge.svg?branch=main)](https://github.com/Daio-io/wax/actions/workflows/build_engine.yml)

Wax is a command-line tool that helps teams reuse their design system and
measure adoption in source code. It supports React, Jetpack Compose, and
SwiftUI.

## What you can do with Wax

- **Reuse a component.** Search for a button by name or try a phrase like
  "primary action." Open the result for its import path and any documented
  props or examples. Coding agents can fetch the same entry as JSON from
  the exact registry snapshot they searched.
- **Plan a migration.** Find the files that still use local components or
  hard-coded styles. Wax compares literal values with registered tokens to
  suggest replacements. Compare scans in CI to see if a pull request changes
  adoption.
- **Share a design system.** Discover registry entries from your component
  source and review them before publishing. App teams can pin the registry
  version they use, whether it comes from their own design system or a public
  one such as shadcn/ui.

## Get started

### 1. Install Wax

Wax is in alpha and runs on macOS and Linux.

```bash
brew tap Daio-io/wax
brew install wax
wax --version
```

[Install with curl, npm, Bun, or a source build](website/docs/getting-started/installation.md).

### 2. Create a registry

A registry is a JSON file that lists your design system's components and
tokens. Wax uses it for search and to match usages in app source.

This example uses two repositories on the same machine. The design-system
repository has a React library called `@acme/design-system` that exports
`Button`.

From your **design-system repository**, preview discovery against your
component source. If the React pack is missing from `wax language list`,
run `wax language install react` first. Replace `src` with your source directory.

```bash
wax registry discover --language react --root src --dry-run
```

Review the JSON, then write the registry and remember it as `acme`.

```bash
wax registry discover --language react --root src \
  --design-system acme --name "Acme Design System"
```

Wax writes `.wax/registries/react.json` in the design-system repository.
You can also [write a registry by hand](website/docs/getting-started/initialize.md#use-a-local-registry)
or [use a public registry](#use-a-public-registry).

### 3. Set up the app and scan for adoption

From your **app repository**, bind the registry you just created.

```bash
wax init --non-interactive --language react --design-system acme
```

Init creates `.wax/wax.config.json` and `.wax/wax.lock.json`. In the config,
set `languages.react.roots` to the app source paths, such as `["src"]`.

```bash
wax validate
wax scan --output html=.wax/out/report.html
```

Start with **UI invocation adoption** in the terminal summary. It shows the
share of eligible component calls in source that match the registry. One
registered `Button` call and one `LocalButton` call give 50% adoption.
Wax reports candidate matches, framework calls, and external calls separately
by default. [See what counts toward adoption](docs/specs/2026-06-20-adoption-metrics-v2-design.md#match-status).

Open `.wax/out/report.html` in your browser. Use
`.wax/out/scan-merged.json` to find source locations for component usages,
token references, and hard-coded styles.

Commit the config, lockfile, and app-local registry files. Init adds the
generated cache and output directories to `.gitignore`.

### 4. Search the app's registry

Look up a component before writing UI. Run this in the same app repository.

```bash
wax search Button --kind component --compact --limit 1
```

Use the result ID, `ds.button` in this example, and replace `DIGEST_FROM_SEARCH`
with the digest from the same result. This fetches the exact entry, including
any documented props and examples.

```bash
wax component ds.button --snapshot DIGEST_FROM_SEARCH
```

For tokens, search with `--kind token` and fetch details with `wax token`.

## Use a public registry

If your React app uses shadcn/ui, you can install a published registry
revision. From the app root, run these commands in place of discovery and
init above.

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

## Usage guides

- [Search components and tokens](website/docs/guides/search.md) and fetch exact entry details.
- [Create or refresh a registry](website/docs/guides/registries.md) for your design system.
- [Scan a repository](website/docs/guides/scan.md) and generate an HTML report.
- [Run Wax in CI](website/docs/guides/ci.md) with locked language packs.

[Docs website](https://daio-io.github.io/wax/) · [CLI reference](website/docs/reference/cli.md) · [Agent skills](website/docs/skills/index.md) · [Contributing](CONTRIBUTING.md)
