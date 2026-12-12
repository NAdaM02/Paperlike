import { describe, expect, it } from "vitest";
import type { CanvasObject, DrawingObject, NoteDocument } from "./api";
import { addStrokes, undoBases, type PendingStroke } from "./inkQueue";

const stroke = (id: string, groupId: string | null = null, yBot = 0): PendingStroke => ({
  obj: {
    type: "drawing",
    id,
    x: 0,
    y: 0,
    z: 1,
    item: { kind: "stroke", points: [[0, 0], [5, 5]], width: 2, color: "#000" },
  } as DrawingObject,
  groupId,
  yBot,
});
const docWith = (objects: CanvasObject[]) => ({ canvas: { objects } }) as unknown as NoteDocument;
const ids = (d: NoteDocument) => d.canvas.objects.map((o) => o.id);

describe("addStrokes", () => {
  it("adds in order, once, and leaves the other objects as they were", () => {
    const keep = stroke("k").obj;
    const d = docWith([keep]);
    const next = addStrokes(d, [stroke("a"), stroke("b")]);
    expect(ids(next)).toEqual(["k", "a", "b"]);
    expect(next.canvas.objects[0]).toBe(keep);
    // Applying the same strokes again changes nothing.
    expect(addStrokes(next, [stroke("a"), stroke("b")])).toBe(next);
    expect(ids(addStrokes(next, [stroke("b"), stroke("c")]))).toEqual(["k", "a", "b", "c"]);
  });

  it("puts a stroke drawn in a fold into that fold", () => {
    const fold = { type: "group", id: "g", x: 0, y: 0, z: 0, width: 100, children: [] } as unknown as CanvasObject;
    const next = addStrokes(docWith([fold]), [stroke("a", "g")]);
    const g = next.canvas.objects.find((o) => o.id === "g") as { children: string[] };
    expect(g.children).toEqual(["a"]);
  });

  it("adds a page for a stroke near the bottom, once", () => {
    let grown = 0;
    const grow = (d: NoteDocument, y: number) => (y > 100 && grown++ === 0 ? { ...d } : d);
    addStrokes(docWith([]), [stroke("a", null, 150), stroke("b", null, 0)], grow);
    expect(grown).toBe(1);
  });
});

describe("one undo step per stroke of a batch", () => {
  /** The editor's history, as NotebookView keeps it. */
  const history = (start: NoteDocument) => {
    let current = start;
    const past: NoteDocument[] = [];
    return {
      snapshot: (base?: (d: NoteDocument) => NoteDocument) => past.push(base ? base(current) : current),
      update: (fn: (d: NoteDocument) => NoteDocument) => (current = fn(current)),
      undo: () => (current = past.pop() ?? current),
      get current() {
        return current;
      },
    };
  };

  it("takes back the strokes one at a time", () => {
    const h = history(docWith([]));
    const batch = [stroke("a"), stroke("b"), stroke("c")];
    for (const base of undoBases([], batch)) h.snapshot(base);
    h.update((d) => addStrokes(d, batch));
    expect(ids(h.current)).toEqual(["a", "b", "c"]);
    h.undo();
    expect(ids(h.current)).toEqual(["a", "b"]);
    h.undo();
    expect(ids(h.current)).toEqual(["a"]);
    h.undo();
    expect(ids(h.current)).toEqual([]);
  });

  it("counts strokes sent earlier that the note has not shown yet", () => {
    // "a" was sent to the note, but the note still reads as before it.
    const h = history(docWith([]));
    const batch = [stroke("b")];
    for (const base of undoBases([stroke("a")], batch)) h.snapshot(base);
    h.update((d) => addStrokes(d, [stroke("a"), ...batch]));
    h.undo();
    expect(ids(h.current)).toEqual(["a"]);
  });
});
