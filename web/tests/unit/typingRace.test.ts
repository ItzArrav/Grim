import { describe, expect, it } from 'vitest';
import {
  TYPING_SCENARIOS,
  computeTypingRaceFrame,
  computeTypingSpeedup,
} from '../../src/core/typingRace.ts';

describe('typingRace pure comparison math', () => {
  it('computes >3x speedup across all 3 everyday scenarios and guards invalid durations', () => {
    expect(TYPING_SCENARIOS).toHaveLength(3);
    for (const scenario of TYPING_SCENARIOS) {
      expect(computeTypingSpeedup(scenario)).toBeGreaterThan(3);
      expect(scenario.grimDecodeMs).toBe(635);
      expect(['vscode', 'slack', 'gmail']).toContain(scenario.appId);
      expect(scenario.appName.length).toBeGreaterThan(0);
      expect(scenario.rawSegments.length).toBeGreaterThanOrEqual(2);
      expect(scenario.rawSegments.some((seg) => seg.removed === true)).toBe(true);
    }

    const sample = TYPING_SCENARIOS[0];
    expect(sample).toBeDefined();
    if (!sample) {
      return;
    }
    expect(computeTypingSpeedup({ ...sample, typingDurationMs: 0 })).toBe(0);
    expect(computeTypingSpeedup({ ...sample, grimSpeakMs: 0, grimDecodeMs: 0 })).toBe(0);
  });

  it('settles immediately with full text when reducedMotion is enabled', () => {
    const scenario = TYPING_SCENARIOS[0];
    expect(scenario).toBeDefined();
    if (!scenario) {
      return;
    }
    const frame = computeTypingRaceFrame(scenario, 0, 2.6, true);
    expect(frame).toEqual({
      typingText: scenario.cleanText,
      typingProgress: 1,
      typingElapsedSec: scenario.typingDurationMs / 1000,
      typingDone: true,
      grimPhase: 'done',
      grimText: scenario.cleanText,
      grimProgress: 1,
      grimElapsedSec: (scenario.grimSpeakMs + scenario.grimDecodeMs) / 1000,
      grimDone: true,
    });
  });

  it('transitions Grim through listening -> decoding -> done while typing is still in progress', () => {
    const scenario = TYPING_SCENARIOS[0];
    expect(scenario).toBeDefined();
    if (!scenario) {
      return;
    }
    const listening = computeTypingRaceFrame(scenario, 500, 1);
    expect(listening.grimPhase).toBe('listening');
    expect(listening.grimDone).toBe(false);
    expect(listening.typingDone).toBe(false);
    expect(listening.typingProgress).toBeGreaterThan(0);

    const decoding = computeTypingRaceFrame(scenario, 3300, 1);
    expect(decoding.grimPhase).toBe('decoding');
    expect(decoding.grimText).toContain('635 ms');
    expect(decoding.grimDone).toBe(false);
    expect(decoding.typingDone).toBe(false);

    const grimFinished = computeTypingRaceFrame(scenario, 4200, 1);
    expect(grimFinished.grimPhase).toBe('done');
    expect(grimFinished.grimDone).toBe(true);
    expect(grimFinished.grimText).toBe(scenario.cleanText);
    expect(grimFinished.typingDone).toBe(false);
    expect(grimFinished.typingProgress).toBeLessThan(0.5);
  });

  it('clamps negative and overshot elapsed times cleanly', () => {
    const scenario = TYPING_SCENARIOS[2];
    expect(scenario).toBeDefined();
    if (!scenario) {
      return;
    }
    const neg = computeTypingRaceFrame(scenario, -400, 2.6);
    expect(neg.typingProgress).toBe(0);
    expect(neg.typingText).toBe('');
    expect(neg.grimProgress).toBe(0);
    expect(neg.grimPhase).toBe('listening');

    const over = computeTypingRaceFrame(scenario, 20000, 2.6);
    expect(over.typingProgress).toBe(1);
    expect(over.typingDone).toBe(true);
    expect(over.typingText).toBe(scenario.cleanText);
    expect(over.grimProgress).toBe(1);
    expect(over.grimDone).toBe(true);

    const zeroTotals = computeTypingRaceFrame(
      { ...scenario, typingDurationMs: 0, grimSpeakMs: 0, grimDecodeMs: 0 },
      100,
      1,
    );
    expect(zeroTotals.typingProgress).toBe(1);
    expect(zeroTotals.grimProgress).toBe(1);
    expect(zeroTotals.grimPhase).toBe('done');
  });
});
