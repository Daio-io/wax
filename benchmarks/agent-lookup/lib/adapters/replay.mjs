// Free adapter for exercising the pipeline without an agent. It replays a
// recorded Claude Code stream and copies a canned screen into the workspace
// when one exists at `test/fixtures/replay/<system>/<task file name>`.
import { existsSync } from 'node:fs';
import { cp, mkdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { BENCH_DIR } from '../config.mjs';
import { parseClaudeStream } from './claude-code.mjs';

export const displayName = 'Replay';
export const id = 'replay';

const STREAM = path.join(BENCH_DIR, 'test', 'fixtures', 'claude-stream.jsonl');

export async function preflight() {
  return { ok: true, version: 'fixture' };
}

export async function run({ cwd, transcriptPath, replay }) {
  const text = await readFile(STREAM, 'utf8');
  await mkdir(path.dirname(transcriptPath), { recursive: true });
  await writeFile(transcriptPath, text);
  if (replay?.source && existsSync(replay.source)) {
    await mkdir(path.dirname(path.join(cwd, replay.target)), { recursive: true });
    await cp(replay.source, path.join(cwd, replay.target));
  }
  return { ...parseClaudeStream(text), wallMs: 1 };
}
