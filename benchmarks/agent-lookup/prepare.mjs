#!/usr/bin/env node
// Installs the pinned wax release and builds cached fixture apps for the
// agent lookup benchmark. Safe to rerun: unchanged fixtures are skipped.
import { listArg, loadConfig, parseArgs } from './lib/config.mjs';
import { prepareFixture } from './lib/prepare.mjs';
import { resolveWax } from './lib/wax.mjs';

const USAGE = `Usage: node benchmarks/agent-lookup/prepare.mjs [options]

Options:
  --systems <ids>   Comma-separated design systems (default: all in config)
  --wax-bin <path>  Use this wax binary instead of the pinned release
  --force           Rebuild fixtures even when the cache is current
  --help            Show this help`;

async function main() {
  const args = parseArgs(process.argv.slice(2), ['force', 'help']);
  if (args.help) {
    console.log(USAGE);
    return;
  }
  const config = loadConfig();
  const log = (line) => console.log(line);
  const wax = await resolveWax(config.wax.version, { waxBin: args.waxBin, log });
  log(`wax ${wax.version} (${wax.source}) at ${wax.bin}`);
  for (const id of listArg(args.systems, config.systems)) {
    const info = await prepareFixture(id, { wax, force: args.force, log });
    if (info.pristineTypeErrors > 0) {
      log(`  warning: ${id} has ${info.pristineTypeErrors} type errors before any agent edits.`);
      log('  Grading ignores them because it only checks files the agent changed.');
    }
  }
}

main().catch((error) => {
  console.error(error.message);
  process.exit(1);
});
