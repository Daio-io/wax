// Renders summary.json into the README block, the website page block, and an
// SVG chart. Output is deterministic for a given summary.

const MINUS = '−';
const GITHUB_TREE = 'https://github.com/Daio-io/wax/tree/main';

export function formatTokens(value) {
  if (value === null || value === undefined) return '—';
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(2)}M`;
  if (value >= 10_000) return `${Math.round(value / 1000)}k`;
  if (value >= 1000) return `${(value / 1000).toFixed(1)}k`;
  return String(Math.round(value));
}

export function formatDuration(ms) {
  if (ms === null || ms === undefined) return '—';
  const seconds = Math.round(ms / 1000);
  if (seconds < 60) return `${seconds}s`;
  return `${Math.floor(seconds / 60)}m ${String(seconds % 60).padStart(2, '0')}s`;
}

export function formatUsd(value) {
  return value === null || value === undefined ? '—' : `$${value.toFixed(2)}`;
}

export function formatCount(value) {
  if (value === null || value === undefined) return '—';
  return Number.isInteger(value) ? String(value) : value.toFixed(1);
}

export function formatChange(change) {
  if (change === null || change === undefined) return '—';
  const pct = Math.round(change * 100);
  if (pct === 0) return '0%';
  return pct < 0 ? `${MINUS}${Math.abs(pct)}%` : `+${pct}%`;
}

export function formatPoints(points) {
  if (points === null || points === undefined) return '—';
  const value = Math.round(points * 100);
  if (value === 0) return '0 pts';
  return value < 0 ? `${MINUS}${Math.abs(value)} pts` : `+${value} pts`;
}

export function plural(count, word) {
  return `${count} ${count === 1 ? word : `${word}s`}`;
}

export function formatPassRate(stats) {
  if (!stats.graded) return '—';
  return `${stats.passes}/${stats.graded} (${Math.round(stats.passRate * 100)}%)`;
}

function table(header, rows, { textColumns = 1 } = {}) {
  const line = (cells) => `| ${cells.join(' | ')} |`;
  const align = header.map((_, i) => (i < textColumns ? '---' : '---:'));
  return [line(header), line(align), ...rows.map(line)].join('\n');
}


function armLabels(summary, config) {
  const ids = Object.keys(summary.overall.arms);
  return { ids, reference: summary.referenceArm, label: (id) => config.arms[id]?.label ?? id };
}

/** One row per metric; columns are arms then the change against the reference arm. */
export function headlineTable(summary, config) {
  const { ids, reference, label } = armLabels(summary, config);
  const others = ids.filter((id) => id !== reference);
  const { arms, deltas } = summary.overall;
  const row = (name, metric, format) => [
    name,
    ...ids.map((id) => format(arms[id].metrics[metric].median)),
    ...others.map((id) => formatChange(deltas[id][metric])),
  ];
  return table(
    ['', ...ids.map(label), ...others.map((id) => `${label(id)} vs ${label(reference)}`)],
    [
      row('Median tokens (excl. cache reads)', 'totalTokens', formatTokens),
      row('Median cache-read tokens', 'cacheReadTokens', formatTokens),
      row('Median time', 'wallMs', formatDuration),
      [
        'Pass rate',
        ...ids.map((id) => formatPassRate(arms[id])),
        ...others.map((id) => formatPoints(deltas[id].passRatePoints)),
      ],
    ],
  );
}

function runShape(meta) {
  return `${plural(meta.systems.length, 'design system')} × ${plural(meta.tasks.length, 'task')} × ${plural(meta.reps, 'rep')} per arm`;
}

export function provenanceLine(summary) {
  const { meta } = summary;
  const runs = Object.values(summary.overall.arms).reduce((n, arm) => n + arm.runs, 0);
  return [
    `${meta.agent.name} ${meta.agent.version}`,
    `\`${meta.model}\``,
    `Wax ${meta.wax.version}`,
    `${runs} runs (${runShape(meta)})`,
    meta.finishedAt.slice(0, 10),
  ].join(' · ');
}

export function readmeBlock(summary, config, { resultsPath, pagePath }) {
  if (!summary) {
    return [
      'No benchmark results are published yet. See',
      `[how the benchmark works](${pagePath}) and run it with the`,
      '[benchmark skill](benchmarks/agent-lookup/SKILL.md).',
    ].join('\n');
  }
  return [
    `Same UI tasks, same agent and model. The only change is whether the agent looks components up with Wax or reads the design system's code.`,
    '',
    headlineTable(summary, config),
    '',
    `<sub>${provenanceLine(summary)}. Tokens exclude cache reads, which are shown separately. [Method and per-task results](${pagePath}) · [raw data](${resultsPath}).</sub>`,
  ].join('\n');
}

function taskTitle(tasks, id) {
  return tasks[id]?.title ?? id;
}

export function taskTable(rows, config, tasks, { withSystem }) {
  if (rows.length === 0) return '';
  const ids = Object.keys(rows[0].arms);
  const others = ids.slice(1);
  const label = (id) => config.arms[id]?.label ?? id;
  const header = [
    ...(withSystem ? ['Design system'] : []),
    'Task',
    ...ids.map((id) => `${label(id)} tokens`),
    ...others.map(() => 'Change'),
    ...ids.map((id) => `${label(id)} time`),
    ...ids.map((id) => `${label(id)} pass`),
  ];
  const body = rows.map((row) => [
    ...(withSystem ? [row.system] : []),
    taskTitle(tasks, row.task),
    ...ids.map((id) => formatTokens(row.arms[id].metrics.totalTokens.median)),
    ...others.map((id) => formatChange(row.deltas[id].totalTokens)),
    ...ids.map((id) => formatDuration(row.arms[id].metrics.wallMs.median)),
    ...ids.map((id) => formatPassRate(row.arms[id])),
  ]);
  return table(header, body, { textColumns: withSystem ? 2 : 1 });
}

function detailTable(summary, config) {
  const { ids, label } = armLabels(summary, config);
  const { arms } = summary.overall;
  const rangeTokens = (id) => {
    const m = arms[id].metrics.totalTokens;
    return m.min === null ? '—' : `${formatTokens(m.min)}–${formatTokens(m.max)}`;
  };
  const metric = (name, read) => [name, ...ids.map(read)];
  return table(
    ['', ...ids.map(label)],
    [
      metric('Token range (excl. cache reads)', rangeTokens),
      metric('Median estimated cost', (id) => formatUsd(arms[id].metrics.costUsd.median)),
      metric('Median tool calls', (id) => formatCount(arms[id].metrics.toolCalls.median)),
      metric('Median agent turns', (id) => formatCount(arms[id].metrics.turns.median)),
      metric('Median tool calls running Wax', (id) => formatCount(arms[id].metrics.waxCalls.median)),
      metric('Median tool calls reading design-system source', (id) => formatCount(arms[id].metrics.dsSourceLookups.median)),
      metric('Average checklist score', (id) =>
        arms[id].checklistScore === null ? '—' : `${Math.round(arms[id].checklistScore * 100)}%`),
      metric('Runs capped (time, turns, or budget)', (id) => String(arms[id].capped)),
      metric('Runs excluded for infrastructure errors', (id) => String(arms[id].errors)),
    ],
  );
}

export function websiteBlock(summary, config, tasks, { resultsDir, chartUrl }) {
  if (!summary) {
    return 'No benchmark results are published yet.';
  }
  const resultsUrl = `${GITHUB_TREE}/${resultsDir}`;
  return [
    `Latest run: ${provenanceLine(summary)}. [Raw results](${resultsUrl}).`,
    '',
    '### Headline',
    '',
    headlineTable(summary, config),
    '',
    `![Median tokens per task, excluding cache reads, for each arm](${chartUrl})`,
    '',
    '### By task',
    '',
    'Medians across every design system in the run.',
    '',
    taskTable(summary.tasks, config, tasks, { withSystem: false }),
    '',
    '### By design system and task',
    '',
    taskTable(summary.cells, config, tasks, { withSystem: true }),
    '',
    '### Run details',
    '',
    detailTable(summary, config),
  ].join('\n');
}

/**
 * Replaces the block between start and end markers. Markdown files use HTML
 * comments; MDX pages (the Docusaurus site) use JSX expression comments.
 */
export function replaceMarkers(text, name, body, { mdx = false } = {}) {
  const start = mdx ? `{/* ${name}:start */}` : `<!-- ${name}:start -->`;
  const end = mdx ? `{/* ${name}:end */}` : `<!-- ${name}:end -->`;
  const from = text.indexOf(start);
  const to = text.indexOf(end);
  if (from === -1 || to === -1 || to < from) throw new Error(`markers ${start} … ${end} not found`);
  return `${text.slice(0, from + start.length)}\n${body}\n${text.slice(to)}`;
}

function escapeXml(value) {
  return String(value).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
}

/** Bar with a 4px rounded data end and a square baseline end. */
function barPath(x, y, width, height) {
  const r = Math.min(4, width / 2, height / 2);
  if (width <= 0) return '';
  return [
    `M${x},${y}`,
    `H${x + width - r}`,
    `A${r},${r} 0 0 1 ${x + width},${y + r}`,
    `V${y + height - r}`,
    `A${r},${r} 0 0 1 ${x + width - r},${y + height}`,
    `H${x}`,
    'Z',
  ].join(' ');
}

/**
 * Horizontal grouped bars: one group per task, one bar per arm, value =
 * median tokens excluding cache reads. Light and dark steps follow the
 * validated reference palette; values are direct-labeled at the bar tips.
 */
export function chartSvg(summary, config, tasks) {
  const ids = Object.keys(summary.overall.arms);
  const label = (id) => config.arms[id]?.label ?? id;
  const width = 720;
  // ~7.2px per character at 13px plus padding, so task names are never clipped.
  const labelWidth = Math.max(
    120,
    Math.ceil(Math.max(...summary.tasks.map((g) => taskTitle(tasks, g.task).length)) * 7.2) + 28,
  );
  const valueRoom = 56;
  const barHeight = 18;
  const barGap = 2;
  const groupGap = 22;
  const top = 64;
  const plotWidth = width - labelWidth - valueRoom - 16;
  const groups = summary.tasks;
  const groupHeight = ids.length * barHeight + (ids.length - 1) * barGap;
  const height = top + groups.length * groupHeight + (groups.length - 1) * groupGap + 24;
  const max = Math.max(
    1,
    ...groups.flatMap((g) => ids.map((id) => g.arms[id].metrics.totalTokens.median ?? 0)),
  );
  const scale = (v) => (v / max) * plotWidth;
  const x0 = labelWidth;
  const parts = [];
  parts.push(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}" width="${width}" height="${height}" role="img" aria-labelledby="t d" font-family="system-ui, -apple-system, Segoe UI, sans-serif">`,
    `<title id="t">Median tokens per task, excluding cache reads</title>`,
    `<desc id="d">${escapeXml(
      groups
        .map((g) => `${taskTitle(tasks, g.task)}: ${ids.map((id) => `${label(id)} ${formatTokens(g.arms[id].metrics.totalTokens.median)}`).join(', ')}`)
        .join('; '),
    )}</desc>`,
    '<style>',
    '.surface{fill:#ffffff}.ink{fill:#191919}.ink2{fill:#666666}.axis{stroke:#d9d9d9}',
    '.s1{fill:#257de0}.s2{fill:#f47230}',
    '@media (prefers-color-scheme: dark){.surface{fill:#191919}.ink{fill:#efefef}.ink2{fill:#9c9c9c}.axis{stroke:#3a3a3a}.s1{fill:#338ced}.s2{fill:#e76624}}',
    '</style>',
    `<rect class="surface" width="${width}" height="${height}" rx="8"/>`,
    `<text class="ink" x="16" y="26" font-size="15" font-weight="600">Median tokens per task (excluding cache reads)</text>`,
  );
  let legendX = 16;
  ids.forEach((id, i) => {
    parts.push(
      `<rect class="s${i + 1}" x="${legendX}" y="38" width="12" height="12" rx="2"/>`,
      `<text class="ink2" x="${legendX + 18}" y="48" font-size="12">${escapeXml(label(id))}</text>`,
    );
    legendX += 30 + label(id).length * 7;
  });
  groups.forEach((group, gi) => {
    const gy = top + gi * (groupHeight + groupGap);
    parts.push(
      `<text class="ink" x="${labelWidth - 12}" y="${gy + groupHeight / 2 + 4}" font-size="13" text-anchor="end">${escapeXml(taskTitle(tasks, group.task))}</text>`,
    );
    ids.forEach((id, i) => {
      const value = group.arms[id].metrics.totalTokens.median;
      const y = gy + i * (barHeight + barGap);
      const w = value === null ? 0 : Math.max(1, scale(value));
      parts.push(
        `<path class="s${i + 1}" d="${barPath(x0, y, w, barHeight)}"><title>${escapeXml(`${taskTitle(tasks, group.task)}, ${label(id)}: ${formatTokens(value)} tokens`)}</title></path>`,
        `<text class="ink" x="${x0 + w + 6}" y="${y + barHeight / 2 + 4}" font-size="12">${formatTokens(value)}</text>`,
      );
    });
  });
  parts.push(
    `<line class="axis" x1="${x0}" x2="${x0}" y1="${top - 6}" y2="${height - 18}" stroke-width="1"/>`,
    '</svg>',
  );
  return `${parts.join('\n')}\n`;
}
