import { describe, expect, it } from "vitest";
import {
  buildHome,
  courseKey,
  expandPlaces,
  layoutMode,
  mergePair,
  pairPlaces,
  resolvePairs,
  ringBox,
  tileHeight,
  type LayoutGroup,
} from "./homeLayout";

const nb = (dir: string, name: string) => ({ path: `C:\\TUM\\${dir}\\${name}`, name });

describe("rings", () => {
  it("never lets two tiles of a group overlap, and keeps the middle free", () => {
    for (const tile of [112, 168, 240]) {
      const th = tileHeight(tile);
      for (let n = 1; n <= 24; n++) {
        const { w, h, pos } = ringBox(n, tile);
        expect(pos.length).toBe(n);
        for (let i = 0; i < n; i++) {
          // Inside the box.
          expect(pos[i].x).toBeGreaterThanOrEqual(0);
          expect(pos[i].y).toBeGreaterThanOrEqual(0);
          expect(pos[i].x + tile).toBeLessThanOrEqual(w);
          expect(pos[i].y + th).toBeLessThanOrEqual(h);
          for (let j = i + 1; j < n; j++) {
            const apart = Math.abs(pos[i].x - pos[j].x) >= tile || Math.abs(pos[i].y - pos[j].y) >= th;
            expect(apart).toBe(true);
          }
        }
      }
    }
  });

  it("is a circle, not an oval, whatever the tile size", () => {
    for (const tile of [72, 112, 168, 240]) {
      const { w, h, pos } = ringBox(8, tile);
      const th = tileHeight(tile);
      const r = pos.map((p) => Math.hypot(p.x + tile / 2 - w / 2, p.y + th / 2 - h / 2));
      expect(Math.max(...r) - Math.min(...r)).toBeLessThanOrEqual(2);
    }
  });

  it("puts the first place at the top", () => {
    const { w, pos } = ringBox(6, 168);
    expect(Math.abs(pos[0].x + 84 - w / 2)).toBeLessThanOrEqual(1);
    expect(Math.min(...pos.map((p) => p.y))).toBe(pos[0].y);
  });
});

describe("pairs", () => {
  it("reads course names like the Study pane", () => {
    expect(courseKey("EM 1 – Exercise")).toBe("em 1");
    expect(courseKey("Mechanics - Tutorials")).toBe("mechanics");
    expect(courseKey("Statics")).toBe("statics");
  });

  it("lines a new pair up by name, with empty places opposite the others", () => {
    const left = [nb("L", "Statics"), nb("L", "Lab"), nb("L", "EM 1")];
    const right = [nb("E", "Extra"), nb("E", "EM 1 – Exercise"), nb("E", "Statics – Tutorial")];
    const show = (p: string | null) => p?.split("\\").pop() ?? "-";
    expect(mergePair(left, right).map((x) => `${show(x.l)}|${show(x.r)}`)).toEqual([
      "-|Extra",
      "Statics|Statics – Tutorial",
      "Lab|-",
      "EM 1|EM 1 – Exercise",
    ]);
  });

  it("keeps stored places, drops places empty on both sides", () => {
    expect(expandPlaces(["a", "b"], [0, 2])).toEqual([null, "a", null, "b"]);
    const L: LayoutGroup = { id: "L", items: [nb("L", "A"), nb("L", "B")], gaps: [1] };
    const R: LayoutGroup = { id: "R", items: [nb("E", "X")], gaps: [0, 1, 3] };
    // Left: A, -, B   Right: -, -, X  → the middle place is empty on both and goes.
    const p = pairPlaces(L, R);
    expect(p.l.map((x) => x?.split("\\").pop() ?? null)).toEqual(["A", "B"]);
    expect(p.r.map((x) => x?.split("\\").pop() ?? null)).toEqual([null, "X"]);
  });

  it("only counts groups that name each other", () => {
    const g = (id: string, pair?: string, zone?: string): LayoutGroup => ({ id, pair, zone, items: [] });
    expect([...resolvePairs([g("a", "b"), g("b", "a"), g("c", "a")])]).toEqual([["a", "b"]]);
    expect([...resolvePairs([g("a", "b", "right"), g("b", "a", "left")])]).toEqual([["b", "a"]]);
  });
});

describe("layout", () => {
  it("chooses wide, medium and narrow from the room there is", () => {
    expect(layoutMode(2000, 600, 600)).toBe("wide");
    expect(layoutMode(1500, 600, 600)).toBe("medium");
    expect(layoutMode(900, 600, 600)).toBe("narrow");
    expect(layoutMode(900, 0, 0)).toBe("plain");
  });

  it("gives both halves of a pair the same ring and shortens the Exercises names", () => {
    const groups: LayoutGroup[] = [
      { id: "L", pair: "E", zone: "left", items: [nb("L", "Statics"), nb("L", "EM 1"), nb("L", "Lab")] },
      { id: "E", pair: "L", zone: "right", items: [nb("E", "EM 1 – Exercise"), nb("E", "Statics – Exercise")] },
      { id: "Old", zone: "center", collapsed: true, items: [nb("O", "Old")] },
    ];
    const h = buildHome(groups, 2400, 168);
    const [l, r] = [h.left[0], h.right[0]];
    expect(l.places.length).toBe(r.places.length);
    expect([l.w, l.h]).toEqual([r.w, r.h]);
    const at = (places: (string | null)[], end: string) => places.findIndex((p) => p?.endsWith(end));
    expect(at(l.places, "\\EM 1")).toBe(at(r.places, "EM 1 – Exercise"));
    expect(h.partners.get(nb("L", "EM 1").path)).toBe(nb("E", "EM 1 – Exercise").path);
    expect(h.names.get(nb("E", "EM 1 – Exercise").path)).toBe("EM 1");
    expect(h.center[0].collapsed).toBe(true);
  });
});
