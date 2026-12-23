import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { appendFile, mkdir, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { BENCH_DIR } from './config.mjs';

export const RESULTS_ROOT = path.join(BENCH_DIR, 'results');

/** Model ids become directory names; keep them filesystem-safe. */
export function modelSlug(model) {
  return model.replace(/[^A-Za-z0-9._-]+/g, '-');
}

export function defaultResultsDir(model, date = new Date()) {
  const base = path.join(RESULTS_ROOT, modelSlug(model), date.toISOString().slice(0, 10));
  if (!existsSync(base)) return base;
  for (let n = 2; ; n += 1) {
    const candidate = `${base}-${n}`;
    if (!existsSync(candidate)) return candidate;
  }
}

/** Latest results directory for a model, by name (dates sort lexically). */
export function latestResultsDir(model) {
  const dir = path.join(RESULTS_ROOT, modelSlug(model));
  if (!existsSync(dir)) return null;
  const runs = readdirSync(dir, { withFileTypes: true })
    .filter((entry) => entry.isDirectory() && existsSync(path.join(dir, entry.name, 'runs.jsonl')))
    .map((entry) => entry.name)
    .sort((a, b) => a.localeCompare(b, 'en', { numeric: true }));
  return runs.length ? path.join(dir, runs.at(-1)) : null;
}

/** Reads runs.jsonl keeping the last record per run id (reruns replace errors). */
export function readRuns(dir) {
  const file = path.join(dir, 'runs.jsonl');
  if (!existsSync(file)) return [];
  const byId = new Map();
  for (const line of readFileSync(file, 'utf8').split('\n')) {
    if (!line.trim()) continue;
    const run = JSON.parse(line);
    byId.set(run.runId, run);
  }
  return [...byId.values()];
}

export function readMeta(dir) {
  const file = path.join(dir, 'meta.json');
  return existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : null;
}

export async function writeMeta(dir, meta) {
  await mkdir(dir, { recursive: true });
  await writeFile(path.join(dir, 'meta.json'), `${JSON.stringify(meta, null, 2)}\n`);
}

export async function appendRun(dir, run) {
  await mkdir(dir, { recursive: true });
  await appendFile(path.join(dir, 'runs.jsonl'), `${JSON.stringify(run)}\n`);
}
