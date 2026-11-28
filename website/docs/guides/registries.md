---
title: Registries
sidebar_position: 1
---

# Create or update a registry

A registry lists the components and tokens Wax can find in your code.
If you already have a registry, [set it up in your app](../getting-started/initialize.md).

## Discover components in a design system

1. Preview discovery from the design-system repository. This example scans
   React source under `src`. If `wax language list` shows no React pack,
   run `wax language install react` first.

   ```bash
   wax registry discover --language react --root src --dry-run
   ```

2. Review the JSON. Rerun with a design-system ID to write the registry and
   remember it on this machine. Rediscovery preserves authored IDs, metadata,
   tokens, and extension fields.

   ```bash
   wax registry discover --language react --root src \
     --design-system acme --name "Acme Design System"
   ```

3. Open the consuming app and run `wax init`. Select `acme` to use the
   registry, then check the app's scan roots.

For an existing registry file, remember it with
`wax registry add acme ./dist/react.registry.json --language react`.
[See registry fields and token examples](../reference/registry.md).

## Refresh an app registry

When a remembered registry source changes, refresh the app's snapshot
and rescan.

```bash
wax sync
wax validate
wax scan
```

Use `wax sync --upgrade` to advance a tag on a root Git source. Review the
lockfile diff before committing. For public bundles, use explicit adoption.

### Git bundles in subdirectories

Set `languages.react.registry` in `.wax/wax.config.json` to a Git object.

```json
{
  "git": "https://github.com/acme/registries.git",
  "tag": "v1",
  "subdir": "systems/acme/1",
  "system": "acme"
}
```

Wax reads `design_systems.acme` in the bundle's `.wax/wax.config.json` and
verifies every declared registry at the pinned commit. Store the files at
`.wax/registries/<language>.json` relative to the bundle directory.
Omit `system` to load a single registry from that layout.

## Explicit public revision adoption

1. Run `wax registry find` and install the exact revision you reviewed.
2. Run `wax registry list` and copy the installed ID.
3. Run `wax sync --design-system REMEMBERED_ID` in the app with that ID.
   Review and commit the config and lockfile diff.

The installed bundle must come from the same system and repository. Wax
updates all app languages bound to that system together. Ordinary sync and
`sync --upgrade` keep existing public revision pins.

## Offline and CI

Init and sync cache the locked registry under `.wax/cache/registries/`.
With a warm cache, `wax search Button --offline` uses that snapshot. A clean
checkout can validate the committed metadata offline and fetch the exact
locked commit when it needs the registry files.
[Install locked language packs for CI](./ci.md).

## Public coverage and provenance

Run `wax registry find --format json` and check `coverage`, `gaps`, and
`upstream` before using a revision. For example, shadcn/ui revision 1
covers the Radix base and uses `@/components/ui/<file>` imports.
Its token values cover the default neutral light theme.

A registry describes the source its publisher inspected. Check the upstream
version and import paths against your app. Report registry issues in the
[catalogue repository](https://github.com/Daio-io/wax-registries). Publish
corrections as new revisions and retain old revisions so apps can keep using
their pins.
