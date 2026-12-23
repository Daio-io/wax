import { chmod, cp, mkdir, mkdtemp, rm, symlink, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { fixtureDir, REPO_ROOT } from './config.mjs';
import { exec, execOrThrow } from './proc.mjs';

const GIT_IDENTITY = [
  '-c', 'user.name=wax-bench',
  '-c', 'user.email=wax-bench@localhost',
  '-c', 'commit.gpgsign=false',
];

// Shadows any global wax so the baseline arm cannot use it by accident.
const MISSING_WAX = '#!/bin/sh\necho "sh: wax: command not found" >&2\nexit 127\n';

/** Copy-on-write clone where the filesystem supports it, plain copy otherwise. */
async function cloneDir(src, dest) {
  const args =
    process.platform === 'darwin' ? ['-cR', src, dest] : ['-a', '--reflink=auto', src, dest];
  const result = await exec('cp', args);
  if (result.code !== 0) await cp(src, dest, { recursive: true, verbatimSymlinks: true });
}

/**
 * Creates an isolated run directory: `app/` is a fresh copy of the prepared
 * fixture (the agent's cwd) and `bin/` is prepended to the agent's PATH.
 */
export async function createWorkspace({ fixtureId, arm, runId, waxBin }) {
  const root = await mkdtemp(path.join(os.tmpdir(), `wax-bench-${runId}-`));
  const app = path.join(root, 'app');
  const bin = path.join(root, 'bin');
  await cloneDir(fixtureDir(fixtureId), app);
  await mkdir(bin);
  if (arm.wax) {
    await symlink(waxBin, path.join(bin, 'wax'));
    if (arm.skill) {
      await cp(
        path.join(REPO_ROOT, 'skills', arm.skill),
        path.join(app, '.agents', 'skills', arm.skill),
        { recursive: true },
      );
      await execOrThrow('git', ['add', '-A'], { cwd: app });
      await execOrThrow('git', [...GIT_IDENTITY, 'commit', '-qm', 'Add agent skill'], { cwd: app });
    }
  } else {
    await writeFile(path.join(bin, 'wax'), MISSING_WAX);
    await chmod(path.join(bin, 'wax'), 0o755);
  }
  return { root, app, bin };
}

/** Files under src/ the agent added, changed, or deleted since the fixture commit. */
export async function touchedFiles(app) {
  const { stdout } = await execOrThrow(
    'git',
    ['status', '--porcelain', '--untracked-files=all', '--', 'src'],
    { cwd: app },
  );
  return stdout
    .split('\n')
    .filter(Boolean)
    .map((line) => ({ status: line.slice(0, 2).trim(), file: line.slice(3).replace(/^"|"$/g, '') }))
    .map(({ status, file }) => ({ status, file: file.includes(' -> ') ? file.split(' -> ')[1] : file }));
}

export async function removeWorkspace(workspace) {
  await rm(workspace.root, { recursive: true, force: true });
}
