---
title: wax-refine-docs
sidebar_position: 5
---

# wax-refine-docs

Use this skill to improve the component documentation Wax extracts from
KDoc, Swift documentation comments, or JSDoc.

Safety boundary: Edit comments based on the implementation. Get separate approval for structural changes. Leave registry writes to the publisher workflow.

## Check what Wax extracts

1. From the design-system repository, run discovery with the matching
   language pack installed.

   ```bash
   wax registry discover --language react --root src --dry-run > before.json
   ```

2. Run the skill's `scripts/docs-coverage.sh` with the path to `before.json`.
   The script requires `jq`. Review missing summaries, parameter docs, guidance,
   and examples.
3. Apply approved comment edits. Run the package checks, then repeat the dry run
   and compare the reports.

[Read the skill](https://github.com/Daio-io/wax/blob/main/skills/wax-refine-docs/SKILL.md) · [Language examples](https://github.com/Daio-io/wax/tree/main/skills/wax-refine-docs/reference) · [Publish registry updates](./wax-registry-discover.md)
