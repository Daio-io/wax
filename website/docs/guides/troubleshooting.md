---
title: Troubleshooting
sidebar_position: 5
---

# Troubleshooting

## `wax init` needs a terminal

For scripts, select each language with `--language`.

```bash
wax init --non-interactive --language react
```

## A language pack is missing

Replace `VERSION_FROM_LOCKFILE` with the value of `languages.react.version`
in `.wax/wax.lock.json`.

```bash
wax language install react@VERSION_FROM_LOCKFILE
wax language doctor
wax scan --no-auto-install
```

## A local registry has digest drift

After editing a local React registry, run `wax language update react` to
refresh its lock entry. This can also update the language pack. Review the
lockfile diff, then run `wax validate`.

## Registry lookup fails

- `offline_cache_miss`. Run the lookup online once to cache the snapshot.
- `snapshot_mismatch`. Use the digest and the source selectors from the same search.
- `ambiguous_entry`. Pass `--language` or a specific registry source.

## A scan is partial

Open `.wax/out/scan-merged.json` and check the language diagnostics. If Wax
didn't find the source directory, check `languages.<id>.roots` in
`.wax/wax.config.json`. Fix the reported issue and rerun the scan.

[Report a Wax issue](https://github.com/Daio-io/wax/issues)
