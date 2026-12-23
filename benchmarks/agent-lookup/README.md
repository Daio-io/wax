# Agent lookup benchmark

Measures how many tokens, how much time, and how much correctness a coding
agent gets when it builds small UI screens with Wax search versus reading the
design system's code. Published results appear in the root
[README](../../README.md#agent-benchmark-wax-vs-reading-the-code) and on the
[website](../../website/docs/benchmarks.md). The design is in the
[spec](../../docs/specs/2026-12-05-agent-lookup-benchmark-design.md).

This is manual tooling: it calls a real agent, costs money, and is not run in
CI. Agents can run it end to end with [SKILL.md](SKILL.md).

## Commands

```bash
node benchmarks/agent-lookup/prepare.mjs      # pinned wax + fixture apps (cached)
node benchmarks/agent-lookup/run.mjs --plan   # matrix, caps, estimate
node benchmarks/agent-lookup/run.mjs --yes    # run every session
node benchmarks/agent-lookup/report.mjs       # summary.json, README, website
node --test benchmarks/agent-lookup/test/     # unit tests (free)
```

Run any script with `--help` for options. To check the pipeline without an
agent, use the free replay adapter:

```bash
node benchmarks/agent-lookup/run.mjs --agent replay --systems shadcn --tasks sign-in \
  --reps 1 --out benchmarks/agent-lookup/.cache/replay --yes
```

## Layout

| Path | Contents |
| --- | --- |
| `benchmark.config.json` | Pinned Wax version, defaults, systems, tasks, and arms |
| `arms/*.md` | Prompt templates; `{{task}}` is the shared task text |
| `tasks/*.json` | Task prompt, output file, and per-system required components |
| `fixtures/` | Shared app files, per-system overlays, and upstream pins |
| `lib/adapters/` | Agent runners (`claude-code`, `replay`) |
| `lib/` | Prepare, workspace, grading, stats, and rendering |
| `results/<model>/<date>/` | Committed `meta.json`, `runs.jsonl`, and `summary.json` |
| `.cache/` | Ignored: wax install, fixtures, transcripts, smoke runs |

## Extending

- **Task**: add `tasks/<id>.json` with a checklist for every system, then add
  the id to `benchmark.config.json`.
- **Design system**: add `fixtures/<id>/fixture.json` (and an `overlay/` if
  needed) for a system in the public catalogue, add checklists to every task,
  then add the id to the config. Run `prepare.mjs` and confirm zero pristine
  type errors.
- **Agent**: add `lib/adapters/<id>.mjs` exporting `id`, `displayName`,
  `preflight()`, and `run()` that returns the shape `parseClaudeStream`
  produces plus `wallMs`, then register it in `lib/adapters/index.mjs`.

Changing tasks, prompts, fixtures, or grading changes the methodology. Do it
in its own PR, and do not compare results across methodologies.
