export type BenchmarkBackend = 'CPU' | 'GPU';

export type BenchmarkMetricKey = 'avgDecodeMs' | 'rtf' | 'peakRssMb' | 'avgLoadMs';

export interface BenchmarkEntry {
  readonly id: string;
  readonly config: string;
  readonly shortLabel: string;
  readonly backend: BenchmarkBackend;
  readonly beamSize: number;
  readonly tag?: string;
  readonly werPct: number;
  readonly cerPct: number;
  readonly avgLoadMs: number;
  readonly avgDecodeMs: number;
  readonly rtf: number;
  readonly peakRssMb: number;
  readonly note: string;
}

/** Exact empirical results from grim/docs/eval-results.json (dist/grim.exe --file, 18 runs). */
export const BENCHMARK_RESULTS: readonly BenchmarkEntry[] = Object.freeze([
  {
    id: 'tiny-q5_1-gpu-b5',
    config: 'tiny-q5_1 (GPU, beam=5)',
    shortLabel: 'tiny-q5_1',
    backend: 'GPU',
    beamSize: 5,
    werPct: 3.57,
    cerPct: 3.38,
    avgLoadMs: 261,
    avgDecodeMs: 490,
    rtf: 0.038,
    peakRssMb: 340.6,
    note: 'Fastest option — 0.038 RTF inside 340.6 MB Peak RSS for rapid English notes.',
  },
  {
    id: 'base-q5_1-gpu-b5',
    config: 'base-q5_1 (GPU, beam=5)',
    shortLabel: 'base-q5_1',
    backend: 'GPU',
    beamSize: 5,
    tag: 'Default',
    werPct: 3.57,
    cerPct: 2.93,
    avgLoadMs: 312,
    avgDecodeMs: 635,
    rtf: 0.049,
    peakRssMb: 438.8,
    note: 'Balanced default — lowest CER (2.93%) on the reference corpus at 0.049 RTF.',
  },
  {
    id: 'base-q8_0-gpu-b5',
    config: 'base-q8_0 (GPU, beam=5)',
    shortLabel: 'base-q8_0',
    backend: 'GPU',
    beamSize: 5,
    werPct: 3.57,
    cerPct: 2.93,
    avgLoadMs: 316,
    avgDecodeMs: 671,
    rtf: 0.052,
    peakRssMb: 469.4,
    note: '8-bit quantized base — matches base-q5_1 CER with ~30 MB higher RSS.',
  },
  {
    id: 'turbo-cpu-b5',
    config: 'large-v3-turbo (CPU, beam=5)',
    shortLabel: 'turbo CPU',
    backend: 'CPU',
    beamSize: 5,
    tag: 'Baseline',
    werPct: 3.57,
    cerPct: 3.15,
    avgLoadMs: 441,
    avgDecodeMs: 17413,
    rtf: 1.358,
    peakRssMb: 1037.8,
    note: 'CPU-only baseline — slower than real time (1.358 RTF) on an 8-core laptop CPU.',
  },
  {
    id: 'turbo-gpu-b5',
    config: 'large-v3-turbo (GPU, beam=5)',
    shortLabel: 'turbo GPU',
    backend: 'GPU',
    beamSize: 5,
    tag: '5.55×',
    werPct: 3.57,
    cerPct: 3.15,
    avgLoadMs: 775,
    avgDecodeMs: 3139,
    rtf: 0.245,
    peakRssMb: 1204.3,
    note: 'Vulkan GPU cuts steady-state decode from 17,413 ms to 3,139 ms (5.55× faster).',
  },
  {
    id: 'turbo-gpu-b1',
    config: 'large-v3-turbo (GPU, beam=1)',
    shortLabel: 'fast_local',
    backend: 'GPU',
    beamSize: 1,
    tag: '7.14×',
    werPct: 3.57,
    cerPct: 3.15,
    avgLoadMs: 678,
    avgDecodeMs: 2440,
    rtf: 0.19,
    peakRssMb: 1122.2,
    note: 'Greedy fast_local decoding hits 7.14× CPU speedup with zero WER/CER regression.',
  },
]);

export const DESIGN_BUDGETS = Object.freeze({
  idleTrayRssMb: 11.8,
  idleCpuLabel: '~0%',
  dashboardOpenRssMb: 84.5,
  postCloseRssMb: 51,
  rustTestsPassed: 49,
  rustTestsFailed: 0,
  rustTestsIgnored: 0,
  vulkanSpeedupBeam5: 5.55,
  vulkanSpeedupBeam1: 7.14,
  benchmarkRuns: 18,
  benchmarkClips: 3,
});

export interface MetricOption {
  readonly key: BenchmarkMetricKey;
  readonly label: string;
  readonly description: string;
}

export const METRIC_OPTIONS: readonly MetricOption[] = Object.freeze([
  { key: 'avgDecodeMs', label: 'Decode (ms)', description: 'Steady-state decode latency excluding model load' },
  { key: 'rtf', label: 'RTF', description: 'Real-Time Factor (below 1.0× runs faster than real time)' },
  { key: 'peakRssMb', label: 'Peak RSS (MB)', description: 'Peak working set including quantized model weights' },
  { key: 'avgLoadMs', label: 'Load (ms)', description: 'Cold model load cost, amortized in tray daemon mode' },
]);

export interface AblationNote {
  readonly badge: string;
  readonly tone: 'green' | 'blue' | 'rose';
  readonly title: string;
  readonly body: string;
}

export const ABLATION_NOTES: readonly AblationNote[] = Object.freeze([
  {
    badge: 'Vulkan GPU + Greedy',
    tone: 'green',
    title: '5.55× to 7.14× faster decode',
    body: 'Fixed audio_ctx buckets (250 / 500 / 800 / 1500) let ggml-vulkan reuse shaders and buffers. Greedy beam_size = 1 cuts decode from 3,139 ms to 2,440 ms with identical 3.57% WER.',
  },
  {
    badge: 'Audio DSP Fix',
    tone: 'blue',
    title: 'No double-denoising on mic arrays',
    body: 'Defaulting [audio] denoise = false prevents stacking RNNoise on top of hardware APOs, keeping fricatives crisp. Onset/tail silence padding grew from 180 ms to 250 ms.',
  },
  {
    badge: 'Decoder Hygiene',
    tone: 'rose',
    title: 'Trimmed prompt for 4-layer turbo',
    body: 'Removed bloated synthetic command lists from initial_prompt and scoped IDE workspace terms to 8 files only when the focused window matches a configured project root.',
  },
]);
