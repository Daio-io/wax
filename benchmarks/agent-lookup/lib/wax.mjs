import { existsSync } from 'node:fs';
import path from 'node:path';
import { CACHE_DIR, REPO_ROOT, WAX_HOME } from './config.mjs';
import { exec, execOrThrow } from './proc.mjs';

/** Environment for every wax call the harness or an agent makes. */
export function waxEnv(base = process.env) {
  return { ...base, WAX_HOME };
}

export async function waxVersion(bin) {
  const { stdout } = await execOrThrow(bin, ['--version']);
  return stdout.trim().replace(/^wax\s+/, '');
}

/** Normalizes `0.13.0-alpha.1` and `0.12.0-alpha1` style versions for comparison. */
export function sameVersion(a, b) {
  const norm = (v) => String(v).trim().replace(/^v/, '').replace(/-alpha\.?/, '-alpha.');
  return norm(a) === norm(b);
}

/**
 * Resolves the wax binary for a benchmark. By default installs the pinned
 * release into the harness cache with scripts/install.sh, leaving any global
 * install untouched. `waxBin` points at another build instead.
 */
export async function resolveWax(pinnedVersion, { waxBin, log = () => {} } = {}) {
  if (waxBin) {
    const bin = path.resolve(waxBin);
    const version = await waxVersion(bin);
    return { bin, version, source: 'custom', pinned: sameVersion(version, pinnedVersion) };
  }
  const dir = path.join(CACHE_DIR, 'wax', pinnedVersion);
  const bin = path.join(dir, 'wax');
  if (!existsSync(bin)) {
    log(`Installing wax ${pinnedVersion} into ${path.relative(REPO_ROOT, dir)}`);
    await execOrThrow(
      path.join(REPO_ROOT, 'scripts', 'install.sh'),
      ['--version', pinnedVersion, '--install-dir', dir],
      { env: waxEnv() },
    );
  }
  const version = await waxVersion(bin);
  if (!sameVersion(version, pinnedVersion)) {
    throw new Error(`cached wax at ${bin} reports ${version}, expected ${pinnedVersion}`);
  }
  return { bin, version, source: 'release', pinned: true };
}

/** Runs wax with the harness WAX_HOME; returns the raw process result. */
export function runWax(bin, args, { cwd, timeoutMs = 300_000 } = {}) {
  return exec(bin, args, { cwd, env: waxEnv(), timeoutMs });
}
