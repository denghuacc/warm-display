// Mirror of the Rust Tanner Helland implementation. Used only for the instant
// slider label; the backend remains authoritative for the applied ramp.

export type RgbMultipliers = [number, number, number];

export const TEMP_MIN = 2000;
export const TEMP_MAX = 8000;
export const TEMP_STEP = 100;
export const TEMP_DEFAULT = 6000;
export const LINEAR_REFERENCE_TEMP = 6500;

export const PRESETS: ReadonlyArray<{ kelvin: number; label: string }> = [
  { kelvin: 2700, label: "夜间" },
  { kelvin: 4000, label: "暖" },
  { kelvin: 5500, label: "柔和" },
  { kelvin: 6500, label: "原色" },
  { kelvin: 8000, label: "冷" },
];

function clamp01(value: number): number {
  return Math.min(1, Math.max(0, value));
}

export function clampTemperature(kelvin: number): number {
  const clamped = Math.min(TEMP_MAX, Math.max(TEMP_MIN, kelvin));
  const snapped = Math.round(clamped / TEMP_STEP) * TEMP_STEP;
  return Math.min(TEMP_MAX, Math.max(TEMP_MIN, snapped));
}

export function temperatureToRgb(kelvin: number): RgbMultipliers {
  const t = kelvin / 100;
  let r: number;
  let g: number;
  let b: number;

  if (t <= 66) {
    r = 255;
    g = 99.4708025861 * Math.log(t) - 161.1195681661;
    b = t <= 19 ? 0 : 138.5177312231 * Math.log(t - 10) - 305.0447927307;
  } else {
    r = 329.698727446 * Math.pow(t - 60, -0.1332047592);
    g = 288.1221695283 * Math.pow(t - 60, -0.0755148492);
    b = 255;
  }

  r = clamp01(r / 255);
  g = clamp01(g / 255);
  b = clamp01(b / 255);

  const brightest = Math.max(r, g, b);
  if (brightest <= 0) {
    return [1, 1, 1];
  }
  return [r / brightest, g / brightest, b / brightest];
}

function formatPercent(multiplier: number): string {
  const tenths = Math.round(multiplier * 1000) / 10;
  return Number.isInteger(tenths) ? `${tenths}%` : `${tenths.toFixed(1)}%`;
}

export function formatRgbLabel([r, g, b]: RgbMultipliers): string {
  return `R ${formatPercent(r)} G ${formatPercent(g)} B ${formatPercent(b)}`;
}
