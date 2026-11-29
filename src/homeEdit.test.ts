import { describe, expect, it } from "vitest";
import {
  gid,
  groupsOf,
  moveCluster,
  moveItem,
  pairWith,
  placesOf,
  renameGroup,
  rotateGroup,
  toggleCollapse,
  ungroup,
  unpair,
  type GroupJson,
  type HomeItemJson,
} from "./homeEdit";

// Paths carry their names: "L/EM 1" is a notebook called "EM 1".
const nameOf = (p: string) => p.split("/").pop() ?? p;
const nb = (path: string): HomeItemJson => ({ kind: "notebook", path });
const group = (id: string, paths: string[], extra: Partial<GroupJson> = {}): GroupJson => ({
  kind: "group",
  id,
  name: id,
  items: paths.map(nb),
  ...extra,
});
const g = (items: HomeItemJson[], id: string) => groupsOf(items).find((x) => gid(x) === id)!;
/** A group's places as names, "-" for an empty place. */
const show = (items: HomeItemJson[], id: string) =>
  placesOf(g(items, id)).map((x) => (x && x.kind !== "group" ? nameOf(x.path) : "-"));
const paired = (left: string[], right: string[]) => {
  const items: HomeItemJson[] = [group("L", left), group("E", right)];
  pairWith(items, "L", "E", nameOf);
  return items;
};

describe("moving inside a group without a pair", () => {
  it("takes the place of the tile it lands on, in either direction", () => {
    const items: HomeItemJson[] = [group("G", ["G/a", "G/b", "G/c", "G/d"])];
    expect(moveItem(items, "G/a", { kind: "tile", path: "G/c", side: "into" }, nameOf)).toBe(true);
    expect(show(items, "G")).toEqual(["b", "c", "a", "d"]);
    moveItem(items, "G/d", { kind: "tile", path: "G/b", side: "into" }, nameOf);
    expect(show(items, "G")).toEqual(["d", "b", "c", "a"]);
  });

  it("stays put when dropped on its own group's free space", () => {
    const items: HomeItemJson[] = [group("G", ["G/a", "G/b", "G/c"])];
    expect(moveItem(items, "G/a", { kind: "group", id: "G" }, nameOf)).toBe(false);
    expect(show(items, "G")).toEqual(["a", "b", "c"]);
  });

  it("comes out of its group anywhere else, and an emptied group goes", () => {
    const items: HomeItemJson[] = [group("G", ["G/a"]), nb("x")];
    expect(moveItem(items, "G/a", { kind: "loose" }, nameOf)).toBe(true);
    expect(items).toEqual([nb("G/a"), nb("x")]);
  });

  it("keeps a group with one member", () => {
    const items: HomeItemJson[] = [group("G", ["G/a", "G/b"])];
    moveItem(items, "G/a", { kind: "loose" }, nameOf);
    expect(show(items, "G")).toEqual(["b"]);
  });

  it("makes a new group from two loose tiles", () => {
    const items: HomeItemJson[] = [nb("x/One"), nb("y/Two")];
    moveItem(items, "y/Two", { kind: "tile", path: "x/One", side: "into" }, nameOf, () => "new");
    expect(items).toEqual([{ kind: "group", id: "new", name: "One · Two", items: [nb("x/One"), nb("y/Two")], zone: "center" }]);
  });

  it("reorders loose tiles and does nothing for a loose tile dropped loose", () => {
    const items: HomeItemJson[] = [nb("a"), nb("b"), nb("c")];
    moveItem(items, "c", { kind: "tile", path: "a", side: "before" }, nameOf);
    expect(items).toEqual([nb("c"), nb("a"), nb("b")]);
    expect(moveItem(items, "a", { kind: "loose" }, nameOf)).toBe(false);
  });
});

describe("pairs", () => {
  it("line up by name when paired, with empty places opposite the others", () => {
    const items = paired(["L/Statics", "L/Lab", "L/EM 1"], ["E/EM 1 – Exercise", "E/Statics – Exercise"]);
    expect(show(items, "L")).toEqual(["Statics", "Lab", "EM 1"]);
    expect(show(items, "E")).toEqual(["Statics – Exercise", "-", "EM 1 – Exercise"]);
    expect(g(items, "L").zone).toBe("left");
    expect(g(items, "E").zone).toBe("right");
  });

  it("trade places within a half, partners included, nothing else moving", () => {
    const items = paired(["L/A", "L/B", "L/C"], ["E/A – Exercise", "E/B – Exercise", "E/C – Exercise"]);
    moveItem(items, "L/A", { kind: "tile", path: "L/C", side: "into" }, nameOf);
    expect(show(items, "L")).toEqual(["C", "B", "A"]);
    expect(show(items, "E")).toEqual(["C – Exercise", "B – Exercise", "A – Exercise"]);
    // The same from the right half.
    moveItem(items, "E/B – Exercise", { kind: "tile", path: "E/C – Exercise", side: "into" }, nameOf);
    expect(show(items, "L")).toEqual(["B", "C", "A"]);
    expect(show(items, "E")).toEqual(["B – Exercise", "C – Exercise", "A – Exercise"]);
  });

  it("put a tile opposite a course when dropped on the other half", () => {
    // Names that do not match: they start on places of their own.
    const items = paired(["L/Advanced Mathematics 1", "L/CAD"], ["E/Advanced Math 1 - Exercise", "E/CAD – Exercise"]);
    expect(show(items, "L")).toEqual(["Advanced Mathematics 1", "-", "CAD"]);
    expect(show(items, "E")).toEqual(["-", "Advanced Math 1 - Exercise", "CAD – Exercise"]);
    moveItem(items, "E/Advanced Math 1 - Exercise", { kind: "tile", path: "L/Advanced Mathematics 1", side: "into" }, nameOf);
    // Now partners; the place left empty on both sides closed up.
    expect(show(items, "L")).toEqual(["Advanced Mathematics 1", "CAD"]);
    expect(show(items, "E")).toEqual(["Advanced Math 1 - Exercise", "CAD – Exercise"]);
  });

  it("fill an empty place with a tile from outside, or open a new place for it", () => {
    const items = paired(["L/A", "L/Lab"], ["E/A – Exercise"]);
    items.push(nb("x/B – Exercise"), nb("y/New"));
    moveItem(items, "x/B – Exercise", { kind: "place", group: "E", index: 1 }, nameOf);
    expect(show(items, "E")).toEqual(["A – Exercise", "B – Exercise"]);
    moveItem(items, "y/New", { kind: "tile", path: "L/A", side: "into" }, nameOf);
    expect(show(items, "L")).toEqual(["New", "A", "Lab"]);
    expect(show(items, "E")).toEqual(["-", "A – Exercise", "B – Exercise"]);
  });

  it("leave an empty place when a course leaves a half", () => {
    const items = paired(["L/A", "L/B"], ["E/A – Exercise", "E/B – Exercise"]);
    moveItem(items, "L/A", { kind: "loose" }, nameOf);
    expect(show(items, "L")).toEqual(["-", "B"]);
    expect(show(items, "E")).toEqual(["A – Exercise", "B – Exercise"]);
  });

  it("ignore a drop on a half's own free space", () => {
    const items = paired(["L/A", "L/B"], ["E/A – Exercise"]);
    expect(moveItem(items, "L/B", { kind: "group", id: "L" }, nameOf)).toBe(false);
    expect(moveItem(items, "L/B", { kind: "group", id: "E" }, nameOf)).toBe(false);
    expect(show(items, "L")).toEqual(["A", "B"]);
  });

  it("turn together, empty places too", () => {
    const items = paired(["L/A", "L/B", "L/C"], ["E/A – Exercise", "E/C – Exercise"]);
    rotateGroup(items, "L", 1, nameOf);
    expect(show(items, "L")).toEqual(["C", "A", "B"]);
    // An empty place at the end is not stored.
    expect(show(items, "E")).toEqual(["C – Exercise", "A – Exercise"]);
    rotateGroup(items, "E", -1, nameOf);
    expect(show(items, "L")).toEqual(["A", "B", "C"]);
    expect(show(items, "E")).toEqual(["A – Exercise", "-", "C – Exercise"]);
  });

  it("fold together", () => {
    const items = paired(["L/A"], ["E/A – Exercise"]);
    toggleCollapse(items, "E", nameOf);
    expect([g(items, "L").collapsed, g(items, "E").collapsed]).toEqual([true, true]);
  });

  it("stay left and right; moving one half across swaps them", () => {
    const items = paired(["L/A"], ["E/A – Exercise"]);
    items.push(group("Old", ["O/x"], { zone: "center" }));
    moveCluster(items, "E", "center", null, nameOf);
    expect([g(items, "L").zone, g(items, "E").zone]).toEqual(["left", "right"]);
    moveCluster(items, "L", "right", null, nameOf);
    expect([g(items, "L").zone, g(items, "E").zone]).toEqual(["right", "left"]);
    moveCluster(items, "Old", "left", null, nameOf);
    expect(g(items, "Old").zone).toBe("left");
  });

  it("forget their places when unpaired, and a pair ends when a half is ungrouped", () => {
    const items = paired(["L/A", "L/Lab"], ["E/A – Exercise"]);
    unpair(items, "L", nameOf);
    expect(g(items, "L").gaps).toBeUndefined();
    expect(g(items, "E").gaps).toBeUndefined();
    pairWith(items, "L", "E", nameOf);
    ungroup(items, "E", nameOf);
    expect(g(items, "L").pair).toBeUndefined();
    expect(items.some((i) => i.kind !== "group" && i.path === "E/A – Exercise")).toBe(true);
  });

  it("pairing a third group ends the old pair", () => {
    const items = paired(["L/A"], ["E/A – Exercise"]);
    items.push(group("T", ["T/A – Tutorial"]));
    pairWith(items, "T", "L", nameOf);
    expect(g(items, "E").pair).toBeUndefined();
    expect([g(items, "T").pair, g(items, "L").pair]).toEqual(["L", "T"]);
  });
});

describe("renaming", () => {
  it("ignores an empty name", () => {
    const items: HomeItemJson[] = [group("G", ["G/a"])];
    expect(renameGroup(items, "G", "  ", nameOf)).toBe(false);
    expect(renameGroup(items, "G", " Lectures ", nameOf)).toBe(true);
    expect(g(items, "G").name).toBe("Lectures");
  });
});
