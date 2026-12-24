import { describe, expect, it } from 'vitest';
import {
  computeDocumentProgress,
  computeManifestoProgress,
  computeViewportProgress,
  computeWordRevealOpacity,
  computeZoomTransform,
} from '../../src/core/scrollMotion.ts';

describe('scrollMotion pure math utilities', () => {
  it('returns neutral progress when viewport or element height is non-positive', () => {
    expect(computeViewportProgress(100, 400, 0)).toEqual({
      visibility: 1,
      enter: 1,
      exit: 0,
      center: 0,
    });
    expect(computeViewportProgress(100, 0, 900)).toEqual({
      visibility: 1,
      enter: 1,
      exit: 0,
      center: 0,
    });
    expect(computeViewportProgress(100, -10, -20)).toEqual({
      visibility: 1,
      enter: 1,
      exit: 0,
      center: 0,
    });
  });

  it('tracks entrance, center proximity, and exit monotonically', () => {
    const offscreenBelow = computeViewportProgress(1000, 400, 900);
    const entering = computeViewportProgress(600, 400, 900);
    const centered = computeViewportProgress(250, 400, 900);
    const exiting = computeViewportProgress(-360, 400, 900);

    expect(offscreenBelow.enter).toBe(0);
    expect(entering.enter).toBeGreaterThan(offscreenBelow.enter);
    expect(centered.enter).toBe(1);
    expect(Math.abs(centered.center)).toBeCloseTo(0, 4);
    expect(centered.exit).toBe(0);
    expect(exiting.exit).toBeGreaterThan(0.5);
    expect(exiting.visibility).toBeLessThan(centered.visibility);
  });

  it('returns identity transform across all presets when reducedMotion is true', () => {
    for (const preset of ['section', 'spotlight', 'heroCopy', 'heroStage'] as const) {
      expect(computeZoomTransform(500, 400, 900, preset, true)).toEqual({
        scale: 1,
        translateY: 0,
        opacity: 1,
      });
    }
  });

  it('zooms section preset smoothly in on enter and subtly out on exit while staying legible', () => {
    const entering = computeZoomTransform(900, 500, 900, 'section');
    const focused = computeZoomTransform(180, 500, 900, 'section');
    const exiting = computeZoomTransform(-450, 500, 900, 'section');

    expect(focused.scale).toBeGreaterThan(entering.scale);
    expect(focused.scale).toBeCloseTo(1, 3);
    expect(exiting.scale).toBeLessThan(focused.scale);
    expect(entering.translateY).toBeGreaterThan(focused.translateY);
    expect(exiting.translateY).toBeLessThan(focused.translateY);
    expect(entering.opacity).toBeGreaterThanOrEqual(0.35);
    expect(focused.opacity).toBe(1);
  });

  it('zooms spotlight preset up near viewport center and clamps bounds cleanly', () => {
    const below = computeZoomTransform(1000, 500, 900, 'spotlight');
    const centered = computeZoomTransform(200, 500, 900, 'spotlight');
    const above = computeZoomTransform(-600, 500, 900, 'spotlight');

    expect(centered.scale).toBeGreaterThan(below.scale);
    expect(centered.scale).toBeGreaterThan(above.scale);
    expect(centered.scale).toBeLessThanOrEqual(1.015);
    expect(below.scale).toBeGreaterThanOrEqual(0.91);
    expect(above.scale).toBeGreaterThanOrEqual(0.91);
    expect(centered.opacity).toBe(1);
    expect(above.opacity).toBeGreaterThanOrEqual(0.35);
  });

  it('applies subtle depth push to heroStage and graceful zoom-out fade to heroCopy on scroll', () => {
    const copyTop = computeZoomTransform(0, 500, 900, 'heroCopy');
    const copyMid = computeZoomTransform(-324, 500, 900, 'heroCopy');
    const copyPast = computeZoomTransform(-1200, 500, 900, 'heroCopy');

    expect(copyTop).toEqual({ scale: 1, translateY: -0, opacity: 1 });
    expect(copyMid.scale).toBeLessThan(copyTop.scale);
    expect(copyMid.translateY).toBeLessThan(0);
    expect(copyMid.opacity).toBeLessThan(copyTop.opacity);
    expect(copyPast.scale).toBeCloseTo(0.94, 4);
    expect(copyPast.opacity).toBeCloseTo(0.18, 4);

    const stageTop = computeZoomTransform(0, 900, 900, 'heroStage');
    const stageMid = computeZoomTransform(-450, 900, 900, 'heroStage');
    const stagePast = computeZoomTransform(-1500, 900, 900, 'heroStage');

    expect(stageTop.scale).toBe(1);
    expect(stageMid.scale).toBeGreaterThan(1);
    expect(stageMid.translateY).toBeGreaterThan(0);
    expect(stageMid.opacity).toBeLessThan(1);
    expect(stagePast.scale).toBeCloseTo(1.085, 4);
    expect(stagePast.opacity).toBeCloseTo(0.55, 4);
  });

  it('computes clamped document scroll progress safely', () => {
    expect(computeDocumentProgress(0, 800, 900)).toBe(0);
    expect(computeDocumentProgress(500, 900, 900)).toBe(0);
    expect(computeDocumentProgress(-100, 2900, 900)).toBe(0);
    expect(computeDocumentProgress(1000, 2900, 900)).toBeCloseTo(0.5, 4);
    expect(computeDocumentProgress(2000, 2900, 900)).toBe(1);
    expect(computeDocumentProgress(5000, 2900, 900)).toBe(1);
  });

  it('computes manifesto progress and sequential word-reveal opacity cleanly', () => {
    expect(computeManifestoProgress(400, 300, 0)).toBe(1);
    expect(computeManifestoProgress(400, 0, 900)).toBe(1);
    expect(computeManifestoProgress(900, 300, 900)).toBe(0);
    const mid = computeManifestoProgress(500, 300, 900);
    expect(mid).toBeGreaterThan(0);
    expect(mid).toBeLessThan(1);
    expect(computeManifestoProgress(150, 300, 900)).toBe(1);

    expect(computeWordRevealOpacity(0, 0, 10, true)).toBe(1);
    expect(computeWordRevealOpacity(0, 0, 0, false)).toBe(1);

    const earlyWord = computeWordRevealOpacity(0.45, 1, 20, false);
    const lateWord = computeWordRevealOpacity(0.45, 18, 20, false);
    expect(earlyWord).toBe(1);
    expect(lateWord).toBeCloseTo(0.22, 4);

    for (let i = 0; i < 20; i += 1) {
      expect(computeWordRevealOpacity(1, i, 20, false)).toBe(1);
      expect(computeWordRevealOpacity(0, i, 20, false)).toBeCloseTo(0.22, 4);
    }
  });
});
