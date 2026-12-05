import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { parseClaudeStream, sessionArgs, sessionEnv } from '../lib/adapters/claude-code.mjs';
import {
  buildPrompt,
  listArg,
  loadConfig,
  loadFixture,
  loadTask,
  parseArgs,
  renderTemplate,
} from '../lib/config.mjs';
import { evaluateChecklist, newTypeErrors, resolvedRegistrySymbols, scanFacts } from '../lib/grade.mjs';
import { extractCodeBlock } from '../lib/prepare.mjs';
import {
  chartSvg,
  formatChange,
  formatDuration,
  formatPoints,
  formatTokens,
  headlineTable,
  readmeBlock,
  replaceMarkers,
  websiteBlock,
} from '../lib/render.mjs';
import { modelSlug } from '../lib/results.mjs';
import { median, relativeChange, summarize } from '../lib/stats.mjs';
import { classifyToolCalls, isWaxCommand } from '../lib/transcript.mjs';
import { parseTscOutput } from '../lib/typecheck.mjs';
import { sameVersion } from '../lib/wax.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
// Synthetic stream in Claude Code's stream-json shape (init, assistant, result).
const stream = readFileSync(path.join(here, 'fixtures', 'claude-stream.jsonl'), 'utf8');
const config = loadConfig();

test('config: every task has a checklist for every configured design system', () => {
  for (const taskId of config.tasks) {
    const task = loadTask(taskId);
    assert.match(task.file, /^src\/screens\/.+\.tsx$/);
    for (const system of config.systems) {
      const groups = task.checklist[system];
      assert.ok(groups?.length, `${taskId} has no checklist for ${system}`);
      for (const group of groups) assert.ok(group.anyOf.length > 0);
    }
  }
});

test('config: fixtures select an exact public catalogue revision', () => {
  for (const system of config.systems) {
    const fixture = loadFixture(system);
    assert.equal(fixture.id, system);
    assert.match(fixture.selector, /^public:[a-z0-9-]+@\d+$/);
    assert.ok(fixture.dsSourcePaths.length > 0);
  }
});

test('prompts: arms share the task text and only the Wax arm mentions Wax', () => {
  const task = loadTask('sign-in');
  const fixture = loadFixture('shadcn');
  const baseline = buildPrompt(config, 'baseline', task, fixture);
  const wax = buildPrompt(config, 'wax', task, fixture);
  assert.ok(baseline.startsWith(task.prompt));
  assert.ok(wax.startsWith(baseline));
  assert.doesNotMatch(baseline, /\bwax\b/i);
  assert.match(wax, /--design-system public:shadcn@1 --language react/);
  assert.match(wax, /\.agents\/skills\/wax-search\/SKILL\.md/);
  assert.doesNotMatch(wax, /\{\{/);
});

test('renderTemplate rejects missing values', () => {
  assert.equal(renderTemplate('a {{x}} b', { x: '1' }), 'a 1 b');
  assert.throws(() => renderTemplate('{{missing}}', {}), /missing/);
});

test('parseArgs handles values, inline values, and booleans', () => {
  const args = parseArgs(['--systems', 'a,b', '--reps=2', '--yes', '--keep-workspaces'], ['yes', 'keep-workspaces']);
  assert.deepEqual(listArg(args.systems, []), ['a', 'b']);
  assert.equal(args.reps, '2');
  assert.equal(args.yes, true);
  assert.equal(args.keepWorkspaces, true);
  assert.throws(() => parseArgs(['--model']), /needs a value/);
});

test('claude adapter isolates the session', () => {
  const args = sessionArgs({ prompt: 'p', model: 'm', maxTurns: 5, maxBudgetUsd: 2 });
  for (const flag of ['--safe-mode', '--disable-slash-commands', '--strict-mcp-config', '--no-session-persistence']) {
    assert.ok(args.includes(flag), flag);
  }
  assert.equal(args[args.indexOf('--tools') + 1], 'Bash,Read,Edit,Write,Glob,Grep');
  const previous = process.env.CLAUDECODE;
  process.env.CLAUDECODE = '1';
  try {
    const env = sessionEnv({ PATH: '/bench/bin' });
    assert.equal(env.CLAUDECODE, undefined);
    assert.equal(env.PATH, '/bench/bin');
  } finally {
    if (previous === undefined) delete process.env.CLAUDECODE;
    else process.env.CLAUDECODE = previous;
  }
});

test('parseClaudeStream sums usage across models and dedupes tool calls', () => {
  const session = parseClaudeStream(stream);
  assert.equal(session.status, 'completed');
  assert.equal(session.model, 'claude-sonnet-5-5');
  assert.equal(session.agentVersion, '2.1.332');
  assert.equal(session.turns, 6);
  assert.equal(session.costUsd, 0.21);
  assert.deepEqual(session.tokens, { input: 411, cacheWrite: 13600, cacheRead: 44100, output: 1230 });
  assert.equal(session.toolCalls.length, 6);
  assert.equal(session.finalText, 'Done: SignIn renders from App.');
});

test('parseClaudeStream reports caps and falls back to message usage', () => {
  const lines = stream.trim().split('\n');
  const result = JSON.parse(lines.at(-1));
  const capped = parseClaudeStream(
    [...lines.slice(0, -1), JSON.stringify({ ...result, subtype: 'error_max_turns', is_error: true })].join('\n'),
  );
  assert.equal(capped.status, 'capped');
  assert.equal(capped.capReason, 'max_turns');

  const killed = parseClaudeStream(lines.slice(0, -1).join('\n'));
  assert.equal(killed.status, 'error');
  assert.match(killed.error, /without a result/);
  // msg_2 appears twice in the stream and is counted once.
  assert.deepEqual(killed.tokens, { input: 11, cacheWrite: 13600, cacheRead: 44100, output: 1200 });
});

test('classifyToolCalls separates Wax commands, skill reads, and source lookups', () => {
  const session = parseClaudeStream(stream);
  const calls = classifyToolCalls(session.toolCalls, { dsSourcePaths: ['src/components/ui'] });
  assert.deepEqual(calls.byName, { Read: 2, Bash: 2, Grep: 1, Write: 1 });
  assert.equal(calls.waxCalls, 1);
  assert.equal(calls.skillReads, 1);
  assert.equal(calls.dsSourceLookups, 2);
});

test('classifyToolCalls counts batched shell calls in every category they touch', () => {
  const dsSourcePaths = loadFixture('shadcn').dsSourcePaths;
  const bash = (command) => ({ name: 'Bash', input: { command } });
  const calls = classifyToolCalls(
    [
      bash('cat .agents/skills/wax-search/SKILL.md; ls src/components/ui; wax search Card --compact'),
      bash('cd src/components; cat ui/card.tsx ui/input.tsx'),
      bash('cat > src/screens/SignIn.tsx <<EOF\nimport { Button } from "@/components/ui/button"\nEOF'),
      { name: 'Glob', input: { pattern: 'src/components/ui/*.tsx' } },
    ],
    { dsSourcePaths },
  );
  assert.equal(calls.waxCalls, 1);
  assert.equal(calls.skillReads, 1);
  assert.equal(calls.dsSourceLookups, 3);
});

test('isWaxCommand matches wax invocations only', () => {
  assert.ok(isWaxCommand('wax search button --compact'));
  assert.ok(isWaxCommand('cd app && wax component ds.button'));
  assert.ok(isWaxCommand('$(wax --version)'));
  assert.ok(!isWaxCommand('npm run waxy'));
  assert.ok(!isWaxCommand('cat .wax/out/scan.json'));
});

test('grading helpers', () => {
  const merged = {
    symbol_usage_summary: [
      { symbol: 'Button', registry_symbol: 'Button', symbol_kind: 'registry', match_status: 'resolved' },
      { symbol: 'Root', registry_symbol: 'TextField.Root', symbol_kind: 'registry', match_status: 'resolved' },
      { symbol: 'Card', symbol_kind: 'registry', match_status: 'candidate' },
      { symbol: 'MyCard', symbol_kind: 'local', match_status: 'local' },
    ],
    repo_summary: {
      metrics: { files_scanned: 1, invocation_adoption_ratio: 0.5 },
      counts: { raw_invocations: { resolved: 2, local: 1, unresolved: 0 }, tokens: { token_reference_site_count: 3, hardcoded_style_candidate_count: 1 } },
    },
  };
  assert.deepEqual(resolvedRegistrySymbols(merged), ['Button', 'TextField.Root']);
  const facts = scanFacts({ languages: [{ version: '1.0.0' }] }, merged);
  assert.equal(facts.tokenReferences, 3);
  assert.equal(facts.adoptionRatio, 0.5);

  const checklist = evaluateChecklist(
    [
      { label: 'Button', anyOf: ['Button'] },
      { label: 'Card', anyOf: ['Card'] },
      { label: 'Input', anyOf: ['Input', 'TextField.Root'] },
    ],
    facts.resolvedSymbols,
  );
  assert.deepEqual(checklist.missing.map((m) => m.label), ['Card']);
  assert.equal(checklist.satisfied[1].symbol, 'TextField.Root');
  assert.ok(Math.abs(checklist.score - 2 / 3) < 1e-9);

  const diagnostics = parseTscOutput(
    [
      'src/screens/SignIn.tsx(4,7): error TS2322: Type string is not assignable.',
      'src/components/ui/chart.tsx(1,1): error TS2307: Cannot find module.',
      'Found 2 errors.',
    ].join('\n'),
  );
  assert.equal(diagnostics.length, 2);
  const touched = [{ status: '??', file: 'src/screens/SignIn.tsx' }, { status: 'M', file: 'src/App.tsx' }];
  assert.deepEqual(newTypeErrors(diagnostics, touched).map((d) => d.code), ['TS2322']);
});

test('extractCodeBlock finds a titled fence', () => {
  const md = ['intro', '  ```css title="src/styles/globals.css"', '  @import "tailwindcss";', '  ```', 'after'].join('\n');
  assert.equal(extractCodeBlock(md, 'src/styles/globals.css'), '@import "tailwindcss";\n');
  assert.throws(() => extractCodeBlock(md, 'missing.css'), /no code block/);
});

test('version and path helpers', () => {
  assert.ok(sameVersion('0.12.0-alpha1', '0.12.0-alpha.1'));
  assert.ok(sameVersion('v0.13.0-alpha.1', '0.13.0-alpha.1'));
  assert.ok(!sameVersion('0.12.0-alpha.1', '0.13.0-alpha.1'));
  assert.equal(modelSlug('us.anthropic/claude:x'), 'us.anthropic-claude-x');
});

function fakeRun({ system = 'shadcn', task = 'sign-in', arm, rep = 1, status = 'completed', pass = true, tokens, wallMs = 60_000 }) {
  return {
    runId: `${system}__${task}__${arm}__r${rep}`,
    system,
    task,
    arm,
    rep,
    status,
    metrics: {
      wallMs,
      turns: 10,
      costUsd: tokens / 100_000,
      tokens: { input: 0, cacheWrite: tokens, cacheRead: tokens * 3, output: 0, total: tokens },
      toolCalls: 12,
      waxCalls: arm === 'wax' ? 3 : 0,
      dsSourceLookups: arm === 'wax' ? 1 : 6,
    },
    grade: status === 'error' ? undefined : { pass, checklist: { score: pass ? 1 : 0.5 } },
  };
}

const sampleRuns = [
  fakeRun({ arm: 'baseline', tokens: 100_000, wallMs: 240_000 }),
  fakeRun({ arm: 'baseline', rep: 2, tokens: 120_000, wallMs: 300_000, pass: false }),
  fakeRun({ arm: 'baseline', rep: 3, tokens: 500_000, status: 'capped', pass: false }),
  fakeRun({ arm: 'wax', tokens: 40_000, wallMs: 120_000 }),
  fakeRun({ arm: 'wax', rep: 2, tokens: 60_000, wallMs: 150_000 }),
  fakeRun({ arm: 'wax', rep: 3, tokens: 0, status: 'error' }),
  fakeRun({ task: 'settings', arm: 'baseline', tokens: 80_000 }),
  fakeRun({ task: 'settings', arm: 'wax', tokens: 50_000 }),
];
const sampleMeta = {
  agent: { id: 'claude-code', name: 'Claude Code', version: '2.1.332' },
  model: 'claude-sonnet-5-5',
  wax: { version: '0.13.0-alpha.1' },
  systems: ['shadcn'],
  tasks: ['sign-in', 'settings'],
  arms: ['baseline', 'wax'],
  reps: 3,
  finishedAt: '2026-12-05T18:00:00.000Z',
};

test('median and relativeChange', () => {
  assert.equal(median([3, 1, 2]), 2);
  assert.equal(median([4, 1, 2, 3]), 2.5);
  assert.equal(median([]), null);
  assert.equal(relativeChange(40, 100), -0.6);
  assert.equal(relativeChange(1, 0), null);
});

test('summarize: capped runs fail without skewing medians; errors are excluded', () => {
  const summary = summarize(sampleRuns, { armIds: ['baseline', 'wax'], systems: ['shadcn'], tasks: ['sign-in', 'settings'], meta: sampleMeta });
  const { baseline, wax } = summary.overall.arms;
  assert.equal(baseline.graded, 4);
  assert.equal(baseline.capped, 1);
  assert.equal(baseline.passes, 2);
  assert.equal(baseline.metrics.totalTokens.median, 100_000);
  assert.equal(wax.errors, 1);
  assert.equal(wax.graded, 3);
  assert.equal(wax.passRate, 1);
  assert.equal(wax.metrics.totalTokens.median, 50_000);
  assert.equal(summary.overall.deltas.wax.totalTokens, -0.5);
  assert.equal(summary.overall.deltas.wax.passRatePoints, 0.5);
  assert.equal(summary.cells.length, 2);
  assert.equal(summary.tasks[0].deltas.wax.totalTokens, (50_000 - 110_000) / 110_000);
});

test('formatters', () => {
  assert.equal(formatTokens(950), '950');
  assert.equal(formatTokens(1234), '1.2k');
  assert.equal(formatTokens(182_400), '182k');
  assert.equal(formatTokens(1_250_000), '1.25M');
  assert.equal(formatDuration(45_000), '45s');
  assert.equal(formatDuration(250_000), '4m 10s');
  assert.equal(formatChange(-0.654), '−65%');
  assert.equal(formatChange(0.12), '+12%');
  assert.equal(formatPoints(0.25), '+25 pts');
});

test('report rendering', () => {
  const summary = summarize(sampleRuns, { armIds: ['baseline', 'wax'], systems: ['shadcn'], tasks: ['sign-in', 'settings'], meta: sampleMeta });
  const headline = headlineTable(summary, config);
  assert.match(headline, /\| Median tokens \(excl\. cache reads\) \| 100k \| 50k \| −50% \|/);
  assert.match(headline, /\| Pass rate \| 2\/4 \(50%\) \| 3\/3 \(100%\) \| \+50 pts \|/);

  const readme = readmeBlock(summary, config, { resultsPath: 'benchmarks/agent-lookup/results/x', pagePath: 'website/docs/benchmarks.md' });
  assert.match(readme, /Claude Code 2\.1\.332 · `claude-sonnet-5-5` · Wax 0\.13\.0-alpha\.1 · 8 runs \(1 design system × 2 tasks × 3 reps per arm\) · 2026-12-05/);
  assert.match(readmeBlock(null, config, { pagePath: 'p.md' }), /No benchmark results are published yet/);

  const tasks = { 'sign-in': { title: 'Sign-in form' }, settings: { title: 'Settings panel' } };
  const page = websiteBlock(summary, config, tasks, { resultsDir: 'benchmarks/agent-lookup/results/x', chartUrl: '/img/c.svg' });
  assert.match(page, /\| shadcn \| Sign-in form \|/);
  assert.match(page, /Runs excluded for infrastructure errors \| 0 \| 1 \|/);

  const svg = chartSvg(summary, config, tasks);
  assert.match(svg, /^<svg /);
  assert.equal((svg.match(/<path class="s\d"/g) ?? []).length, 4);
  assert.match(svg, /Settings panel, Wax search: 50k tokens/);
  assert.match(svg, /prefers-color-scheme: dark/);
});

test('replaceMarkers swaps only the marked block', () => {
  const text = 'a\n<!-- x:start -->\nold\n<!-- x:end -->\nb';
  assert.equal(replaceMarkers(text, 'x', 'new'), 'a\n<!-- x:start -->\nnew\n<!-- x:end -->\nb');
  assert.throws(() => replaceMarkers('none', 'x', 'y'), /not found/);
  const mdx = 'a\n{/* x:start */}\nold\n{/* x:end */}\nb';
  assert.equal(replaceMarkers(mdx, 'x', 'new', { mdx: true }), 'a\n{/* x:start */}\nnew\n{/* x:end */}\nb');
});
