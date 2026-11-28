---
title: Get started
sidebar_position: 1
---

# Get started with Wax

Wax uses a design-system registry to answer two questions. Which component or
token should I use? Where does the app use it today?

Search the registry to check details such as a component's import path before
you write UI. Scan React, Jetpack Compose, or SwiftUI source to find usages
and hard-coded styles by file and line. Start with your team's registry or a
public registry like shadcn/ui.

## Run your first scan

1. [Install Wax](./installation.md) and run `wax --version`.
2. Choose your registry, then run `wax init` at the repository root. Check
   the source roots. Wax stores downloaded language packs in `~/.wax/`.
   [Set up a local or public registry](./initialize.md).
3. Check the configuration and scan.

   ```bash
   wax validate
   wax scan
   ```

Open `.wax/out/scan-merged.json` for source locations and token findings.

## Use Wax

- [Search for a component or token](../guides/search.md).
- [Create or update a registry](../guides/registries.md).
- [Run a one-shot scan or write an HTML report](../guides/scan.md).
- [Compare scans in CI](../guides/ci.md).

[Wax on GitHub](https://github.com/Daio-io/wax)
