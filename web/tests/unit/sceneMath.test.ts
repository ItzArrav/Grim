import { describe, expect, it } from 'vitest';
import {
  AURA_COLORS,
  clamp,
  computeBarAmplitude,
  computeDualWaveHeight,
  computePinMatrixElevation,
  generateAcousticParticleLayout,
  interpolateAura,
  selectQualityTier,
  stepSpring,
} from '../../src/core/sceneMath.ts';

describe('Grim 3D acoustic scene math', () => {
  it('matches overlay.rs aura RGB targets', () => {
    expect(AURA_COLORS.listening).toEqual([0.76, 0.56, 0.97]);
    expect(AURA_COLORS.meeting).toEqual([0.93, 0.45, 0.49]);
    expect(AURA_COLORS.transcribing).toEqual([0.55, 0.72, 0.98]);
  });

  it('computes symmetric bell-weighted bar amplitudes in [0.1, 1.0]', () => {
    const count = 24;
    for (const mode of ['idle', 'listening', 'transcribing', 'meeting', 'delivered'] as const) {
      const vals = Array.from({ length: count }, (_, i) =>
        computeBarAmplitude(i, count, 1.25, 0.7, mode),
      );
      for (const v of vals) {
        expect(v).toBeGreaterThanOrEqual(0.1);
        expect(v).toBeLessThanOrEqual(1.0);
      }
    }

    const centerIdle = computeBarAmplitude(12, count, 1.0, 0.1, 'idle');
    const centerListen = computeBarAmplitude(12, count, 1.0, 0.9, 'listening');
    expect(centerListen).toBeGreaterThan(centerIdle);
  });

  it('computes counter-phased dual stream waves for meeting diarization', () => {
    const you = computeDualWaveHeight(0.5, 1.0, 0.6, 'you');
    const remote = computeDualWaveHeight(0.5, 1.0, 0.6, 'remote');
    expect(Number.isFinite(you)).toBe(true);
    expect(Number.isFinite(remote)).toBe(true);
    expect(you).not.toBeCloseTo(remote, 4);
  });

  it('advances damped spring cleanly toward target and clamps output', () => {
    const start = { value: 0, velocity: 0 };
    const next = stepSpring(start, 1, 0.016, 220, 22);
    expect(next.value).toBeGreaterThan(0);
    expect(next.value).toBeLessThan(1.2);
    expect(next.velocity).toBeGreaterThan(0);

    let settled = start;
    for (let i = 0; i < 120; i += 1) {
      settled = stepSpring(settled, 1, 0.016, 220, 22);
    }
    expect(settled.value).toBeCloseTo(1, 2);
    expect(clamp(5, 0, 1)).toBe(1);
    expect(clamp(-2, 0, 1)).toBe(0);
  });

  it('interpolates aura RGB channels monotonically', () => {
    const a = AURA_COLORS.listening;
    const b = AURA_COLORS.transcribing;
    expect(interpolateAura(a, b, 0)).toEqual(a);
    expect(interpolateAura(a, b, 1)).toEqual(b);
    const mid = interpolateAura(a, b, 0.5);
    expect(mid[0]).toBeCloseTo((a[0] + b[0]) / 2, 4);
    expect(mid[1]).toBeCloseTo((a[1] + b[1]) / 2, 4);
    expect(mid[2]).toBeCloseTo((a[2] + b[2]) / 2, 4);
  });

  it('selects quality tier honoring reduced motion and hardware concurrency', () => {
    expect(selectQualityTier({ reducedMotion: true, hardwareConcurrency: 16, devicePixelRatio: 2 })).toEqual({
      tier: 'minimal',
      dpr: 1,
      ribbonSegments: 40,
      barCount: 16,
      animate: false,
    });
    expect(selectQualityTier({ reducedMotion: false, hardwareConcurrency: 2, devicePixelRatio: 2 })).toEqual({
      tier: 'balanced',
      dpr: 1.5,
      ribbonSegments: 64,
      barCount: 20,
      animate: true,
    });
    expect(selectQualityTier({ reducedMotion: false, hardwareConcurrency: 12, devicePixelRatio: 3 })).toEqual({
      tier: 'high',
      dpr: 2,
      ribbonSegments: 96,
      barCount: 24,
      animate: true,
    });
  });

  it('generates deterministic bounded 3D acoustic particle layout', () => {
    const a = generateAcousticParticleLayout(128);
    const b = generateAcousticParticleLayout(128);

    expect(a.positions).toHaveLength(128 * 3);
    expect(a.seeds).toHaveLength(128);
    expect(a.radii).toHaveLength(128);
    expect(Array.from(a.positions)).toEqual(Array.from(b.positions));
    for (let i = 0; i < 128; i += 1) {
      expect(a.seeds[i]).toBeGreaterThanOrEqual(0);
      expect(a.seeds[i]).toBeLessThanOrEqual(1);
      expect(a.radii[i]).toBeGreaterThan(0.5);
    }
    expect(generateAcousticParticleLayout(0).positions).toHaveLength(0);
  });

  it('computes bounded kinetic pin-matrix elevation across all 5 modes', () => {
    const modes = ['idle', 'listening', 'transcribing', 'meeting', 'delivered'] as const;
    for (const mode of modes) {
      for (const nx of [-0.9, -0.45, 0, 0.45, 0.9]) {
        for (const nz of [-0.9, -0.45, 0, 0.45, 0.9]) {
          const h = computePinMatrixElevation(nx, nz, 1.2, 0.7, mode, 0.45);
          expect(h).toBeGreaterThanOrEqual(0.06);
          expect(h).toBeLessThanOrEqual(1.0);
        }
      }
    }

    // Idle emphasizes the central Grim bar over outer rim corners
    const idleCenter = computePinMatrixElevation(0, 0, 0.5, 0.3, 'idle', 0);
    const idleCorner = computePinMatrixElevation(0.88, 0.82, 0.5, 0.3, 'idle', 0);
    expect(idleCenter).toBeGreaterThan(idleCorner + 0.25);

    // Listening scales monotonically with mic level
    const listenQuiet = computePinMatrixElevation(0.1, 0.1, 0.2, 0.1, 'listening', 0);
    const listenLoud = computePinMatrixElevation(0.1, 0.1, 0.2, 0.9, 'listening', 0);
    expect(listenLoud).toBeGreaterThan(listenQuiet);

    // Meeting produces counter-phased hemispheres and recesses the center divider seam
    const meetNear = computePinMatrixElevation(0.35, 0.45, 0.4, 0.7, 'meeting', 0);
    const meetFar = computePinMatrixElevation(0.35, -0.45, 0.4, 0.7, 'meeting', 0);
    const meetSeam = computePinMatrixElevation(0.35, 0, 0.4, 0.7, 'meeting', 0);
    expect(meetNear).not.toBeCloseTo(meetFar, 2);
    expect(meetSeam).toBeLessThan(Math.max(meetNear, meetFar));

    // Transcribing peaks sharply where diagonal coordinate matches sweep
    const onSweep = computePinMatrixElevation(0, 0, 0.5, 0.7, 'transcribing', 0.5);
    const offSweep = computePinMatrixElevation(0.75, 0.75, 0.5, 0.7, 'transcribing', 0.1);
    expect(onSweep).toBeGreaterThan(offSweep + 0.3);
  });
});
