---
title: wax-registry-discover
sidebar_position: 4
---

# wax-registry-discover

Use this skill to review new or changed entries in a design system's registry.

Safety boundary: Preview changes first, preserve authored fields, and get explicit approval before editing. Edit the publisher's registry.

## Preview and apply changes

1. Preview discovery in the design-system repository with the matching
   language pack installed.

   ```bash
   wax registry discover --language react --root src --dry-run
   ```

2. Review additions and updates. Apply only approved edits to the publisher
   registry. Review removals separately and preserve authored IDs, values, and
   extensions.
3. Run `wax validate` after writing the publisher registry. In a consuming app,
   run `wax sync` and `wax scan` to see the effect of the updated entries.

[Create a registry](../guides/registries.md) · [Read the skill](https://github.com/Daio-io/wax/blob/main/skills/wax-registry-discover/SKILL.md) · [Token maintenance](https://github.com/Daio-io/wax/blob/main/skills/wax-registry-discover/token-value-maintenance.md)
