import { describe, expect, it } from "vitest";
import {
  clampTemperature,
  formatRgbLabel,
  temperatureToRgb,
} from "./temperature";

describe("temperatureToRgb", () => {
  it("matches the Rust reference multipliers", () => {
    const cases: Array<[number, [number, number, number]]> = [
      [2000, [1.0, 0.536739, 0.054526]],
      [2700, [1.0, 0.653804, 0.342767]],
      [4000, [1.0, 0.807122, 0.651299]],
      [5500, [1.0, 0.931345, 0.871551]],
      [6000, [1.0, 0.965287, 0.928783]],
      [6500, [1.0, 0.99651, 0.980557]],
      [8000, [0.867508, 0.901134, 1.0]],
    ];

    for (const [kelvin, expected] of cases) {
      const actual = temperatureToRgb(kelvin);
      for (let index = 0; index < 3; index += 1) {
        expect(Math.abs(actual[index] - expected[index])).toBeLessThan(0.000001);
      }
    }
  });

  it("keeps the brightest channel at exactly one", () => {
    for (let kelvin = 2000; kelvin <= 8000; kelvin += 100) {
      const rgb = temperatureToRgb(kelvin);
      expect(Math.max(...rgb)).toBeCloseTo(1, 12);
    }
  });
});

describe("formatRgbLabel", () => {
  it("formats percentages like the UI specification", () => {
    expect(formatRgbLabel(temperatureToRgb(6000))).toBe(
      "R 100% G 96.5% B 92.9%",
    );
    expect(formatRgbLabel([1, 1, 1])).toBe("R 100% G 100% B 100%");
  });
});

describe("clampTemperature", () => {
  it("clamps and snaps to the slider domain", () => {
    expect(clampTemperature(100)).toBe(2000);
    expect(clampTemperature(9000)).toBe(8000);
    expect(clampTemperature(6049)).toBe(6000);
    expect(clampTemperature(6050)).toBe(6100);
  });
});
