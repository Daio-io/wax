---
name: wax-agent-lookup-benchmark
description: Use when asked to run, rerun, smoke-test, or publish the Wax agent lookup benchmark, which compares coding-agent tokens, time, and correctness when building UI with Wax search versus reading design-system code.
---

# Run the agent lookup benchmark

This benchmark gives a coding agent the same small UI tasks in two arms, code
lookup and Wax search, and records tokens, time, and deterministic correctness
for every session. You orchestrate; the scripts measure. Never estimate or
edit numbers yourself.

Read [the benchmark spec](../../docs/specs/2026-12-05-agent-lookup-benchmark-design.md)
if you need the methodology. This skill is repository tooling for maintainers.
It is not part of the shipped Wax skills.

## Before you start

- Work from the repository root on a branch, not `main`.
- You need Node.js 20 or later, npm, network access, and the agent CLI for the
  adapter (`claude` for the default `claude-code` adapter), signed in.
- Sessions are billed to the user's account. A full run is 54 sessions.

## 1. Prepare the fixtures

```bash
node benchmarks/agent-lookup/prepare.mjs
```

This installs the pinned Wax release into `benchmarks/agent-lookup/.cache/`
(the global `wax` is not touched) and builds one fixture app per design system
at the upstream commit its public registry was generated from. Unchanged
fixtures are skipped. Report any warnings to the user.

## 2. Show the plan and get approval

```bash
node benchmarks/agent-lookup/run.mjs --plan
```

Show the user the session count, caps, output directory, and cost and time
estimate. **Do not start until the user approves the spend.** Approval for one
run does not cover a later one.

For a smoke test, narrow the matrix and write outside `results/` so nothing is
published:

```bash
node benchmarks/agent-lookup/run.mjs --systems shadcn --tasks sign-in --reps 1 \
  --out benchmarks/agent-lookup/.cache/smoke --yes
```

## 3. Run

```bash
node benchmarks/agent-lookup/run.mjs --yes
```

A full run takes hours. Run it in the background and check its output
periodically. Each line reports one session's status, pass or fail, tokens,
time, and estimated cost. Results are appended to
`benchmarks/agent-lookup/results/<model>/<date>/runs.jsonl` as they finish, so
an interrupted run loses at most the sessions in flight.

If sessions errored, or the run was interrupted, continue it:

```bash
node benchmarks/agent-lookup/run.mjs --resume benchmarks/agent-lookup/results/<model>/<date> --yes
```

`--resume` reruns only errored or missing sessions. Capped and failed sessions
are real results. Never rerun them to improve the numbers.

## 4. Review before publishing

Check these and tell the user what you found:

- `meta.json` has `"pinned": true` under `wax`. If not, the user must agree to
  publish results from an unreleased Wax build, and the PR must say so.
- No sessions remain in `error` status.
- Every Wax-arm run has `metrics.waxCalls` above 0, and every code-lookup run
  has 0. Otherwise the prompts or PATH isolation are broken: stop and report.
- Look at outliers (the highest-token run per arm, any capped run). Read their
  transcripts in `benchmarks/agent-lookup/.cache/transcripts/` and summarize
  what happened. Do not delete or edit runs.

## 5. Publish

```bash
node benchmarks/agent-lookup/report.mjs --results benchmarks/agent-lookup/results/<model>/<date>
node --test benchmarks/agent-lookup/test/
```

The report writes `summary.json` next to the runs and updates the marked blocks
in `README.md` and `website/docs/benchmarks.md`, plus the chart in
`website/static/img/benchmarks/`. Review the diff. If the website toolchain is
available, also run `npm --prefix website ci && npm --prefix website test`.

Commit only when the user asks. Commit the results directory and the generated
README, website page, and chart together, for example
`docs: publish agent lookup benchmark results (2026-12-05)`. In the PR body,
include the headline table, the provenance line, and anything the review found.

## Rules

- Publish every run, including tasks where Wax loses or ties.
- Do not change tasks, prompts, fixtures, or grading in the same PR as results.
  A methodology change gets its own PR, and results are only comparable within
  one methodology.
- Do not commit anything under `benchmarks/agent-lookup/.cache/`.
