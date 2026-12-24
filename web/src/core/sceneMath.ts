export type SceneMode = 'idle' | 'listening' | 'transcribing' | 'meeting' | 'delivered';

export type AuraRgb = readonly [number, number, number];

export interface SpringState {
  readonly value: number;
  readonly velocity: number;
}

export interface QualityInput {
  readonly reducedMotion: boolean;
  readonly hardwareConcurrency: number;
  readonly devicePixelRatio: number;
}

export interface QualityProfile {
  readonly tier: 'minimal' | 'balanced' | 'high';
  readonly dpr: number;
  readonly ribbonSegments: number;
  readonly barCount: number;
  readonly animate: boolean;
}

/** Aura RGB targets mirrored directly from grim/src/overlay.rs (aura_color). */
export const AURA_COLORS: Readonly<Record<SceneMode, AuraRgb>> = Object.freeze({
  idle: [0.46, 0.45, 0.41],
  listening: [0.76, 0.56, 0.97],
  transcribing: [0.55, 0.72, 0.98],
  meeting: [0.93, 0.45, 0.49],
  delivered: [0.18, 0.62, 0.39],
});

export function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

export function interpolateAura(from: AuraRgb, to: AuraRgb, t: number): readonly [number, number, number] {
  const k = clamp(t, 0, 1);
  return [
    from[0] + (to[0] - from[0]) * k,
    from[1] + (to[1] - from[1]) * k,
    from[2] + (to[2] - from[2]) * k,
  ];
}

export function computeBarAmplitude(
  index: number,
  total: number,
  elapsed: number,
  level: number,
  mode: SceneMode,
): number {
  const safeTotal = Math.max(2, total);
  const mid = (safeTotal - 1) * 0.5;
  const dist = clamp(Math.abs(index - mid) / mid, 0, 1);
  const bell = 1 - 0.58 * dist * dist;
  const safeLevel = clamp(level, 0, 1);

  if (mode === 'transcribing') {
    const wave = Math.pow(Math.sin(elapsed * 5.2 - index * 0.45) * 0.5 + 0.5, 1.4);
    return clamp(0.18 + 0.68 * wave * (0.55 + 0.45 * bell), 0.1, 1.0);
  }

  if (mode === 'delivered') {
    const pulse = 0.5 + 0.5 * Math.cos(dist * Math.PI * 1.4 - elapsed * 4.5);
    return clamp(0.16 + 0.42 * pulse * bell, 0.1, 1.0);
  }

  if (mode === 'meeting') {
    const side = index < safeTotal / 2 ? 1 : -1;
    const wave = 0.5 + 0.5 * Math.sin(elapsed * 4.6 + side * index * 0.65);
    return clamp(0.18 + (0.28 + safeLevel * 0.54) * wave * bell, 0.1, 1.0);
  }

  if (mode === 'listening') {
    const harmonic = 0.5 + 0.5 * Math.sin(elapsed * 6.8 - Math.abs(index - mid) * 0.55 + index * 0.28);
    return clamp(0.16 + (0.16 + safeLevel * 0.82) * harmonic * bell, 0.1, 1.0);
  }

  const idleBreath = 0.5 + 0.5 * Math.sin(elapsed * 1.9 + index * 0.35);
  return clamp(0.12 + 0.22 * idleBreath * bell, 0.1, 1.0);
}

export function computeDualWaveHeight(
  u: number,
  elapsed: number,
  level: number,
  track: 'you' | 'remote',
): number {
  const safeLevel = clamp(level, 0.1, 1);
  const envelope = Math.sin(clamp(u, 0, 1) * Math.PI);
  if (track === 'you') {
    return (Math.sin(u * 10 - elapsed * 3.8) * 0.5 + Math.sin(u * 21 - elapsed * 2.1) * 0.28) * safeLevel * envelope;
  }
  return (Math.cos(u * 9 + elapsed * 3.2) * 0.46 + Math.sin(u * 17 + elapsed * 1.8) * 0.3) * safeLevel * envelope;
}

export function stepSpring(
  state: SpringState,
  target: number,
  dt: number,
  stiffness = 220,
  damping = 22,
): SpringState {
  const safeDt = clamp(dt, 0.001, 0.05);
  const force = (target - state.value) * stiffness;
  const accel = force - state.velocity * damping;
  const nextVelocity = state.velocity + accel * safeDt;
  const nextValue = state.value + nextVelocity * safeDt;
  return { value: nextValue, velocity: nextVelocity };
}

export function selectQualityTier(input: QualityInput): QualityProfile {
  if (input.reducedMotion) {
    return { tier: 'minimal', dpr: 1, ribbonSegments: 40, barCount: 16, animate: false };
  }
  if (input.hardwareConcurrency <= 4) {
    return {
      tier: 'balanced',
      dpr: clamp(input.devicePixelRatio, 1, 1.5),
      ribbonSegments: 64,
      barCount: 20,
      animate: true,
    };
  }
  return {
    tier: 'high',
    dpr: clamp(input.devicePixelRatio, 1, 2),
    ribbonSegments: 96,
    barCount: 24,
    animate: true,
  };
}

export interface ParticleLayout {
  readonly positions: Float32Array;
  readonly seeds: Float32Array;
  readonly radii: Float32Array;
}

/** Deterministic golden-angle orbital constellation for the GPU acoustic particle field. */
export function generateAcousticParticleLayout(count: number): ParticleLayout {
  const safeCount = Math.max(0, Math.floor(count));
  const positions = new Float32Array(safeCount * 3);
  const seeds = new Float32Array(safeCount);
  const radii = new Float32Array(safeCount);
  const goldenAngle = 2.399963229728653;

  for (let i = 0; i < safeCount; i += 1) {
    const t = safeCount > 1 ? i / (safeCount - 1) : 0;
    const angle = i * goldenAngle;
    const radius = 0.85 + Math.pow(t, 0.72) * 5.6;
    const seed = (Math.sin(i * 12.9898 + 78.233) * 43758.5453) % 1;
    const normSeed = seed < 0 ? seed + 1 : seed;
    const spreadY = (normSeed - 0.5) * 0.42;

    positions[i * 3] = Math.cos(angle) * radius;
    positions[i * 3 + 1] = spreadY;
    positions[i * 3 + 2] = Math.sin(angle) * radius * 0.78;
    seeds[i] = normSeed;
    radii[i] = radius;
  }

  return { positions, seeds, radii };
}

const GRIM_BAR_XS: readonly number[] = [-0.56, -0.28, 0, 0.28, 0.56];
const GRIM_BAR_HALFS: readonly number[] = [0.22, 0.48, 0.72, 0.48, 0.22];

/**
 * Computes normalized pin elevation in [0.06, 1.0] for the kinetic acoustic pin-matrix transducer.
 * Coordinates (nx, nz) lie in normalized circular aperture space [-1, 1].
 */
export function computePinMatrixElevation(
  nx: number,
  nz: number,
  elapsed: number,
  level: number,
  mode: SceneMode,
  sweep: number,
): number {
  const r = Math.hypot(nx, nz);
  const edge = clamp(1 - r * r * 0.42, 0.25, 1);
  const safeLevel = clamp(level, 0, 1);
  const angle = Math.atan2(nz, nx);

  if (mode === 'listening') {
    const wave = 0.5 + 0.5 * Math.sin(r * 8.5 - elapsed * 6.2);
    const harmonic = 0.5 + 0.5 * Math.cos(angle * 3 + elapsed * 1.8);
    const relief = 0.14 + (0.2 + safeLevel * 0.66) * (wave * 0.72 + harmonic * 0.28) * edge;
    return clamp(relief, 0.06, 1.0);
  }

  if (mode === 'transcribing') {
    const diag = (nx * 0.72 + nz * 0.69) * 0.5 + 0.5;
    const band = Math.exp(-Math.pow((diag - sweep) * 7.5, 2));
    const micro = 0.5 + 0.5 * Math.sin(r * 6.0 - elapsed * 3.4);
    const relief = 0.11 + (band * 0.84 + micro * 0.14) * edge;
    return clamp(relief, 0.06, 1.0);
  }

  if (mode === 'meeting') {
    const splitGap = Math.abs(nz) < 0.065 ? 0.25 : 1;
    const trackSign = nz >= 0 ? 1 : -1;
    const wave = 0.5 + 0.5 * Math.sin(nx * 4.8 * trackSign - elapsed * 3.6 + r * 3.2 * trackSign);
    const relief = (0.14 + (0.26 + safeLevel * 0.56) * wave * edge) * splitGap;
    return clamp(relief, 0.06, 1.0);
  }

  if (mode === 'delivered') {
    const ring = Math.exp(-Math.pow((r - sweep * 1.35) * 6.0, 2));
    const calm = 0.5 + 0.5 * Math.sin(r * 4.0 - elapsed * 1.8);
    const relief = 0.12 + (ring * 0.76 + calm * 0.16) * edge;
    return clamp(relief, 0.06, 1.0);
  }

  // Idle: unmistakable 5-bar Grim acoustic signature sculpted over a slow concentric ripple
  let emblem = 0;
  for (let i = 0; i < GRIM_BAR_XS.length; i += 1) {
    const bx = GRIM_BAR_XS[i] ?? 0;
    const halfLen = GRIM_BAR_HALFS[i] ?? 0.22;
    const dx = Math.abs(nx - bx);
    const dz = Math.max(0, Math.abs(nz) - halfLen * 0.62);
    const ridge = Math.exp(-(dx * dx) / 0.0085 - (dz * dz) / 0.022);
    if (ridge > emblem) {
      emblem = ridge;
    }
  }
  const ripple = 0.5 + 0.5 * Math.sin(r * 5.2 - elapsed * 1.45);
  const breath = 0.88 + 0.12 * Math.sin(elapsed * 1.6);
  const relief = 0.12 + emblem * 0.66 * breath + ripple * 0.16 * edge;
  return clamp(relief, 0.06, 1.0);
}
