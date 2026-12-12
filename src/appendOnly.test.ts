import { describe, expect, it } from "vitest";
import { appendedTail, sortedAppend } from "./appendOnly";

type O = { id: string; z: number; layer: number };
const o = (id: string, z: number, layer = 1): O => ({ id, z, layer });
const order = (a: O, b: O) => a.layer - b.layer || a.z - b.z;

describe("appendedTail", () => {
  it("returns only what was added at the end", () => {
    const a = o("a", 1), b = o("b", 2), c = o("c", 3);
    expect(appendedTail([a, b], [a, b, c])).toEqual([c]);
  });

  it("is null when anything before the end changed, or nothing was added", () => {
    const a = o("a", 1), b = o("b", 2), c = o("c", 3);
    expect(appendedTail([a, b], [a, { ...b }, c])).toBeNull();
    expect(appendedTail([a, b], [a, b])).toBeNull();
    expect(appendedTail([a, b], [a])).toBeNull();
  });
});

describe("sortedAppend", () => {
  it("matches a full stable sort when the new items belong at the end", () => {
    const objs = [o("p", 1, 0), o("a", 3), o("b", 2), o("c", 3)];
    const sorted = [...objs].sort(order);
    const tail = [o("d", 3), o("e", 4)];
    expect(sortedAppend(sorted, tail, order)).toEqual([...objs, ...tail].sort(order));
  });

  it("is null when a new item sorts before an old one", () => {
    const sorted = [o("a", 1), o("b", 5)];
    expect(sortedAppend(sorted, [o("c", 2)], order)).toBeNull();
    // A PDF (layer 0) goes under everything.
    expect(sortedAppend(sorted, [o("p", 9, 0)], order)).toBeNull();
    expect(sortedAppend(sorted, [o("c", 6), o("d", 5.5)], order)).toBeNull();
  });
});
