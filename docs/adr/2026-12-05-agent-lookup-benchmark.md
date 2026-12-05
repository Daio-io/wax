# ADR: Agent lookup benchmark

**Status:** Accepted  
**Date:** 2026-12-05  
**Type:** Engineering tooling and published claim  
**Related:** [Benchmark design spec](../specs/2026-12-05-agent-lookup-benchmark-design.md) · [Registry search ADR](./2026-10-22-registry-search.md) · [Public registry catalogue ADR](./2026-11-16-public-registry-catalogue.md)

## Context

Wax's pitch to agent users is that searching a registry is cheaper and more
accurate than reading a design system's code. We had no data for that claim.
Any number we publish has to survive a skeptical reader. That means pinned
inputs, a stated method, raw records, and no cherry-picking.

## Decision

1. **Prompt comparison, not discovery.** Two arms share the task prompt; the
   Wax arm is explicitly told to use Wax with the public registry selector and
   gets the `wax-search` skill. We measure the effect of using Wax, not whether
   agents find it.
2. **Public registries only.** Fixtures use shadcn/ui, Radix Themes, and
   Neobrutalism Components from the public catalogue, each pinned to the
   upstream commit its registry was generated from. No synthetic design system.
3. **Deterministic grading.** Typecheck of agent-touched files plus a
   `wax scan` checklist of required components. No model judge.
4. **Agent-neutral harness, Claude Code default.** Adapters normalize usage.
   Results record agent, model, and Wax version, and are stored per model.
5. **Manual, agent-runnable, committed.** Runs are started by a maintainer or
   an agent following `benchmarks/agent-lookup/SKILL.md`. Raw records are
   committed. README and website views are generated from them, and every
   result is published, including losses.

## Implementation summary

| Work | What shipped |
|------|--------------|
| Harness | `benchmarks/agent-lookup/` prepare, run, and report scripts; Claude Code and replay adapters; unit tests |
| Fixtures | Three pinned Vite and React fixture apps built from upstream archives |
| Publishing | README and `website/docs/benchmarks.md` marker blocks, SVG chart, methodology page |

## Consequences

- The claim on the README is backed by reproducible records and can be refreshed
  when Wax, registries, or models change.
- Well-known design systems make the measured advantage conservative.
- Each full run costs real money and hours. That is why it is manual and not part of CI.
- Methodology changes reset comparability, so they ship in separate PRs.
