# Benchmark results

Each benchmark run writes `<model>/<date>/` with three files. Commit all three
for published runs; never edit them by hand.

## `meta.json`

The run's provenance: repository commit, agent and version, model, Wax version
(and whether it is the pinned release), language-pack version, matrix, caps,
SHA-256 of each arm template and task prompt, and each fixture's prepared state
(upstream commit, resolved dependency versions, pristine type-error count).

## `runs.jsonl`

One JSON object per session. A rerun with `--resume` appends a new line for the
same `runId`; readers keep the last line per `runId`.

| Field | Meaning |
| --- | --- |
| `runId` | `<system>__<task>__<arm>__r<rep>` |
| `status` | `completed`, `capped` (`capReason`: `timeout`, `max_turns`, `budget`), or `error` |
| `metrics.tokens` | `input`, `cacheWrite`, `cacheRead`, `output`, and `total` (= input + cacheWrite + output), summed over all model calls |
| `metrics.wallMs` | Session wall time measured by the harness |
| `metrics.costUsd` | Agent-reported cost at list prices |
| `metrics.toolCalls`, `waxCalls`, `dsSourceLookups`, `skillReads` | Tool-call counts from the transcript |
| `grade.pass` | Completed, typechecks, and every checklist component resolved by `wax scan` |
| `grade.typecheck` | New type errors in files the agent touched |
| `grade.checklist` | Required components found and missing |
| `grade.scan` | Resolved registry symbols, adoption ratio, token references, hard-coded style candidates |

## `summary.json`

Written by `report.mjs`: per-arm, per-task, and per-cell medians with min and
max, pass rates, and changes against the reference arm.
