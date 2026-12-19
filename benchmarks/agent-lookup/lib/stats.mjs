// Aggregates run records into the published summary. Efficiency medians use
// completed runs only; capped runs count as failures in the pass rate; runs
// that errored (infrastructure failures) are reported but excluded.

const METRICS = {
  totalTokens: (run) => run.metrics.tokens.total,
  cacheReadTokens: (run) => run.metrics.tokens.cacheRead,
  wallMs: (run) => run.metrics.wallMs,
  costUsd: (run) => run.metrics.costUsd,
  toolCalls: (run) => run.metrics.toolCalls,
  turns: (run) => run.metrics.turns,
  waxCalls: (run) => run.metrics.waxCalls,
  dsSourceLookups: (run) => run.metrics.dsSourceLookups,
};

export function median(values) {
  const sorted = values.filter((v) => typeof v === 'number' && Number.isFinite(v)).sort((a, b) => a - b);
  if (sorted.length === 0) return null;
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

function spread(values) {
  const nums = values.filter((v) => typeof v === 'number' && Number.isFinite(v));
  if (nums.length === 0) return { median: null, min: null, max: null };
  return { median: median(nums), min: Math.min(...nums), max: Math.max(...nums) };
}

/** Relative change from `reference` to `value`, e.g. -0.6 for 60% fewer. */
export function relativeChange(value, reference) {
  if (value === null || reference === null || reference === 0) return null;
  return (value - reference) / reference;
}

export function groupStats(runs) {
  const graded = runs.filter((run) => run.status !== 'error');
  const completed = graded.filter((run) => run.status === 'completed');
  const passes = graded.filter((run) => run.grade?.pass).length;
  const metrics = {};
  for (const [name, read] of Object.entries(METRICS)) metrics[name] = spread(completed.map(read));
  const checklistScores = graded.map((run) => run.grade?.checklist?.score ?? 0);
  return {
    runs: runs.length,
    graded: graded.length,
    completed: completed.length,
    capped: graded.length - completed.length,
    errors: runs.length - graded.length,
    passes,
    passRate: graded.length ? passes / graded.length : null,
    checklistScore: checklistScores.length
      ? checklistScores.reduce((a, b) => a + b, 0) / checklistScores.length
      : null,
    metrics,
  };
}

function deltas(stats, referenceStats) {
  const out = {};
  for (const name of Object.keys(METRICS)) {
    out[name] = relativeChange(stats.metrics[name].median, referenceStats.metrics[name].median);
  }
  out.passRatePoints =
    stats.passRate === null || referenceStats.passRate === null
      ? null
      : stats.passRate - referenceStats.passRate;
  return out;
}

function byArm(runs, armIds) {
  return Object.fromEntries(armIds.map((arm) => [arm, groupStats(runs.filter((r) => r.arm === arm))]));
}

/**
 * Builds summary.json. The first arm in `armIds` is the reference every other
 * arm is compared with.
 */
export function summarize(runs, { armIds, systems, tasks, meta }) {
  const [reference, ...others] = armIds;
  const withDeltas = (arms) => {
    const out = {};
    for (const arm of others) out[arm] = deltas(arms[arm], arms[reference]);
    return out;
  };
  const overall = byArm(runs, armIds);
  const cells = [];
  for (const system of systems) {
    for (const task of tasks) {
      const subset = runs.filter((r) => r.system === system && r.task === task);
      if (subset.length === 0) continue;
      const arms = byArm(subset, armIds);
      cells.push({ system, task, arms, deltas: withDeltas(arms) });
    }
  }
  const taskRows = tasks
    .map((task) => {
      const subset = runs.filter((r) => r.task === task);
      if (subset.length === 0) return null;
      const arms = byArm(subset, armIds);
      return { task, arms, deltas: withDeltas(arms) };
    })
    .filter(Boolean);
  return {
    schemaVersion: 1,
    meta,
    referenceArm: reference,
    overall: { arms: overall, deltas: withDeltas(overall) },
    tasks: taskRows,
    cells,
  };
}
