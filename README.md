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

1. **Install Wax** on macOS or Linux. Wax is in alpha.

   ```bash
   brew tap Daio-io/wax
   brew install wax
   wax --version
   ```

   Use the [installation guide](website/docs/getting-started/installation.md)
   for curl, npm, Bun, or a source build.

2. **Set up a repository.** Pick a local or public registry, then run
   `wax init` from the repository root. Check that `languages.<id>.roots` in
   `.wax/wax.config.json` points to your app code.
   [Set up a local or public registry](website/docs/getting-started/initialize.md).

3. **Run your first scan.**

   ```bash
   wax validate
   wax scan
   ```

   The terminal shows adoption counts. Wax saves the scan data to
   `.wax/out/scan-merged.json`.

## Search a registry

Try a public registry without setting up an app. This command finds the
shadcn/ui Button and returns its ID and registry snapshot digest.

```bash
wax search Button --design-system public:shadcn@1 --language react \
  --kind component --compact --limit 1
```

The result ID is `ds.button`. Look up that entry with the returned digest
to get the registered import path, `@/components/ui/button`.
[Fetch the exact entry](website/docs/guides/search.md#try-a-public-registry).

## Usage guides

- [Search components and tokens](website/docs/guides/search.md) and fetch exact entry details.
- [Create or refresh a registry](website/docs/guides/registries.md) for your design system.
- [Scan a repository](website/docs/guides/scan.md) and generate an HTML report.
- [Run Wax in CI](website/docs/guides/ci.md) with locked language packs.

[Docs website](https://daio-io.github.io/wax/) · [CLI reference](website/docs/reference/cli.md) · [Agent skills](website/docs/skills/index.md) · [Contributing](CONTRIBUTING.md)
