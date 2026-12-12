import { describe, expect, it } from "vitest";
import { liveInkDirty, smoothInk, strokeOutline, strokeOutlineSides, traceOutline, type Pt } from "./ink";
import { smoothPoints } from "./eraser";

/** A wavy stroke, `n` samples long. */
const wave = (n: number): Pt[] => Array.from({ length: n }, (_, i) => [i * 3, Math.sin(i / 3) * 10] as Pt);
const press = (n: number) => Array.from({ length: n }, (_, i) => 0.3 + 0.4 * Math.abs(Math.sin(i / 5)));

describe("strokeOutlineSides", () => {
  it("traces the same ring strokeOutline returns", () => {
    for (const taper of [true, false]) {
      const pts = wave(40);
      const ring = strokeOutline(pts, press(40), 4, taper);
      const traced: Pt[] = [];
      const ctx = {
        moveTo: (x: number, y: number) => traced.push([x, y]),
        lineTo: (x: number, y: number) => traced.push([x, y]),
        closePath: () => traced.push([traced[0][0], traced[0][1]]),
      } as unknown as CanvasPath;
      traceOutline(ctx, strokeOutlineSides(pts, press(40), 4, taper)!);
      expect(traced).toEqual(ring);
    }
  });

  it("is null where strokeOutline is empty", () => {
    expect(strokeOutlineSides([[0, 0]], undefined, 4)).toBeNull();
    expect(strokeOutlineSides([[1, 1], [1, 1]], undefined, 4)).toBeNull();
    expect(strokeOutline([[1, 1], [1, 1]], undefined, 4)).toEqual([]);
  });
});

/** Box holding every point of `pts` from `from` on. */
const covers = (box: { x1: number; y1: number; x2: number; y2: number }, pts: Pt[], from = 0) =>
  pts.slice(from).every(([x, y]) => x >= box.x1 && x <= box.x2 && y >= box.y1 && y <= box.y2);

describe("liveInkDirty", () => {
  it("is null when nothing moved", () => {
    const pts = smoothPoints(wave(30));
    expect(liveInkDirty({ kind: "line", pts, cap: "round" }, { kind: "line", pts: pts.slice(), cap: "round" })).toBeNull();
  });

  it("keeps a growing mouse stroke to its tail", () => {
    const raw = wave(200);
    const a = smoothPoints(raw.slice(0, 199));
    const b = smoothPoints(raw);
    const box = liveInkDirty({ kind: "line", pts: a, cap: "round" }, { kind: "line", pts: b, cap: "round" });
    expect(box).not.toBe("all");
    if (!box || box === "all") throw new Error("expected a box");
    // Only the last few samples are inside; the start of the stroke is not.
    expect(box.x1).toBeGreaterThan(500);
    expect(covers(box, b, 195)).toBe(true);
    expect(covers(box, a, 195)).toBe(true);
  });

  it("covers every outline point that moved, old and new", () => {
    const raw = wave(120);
    const p = press(120);
    const a0 = smoothInk(raw.slice(0, 119), p.slice(0, 119));
    const b0 = smoothInk(raw, p);
    const a = strokeOutlineSides(a0.pts, a0.pressure, 4)!;
    const b = strokeOutlineSides(b0.pts, b0.pressure, 4)!;
    const box = liveInkDirty({ kind: "fill", sides: a }, { kind: "fill", sides: b });
    if (!box || box === "all") throw new Error("expected a box");
    const moved = (x: Pt[], y: Pt[]) => x.filter((q, i) => !y[i] || q[0] !== y[i][0] || q[1] !== y[i][1]);
    for (const pt of [...moved(a.left, b.left), ...moved(b.left, a.left), ...moved(a.right, b.right), ...moved(b.right, a.right)]) {
      expect(covers(box, [pt])).toBe(true);
    }
    expect(covers(box, a.endCap)).toBe(true);
    expect(covers(box, b.endCap)).toBe(true);
    // The end taper is short, so the stroke's start is left alone.
    expect(box.x1).toBeGreaterThan(200);
  });

  it("repaints everything when the kind of ink changes", () => {
    const pts = wave(5);
    const sides = strokeOutlineSides(pts, undefined, 4, false)!;
    expect(liveInkDirty({ kind: "line", pts, cap: "butt" }, { kind: "fill", sides })).toBe("all");
    expect(liveInkDirty({ kind: "line", pts, cap: "butt" }, { kind: "line", pts, cap: "round" })).toBe("all");
  });
});
