import { describe, expect, it } from 'vitest';
import { BENCHMARK_RESULTS, DESIGN_BUDGETS } from '../../src/data/benchmarks.ts';
import {
  computeSpeedupVsCpu,
  computeRaceProgress,
  classifyRtf,
  normalizeMetricBars,
  formatMetricValue,
  getMetricSummary,
} from '../../src/core/benchmarkMetrics.ts';

describe('Grim empirical benchmark data & metrics', () => {
  it('matches all 6 verified configurations from docs/eval-results.json', () => {
    expect(BENCHMARK_RESULTS).toHaveLength(6);

    const tiny = BENCHMARK_RESULTS.find((r) => r.id === 'tiny-q5_1-gpu-b5');
    const base = BENCHMARK_RESULTS.find((r) => r.id === 'base-q5_1-gpu-b5');
    const baseQ8 = BENCHMARK_RESULTS.find((r) => r.id === 'base-q8_0-gpu-b5');
    const cpu = BENCHMARK_RESULTS.find((r) => r.id === 'turbo-cpu-b5');
    const gpuB5 = BENCHMARK_RESULTS.find((r) => r.id === 'turbo-gpu-b5');
    const gpuB1 = BENCHMARK_RESULTS.find((r) => r.id === 'turbo-gpu-b1');

    expect(tiny).toMatchObject({ werPct: 3.57, cerPct: 3.38, avgLoadMs: 261, avgDecodeMs: 490, rtf: 0.038, peakRssMb: 340.6 });
    expect(base).toMatchObject({ werPct: 3.57, cerPct: 2.93, avgLoadMs: 312, avgDecodeMs: 635, rtf: 0.049, peakRssMb: 438.8 });
    expect(baseQ8).toMatchObject({ werPct: 3.57, cerPct: 2.93, avgLoadMs: 316, avgDecodeMs: 671, rtf: 0.052, peakRssMb: 469.4 });
    expect(cpu).toMatchObject({ werPct: 3.57, cerPct: 3.15, avgLoadMs: 441, avgDecodeMs: 17413, rtf: 1.358, peakRssMb: 1037.8 });
    expect(gpuB5).toMatchObject({ werPct: 3.57, cerPct: 3.15, avgLoadMs: 775, avgDecodeMs: 3139, rtf: 0.245, peakRssMb: 1204.3 });
    expect(gpuB1).toMatchObject({ werPct: 3.57, cerPct: 3.15, avgLoadMs: 678, avgDecodeMs: 2440, rtf: 0.19, peakRssMb: 1122.2 });
  });

  it('tracks exact README design budgets and test counts', () => {
    expect(DESIGN_BUDGETS.idleTrayRssMb).toBe(11.8);
    expect(DESIGN_BUDGETS.dashboardOpenRssMb).toBe(84.5);
    expect(DESIGN_BUDGETS.postCloseRssMb).toBe(51);
    expect(DESIGN_BUDGETS.rustTestsPassed).toBe(49);
    expect(DESIGN_BUDGETS.rustTestsFailed).toBe(0);
  });

  it('computes 5.55x Vulkan GPU speedup and 7.14x fast_local speedup vs CPU baseline', () => {
    expect(computeSpeedupVsCpu(3139, 17413)).toBeCloseTo(5.55, 2);
    expect(computeSpeedupVsCpu(2440, 17413)).toBeCloseTo(7.14, 2);
    expect(computeSpeedupVsCpu(0, 17413)).toBe(0);
    expect(computeSpeedupVsCpu(1000, 0)).toBe(0);
  });

  it('classifies real-time factor accurately', () => {
    expect(classifyRtf(0.038)).toBe('instant');
    expect(classifyRtf(0.245)).toBe('realtime');
    expect(classifyRtf(0.99)).toBe('realtime');
    expect(classifyRtf(1.0)).toBe('slower');
    expect(classifyRtf(1.358)).toBe('slower');
  });

  it('normalizes bar heights into [0.08, 1] without mutating input arrays', () => {
    const snapshot = BENCHMARK_RESULTS.map((r) => ({ ...r }));
    const bars = normalizeMetricBars(BENCHMARK_RESULTS, 'avgDecodeMs');

    expect(bars).toHaveLength(6);
    expect(BENCHMARK_RESULTS).toEqual(snapshot);
    for (const value of bars) {
      expect(value).toBeGreaterThanOrEqual(0.08);
      expect(value).toBeLessThanOrEqual(1);
    }
    const cpuIdx = BENCHMARK_RESULTS.findIndex((r) => r.id === 'turbo-cpu-b5');
    const tinyIdx = BENCHMARK_RESULTS.findIndex((r) => r.id === 'tiny-q5_1-gpu-b5');
    expect(bars[cpuIdx]).toBeCloseTo(1, 5);
    const tinyBar = bars[tinyIdx] ?? 1;
    expect(tinyBar).toBeGreaterThanOrEqual(0.08);
    expect(tinyBar).toBeLessThan(0.2);

    expect(normalizeMetricBars([], 'avgDecodeMs')).toEqual([]);
  });

  it('handles equal or zero metric values safely when normalizing', () => {
    const first = BENCHMARK_RESULTS[0];
    const second = BENCHMARK_RESULTS[1];
    expect(first).toBeDefined();
    expect(second).toBeDefined();
    if (!first || !second) {
      return;
    }
    const flat = [
      { ...first, avgDecodeMs: 0 },
      { ...second, avgDecodeMs: 0 },
    ];
    expect(normalizeMetricBars(flat, 'avgDecodeMs')).toEqual([0.08, 0.08]);
  });

  it('formats metrics and computes metric summaries cleanly', () => {
    expect(formatMetricValue(17413, 'avgDecodeMs')).toBe('17,413 ms');
    expect(formatMetricValue(0.19, 'rtf')).toBe('0.190×');
    expect(formatMetricValue(1204.3, 'peakRssMb')).toBe('1,204.3 MB');
    expect(formatMetricValue(261, 'avgLoadMs')).toBe('261 ms');

    const summary = getMetricSummary(BENCHMARK_RESULTS, 'avgDecodeMs');
    expect(summary.fastest.id).toBe('tiny-q5_1-gpu-b5');
    expect(summary.slowest.id).toBe('turbo-cpu-b5');
    expect(() => getMetricSummary([], 'avgDecodeMs')).toThrow(/empty/);
  });

  it('computes clamped CPU vs GPU race progress cleanly', () => {
    expect(computeRaceProgress(0, 2440, 4)).toBe(0);
    expect(computeRaceProgress(-50, 2440, 4)).toBe(0);
    expect(computeRaceProgress(305, 2440, 4)).toBeCloseTo(0.5, 4);
    expect(computeRaceProgress(610, 2440, 4)).toBe(1);
    expect(computeRaceProgress(2000, 2440, 4)).toBe(1);
    expect(computeRaceProgress(500, 0, 4)).toBe(1);
    expect(computeRaceProgress(610, 17413, 4)).toBeCloseTo(0.1401, 3);
  });
});
