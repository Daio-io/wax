#!/usr/bin/env node
// Runs the agent lookup benchmark: every (design system × task × arm × rep)
// is one isolated agent session, graded deterministically and appended to
// results/<model>/<date>/runs.jsonl.
import { existsSync, readFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createInterface } from 'node:readline/promises';
import { getAdapter } from './lib/adapters/index.mjs';
import {
  BENCH_DIR,
  buildPrompt,
  CACHE_DIR,
  fixtureDir,
  listArg,
  loadConfig,
  loadFixture,
  loadTask,
  parseArgs,
  REPO_ROOT,
  sha256,
  WAX_HOME,
} from './lib/config.mjs';
import { gradeRun } from './lib/grade.mjs';
import { fixtureHash, readPreparedInfo } from './lib/prepare.mjs';
import { execOrThrow } from './lib/proc.mjs';
import {
  appendRun,
  defaultResultsDir,
  latestResultsDir,
  readMeta,
  readRuns,
  RESULTS_ROOT,
  writeMeta,
} from './lib/results.mjs';
import { median } from './lib/stats.mjs';
import { classifyToolCalls } from './lib/transcript.mjs';
import { formatDuration, formatTokens, formatUsd, plural } from './lib/render.mjs';
import { resolveWax } from './lib/wax.mjs';
import { createWorkspace, removeWorkspace, touchedFiles } from './lib/workspace.mjs';

const USAGE = `Usage: node benchmarks/agent-lookup/run.mjs [options]

Selection:
  --systems <ids>          Design systems (default: all in benchmark.config.json)
  --tasks <ids>            Tasks (default: all)
  --arms <ids>             Arms (default: all; the first is the reference)
  --reps <n>               Repetitions per system × task × arm (default: config)

Agent:
  --agent <id>             Runner adapter: claude-code or replay (default: config)
  --model <id>             Model id (default: config)
  --timeout-minutes <n>    Wall-time cap per run
  --max-turns <n>          Turn cap per run
  --max-budget-usd <n>     Spend cap per run
  --concurrency <n>        Sessions at once (default: config)

Wax:
  --wax-bin <path>         Use this wax build in the Wax arm (grading always uses the pinned release)

Output:
  --out <dir>              Results directory (default: results/<model>/<date>)
  --resume <dir>           Continue a results directory, rerunning only errored or missing runs
  --keep-workspaces        Keep each run's temp directory for inspection

Control:
  --plan                   Print the plan and estimate, then exit
  --yes                    Start without the confirmation prompt
  --help                   Show this help`;

function intArg(value, fallback, name) {
  if (value === undefined) return fallback;
  const n = Number(value);
  if (!Number.isFinite(n) || n <= 0) throw new Error(`--${name} must be a positive number`);
  return n;
}

function buildJobs({ systems, tasks, arms, reps }) {
  const jobs = [];
  for (let rep = 1; rep <= reps; rep += 1) {
    for (const system of systems) {
      for (const task of tasks) {
        for (const arm of arms) jobs.push({ system, task, arm, rep, runId: `${system}__${task}__${arm}__r${rep}` });
      }
    }
  }
  return jobs;
}

function estimatePerRun(config, model) {
  const latest = latestResultsDir(model);
  if (latest) {
    const runs = readRuns(latest).filter((run) => run.status === 'completed');
    const cost = median(runs.map((run) => run.metrics.costUsd));
    const wall = median(runs.map((run) => run.metrics.wallMs));
    if (cost !== null && wall !== null) {
      return { usd: cost, minutes: wall / 60_000, basis: `median of ${path.relative(BENCH_DIR, latest)}` };
    }
  }
  return {
    usd: config.defaults.estimatedUsdPerRun,
    minutes: config.defaults.estimatedMinutesPerRun,
    basis: 'benchmark.config.json defaults',
  };
}

async function confirm(question) {
  if (!process.stdin.isTTY) return false;
  const rl = createInterface({ input: process.stdin, output: process.stdout });
  const answer = await rl.question(question);
  rl.close();
  return /^y(es)?$/i.test(answer.trim());
}

async function checkFixtures(systems) {
  const problems = [];
  for (const id of systems) {
    const info = readPreparedInfo(id);
    if (!info || !existsSync(fixtureDir(id))) problems.push(`${id} is not prepared`);
    else if (info.fixtureHash !== (await fixtureHash(id))) problems.push(`${id} changed since it was prepared`);
  }
  if (problems.length) {
    throw new Error(`${problems.join('; ')}. Run: node benchmarks/agent-lookup/prepare.mjs`);
  }
}

async function repoCommit() {
  try {
    return (await execOrThrow('git', ['rev-parse', 'HEAD'], { cwd: REPO_ROOT })).stdout.trim();
  } catch {
    return null;
  }
}

async function runJob(job, ctx) {
  const fixture = ctx.fixtures[job.system];
  const task = ctx.tasks[job.task];
  const arm = ctx.config.arms[job.arm];
  const prompt = buildPrompt(ctx.config, job.arm, task, fixture);
  const startedAt = new Date().toISOString();
  const workspace = await createWorkspace({
    fixtureId: job.system,
    arm,
    runId: job.runId,
    waxBin: ctx.wax.bin,
  });
  try {
    const session = await ctx.adapter.run({
      cwd: workspace.app,
      prompt,
      model: ctx.model,
      env: { PATH: `${workspace.bin}${path.delimiter}${process.env.PATH}`, WAX_HOME },
      timeoutMs: ctx.caps.timeoutMinutes * 60_000,
      maxTurns: ctx.caps.maxTurns,
      maxBudgetUsd: ctx.caps.maxBudgetUsd,
      transcriptPath: path.join(ctx.transcriptDir, `${job.runId}.jsonl`),
      replay: {
        source: path.join(BENCH_DIR, 'test', 'fixtures', 'replay', job.system, path.basename(task.file)),
        target: task.file,
      },
    });
    const touched = await touchedFiles(workspace.app);
    const grade = await gradeRun({ app: workspace.app, task, fixture, waxBin: ctx.graderWax.bin, touched, session });
    const calls = classifyToolCalls(session.toolCalls, fixture);
    const tokens = { ...session.tokens, total: session.tokens.input + session.tokens.cacheWrite + session.tokens.output };
    return {
      schemaVersion: 1,
      runId: job.runId,
      system: job.system,
      task: job.task,
      arm: job.arm,
      rep: job.rep,
      startedAt,
      status: session.status,
      capReason: session.capReason,
      error: session.error,
      agent: { id: ctx.adapter.id, version: session.agentVersion ?? ctx.agentVersion, model: session.model ?? ctx.model },
      promptSha256: sha256(prompt),
      metrics: {
        wallMs: session.wallMs,
        apiMs: session.apiMs,
        turns: session.turns,
        costUsd: session.costUsd,
        tokens,
        toolCalls: calls.total,
        waxCalls: calls.waxCalls,
        dsSourceLookups: calls.dsSourceLookups,
        skillReads: calls.skillReads,
      },
      toolCallsByName: calls.byName,
      tokensByModel: session.tokensByModel,
      touchedFiles: touched.map((t) => t.file),
      grade,
    };
  } finally {
    if (!ctx.keepWorkspaces) await removeWorkspace(workspace);
    else console.log(`  kept ${workspace.root}`);
  }
}

/** Transcripts stay out of git; key them by results directory. */
function transcriptKey(outDir) {
  const rel = path.relative(RESULTS_ROOT, outDir);
  const inside = rel && !rel.startsWith('..') && !path.isAbsolute(rel);
  return (inside ? rel : path.basename(outDir)).replaceAll(path.sep, '__');
}

async function pool(items, size, worker) {
  let next = 0;
  const lanes = Array.from({ length: Math.min(size, items.length) }, async () => {
    while (next < items.length) {
      const index = next;
      next += 1;
      await worker(items[index], index);
    }
  });
  await Promise.all(lanes);
}

async function main() {
  const args = parseArgs(process.argv.slice(2), ['plan', 'yes', 'keep-workspaces', 'help']);
  if (args.help) {
    console.log(USAGE);
    return;
  }
  const config = loadConfig();
  const resumeDir = args.resume ? path.resolve(args.resume) : null;
  const prior = resumeDir ? readMeta(resumeDir) : null;
  if (resumeDir && !prior) throw new Error(`${resumeDir} has no meta.json to resume`);
  // A resumed run keeps its original matrix and model unless flags override them.
  const systems = listArg(args.systems, prior?.systems ?? config.systems);
  const taskIds = listArg(args.tasks, prior?.tasks ?? config.tasks);
  const armIds = listArg(args.arms, prior?.arms ?? Object.keys(config.arms));
  for (const arm of armIds) if (!config.arms[arm]) throw new Error(`unknown arm "${arm}"`);
  const reps = intArg(args.reps, prior?.reps ?? config.defaults.reps, 'reps');
  const model = args.model ?? prior?.model ?? config.defaults.model;
  const concurrency = intArg(args.concurrency, config.defaults.concurrency, 'concurrency');
  const caps = {
    timeoutMinutes: intArg(args.timeoutMinutes, config.defaults.timeoutMinutes, 'timeout-minutes'),
    maxTurns: intArg(args.maxTurns, config.defaults.maxTurns, 'max-turns'),
    maxBudgetUsd: intArg(args.maxBudgetUsd, config.defaults.maxBudgetUsdPerRun, 'max-budget-usd'),
  };
  const fixtures = Object.fromEntries(systems.map((id) => [id, loadFixture(id)]));
  const tasks = Object.fromEntries(taskIds.map((id) => [id, loadTask(id)]));
  const adapter = getAdapter(args.agent ?? config.defaults.agent);

  const outDir = resumeDir ?? path.resolve(args.out ?? defaultResultsDir(model));
  const existing = resumeDir ? readRuns(outDir) : [];
  const done = new Set(existing.filter((run) => run.status !== 'error').map((run) => run.runId));
  const jobs = buildJobs({ systems, tasks: taskIds, arms: armIds, reps }).filter((job) => !done.has(job.runId));

  const estimate = estimatePerRun(config, model);
  console.log(`Agent lookup benchmark`);
  console.log(`  agent      ${adapter.displayName} (${adapter.id}), model ${model}`);
  console.log(`  matrix     ${plural(systems.length, 'system')} × ${plural(taskIds.length, 'task')} × ${plural(armIds.length, 'arm')} × ${plural(reps, 'rep')}`);
  console.log(`  sessions   ${jobs.length}${done.size ? ` (${done.size} already recorded)` : ''}`);
  console.log(`  caps       ${caps.timeoutMinutes} min, ${caps.maxTurns} turns, $${caps.maxBudgetUsd} per session`);
  console.log(`  output     ${path.relative(REPO_ROOT, outDir)}`);
  if (adapter.id !== 'replay') {
    const usd = jobs.length * estimate.usd;
    const hours = (jobs.length * estimate.minutes) / concurrency / 60;
    console.log(`  estimate   ~$${usd.toFixed(0)} at list prices, ~${hours.toFixed(1)} h with concurrency ${concurrency} (${estimate.basis})`);
  }
  if (args.plan) return;
  if (jobs.length === 0) {
    console.log('Nothing to run.');
    return;
  }

  const preflight = await adapter.preflight();
  if (!preflight.ok) throw new Error(preflight.error);
  await checkFixtures(systems);
  const wax = await resolveWax(config.wax.version, { waxBin: args.waxBin, log: console.log });
  if (!wax.pinned) console.log(`  warning: wax ${wax.version} is not the pinned ${config.wax.version}; results will say so.`);
  // Grading never depends on the arm's tooling: it always uses the pinned release.
  const graderWax = args.waxBin ? await resolveWax(config.wax.version, { log: console.log }) : wax;

  if (!args.yes && !(await confirm(`Start ${jobs.length} agent sessions? [y/N] `))) {
    console.log(process.stdin.isTTY ? 'Cancelled.' : 'Not a TTY: pass --yes to start.');
    process.exitCode = 1;
    return;
  }

  const meta = {
    schemaVersion: 1,
    createdAt: prior?.createdAt ?? new Date().toISOString(),
    finishedAt: null,
    repoCommit: await repoCommit(),
    agent: { id: adapter.id, name: adapter.displayName, version: preflight.version },
    model,
    wax: {
      version: wax.version,
      pinnedVersion: config.wax.version,
      pinned: wax.pinned,
      source: wax.source,
      graderVersion: graderWax.version,
      languagePackVersion: readPreparedInfo(systems[0])?.wax?.languagePackVersion ?? null,
    },
    systems,
    tasks: taskIds,
    arms: armIds,
    reps,
    caps,
    concurrency,
    prompts: {
      arms: Object.fromEntries(
        armIds.map((arm) => [arm, sha256(readFileSync(path.join(BENCH_DIR, config.arms[arm].promptFile), 'utf8'))]),
      ),
      tasks: Object.fromEntries(taskIds.map((id) => [id, sha256(tasks[id].prompt)])),
    },
    fixtures: Object.fromEntries(systems.map((id) => [id, readPreparedInfo(id)])),
    host: { platform: process.platform, arch: process.arch, node: process.version, cpus: os.cpus().length },
  };
  await writeMeta(outDir, meta);

  const ctx = {
    config,
    fixtures,
    tasks,
    adapter,
    agentVersion: preflight.version,
    model,
    caps,
    wax,
    graderWax,
    keepWorkspaces: Boolean(args.keepWorkspaces),
    transcriptDir: path.join(CACHE_DIR, 'transcripts', transcriptKey(outDir)),
  };
  console.log(`  transcripts ${path.relative(REPO_ROOT, ctx.transcriptDir)}`);
  let finished = 0;
  await pool(jobs, concurrency, async (job) => {
    let record;
    try {
      record = await runJob(job, ctx);
    } catch (error) {
      record = {
        schemaVersion: 1,
        runId: job.runId,
        system: job.system,
        task: job.task,
        arm: job.arm,
        rep: job.rep,
        startedAt: new Date().toISOString(),
        status: 'error',
        error: `harness: ${error.message}`,
      };
    }
    await appendRun(outDir, record);
    finished += 1;
    const m = record.metrics;
    const outcome =
      record.status === 'error'
        ? `ERROR ${record.error}`
        : `${record.status}${record.capReason ? ` (${record.capReason})` : ''}, ${record.grade.pass ? 'pass' : 'fail'}, ${formatTokens(m.tokens.total)} tokens, ${formatDuration(m.wallMs)}, ${formatUsd(m.costUsd)}`;
    console.log(`[${finished}/${jobs.length}] ${job.runId}: ${outcome}`);
  });

  meta.finishedAt = new Date().toISOString();
  await writeMeta(outDir, meta);
  const all = readRuns(outDir);
  const errors = all.filter((run) => run.status === 'error').length;
  console.log(`Done. ${all.length} runs recorded in ${path.relative(REPO_ROOT, outDir)}${errors ? `, ${errors} errored (rerun with --resume)` : ''}.`);
  console.log(`Next: node benchmarks/agent-lookup/report.mjs --results ${path.relative(REPO_ROOT, outDir)}`);
}

main().catch((error) => {
  console.error(error.message);
  process.exit(1);
});
