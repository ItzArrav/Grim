import { clamp } from './sceneMath.ts';

export type ZoomPreset = 'section' | 'spotlight' | 'heroCopy' | 'heroStage';

export interface ViewportProgress {
  readonly visibility: number;
  readonly enter: number;
  readonly exit: number;
  readonly center: number;
}

export interface ZoomTransform {
  readonly scale: number;
  readonly translateY: number;
  readonly opacity: number;
}

const NEUTRAL_PROGRESS: ViewportProgress = Object.freeze({
  visibility: 1,
  enter: 1,
  exit: 0,
  center: 0,
});

const NEUTRAL_TRANSFORM: ZoomTransform = Object.freeze({
  scale: 1,
  translateY: 0,
  opacity: 1,
});

function easeOutCubic(t: number): number {
  const k = clamp(t, 0, 1);
  return 1 - Math.pow(1 - k, 3);
}

/** Computes normalized entrance, exit, and viewport-center proximity for an element rect. */
export function computeViewportProgress(
  rectTop: number,
  rectHeight: number,
  viewportHeight: number,
): ViewportProgress {
  if (viewportHeight <= 0 || rectHeight <= 0) {
    return NEUTRAL_PROGRESS;
  }

  const enterStart = viewportHeight * 0.96;
  const enterEnd = viewportHeight * 0.28;
  const rawEnter = (enterStart - rectTop) / Math.max(1, enterStart - enterEnd);
  const enter = easeOutCubic(rawEnter);

  const rectBottom = rectTop + rectHeight;
  const exitStart = viewportHeight * 0.55;
  const exitEnd = -viewportHeight * 0.1;
  const exit = clamp((exitStart - rectBottom) / Math.max(1, exitStart - exitEnd), 0, 1);

  const elementCenter = rectTop + rectHeight * 0.5;
  const viewportCenter = viewportHeight * 0.5;
  const center = clamp((elementCenter - viewportCenter) / Math.max(1, viewportHeight * 0.75), -1, 1);

  const visibility = clamp(enter * (1 - exit * 0.75), 0, 1);
  return { visibility, enter, exit, center };
}

/** Computes smooth scroll-linked zoom-in / zoom-out transform values for a preset. */
export function computeZoomTransform(
  rectTop: number,
  rectHeight: number,
  viewportHeight: number,
  preset: ZoomPreset,
  reducedMotion = false,
): ZoomTransform {
  if (reducedMotion) {
    return NEUTRAL_TRANSFORM;
  }

  if (preset === 'heroCopy') {
    const scrollRatio = clamp(-rectTop / Math.max(1, viewportHeight * 0.72), 0, 1);
    return {
      scale: 1 - scrollRatio * 0.06,
      translateY: -scrollRatio * 28,
      opacity: 1 - scrollRatio * 0.82,
    };
  }

  if (preset === 'heroStage') {
    const scrollRatio = clamp(-rectTop / Math.max(1, viewportHeight), 0, 1);
    return {
      scale: 1 + scrollRatio * 0.085,
      translateY: scrollRatio * 24,
      opacity: 1 - scrollRatio * 0.45,
    };
  }

  const { enter, exit, center } = computeViewportProgress(rectTop, rectHeight, viewportHeight);
  const enterOpacity = clamp(0.35 + clamp(enter / 0.35, 0, 1) * 0.65, 0.35, 1);
  const opacity = clamp(enterOpacity - exit * 0.22, 0.35, 1);

  if (preset === 'spotlight') {
    const focus = 1 - Math.abs(center);
    return {
      scale: clamp(0.915 + enter * 0.085 + focus * 0.015 - exit * 0.055, 0.91, 1.015),
      translateY: (1 - enter) * 34 - exit * 18,
      opacity,
    };
  }

  return {
    scale: clamp(0.945 + enter * 0.055 - exit * 0.025, 0.92, 1),
    translateY: (1 - enter) * 28 - exit * 10,
    opacity,
  };
}

/** Computes clamped [0, 1] document scroll progress for the top indicator bar. */
export function computeDocumentProgress(
  scrollY: number,
  scrollHeight: number,
  viewportHeight: number,
): number {
  const maxScroll = scrollHeight - viewportHeight;
  if (maxScroll <= 0) {
    return 0;
  }
  return clamp(scrollY / maxScroll, 0, 1);
}

/** Maps a manifesto section's viewport position from bottom entry (0) to upper-center (1). */
export function computeManifestoProgress(
  rectTop: number,
  rectHeight: number,
  viewportHeight: number,
): number {
  if (viewportHeight <= 0 || rectHeight <= 0) {
    return 1;
  }
  const start = viewportHeight * 0.86;
  const end = viewportHeight * 0.24;
  return clamp((start - rectTop) / Math.max(1, start - end), 0, 1);
}

/** Computes sequential word-by-word illumination opacity in [0.22, 1.0]. */
export function computeWordRevealOpacity(
  progress: number,
  index: number,
  total: number,
  reducedMotion = false,
): number {
  if (reducedMotion || total <= 0) {
    return 1;
  }
  const safeIndex = clamp(index, 0, total - 1);
  const start = (safeIndex / total) * 0.82;
  const t = clamp((clamp(progress, 0, 1) - start) / 0.18, 0, 1);
  return 0.22 + t * 0.78;
}
