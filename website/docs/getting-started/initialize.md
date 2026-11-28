---
title: Initialize a repository
sidebar_position: 3
---

# Initialize a repository

Wax uses a registry to match design-system imports in your app. If you have
a local registry, place it in `.wax/` before running init. For a public
registry, install the revision first.

From the app's root, run this command to select languages and a registry.

```bash
wax init
```

For scripts, pass `--non-interactive` and repeat `--language` for each stack.
Use `react` for React, `compose` for Jetpack Compose, or `swift` for SwiftUI.

```bash
wax init --non-interactive --language react --language compose
```

## Use a local registry

1. Before init, save your registry as `.wax/<language>.registry.json`.
   For React, save this example to `.wax/react.registry.json`. It matches
   `Button` imported from `@acme/design-system`.

   ```json
   {
     "schema_version": 1,
     "components": [
       {"id": "ds.button", "symbol": "Button", "package": "@acme/design-system"}
     ]
   }
   ```

2. Run `wax init --non-interactive --language react`. Wax keeps your registry
   file and pins it in the lockfile. Set `languages.react.roots` in
   `.wax/wax.config.json` to your source paths, such as `["src"]`.
3. Validate and scan.

   ```bash
   wax validate
   wax scan
   ```

[Discover entries from design-system source](../guides/registries.md) or
[look up registry fields](../reference/registry.md).

## Initialize from an exact public revision

Use `wax registry find` to see published revisions. For an app that uses
shadcn/ui, install revision 1 and bind it during setup.

```bash
wax registry find shadcn
wax registry install shadcn --version 1
wax init --non-interactive --language react --design-system public-shadcn-r1
```

Check `languages.react.roots` in `.wax/wax.config.json` against your app's
source paths before running `wax validate` and `wax scan`. This registry
matches shadcn/ui imports such as `@/components/ui/button`.
[Check catalogue coverage and gaps](../guides/registries.md#public-coverage-and-provenance).

## Commit the setup

Commit `.wax/wax.config.json`, `.wax/wax.lock.json`, and any local registry
files you use. Keep `.wax/cache/` and `.wax/out/` ignored.

Wax installs language packs during init unless you pass `--no-install`.
[See all init options](../reference/cli.md#wax-init).
