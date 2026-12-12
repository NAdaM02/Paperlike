import { describe, expect, it } from "vitest";
import { CanvasObject } from "./api";
import { autoLandscape } from "./pageSheet";

const pdf = (id: string, pageWidth: number, aspects: number[]): CanvasObject => ({
  type: "pdf",
  id,
  x: 0,
  y: 0,
  z: 1,
  media: `${id}.pdf`,
  pages: aspects.map((_, i) => i + 1),
  aspects,
  layout: "stack",
  pageWidth,
  gap: 14,
});

describe("autoLandscape", () => {
  it("picks landscape for slides and portrait for A4", () => {
    expect(autoLandscape([])).toBe(false);
    expect(autoLandscape([pdf("s", 900, [0.5625, 0.5625])])).toBe(true);
    expect(autoLandscape([pdf("a4", 794, [1.414, 1.414])])).toBe(false);
  });

  it("uses the 60% wide-area threshold", () => {
    expect(autoLandscape([pdf("w", 100, [0.5, 0.5, 0.5]), pdf("t", 100, [1.0])])).toBe(true);
    expect(autoLandscape([pdf("w", 100, [0.5, 0.5]), pdf("t", 100, [1.0])])).toBe(false);
  });
});
