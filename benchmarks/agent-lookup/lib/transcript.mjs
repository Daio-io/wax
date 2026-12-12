// Agent-neutral analysis of the tool calls an adapter reports.
// Each tool call is `{ name, input }` where `input` is the tool's arguments.

const WAX_COMMAND = /(^|[\s;&|(`$])wax(\s|$)/;
const SEARCH_TOOLS = new Set(['Read', 'Grep', 'Glob', 'LS', 'NotebookRead']);
const SHELL_TOOLS = new Set(['Bash', 'Shell', 'exec_command', 'shell']);

function shellCommand(call) {
  if (!SHELL_TOOLS.has(call.name)) return null;
  const { command, cmd } = call.input ?? {};
  if (Array.isArray(command)) return command.join(' ');
  return command ?? cmd ?? null;
}

function mentionsAny(text, needles) {
  return typeof text === 'string' && needles.some((needle) => text.includes(needle));
}

/** True when a shell command invokes the wax CLI. */
export function isWaxCommand(command) {
  return typeof command === 'string' && WAX_COMMAND.test(command);
}

/**
 * Summarizes tool calls. One shell call often batches several steps, so each
 * category is counted independently: a call that runs wax and reads source
 * counts once in each. `dsSourceLookups` counts calls that read, list, or
 * search the design system's source or package; in the Wax arm these are
 * fallbacks. Shell heredocs are treated as file writes, not lookups.
 */
export function classifyToolCalls(toolCalls, { dsSourcePaths }) {
  const byName = {};
  let waxCalls = 0;
  let dsSourceLookups = 0;
  let skillReads = 0;
  for (const call of toolCalls) {
    byName[call.name] = (byName[call.name] ?? 0) + 1;
    const command = shellCommand(call);
    let target = null;
    if (command !== null) {
      if (isWaxCommand(command)) waxCalls += 1;
      if (!command.includes('<<')) target = command;
    } else if (SEARCH_TOOLS.has(call.name)) {
      const { file_path: filePath, path: searchPath, pattern, glob } = call.input ?? {};
      target = [filePath, searchPath, pattern, glob].filter(Boolean).join(' ');
    }
    if (target === null) continue;
    if (target.includes('.agents/skills/')) skillReads += 1;
    if (mentionsAny(target, dsSourcePaths)) dsSourceLookups += 1;
  }
  return { total: toolCalls.length, byName, waxCalls, dsSourceLookups, skillReads };
}
