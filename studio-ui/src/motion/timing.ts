/**
 * Deterministic motion timing & physics primitives synthesized from `/cinetic`
 * (`approach`, `settle`, `accel`, `live`, `stagger`, `logScale`, `at`, `mix`)
 * and `haute-motion-director` exponential curves.
 */

export const clamp01 = (v: number): number => Math.min(1, Math.max(0, v));

export const mix = (p: number, from: number, to: number): number => from + (to - from) * p;

export const secToFrames = (sec: number, fps: number): number => sec * fps;

/** Exponential ease-out curve (default k=6). */
export const expoOut = (t: number, k = 6): number => {
  const u = clamp01(t);
  return u >= 1 ? 1 : (1 - Math.exp(-k * u)) / (1 - Math.exp(-k));
};

/** Exponential ease-in curve for accelerating exits. */
export const expoIn = (t: number, k = 5.5): number => {
  const u = clamp01(t);
  return u <= 0 ? 0 : (Math.exp(k * u) - 1) / (Math.exp(k) - 1);
};

/** Arrival already in motion with a long tail (half the remaining distance every halfLife frames). */
export const approach = (frame: number, start: number, halfLife = 5.5): number => {
  if (frame <= start) return 0;
  return 1 - Math.pow(0.5, (frame - start) / Math.max(0.5, halfLife));
};

/** Critically damped arrival from rest with zero overshoot and smooth exponential settle. */
export const settle = (frame: number, start: number, halfLife = 7.5): number => {
  if (frame <= start) return 0;
  const x = (frame - start) / Math.max(0.5, halfLife);
  return 1 - (1 + 1.68 * x) * Math.exp(-1.68 * x);
};

/** Accelerating exit starting at `start` over `dur` frames. */
export const accel = (frame: number, start: number, dur: number): number => {
  if (frame <= start) return 0;
  return expoIn(clamp01((frame - start) / Math.max(1, dur)), 5);
};

/** Clamped progress 0..1 across [start, start + dur]. */
export const at = (
  frame: number,
  start: number,
  dur: number,
  curve: (t: number) => number = expoOut,
): number => {
  if (frame <= start) return 0;
  if (frame >= start + dur) return 1;
  return curve((frame - start) / Math.max(1, dur));
};

/** Compressing stagger delay so multi-element lists accelerate into place. */
export const stagger = (index: number, base = 3): number => base * Math.pow(Math.max(0, index), 0.82);

/** Subtle continuous idle motion during holds (`live` drift + push). */
export const liveIdle = (
  frame: number,
  fps: number,
  opts?: { drift?: number; push?: number; roll?: number },
): { x: number; y: number; scale: number; rotate: number } => {
  const t = frame / Math.max(1, fps);
  const drift = opts?.drift ?? 3.5;
  const push = opts?.push ?? 0.004;
  const roll = opts?.roll ?? 0.1;
  return {
    x: Math.sin(t * 1.15) * drift,
    y: Math.cos(t * 0.9) * (drift * 0.7),
    scale: Math.exp(push * t),
    rotate: Math.sin(t * 0.75) * roll,
  };
};

/** Deterministic seeded PRNG for grain/particles (no Math.random). */
export const seededRand = (seed: number): number => {
  const x = Math.sin(seed * 12.9898 + 78.233) * 43758.5453;
  return x - Math.floor(x);
};
