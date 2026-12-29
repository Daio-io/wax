---
title: Search
sidebar_position: 2
---

# Search components and tokens

Use `wax search` to find a registry entry by name or intent. Use the entry ID
and snapshot digest to fetch its details from the same registry version.

## Try a public registry

1. Search shadcn/ui revision 1 for Button. You can run this outside an app.

   ```bash
   wax search Button --design-system public:shadcn@1 --language react \
     --kind component --format json --limit 1
   ```

2. Find the `ds.button` result. Copy its `snapshot.digest` and replace
   `DIGEST_FROM_SEARCH` in this command.

   ```bash
   wax component ds.button --design-system public:shadcn@1 --language react \
     --snapshot DIGEST_FROM_SEARCH --format json
   ```

   The detail response includes the registered symbol and import path.
   Use `wax token` in place of `wax component` for a token result.

Run `wax registry find` to see other public revisions.
[Set up your app with a public registry](../getting-started/initialize.md#initialize-from-an-exact-public-revision).

## Search your app's registry

Run these commands at the root of an initialized app.

```bash
wax search "primary action" --kind component --compact
wax search "brand color" --kind token --format json
wax search --all --kind token --compact
```

Wax uses the registry pinned in the app lockfile. Outside an app, pass
`--design-system` with a remembered ID, local path, URL, or Git source.
Keep the same source and language when you fetch details.

A multi-word query also returns entries that match only some of its words, so
`"empty state"` can find `Empty`. These rank below entries that match the whole
query, and entries matching more words come first.

Use the `--all` command above to browse the token inventory without a query.
When a compact search has no matches, Wax prints `results=0` followed by an
`inventory` line with component and token counts and the token categories
present in the selected snapshots.

`--offline` uses cached snapshots. Use `--format json` for scripts. An empty
JSON `results` array means no entries matched.

[CLI options](../reference/cli.md#wax-search) · [Agent lookup workflow](../skills/wax-search.md)
