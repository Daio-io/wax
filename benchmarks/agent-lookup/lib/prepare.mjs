import { createWriteStream, existsSync } from 'node:fs';
import { cp, mkdir, mkdtemp, readdir, readFile, rm, stat, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { Readable } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import {
  BENCH_DIR,
  CACHE_DIR,
  fixtureDir,
  loadFixture,
  loadSharedFixture,
  readJson,
  renderTemplate,
  sha256,
} from './config.mjs';
import { execOrThrow } from './proc.mjs';
import { typecheck } from './typecheck.mjs';
import { runWax } from './wax.mjs';

const TEXT_EXTENSIONS = new Set(['.ts', '.tsx', '.css', '.mdx', '.md', '.json']);
const GIT_IDENTITY = [
  '-c', 'user.name=wax-bench',
  '-c', 'user.email=wax-bench@localhost',
  '-c', 'commit.gpgsign=false',
];

export function preparedInfoPath(id) {
  return `${fixtureDir(id)}.prepared.json`;
}

export function readPreparedInfo(id) {
  const file = preparedInfoPath(id);
  return existsSync(file) ? readJson(file) : null;
}

async function listFiles(dir) {
  if (!existsSync(dir)) return [];
  const out = [];
  for (const entry of await readdir(dir, { withFileTypes: true, recursive: true })) {
    if (entry.isFile()) out.push(path.join(entry.parentPath ?? entry.path, entry.name));
  }
  return out.sort();
}

/** Hash of everything that defines a fixture, so stale caches are rebuilt. */
export async function fixtureHash(id) {
  const parts = [];
  const sources = [
    path.join(BENCH_DIR, 'fixtures', 'shared.json'),
    path.join(BENCH_DIR, 'fixtures', id, 'fixture.json'),
    ...(await listFiles(path.join(BENCH_DIR, 'fixtures', '_base'))),
    ...(await listFiles(path.join(BENCH_DIR, 'fixtures', id, 'overlay'))),
  ];
  for (const file of sources) {
    let text = await readFile(file, 'utf8');
    if (file.endsWith('fixture.json')) {
      // Fields that only steer grading and classification do not change the built app.
      const { dsSourcePaths: _ignored, ...build } = JSON.parse(text);
      text = JSON.stringify(build);
    }
    parts.push(path.relative(BENCH_DIR, file), text);
  }
  return sha256(parts.join('\0'));
}

async function download(url, dest) {
  if (existsSync(dest)) return;
  await mkdir(path.dirname(dest), { recursive: true });
  const response = await fetch(url);
  if (!response.ok) throw new Error(`download failed ${response.status}: ${url}`);
  const partial = `${dest}.partial`;
  await pipeline(Readable.fromWeb(response.body), createWriteStream(partial));
  await cp(partial, dest);
  await rm(partial);
}

/** Extracts only the upstream paths a fixture copies into a fresh directory. */
async function extractUpstream(fixture) {
  const { upstream } = fixture;
  const repoName = new URL(upstream.repository).pathname.split('/').filter(Boolean).pop();
  const archive = path.join(CACHE_DIR, 'downloads', `${fixture.id}-${upstream.commit}.tar.gz`);
  await download(upstream.archive, archive);
  const dir = path.join(CACHE_DIR, 'upstream', `${fixture.id}-${upstream.commit}`);
  await rm(dir, { recursive: true, force: true });
  await mkdir(dir, { recursive: true });
  const members = [
    ...upstream.copy.map((rule) => rule.from),
    ...upstream.extractCodeBlock.map((rule) => rule.from),
  ].map((member) => `${repoName}-${upstream.commit}/${member}`);
  await execOrThrow('tar', ['-xzf', archive, '-C', dir, '--strip-components=1', ...members]);
  return dir;
}

function applyRewrites(text, rewrites) {
  let out = text;
  for (const { find, replace } of rewrites) out = out.split(find).join(replace);
  return out;
}

async function copyUpstreamFile(from, to, rewrites) {
  await mkdir(path.dirname(to), { recursive: true });
  if (TEXT_EXTENSIONS.has(path.extname(from)) && rewrites.length > 0) {
    await writeFile(to, applyRewrites(await readFile(from, 'utf8'), rewrites));
  } else {
    await cp(from, to);
  }
}

/** Returns the body of the first fenced code block whose info string has `title="<title>"`. */
export function extractCodeBlock(markdown, title) {
  const lines = markdown.split('\n');
  const start = lines.findIndex((line) => /^\s*```/.test(line) && line.includes(`title="${title}"`));
  if (start === -1) throw new Error(`no code block titled ${title}`);
  const indent = lines[start].match(/^\s*/)[0];
  const body = [];
  for (const line of lines.slice(start + 1)) {
    if (/^\s*```\s*$/.test(line)) return `${body.join('\n')}\n`;
    body.push(line.startsWith(indent) ? line.slice(indent.length) : line);
  }
  throw new Error(`unterminated code block titled ${title}`);
}

async function copyFromUpstream(fixture, upstreamDir, dest) {
  const { copy, extractCodeBlock: blocks, rewrites } = fixture.upstream;
  for (const rule of copy) {
    const from = path.join(upstreamDir, rule.from);
    const exclude = new Set(rule.exclude ?? []);
    if ((await stat(from)).isDirectory()) {
      for (const file of await listFiles(from)) {
        const rel = path.relative(from, file);
        if (exclude.has(rel)) continue;
        await copyUpstreamFile(file, path.join(dest, rule.to, rel), rewrites);
      }
    } else {
      await copyUpstreamFile(from, path.join(dest, rule.to), rewrites);
    }
  }
  for (const rule of blocks) {
    const markdown = await readFile(path.join(upstreamDir, rule.from), 'utf8');
    await mkdir(path.dirname(path.join(dest, rule.to)), { recursive: true });
    await writeFile(path.join(dest, rule.to), extractCodeBlock(markdown, rule.title));
  }
}

function packageJson(fixture, shared) {
  return {
    name: `acme-${fixture.id}`,
    private: true,
    version: '0.0.0',
    type: 'module',
    scripts: shared.scripts,
    dependencies: sortKeys({ ...shared.dependencies, ...fixture.dependencies }),
    devDependencies: sortKeys({ ...shared.devDependencies, ...fixture.devDependencies }),
  };
}

function sortKeys(object) {
  return Object.fromEntries(Object.entries(object).sort(([a], [b]) => a.localeCompare(b)));
}

/**
 * Builds `.cache/fixtures/<id>`: base app + overlay + pinned upstream design
 * system source, installed dependencies, and a git commit marking the pristine
 * state. Skips work when the cached fixture hash still matches.
 */
export async function prepareFixture(id, { wax, force = false, log = () => {} } = {}) {
  const fixture = loadFixture(id);
  const hash = await fixtureHash(id);
  const existing = readPreparedInfo(id);
  if (!force && existing?.fixtureHash === hash && existsSync(fixtureDir(id))) {
    log(`${id}: up to date`);
    return existing;
  }
  const dest = fixtureDir(id);
  log(`${id}: assembling fixture`);
  await rm(dest, { recursive: true, force: true });
  await rm(preparedInfoPath(id), { force: true });
  await mkdir(dest, { recursive: true });

  const baseDir = path.join(BENCH_DIR, 'fixtures', '_base');
  await cp(baseDir, dest, { recursive: true });
  await rm(path.join(dest, 'gitignore'));
  await cp(path.join(baseDir, 'gitignore'), path.join(dest, '.gitignore'));
  const overlay = path.join(BENCH_DIR, 'fixtures', id, 'overlay');
  if (existsSync(overlay)) await cp(overlay, dest, { recursive: true });
  if (fixture.upstream) {
    log(`${id}: fetching ${fixture.upstream.repository}@${fixture.upstream.commit.slice(0, 7)}`);
    await copyFromUpstream(fixture, await extractUpstream(fixture), dest);
  }
  const agentsFile = path.join(dest, 'AGENTS.md');
  await writeFile(
    agentsFile,
    renderTemplate(await readFile(agentsFile, 'utf8'), {
      systemName: fixture.name,
      systemLocation: fixture.location,
    }),
  );
  await writeFile(
    path.join(dest, 'package.json'),
    `${JSON.stringify(packageJson(fixture, loadSharedFixture()), null, 2)}\n`,
  );

  log(`${id}: installing dependencies`);
  await execOrThrow('npm', ['install', '--no-audit', '--no-fund', '--loglevel=error'], {
    cwd: dest,
    timeoutMs: 900_000,
  });

  log(`${id}: typechecking the pristine fixture`);
  const pristine = await typecheck(dest);

  log(`${id}: warming the ${fixture.selector} registry cache and language pack`);
  const scratch = await mkdtemp(path.join(os.tmpdir(), 'wax-bench-warm-'));
  let languagePackVersion = null;
  try {
    await mkdir(path.join(scratch, 'src'), { recursive: true });
    await writeFile(
      path.join(scratch, 'src', 'Warm.tsx'),
      'export function Warm() { return <div /> }\n',
    );
    const search = await runWax(
      wax.bin,
      ['search', 'button', '--design-system', fixture.selector, '--language', fixture.language, '--compact', '--limit', '1'],
      { cwd: scratch },
    );
    if (search.code !== 0) throw new Error(`wax search failed for ${fixture.selector}: ${search.stderr || search.stdout}`);
    const scan = await runWax(
      wax.bin,
      ['scan', '--design-system', fixture.selector, '--language', fixture.language, '--root', 'src', '--format', 'json-summary'],
      { cwd: scratch },
    );
    if (scan.code !== 0) throw new Error(`wax scan failed for ${fixture.selector}: ${scan.stderr || scan.stdout}`);
    languagePackVersion = JSON.parse(scan.stdout).languages?.[0]?.version ?? null;
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }

  await execOrThrow('git', ['init', '-q'], { cwd: dest });
  await execOrThrow('git', ['add', '-A'], { cwd: dest });
  await execOrThrow('git', [...GIT_IDENTITY, 'commit', '-qm', 'Pristine fixture'], { cwd: dest });

  const installed = JSON.parse(
    (await execOrThrow('npm', ['ls', '--depth=0', '--json'], { cwd: dest })).stdout,
  );
  const info = {
    id,
    fixtureHash: hash,
    preparedAt: new Date().toISOString(),
    upstream: fixture.upstream
      ? { repository: fixture.upstream.repository, commit: fixture.upstream.commit }
      : null,
    wax: { version: wax.version, languagePackVersion },
    pristineTypeErrors: pristine.diagnostics.length,
    pristineTypeErrorSample: pristine.diagnostics.slice(0, 5),
    dependencies: Object.fromEntries(
      Object.entries(installed.dependencies ?? {}).map(([name, value]) => [name, value.version]),
    ),
  };
  await writeFile(preparedInfoPath(id), `${JSON.stringify(info, null, 2)}\n`);
  log(
    `${id}: ready (${info.pristineTypeErrors} pristine type errors, react pack ${languagePackVersion})`,
  );
  return info;
}
