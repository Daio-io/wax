import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const BENCH_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const REPO_ROOT = path.resolve(BENCH_DIR, '..', '..');
export const CACHE_DIR = process.env.WAX_BENCH_CACHE
  ? path.resolve(process.env.WAX_BENCH_CACHE)
  : path.join(BENCH_DIR, '.cache');
export const WAX_HOME = path.join(CACHE_DIR, 'wax-home');

export function readJson(file) {
  return JSON.parse(readFileSync(file, 'utf8'));
}

export function loadConfig() {
  return readJson(path.join(BENCH_DIR, 'benchmark.config.json'));
}

export function loadTask(id) {
  const file = path.join(BENCH_DIR, 'tasks', `${id}.json`);
  if (!existsSync(file)) throw new Error(`unknown task "${id}"`);
  return readJson(file);
}

export function loadFixture(id) {
  const file = path.join(BENCH_DIR, 'fixtures', id, 'fixture.json');
  if (!existsSync(file)) throw new Error(`unknown design system "${id}"`);
  return readJson(file);
}

export function loadSharedFixture() {
  return readJson(path.join(BENCH_DIR, 'fixtures', 'shared.json'));
}

export function fixtureDir(id) {
  return path.join(CACHE_DIR, 'fixtures', id);
}

export function renderTemplate(template, values) {
  return template.replace(/\{\{(\w+)\}\}/g, (match, key) => {
    if (!(key in values)) throw new Error(`template value "${key}" is missing`);
    return values[key];
  });
}

/** Builds the exact prompt one arm sends for one task and design system. */
export function buildPrompt(config, armId, task, fixture) {
  const arm = config.arms[armId];
  if (!arm) throw new Error(`unknown arm "${armId}"`);
  const template = readFileSync(path.join(BENCH_DIR, arm.promptFile), 'utf8');
  return renderTemplate(template, {
    task: task.prompt,
    systemName: fixture.name,
    selector: fixture.selector,
    language: fixture.language,
  }).trim();
}

export function sha256(text) {
  return createHash('sha256').update(text).digest('hex');
}

/** Parses `--flag value`, `--flag=value`, and boolean `--flag` arguments. */
export function parseArgs(argv, booleans = []) {
  const args = { _: [] };
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (!token.startsWith('--')) {
      args._.push(token);
      continue;
    }
    const [rawKey, inline] = token.slice(2).split(/=(.*)/s, 2);
    const key = rawKey.replace(/-([a-z])/g, (_, c) => c.toUpperCase());
    if (booleans.includes(rawKey)) {
      args[key] = inline === undefined ? true : inline !== 'false';
    } else if (inline !== undefined) {
      args[key] = inline;
    } else {
      const next = argv[i + 1];
      if (next === undefined || next.startsWith('--')) throw new Error(`--${rawKey} needs a value`);
      args[key] = next;
      i += 1;
    }
  }
  return args;
}

export function listArg(value, fallback) {
  if (value === undefined) return fallback;
  return String(value)
    .split(',')
    .map((item) => item.trim())
    .filter(Boolean);
}
