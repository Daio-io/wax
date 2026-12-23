import * as claudeCode from './claude-code.mjs';
import * as replay from './replay.mjs';

// Each adapter exports `id`, `preflight()`, and `run(options)` returning the
// normalized session shape produced by `parseClaudeStream` plus `wallMs`.
const ADAPTERS = { [claudeCode.id]: claudeCode, [replay.id]: replay };

export function getAdapter(id) {
  const adapter = ADAPTERS[id];
  if (!adapter) {
    throw new Error(`unknown agent adapter "${id}" (available: ${Object.keys(ADAPTERS).join(', ')})`);
  }
  return adapter;
}
