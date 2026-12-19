import { spawn } from 'node:child_process';

// Children run in their own process group so a timeout can kill a whole agent
// session tree. That also means Ctrl-C does not reach them, so kill them here.
const active = new Set();
let handlersInstalled = false;

function installSignalHandlers() {
  if (handlersInstalled) return;
  handlersInstalled = true;
  for (const signal of ['SIGINT', 'SIGTERM']) {
    process.once(signal, () => {
      for (const child of active) killGroup(child, 'SIGTERM');
      process.exit(130);
    });
  }
}

/**
 * Runs a command to completion. Never throws for a nonzero exit; callers read
 * `code`. With `timeoutMs`, the whole process group is killed on expiry.
 */
export function exec(command, args, { cwd, env, timeoutMs, input, onStdout } = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, {
      cwd,
      env: env ?? process.env,
      stdio: ['pipe', 'pipe', 'pipe'],
      detached: process.platform !== 'win32',
    });
    active.add(child);
    installSignalHandlers();
    let stdout = '';
    let stderr = '';
    let timedOut = false;
    let timer;
    let killTimer;
    if (timeoutMs) {
      timer = setTimeout(() => {
        timedOut = true;
        killGroup(child, 'SIGTERM');
        killTimer = setTimeout(() => killGroup(child, 'SIGKILL'), 10_000);
      }, timeoutMs);
    }
    child.stdout.on('data', (chunk) => {
      stdout += chunk;
      onStdout?.(chunk);
    });
    child.stderr.on('data', (chunk) => {
      stderr += chunk;
    });
    child.on('error', (error) => {
      active.delete(child);
      clearTimeout(timer);
      clearTimeout(killTimer);
      reject(error);
    });
    child.on('close', (code, signal) => {
      active.delete(child);
      clearTimeout(timer);
      clearTimeout(killTimer);
      resolve({ code, signal, stdout, stderr, timedOut });
    });
    if (input !== undefined) child.stdin.end(input);
    else child.stdin.end();
  });
}

function killGroup(child, signal) {
  try {
    if (process.platform !== 'win32') process.kill(-child.pid, signal);
    else child.kill(signal);
  } catch {
    // Already exited.
  }
}

export async function execOrThrow(command, args, options = {}) {
  const result = await exec(command, args, options);
  if (result.code !== 0) {
    const detail = (result.stderr || result.stdout).trim().split('\n').slice(-20).join('\n');
    throw new Error(`${command} ${args.join(' ')} exited ${result.code}\n${detail}`);
  }
  return result;
}
