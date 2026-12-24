import {
  computeRaceProgress,
  formatMetricValue,
  normalizeMetricBars,
} from '../core/benchmarkMetrics.ts';
import {
  ABLATION_NOTES,
  BENCHMARK_RESULTS,
  DESIGN_BUDGETS,
  METRIC_OPTIONS,
  type BenchmarkEntry,
  type BenchmarkMetricKey,
} from '../data/benchmarks.ts';
import { GRIM_LINKS } from '../data/content.ts';
import { el, externalLink } from './dom.ts';

export interface BenchmarkHandle {
  readonly element: HTMLElement;
  readonly dispose: () => void;
}

function getToneClass(entry: BenchmarkEntry): 'emerald' | 'ice' | 'stone' {
  if (entry.backend === 'CPU') {
    return 'stone';
  }
  return entry.beamSize === 1 ? 'emerald' : 'ice';
}

export function buildBenchmarksSection(): BenchmarkHandle {
  const section = el('section', 'section');
  section.id = 'benchmarks';
  const container = el('div', 'container');

  const headerRow = el('div', 'section-header-row');
  const header = el('div', 'section-header reveal');
  header.append(
    el('span', 'eyebrow', 'Quantitative Evaluation · docs/EVALUATION.md'),
    el('h2', 'section-title', 'Measured across 18 release runs.'),
    el(
      'p',
      'section-lead',
      'Exact numbers from dist/grim.exe --file via scripts/eval-metrics.ps1 (3 WAV clips, 6 configurations, threads = 8, flash_attn = false, denoise = false).',
    ),
  );
  headerRow.append(
    header,
    externalLink('Methodology & JSON ↗', GRIM_LINKS.evaluationDoc, 'quiet-link'),
  );

  // Unified architectural Benchmark Studio stack
  const studio = el('div', 'stack bench-studio');
  studio.dataset.zoom = 'spotlight';

  const toolbar = el('div', 'bench-toolbar');
  const metricGroup = el('div', 'metric-group');
  metricGroup.setAttribute('role', 'group');
  metricGroup.setAttribute('aria-label', 'Choose benchmark chart metric');
  const metricDesc = el('span', 'metric-desc', METRIC_OPTIONS[0]?.description ?? '');
  toolbar.append(metricGroup, metricDesc);

  const barsContainer = el('div', 'bench-bars');
  barsContainer.setAttribute('role', 'group');
  barsContainer.setAttribute('aria-label', 'Benchmark comparison bars');

  const readoutBar = el('div', 'bench-readout-bar');
  const selectedText = el('div');
  selectedText.id = 'bench-selected-readout';
  selectedText.setAttribute('aria-live', 'polite');

  const legend = el('div', 'bench-legend');
  const makeLegend = (color: string, label: string) => {
    const span = el('span');
    const dot = el('span', 'legend-dot');
    dot.style.background = color;
    span.append(dot, label);
    return span;
  };
  legend.append(
    makeLegend('var(--stone)', 'CPU baseline'),
    makeLegend('var(--ice)', 'Vulkan GPU (beam=5)'),
    makeLegend('var(--emerald)', 'Vulkan fast_local (beam=1)'),
  );
  readoutBar.append(selectedText, legend);

  // Integrated live decode race band
  const raceBand = el('div', 'bench-race-band');
  const raceHead = el('div', 'race-head');
  const raceTitleWrap = el('div');
  raceTitleWrap.append(
    el('strong', undefined, 'Replay large-v3-turbo decode (4× speed)'),
    el('span', undefined, 'Visualizes actual steady-state decode latency from docs/eval-results.json.'),
  );
  const raceBtn = el('button', 'btn btn-alabaster btn-sm', 'Race CPU vs GPU');
  raceBtn.type = 'button';
  raceBtn.id = 'bench-race-btn';
  raceHead.append(raceTitleWrap, raceBtn);

  const raceRows = el('div', 'race-rows');
  const raceConfigs: readonly { id: string; label: string; ms: number; tone: string; tag: string }[] = [
    { id: 'gpu-b1', label: 'large-v3-turbo (GPU, beam=1)', ms: 2440, tone: 'emerald', tag: '7.14× faster' },
    { id: 'gpu-b5', label: 'large-v3-turbo (GPU, beam=5)', ms: 3139, tone: 'ice', tag: '5.55× faster' },
    { id: 'cpu-b5', label: 'large-v3-turbo (CPU, beam=5)', ms: 17413, tone: 'stone', tag: '1.00× baseline' },
  ];

  const raceFills = new Map<string, { fill: HTMLElement; time: HTMLElement; ms: number }>();
  for (const cfg of raceConfigs) {
    const row = el('div', 'race-row');
    const meta = el('div', 'race-meta');
    const time = el('span', 'mono tnum race-time', `0 ms / ${cfg.ms.toLocaleString('en-US')} ms`);
    meta.append(el('span', 'mono', cfg.label), el('span', `race-speed ${cfg.tone}`, cfg.tag), time);
    const track = el('div', 'race-track');
    const fill = el('div', `race-fill ${cfg.tone}`);
    fill.style.width = '0%';
    track.appendChild(fill);
    row.append(meta, track);
    raceRows.appendChild(row);
    raceFills.set(cfg.id, { fill, time, ms: cfg.ms });
  }
  raceBand.append(raceHead, raceRows);

  studio.append(toolbar, barsContainer, readoutBar, raceBand);

  // Full empirical data table
  const tableStack = el('div', 'stack table-stack');
  tableStack.dataset.zoom = 'section';
  const tableScroll = el('div', 'table-scroll');
  const table = el('table', 'data-table');
  table.appendChild(el('caption', 'sr-only', 'Empirical Whisper model benchmarks across CPU and Vulkan GPU (18 release runs)'));
  const thead = el('thead');
  const hr = el('tr');
  const cols: readonly [string, boolean][] = [
    ['Configuration', false],
    ['WER (%)', true],
    ['CER (%)', true],
    ['Avg Load (ms)', true],
    ['Avg Decode (ms)', true],
    ['RTF', true],
    ['Peak RSS (MB)', true],
  ];
  for (const [label, numeric] of cols) {
    const th = el('th', numeric ? 'num' : undefined, label);
    th.scope = 'col';
    hr.appendChild(th);
  }
  thead.appendChild(hr);

  const tbody = el('tbody');
  const rowMap = new Map<string, HTMLTableRowElement>();
  const barRowMap = new Map<string, { btn: HTMLButtonElement; fill: HTMLElement; value: HTMLElement }>();

  let currentMetric: BenchmarkMetricKey = 'avgDecodeMs';
  const defaultEntry =
    BENCHMARK_RESULTS.find((r) => r.id === 'turbo-gpu-b1') ?? BENCHMARK_RESULTS[0];
  if (!defaultEntry) {
    throw new Error('BENCHMARK_RESULTS must not be empty');
  }
  let selectedEntry: BenchmarkEntry = defaultEntry;

  const renderReadout = () => {
    selectedText.replaceChildren();
    const metricVal = formatMetricValue(selectedEntry[currentMetric], currentMetric);
    const meta = `WER ${selectedEntry.werPct.toFixed(2)}% · CER ${selectedEntry.cerPct.toFixed(2)}%`;
    selectedText.append(
      el('strong', undefined, `${selectedEntry.config}: `),
      el('span', 'tnum', `${metricVal} (${meta}) — ${selectedEntry.note}`),
    );
  };

  const paintBars = () => {
    const ratios = normalizeMetricBars(BENCHMARK_RESULTS, currentMetric);
    BENCHMARK_RESULTS.forEach((entry, idx) => {
      const ref = barRowMap.get(entry.id);
      if (!ref) {
        return;
      }
      const ratio = ratios[idx] ?? 0.08;
      ref.fill.style.width = `${(ratio * 100).toFixed(2)}%`;
      ref.value.textContent = formatMetricValue(entry[currentMetric], currentMetric);
    });
  };

  const selectEntry = (entry: BenchmarkEntry) => {
    selectedEntry = entry;
    for (const [id, tr] of rowMap.entries()) {
      tr.classList.toggle('selected', id === entry.id);
    }
    for (const [id, ref] of barRowMap.entries()) {
      const isMatch = id === entry.id;
      ref.btn.classList.toggle('selected', isMatch);
      ref.btn.setAttribute('aria-pressed', String(isMatch));
    }
    renderReadout();
  };

  for (const entry of BENCHMARK_RESULTS) {
    const tone = getToneClass(entry);

    // Interactive horizontal bar row
    const barBtn = el('button', 'bench-bar-row');
    barBtn.type = 'button';
    barBtn.dataset.benchId = entry.id;
    const barLabel = el('span', 'bench-bar-label');
    barLabel.append(el('span', undefined, entry.config));
    if (entry.tag) {
      barLabel.append(el('span', `bench-inline-tag ${tone}`, entry.tag));
    }
    const track = el('span', 'bench-bar-track');
    track.setAttribute('aria-hidden', 'true');
    const fill = el('span', `bench-bar-fill ${tone}`);
    fill.style.width = '8%';
    track.appendChild(fill);
    const valSpan = el('span', 'bench-bar-value tnum');
    barBtn.append(barLabel, track, valSpan);
    barBtn.addEventListener('click', () => selectEntry(entry));
    barRowMap.set(entry.id, { btn: barBtn, fill, value: valSpan });
    barsContainer.appendChild(barBtn);

    // Table row
    const tr = el('tr');
    tr.tabIndex = 0;
    tr.dataset.benchId = entry.id;
    const cfgCell = el('th');
    cfgCell.scope = 'row';
    cfgCell.append(el('span', 'mono', entry.config));
    if (entry.tag) {
      cfgCell.append(' ', el('span', `bench-inline-tag ${tone}`, entry.tag));
    }

    tr.append(
      cfgCell,
      el('td', 'num', entry.werPct.toFixed(2)),
      el('td', 'num', entry.cerPct.toFixed(2)),
      el('td', 'num', entry.avgLoadMs.toLocaleString('en-US')),
      el('td', 'num', entry.avgDecodeMs.toLocaleString('en-US')),
      el('td', 'num', entry.rtf.toFixed(3)),
      el('td', 'num', entry.peakRssMb.toLocaleString('en-US', { minimumFractionDigits: 1, maximumFractionDigits: 1 })),
    );
    tr.addEventListener('click', () => selectEntry(entry));
    tr.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        selectEntry(entry);
      }
    });
    rowMap.set(entry.id, tr);
    tbody.appendChild(tr);
  }
  table.append(thead, tbody);
  tableScroll.appendChild(table);
  tableStack.appendChild(tableScroll);

  const metricBtns: HTMLButtonElement[] = [];
  for (const opt of METRIC_OPTIONS) {
    const btn = el('button', 'metric-btn', opt.label);
    btn.type = 'button';
    btn.dataset.metric = opt.key;
    const isInitial = opt.key === currentMetric;
    btn.classList.toggle('active', isInitial);
    btn.setAttribute('aria-pressed', String(isInitial));
    btn.addEventListener('click', () => {
      currentMetric = opt.key;
      metricDesc.textContent = opt.description;
      for (const other of metricBtns) {
        const active = other === btn;
        other.classList.toggle('active', active);
        other.setAttribute('aria-pressed', String(active));
      }
      paintBars();
      renderReadout();
    });
    metricBtns.push(btn);
    metricGroup.appendChild(btn);
  }

  paintBars();
  selectEntry(selectedEntry);

  // Integrated ablation & test proof stack
  const ablationStack = el('div', 'stack ablation-stack');
  ablationStack.dataset.zoom = 'section';
  const ablationGrid = el('div', 'ablation-grid');
  for (const note of ABLATION_NOTES) {
    const cell = el('article', 'ablation-cell');
    cell.append(
      el('span', 'ablation-kicker', note.badge),
      el('h3', undefined, note.title),
      el('p', undefined, note.body),
    );
    ablationGrid.appendChild(cell);
  }

  const proofRow = el('div', 'test-proof-row');
  const strongProof = el('strong');
  strongProof.append(
    el('span', 'status-dot'),
    `cargo test --locked · ${DESIGN_BUDGETS.rustTestsPassed} passed, ${DESIGN_BUDGETS.rustTestsFailed} failed`,
  );
  proofRow.append(
    strongProof,
    el('span', undefined, 'Covers audio resampling, RNNoise energy retention, voice commands, MCP stdio, HTTP query clamping, and overlay alpha.'),
  );
  ablationStack.append(ablationGrid, proofRow);

  // Live 4× race loop
  let raceRaf = 0;
  let raceDisposed = false;
  const maxRaceMs = 17413;

  const paintRace = (elapsedMs: number) => {
    for (const item of raceFills.values()) {
      const progress = computeRaceProgress(elapsedMs, item.ms, 4);
      const shownMs = Math.round(item.ms * progress);
      item.fill.style.width = `${(progress * 100).toFixed(2)}%`;
      item.time.textContent =
        progress >= 1
          ? `DONE · ${item.ms.toLocaleString('en-US')} ms`
          : `${shownMs.toLocaleString('en-US')} / ${item.ms.toLocaleString('en-US')} ms`;
    }
  };

  raceBtn.addEventListener('click', () => {
    window.cancelAnimationFrame(raceRaf);
    const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    if (reduced) {
      paintRace(maxRaceMs);
      raceBtn.textContent = 'Race again (4×)';
      return;
    }
    const start = performance.now();
    raceBtn.textContent = 'Racing…';
    const step = (now: number) => {
      if (raceDisposed) {
        return;
      }
      const elapsed = now - start;
      paintRace(elapsed);
      if (elapsed * 4 < maxRaceMs) {
        raceRaf = window.requestAnimationFrame(step);
      } else {
        raceBtn.textContent = 'Race again (4×)';
      }
    };
    raceRaf = window.requestAnimationFrame(step);
  });

  container.append(headerRow, studio, tableStack, ablationStack);
  section.appendChild(container);
  return {
    element: section,
    dispose: () => {
      raceDisposed = true;
      window.cancelAnimationFrame(raceRaf);
    },
  };
}
