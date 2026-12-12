// Runs one benchmark session with headless Claude Code and normalizes its
// stream-json output. Isolation: --safe-mode drops user CLAUDE.md, skills,
// plugins, hooks, and MCP servers; only core file and shell tools are enabled.
import { createWriteStream } from 'node:fs';
import { mkdir } from 'node:fs/promises';
import path from 'node:path';
import { exec, execOrThrow } from '../proc.mjs';

export const displayName = 'Claude Code';
export const id = 'claude-code';

const TOOLS = 'Bash,Read,Edit,Write,Glob,Grep';
// Variables that make a nested claude think it runs inside another session or tool host.
const STRIP_ENV = [/^CLAUDECODE$/, /^CLAUDE_CODE_ENTRYPOINT$/, /^CLAUDE_CODE_SESSION/, /^CLAUDE_AGENT_SDK/, /^BB_/];

export async function preflight() {
  try {
    const { stdout } = await execOrThrow('claude', ['--version']);
    return { ok: true, version: stdout.trim().split(/\s+/)[0] };
  } catch (error) {
    return { ok: false, error: `claude CLI is not available: ${error.message}` };
  }
}

export function sessionEnv(extra) {
  const env = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (!STRIP_ENV.some((pattern) => pattern.test(key))) env[key] = value;
  }
  return { ...env, DISABLE_AUTOUPDATER: '1', ...extra };
}

export function sessionArgs({ prompt, model, maxTurns, maxBudgetUsd }) {
  return [
    '-p', prompt,
    '--model', model,
    '--output-format', 'stream-json',
    '--verbose',
    '--safe-mode',
    '--disable-slash-commands',
    '--tools', TOOLS,
    '--strict-mcp-config',
    '--mcp-config', '{"mcpServers":{}}',
    '--permission-mode', 'bypassPermissions',
    '--no-session-persistence',
    '--max-turns', String(maxTurns),
    '--max-budget-usd', String(maxBudgetUsd),
  ];
}

function emptyTokens() {
  return { input: 0, cacheWrite: 0, cacheRead: 0, output: 0 };
}

function addUsage(tokens, usage) {
  tokens.input += usage.input_tokens ?? 0;
  tokens.cacheWrite += usage.cache_creation_input_tokens ?? 0;
  tokens.cacheRead += usage.cache_read_input_tokens ?? 0;
  tokens.output += usage.output_tokens ?? 0;
}

const NO_RESULT = 'session ended without a result event';
const CAP_SUBTYPES = { error_max_turns: 'max_turns', error_max_budget_usd: 'budget' };

/** Normalizes Claude Code stream-json text. Pure, so it is unit-tested directly. */
export function parseClaudeStream(text) {
  let init = null;
  let result = null;
  const toolCalls = [];
  const seenToolIds = new Set();
  const messageUsage = new Map();
  let lastText = '';
  for (const line of text.split('\n')) {
    if (!line.trim()) continue;
    let event;
    try {
      event = JSON.parse(line);
    } catch {
      continue;
    }
    if (event.type === 'system' && event.subtype === 'init') init = event;
    else if (event.type === 'result') result = event;
    else if (event.type === 'assistant' && event.message && !event.parent_tool_use_id) {
      const { message } = event;
      if (message.id && message.usage) messageUsage.set(message.id, message.usage);
      for (const block of message.content ?? []) {
        if (block.type === 'tool_use' && !seenToolIds.has(block.id)) {
          seenToolIds.add(block.id);
          toolCalls.push({ name: block.name, input: block.input ?? {} });
        } else if (block.type === 'text' && block.text) {
          lastText = block.text;
        }
      }
    }
  }

  const tokens = emptyTokens();
  let byModel = null;
  if (result?.modelUsage && Object.keys(result.modelUsage).length > 0) {
    byModel = {};
    for (const [model, usage] of Object.entries(result.modelUsage)) {
      const entry = {
        input: usage.inputTokens ?? 0,
        cacheWrite: usage.cacheCreationInputTokens ?? 0,
        cacheRead: usage.cacheReadInputTokens ?? 0,
        output: usage.outputTokens ?? 0,
        costUsd: usage.costUSD ?? null,
      };
      byModel[model] = entry;
      tokens.input += entry.input;
      tokens.cacheWrite += entry.cacheWrite;
      tokens.cacheRead += entry.cacheRead;
      tokens.output += entry.output;
    }
  } else if (result?.usage) {
    addUsage(tokens, result.usage);
  } else {
    for (const usage of messageUsage.values()) addUsage(tokens, usage);
  }

  let status = 'error';
  let capReason = null;
  let error = null;
  if (result) {
    if (CAP_SUBTYPES[result.subtype]) {
      status = 'capped';
      capReason = CAP_SUBTYPES[result.subtype];
    } else if (result.subtype === 'success' && !result.is_error) {
      status = 'completed';
    } else {
      error = `${result.subtype}${result.result ? `: ${String(result.result).slice(0, 300)}` : ''}`;
    }
  } else {
    error = NO_RESULT;
  }

  return {
    status,
    capReason,
    error,
    model: init?.model ?? null,
    agentVersion: init?.claude_code_version ?? null,
    apiMs: result?.duration_api_ms ?? null,
    turns: result?.num_turns ?? null,
    costUsd: result?.total_cost_usd ?? null,
    tokens,
    tokensByModel: byModel,
    toolCalls,
    finalText: (result?.result ?? lastText ?? '').slice(0, 2000),
  };
}

/** Runs one session in `cwd`; the full stream is written to `transcriptPath`. */
export async function run({ cwd, prompt, model, env, timeoutMs, maxTurns, maxBudgetUsd, transcriptPath }) {
  await mkdir(path.dirname(transcriptPath), { recursive: true });
  const transcript = createWriteStream(transcriptPath);
  const started = Date.now();
  const processResult = await exec('claude', sessionArgs({ prompt, model, maxTurns, maxBudgetUsd }), {
    cwd,
    env: sessionEnv(env),
    timeoutMs,
    onStdout: (chunk) => transcript.write(chunk),
  });
  const wallMs = Date.now() - started;
  await new Promise((resolve) => transcript.end(resolve));
  const parsed = parseClaudeStream(processResult.stdout);
  if (processResult.timedOut) {
    parsed.status = 'capped';
    parsed.capReason = 'timeout';
    parsed.error = null;
  } else if (parsed.error === NO_RESULT) {
    parsed.error = `${NO_RESULT} (exit ${processResult.code}): ${processResult.stderr.trim().slice(-500)}`;
  }
  return { ...parsed, wallMs };
}
