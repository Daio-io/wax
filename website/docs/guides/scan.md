---
title: Scan
sidebar_position: 3
---

# Scan a repository

Run these commands from your configured app's root.

```bash
wax validate
wax scan
```

Open `.wax/out/scan-merged.json` for component usage, token references, and
hard-coded styles with source locations. The terminal shows a summary. Add
`--strict` to fail the run when a language is partial or failed. Wax writes the
available results before returning the error.

Optionally run `wax sync` before validation to refresh remembered registry
sources. [Set up a repository](../getting-started/initialize.md).

## Scan without configuration

From a React app with shadcn/ui code in `src` and without `.wax/wax.config.json`,
run this one-shot scan. Wax writes cache data and `.wax/out/`.

```bash
wax scan --language react --root src --design-system public:shadcn@1
```

Wax counts this usage because the import path matches the registry.

```tsx
import { Button } from '@/components/ui/button';

export function SaveAction() {
  return <Button>Save</Button>;
}
```

Replace `src` with your source directory. Repeat `--root` for more directories.
You can also pass a local registry path, URL, Git source, or remembered
design-system ID to `--design-system`. A Git source accepts `--tag`.
Use `--offline` once Wax has cached the selected registry snapshot.

Run `wax init` to save your setup for repeat scans.

## Write an HTML report

In a configured app, write and open `.wax/out/report.html` in your browser.

```bash
wax scan --output html=.wax/out/report.html
```

For a machine-readable summary on stdout, run `wax scan --format json-summary`.
For a named root group, run `wax scan --root-group web` after
[configuring the group](../reference/configuration.md#scan-root-groups).

[Output fields and formats](../reference/scan-output.md) · [CI and baseline comparisons](./ci.md)
