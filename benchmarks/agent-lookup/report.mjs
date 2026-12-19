#!/usr/bin/env node
// Summarizes a results directory and updates the published views: the README
// block, the website benchmark page block, and the website chart.
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { loadConfig, loadTask, parseArgs, REPO_ROOT } from './lib/config.mjs';
import { chartSvg, readmeBlock, replaceMarkers, websiteBlock } from './lib/render.mjs';
import { latestResultsDir, readMeta, readRuns } from './lib/results.mjs';
import { summarize } from './lib/stats.mjs';

const MARKER = 'agent-lookup-benchmark';
const USAGE = `Usage: node benchmarks/agent-lookup/report.mjs [options]

Options:
  --results <dir>  Results directory (default: latest for --model)
  --model <id>     Model whose latest results to publish (default: config)
  --stdout         Print the summary tables instead of writing files
  --help           Show this help`;

async function updateFile(file, body, options) {
  const text = await readFile(file, 'utf8');
  const next = replaceMarkers(text, MARKER, body, options);
  if (next !== text) await writeFile(file, next);
  return next !== text;
}

async function main() {
  const args = parseArgs(process.argv.slice(2), ['stdout', 'help']);
  if (args.help) {
    console.log(USAGE);
    return;
  }
  const config = loadConfig();
  const model = args.model ?? config.defaults.model;
  const dir = args.results ? path.resolve(args.results) : latestResultsDir(model);
  const readme = path.join(REPO_ROOT, config.report.readme);
  const page = path.join(REPO_ROOT, config.report.websitePage);
  const chart = path.join(REPO_ROOT, config.report.websiteChart);
  const pagePath = path.relative(REPO_ROOT, page).replaceAll(path.sep, '/');

  let summary = null;
  let resultsDir = null;
  let tasks = {};
  if (dir) {
    const meta = readMeta(dir);
    const runs = readRuns(dir);
    if (!meta || runs.length === 0) throw new Error(`${dir} has no meta.json or runs.jsonl`);
    if (!meta.finishedAt) {
      console.warn('warning: this run has not finished; publishing partial results.');
      meta.finishedAt = runs.map((run) => run.startedAt).sort().at(-1);
    }
    tasks = Object.fromEntries(meta.tasks.map((id) => [id, loadTask(id)]));
    summary = summarize(runs, { armIds: meta.arms, systems: meta.systems, tasks: meta.tasks, meta });
    resultsDir = path.relative(REPO_ROOT, dir).replaceAll(path.sep, '/');
    await writeFile(path.join(dir, 'summary.json'), `${JSON.stringify(summary, null, 2)}\n`);
    console.log(`Wrote ${resultsDir}/summary.json`);
  } else {
    console.log(`No results for ${model}; writing placeholders.`);
  }

  const readmeBody = readmeBlock(summary, config, { resultsPath: resultsDir, pagePath });
  const chartUrl = `/img/${path.relative(path.join(REPO_ROOT, 'website', 'static', 'img'), chart).replaceAll(path.sep, '/')}`;
  const pageBody = websiteBlock(summary, config, tasks, { resultsDir, chartUrl });
  if (args.stdout) {
    console.log(`\n${readmeBody}\n\n${pageBody}`);
    return;
  }
  console.log(`${(await updateFile(readme, readmeBody)) ? 'Updated' : 'Unchanged'} ${config.report.readme}`);
  console.log(`${(await updateFile(page, pageBody, { mdx: true })) ? 'Updated' : 'Unchanged'} ${config.report.websitePage}`);
  if (summary) {
    await mkdir(path.dirname(chart), { recursive: true });
    await writeFile(chart, chartSvg(summary, config, tasks));
    console.log(`Wrote ${config.report.websiteChart}`);
  }
}

main().catch((error) => {
  console.error(error.message);
  process.exit(1);
});
