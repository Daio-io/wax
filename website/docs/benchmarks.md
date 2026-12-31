---
title: Agent benchmark
sidebar_position: 5
---

# Agent lookup benchmark

When a coding agent builds UI with a design system, it has to find the right
components and learn their props. It can read the design system's source, or
it can ask Wax. This benchmark measures the difference: the same small UI
tasks, the same agent and model, run once with each lookup method.

## Results

{/* agent-lookup-benchmark:start */}
No benchmark results are published yet.
{/* agent-lookup-benchmark:end */}

## What is compared

Each run gives an agent one task in a fresh copy of a small React app that
already has the design system installed. Two arms differ only in how the agent
looks components up:

| Arm | What the agent gets |
| --- | --- |
| **Code lookup** | The task prompt. The agent reads the design system's source or installed package to find components. Wax is not on `PATH`. |
| **Wax search** | The same task prompt, plus an instruction to use `wax search`, `wax component`, and `wax token` against the public registry, and the [`wax-search` skill](./skills/wax-search.md) in the workspace. The agent may still read source when Wax lacks a fact. |

The Wax arm is told to use Wax. The benchmark measures what changes when an
agent uses Wax, not whether it discovers Wax by itself.

### Design systems

All three come from the [public registry catalogue](./guides/search.md#try-a-public-registry).
Each fixture app pins the same upstream version its registry was generated from.

| Design system | Registry | How the app gets it |
| --- | --- | --- |
| shadcn/ui | `public:shadcn@1` | Copy-in components under `src/components/ui` |
| Radix Themes | `public:radix-themes@1` | The `@radix-ui/themes` npm package |
| Neobrutalism Components | `public:neobrutalism@1` | Copy-in components under `src/components/ui` |

### Tasks

1. **Sign-in form**: a card with email and password fields, a checkbox, two buttons, and an error alert.
2. **Settings panel**: a card with two switches, a select, and footer buttons, using design tokens.
3. **Project list with empty state**: a table with status badges, a row actions menu, and an empty state.

### What is measured

- **Tokens**: input and output tokens the agent processed, summed across every
  model call in the session. Cache reads are reported separately because they
  are cheap and grow with session length.
- **Time**: wall-clock time from session start to finish.
- **Correctness**: a run passes when the agent finished on its own, its files
  typecheck, and `wax scan` finds every design-system component the task
  requires (for example, the design system's `Button`, `Input`, and `Alert` for
  the sign-in form). Grading is deterministic; no model judges the output.
- **Behavior**: tool calls, Wax commands, and reads of the design system's
  source, which shows how often the Wax arm fell back to source.

Medians use runs that finished on their own. A run that hits the time, turn,
or spend cap counts as a failure in the pass rate and is left out of the
medians. Runs that fail for infrastructure reasons, such as an API outage, are
reported and rerun.

## Known biases

- shadcn/ui and Radix Themes are well known, so models already know much of
  their API. That helps the code-lookup arm and makes Wax's measured advantage
  conservative for those systems. Neobrutalism Components is less familiar to
  models.
- The Wax arm reads the `wax-search` skill, and those tokens are counted against it.
- Results are for one agent and model. Other agents and models will differ, so
  every published result names the agent, model, and Wax version that produced it.
- Three repetitions per task show the direction of the difference, but agent
  runs vary. Ranges are in the [raw results](https://github.com/Daio-io/wax/tree/main/benchmarks/agent-lookup/results).

## Run it yourself

The harness lives in
[`benchmarks/agent-lookup`](https://github.com/Daio-io/wax/tree/main/benchmarks/agent-lookup).
It needs Node.js 20 or later, npm, and the agent's CLI. Ask a coding agent to
follow the
[benchmark skill](https://github.com/Daio-io/wax/blob/main/benchmarks/agent-lookup/SKILL.md),
or run the steps yourself:

```bash
node benchmarks/agent-lookup/prepare.mjs
node benchmarks/agent-lookup/run.mjs --plan
node benchmarks/agent-lookup/run.mjs --yes
node benchmarks/agent-lookup/report.mjs
```

A full run is 54 agent sessions billed to your own account. The design is
described in the
[benchmark spec](https://github.com/Daio-io/wax/blob/main/docs/specs/2026-12-05-agent-lookup-benchmark-design.md).
