import type { BenchmarkEntry, BenchmarkMetricKey } from '../data/benchmarks.ts';

export type RtfClass = 'instant' | 'realtime' | 'slower';

const MIN_BAR_HEIGHT = 0.08;

export function computeSpeedupVsCpu(gpuDecodeMs: number, cpuDecodeMs: number): number {
  if (gpuDecodeMs <= 0 || cpuDecodeMs <= 0) {
    return 0;
  }
  return cpuDecodeMs / gpuDecodeMs;
}

export function computeRaceProgress(elapsedMs: number, durationMs: number, speedScale = 4): number {
  if (durationMs <= 0) {
    return 1;
  }
  if (elapsedMs <= 0 || speedScale <= 0) {
    return 0;
  }
  return Math.min(1, (elapsedMs * speedScale) / durationMs);
}

export function classifyRtf(rtf: number): RtfClass {
  if (rtf < 0.1) {
    return 'instant';
  }
  if (rtf < 1) {
    return 'realtime';
  }
  return 'slower';
}

export function normalizeMetricBars(
  entries: readonly BenchmarkEntry[],
  metric: BenchmarkMetricKey,
): number[] {
  if (entries.length === 0) {
    return [];
  }
  const values = entries.map((entry) => entry[metric]);
  const maxVal = Math.max(...values);
  if (maxVal <= 0) {
    return entries.map(() => MIN_BAR_HEIGHT);
  }
  return values.map((value) => {
    const ratio = value / maxVal;
    return Math.min(1, Math.max(MIN_BAR_HEIGHT, ratio));
  });
}

export function formatMetricValue(value: number, metric: BenchmarkMetricKey): string {
  switch (metric) {
    case 'avgDecodeMs':
    case 'avgLoadMs':
      return `${Math.round(value).toLocaleString('en-US')} ms`;
    case 'rtf':
      return `${value.toFixed(3)}×`;
    case 'peakRssMb':
      return `${value.toLocaleString('en-US', { minimumFractionDigits: 1, maximumFractionDigits: 1 })} MB`;
  }
}

export function getMetricSummary(
  entries: readonly BenchmarkEntry[],
  metric: BenchmarkMetricKey,
): { fastest: BenchmarkEntry; slowest: BenchmarkEntry } {
  if (entries.length === 0) {
    throw new Error('Cannot summarize an empty benchmark array');
  }
  const sorted = [...entries].sort((a, b) => a[metric] - b[metric]);
  const fastest = sorted[0];
  const slowest = sorted[sorted.length - 1];
  if (!fastest || !slowest) {
    throw new Error('Cannot summarize an empty benchmark array');
  }
  return { fastest, slowest };
}
