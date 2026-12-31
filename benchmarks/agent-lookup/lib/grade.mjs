// Deterministic grading of one finished run: the task file exists, the
// agent's files typecheck, and `wax scan` finds the design-system components
// the task's checklist requires. No LLM judge.
import { existsSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { typecheck } from './typecheck.mjs';
import { runWax } from './wax.mjs';

const SCAN_ROOT = 'src/screens';

/** Registry symbols the scan resolved, for example `Button` or `TextField.Root`. */
export function resolvedRegistrySymbols(merged) {
  const symbols = new Set();
  for (const usage of merged.symbol_usage_summary ?? []) {
    if (usage.symbol_kind === 'registry' && usage.match_status === 'resolved') {
      symbols.add(usage.registry_symbol ?? usage.symbol);
    }
  }
  return [...symbols].sort();
}

export function evaluateChecklist(groups, symbols) {
  const available = new Set(symbols);
  const satisfied = [];
  const missing = [];
  for (const group of groups) {
    const hit = group.anyOf.find((symbol) => available.has(symbol));
    if (hit) satisfied.push({ label: group.label, symbol: hit });
    else missing.push({ label: group.label, anyOf: group.anyOf });
  }
  return {
    satisfied,
    missing,
    score: groups.length === 0 ? 1 : satisfied.length / groups.length,
  };
}

/** Type errors in files the agent touched; pristine fixture errors elsewhere are ignored. */
export function newTypeErrors(diagnostics, touched) {
  const files = new Set(touched.filter((t) => t.status !== 'D').map((t) => t.file));
  return diagnostics.filter((d) => files.has(d.file));
}

export function scanFacts(summary, merged) {
  const counts = merged.repo_summary?.counts ?? {};
  return {
    languagePackVersion: summary.languages?.[0]?.version ?? null,
    filesScanned: merged.repo_summary?.metrics?.files_scanned ?? 0,
    resolvedInvocations: counts.raw_invocations?.resolved ?? 0,
    localInvocations: counts.raw_invocations?.local ?? 0,
    unresolvedInvocations: counts.raw_invocations?.unresolved ?? 0,
    adoptionRatio: merged.repo_summary?.metrics?.invocation_adoption_ratio ?? null,
    tokenReferences: counts.tokens?.token_reference_site_count ?? 0,
    hardcodedStyleCandidates: counts.tokens?.hardcoded_style_candidate_count ?? 0,
    resolvedSymbols: resolvedRegistrySymbols(merged),
  };
}

async function scan(app, fixture, waxBin) {
  if (!existsSync(path.join(app, SCAN_ROOT))) return { ok: false, error: `${SCAN_ROOT} does not exist` };
  const base = [
    'scan', '--design-system', fixture.selector, '--language', fixture.language,
    '--root', SCAN_ROOT, '--format', 'json-summary', '--no-auto-install',
  ];
  let result = await runWax(waxBin, [...base, '--offline'], { cwd: app });
  if (result.code !== 0) result = await runWax(waxBin, base, { cwd: app });
  if (result.code !== 0) {
    return { ok: false, error: (result.stderr || result.stdout).trim().slice(-500) };
  }
  const summary = JSON.parse(result.stdout);
  const merged = JSON.parse(await readFile(path.join(app, summary.scan_path), 'utf8'));
  return { ok: true, facts: scanFacts(summary, merged) };
}

export async function gradeRun({ app, task, fixture, waxBin, touched, session }) {
  const taskFileExists = existsSync(path.join(app, task.file));
  const tsc = await typecheck(app);
  const errors = newTypeErrors(tsc.diagnostics, touched);
  const scanned = await scan(app, fixture, waxBin);
  const checklist = evaluateChecklist(
    task.checklist[fixture.id] ?? [],
    scanned.ok ? scanned.facts.resolvedSymbols : [],
  );
  const typecheckPass = taskFileExists && errors.length === 0;
  return {
    pass:
      session.status === 'completed' && typecheckPass && scanned.ok && checklist.missing.length === 0,
    taskFileExists,
    typecheck: {
      pass: typecheckPass,
      newErrors: errors.length,
      sample: errors.slice(0, 5),
    },
    checklist,
    scan: scanned.ok ? scanned.facts : { error: scanned.error },
  };
}
