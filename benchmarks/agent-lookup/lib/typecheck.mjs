import path from 'node:path';
import { exec } from './proc.mjs';

const DIAGNOSTIC = /^(.+?)\((\d+),(\d+)\): error (TS\d+): (.*)$/;

/** Parses `tsc --pretty false` output into diagnostics with repo-relative files. */
export function parseTscOutput(text) {
  const diagnostics = [];
  for (const line of text.split('\n')) {
    const match = DIAGNOSTIC.exec(line.trim());
    if (!match) continue;
    diagnostics.push({
      file: match[1].replaceAll('\\', '/'),
      line: Number(match[2]),
      column: Number(match[3]),
      code: match[4],
      message: match[5],
    });
  }
  return diagnostics;
}

export async function typecheck(appDir) {
  const tsc = path.join(appDir, 'node_modules', '.bin', 'tsc');
  const result = await exec(tsc, ['-p', 'tsconfig.json', '--pretty', 'false'], {
    cwd: appDir,
    timeoutMs: 300_000,
  });
  return {
    exitCode: result.code,
    diagnostics: parseTscOutput(`${result.stdout}\n${result.stderr}`),
  };
}
