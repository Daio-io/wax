---
title: wax-scan
sidebar_position: 3
---

# wax-scan

Use this skill to measure component and token usage from a fresh scan.

Safety boundary: Base the report on fresh scan data. Keep inferred token values out of registries.

## Run the scan

In a configured app, validate and scan.

```bash
wax validate
wax scan
```

An optional `wax sync` before validation refreshes registry inputs. For a
one-shot scan without app config, pass the source, language, and roots.
Use `--offline` only when the registry snapshot is cached.

```bash
wax scan --language react --root src --design-system public:shadcn@1
```

Use `wax init` to save the setup for repeat scans.

## Read the results

Run the skill's `scripts/extract-insights.sh` with the path to
`.wax/out/scan-merged.json`. Use the extracted counts to report adoption and
token matches. If validation fails, fix the configuration before reporting
results.

[Scan guide](../guides/scan.md) · [Read the skill](https://github.com/Daio-io/wax/blob/main/skills/wax-scan/SKILL.md)
