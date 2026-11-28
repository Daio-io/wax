---
title: Continuous integration
sidebar_position: 4
---

# Run Wax in CI

Commit the config, lockfile, and local registry files from setup.
[Set up a repository](../getting-started/initialize.md).

1. Install Wax and `jq` on the runner. Install each language pack at its
   lockfile version.

   ```bash
   set -euo pipefail
   jq -r '.languages | to_entries[] | "\(.key)@\(.value.version)"' .wax/wax.lock.json |
     while IFS= read -r pack; do
       wax language install "$pack"
     done
   ```

2. Validate and scan.

   ```bash
   wax validate
   wax scan --no-auto-install --strict \
     --output json-summary=.wax/out/summary.json \
     --output markdown=.wax/out/summary.md
   ```

   `--no-auto-install` requires the locked packs to be installed already.
   `--strict` fails the job if any language reports a partial or failed scan.

3. Upload `.wax/out/` as a CI artifact. To compare runs, download the previous
   summary and pass its path to `--baseline` on the next scan.

[GitHub Actions example](https://github.com/Daio-io/wax/blob/main/docs/ci-scan-summary.md)
