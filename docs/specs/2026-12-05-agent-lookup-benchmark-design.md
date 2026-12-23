# Agent Lookup Benchmark Design

**Status:** Accepted (implemented)

**Date:** 2026-12-05

**Audience:** Maintainers who run, extend, or cite the agent lookup benchmark

**Related:** [Registry search ADR](../adr/2026-10-22-registry-search.md) · [Public registry catalogue ADR](../adr/2026-11-16-public-registry-catalogue.md) · [Benchmark ADR](../adr/2026-12-05-agent-lookup-benchmark.md) · [Harness](../../benchmarks/agent-lookup/README.md) · [Published page](../../website/docs/benchmarks.md)

## Summary

The benchmark answers one question with data we can publish: when a coding
agent builds UI with a design system, how do token use, time, and correctness
change when it looks components up with Wax instead of reading the design
system's code?

Every session gives an agent one small UI task in a fresh copy of a fixture
app. Two arms share the task prompt and differ only in lookup tooling. A
deterministic grader checks each result. Results are committed, and a report
script regenerates the README and website views from them.

## Goals

- Produce numbers a skeptical reader can reproduce and audit: pinned inputs,
  raw per-session records, published methodology, and every result shown,
  including losses.
- Keep the harness agent-neutral. Tasks and arms are data; an adapter runs a
  session and reports normalized usage. Results always name the agent, model,
  and Wax version.
- Make reruns cheap to start: an agent can run the whole flow from
  [`SKILL.md`](../../benchmarks/agent-lookup/SKILL.md), and the scripts do all
  the measuring.

## Non-goals

- Testing whether an agent discovers Wax unprompted. The Wax arm is told to use Wax.
- Grading visual quality or UX with a model judge.
- Running in CI. Sessions cost money and need agent credentials.

## Design

### Arms

| Arm | Prompt | Tools in the workspace |
| --- | --- | --- |
| `baseline` (Code lookup) | Task text + "use the design system already in this repository" + "make sure `npm run typecheck` passes for your files" | No `wax` on `PATH`: a shim shadows any global install and exits 127 |
| `wax` (Wax search) | The baseline prompt, plus: use Wax with `--design-system public:<id>@<rev> --language react`, follow `.agents/skills/wax-search/SKILL.md`, read source only when Wax lacks a fact | `wax` (pinned release) on `PATH`; `skills/wax-search` copied into `.agents/skills/` |

The Wax arm uses the public selector directly instead of configuring the app
with `wax init`. That exercises public registry search as a new user would
first try it. Registry snapshots are prefetched during preparation so network
variance does not reach session timings.

### Design systems and fixtures

Fixtures cover both ways a design system reaches an app: copy-in source
(shadcn/ui, Neobrutalism Components) and an installed npm package (Radix
Themes). Each fixture is a Vite, React 19, and TypeScript app assembled by
`prepare.mjs` from:

1. shared files in `fixtures/_base/` and a per-system overlay,
2. design-system source extracted from the upstream archive at the commit
   recorded in the public registry's `provenance.json`, with import rewrites
   that mirror what the shadcn CLI does at install time,
3. dependencies pinned to exact versions, and
4. a git commit marking the pristine state.

Preparation fails loudly if the pinned upstream cannot be fetched, records the
fixture's pristine type-error count (zero for all current fixtures), and stores
a hash of the fixture definition so stale caches are rebuilt.

### Tasks

Three tasks, each needing four or five design-system components:
sign-in form, settings panel (with an explicit instruction to use tokens), and
project list with an empty state. Each task names its output file under
`src/screens/` and has a per-system checklist of required registry symbols,
expressed as `anyOf` groups (for example `Callout.Root` for Radix Themes where
shadcn/ui uses `Alert`).

### Isolation

Each session runs in a fresh temporary directory containing only the fixture
app. The Claude Code adapter runs headless with `--safe-mode` (no user
`CLAUDE.md`, skills, plugins, hooks, or MCP servers), `--disable-slash-commands`,
an empty strict MCP config, tools limited to `Bash, Read, Edit, Write, Glob,
Grep`, and no session persistence. Subagents and web tools are unavailable so
all work, and all usage, stays in the measured session. Wax state lives in a
harness-owned `WAX_HOME`.

### Caps

Per session: 15 minutes wall time, 60 turns, and $5 spend by default. A
session that hits a cap is recorded as `capped`, counts as a failure in the
pass rate, and is excluded from efficiency medians. The planner prints a cost
and duration estimate, and the runner requires confirmation or `--yes`.

### Measurement

- **Tokens** come from the agent's own usage report, summed over every model
  in the session. `total = input + cacheWrite + output`. Cache reads are
  reported separately: they are billed at a fraction of input cost and grow
  with session length, so mixing them in would hide the work difference.
- **Time** is wall-clock time measured by the harness around the session.
- **Tool behavior** is classified from the transcript: Wax commands, reads of
  `.agents/skills/`, and lookups whose path or command targets the design
  system's source (`src/components/ui` or `node_modules/@radix-ui/themes`).

### Grading

Grading is deterministic and identical for both arms:

1. The task file exists.
2. `tsc` reports no errors in files the agent added or changed under `src/`.
3. `wax scan --design-system public:<id>@<rev> --root src/screens` (pinned
   Wax, offline cache first) resolves every checklist group.

A run passes when the session completed and all three hold. The scan also
records adoption ratio, token references, and hard-coded style candidates for
the detail tables. Using Wax to grade is not a bias toward the Wax arm: the
scan reads the code both arms produce with the same registry.

### Aggregation and publishing

`report.mjs` keeps the last record per run id, then reports per arm, per task,
and per design system and task: medians with min and max, pass rate, average
checklist score, and relative change against the reference arm (the first arm,
`baseline`). It rewrites only the content between
`agent-lookup-benchmark:start` and `agent-lookup-benchmark:end` markers: HTML
comments in `README.md` and MDX comments in `website/docs/benchmarks.md`. It
also regenerates the chart in `website/static/img/benchmarks/`.

### Results layout

`benchmarks/agent-lookup/results/<model>/<date>/` holds `meta.json`,
`runs.jsonl`, and `summary.json`; the
[results README](../../benchmarks/agent-lookup/results/README.md) documents
the fields. Transcripts stay in the ignored `.cache/transcripts/` directory
because they are large. Reviewers can regenerate them by rerunning.

## Known biases and limits

- shadcn/ui and Radix Themes are well represented in model training data,
  which favors the code-lookup arm. Neobrutalism Components is included as a
  less familiar system.
- The Wax arm pays for reading the search skill.
- Three repetitions show direction, not tight confidence intervals. `--reps`
  raises the count.
- The source-lookup classifier is a heuristic over paths and commands. It
  counts targeted reads, not general searches across the whole repository.

## Changing the methodology

Changes to tasks, prompts, fixtures, caps, or grading are methodology changes.
Make them in their own PR, and do not compare results across methodologies.
Bumping the pinned Wax version is a normal rerun, recorded in `meta.json`.
