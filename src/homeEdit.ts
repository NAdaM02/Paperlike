// Changes to Home's arrangement (specs/ui-flows.md §1.2), on the items of home.json. Pure apart
// from editing the array it is given, so every rule is tested without a DOM or the app.

import { pairPlaces, resolvePairs, type LayoutGroup, type Zone } from "./homeLayout";

export type HomeItemJson =
  | { kind: "notebook"; path: string }
  | { kind: "note"; path: string }
  | {
      kind: "group";
      name: string;
      items: HomeItemJson[];
      id?: string;
      zone?: string;
      collapsed?: boolean;
      pair?: string;
      gaps?: number[];
    };
export type GroupJson = Extract<HomeItemJson, { kind: "group" }>;

/** Where a dragged tile lands. In a group, "into" a tile means at that tile's place. */
export type DropTarget =
  | { kind: "tile"; path: string; side: "before" | "after" | "into" }
  | { kind: "place"; group: string; index: number }
  | { kind: "group"; id: string }
  | { kind: "loose" };

/** A path's display name (the folder or file name). */
export type NameOf = (path: string) => string;

export const gid = (g: GroupJson) => g.id ?? `group:${g.name}`;
export const groupsOf = (items: HomeItemJson[]) => items.filter((i): i is GroupJson => i.kind === "group");
export const newGroupId = () => `g${Date.now().toString(16)}${Math.random().toString(16).slice(2, 6)}`;

/** Short group title from the two tiles that formed it. */
export function makeGroupName(a: string, b: string): string {
  const left = (a || "Note").trim() || "Note";
  const right = (b || "Note").trim() || "Note";
  const joined = `${left} · ${right}`;
  return joined.length > 36 ? `${joined.slice(0, 33)}…` : joined;
}

/** Groups that lost their last item go; their partner is no longer paired. */
export function dropEmptyGroups(items: HomeItemJson[]) {
  const gone = new Set(groupsOf(items).filter((g) => !g.items.length).map(gid));
  for (let i = items.length - 1; i >= 0; i--) {
    const it = items[i];
    if (it.kind === "group" && gone.has(gid(it))) items.splice(i, 1);
  }
  for (const g of groupsOf(items)) if (g.pair && gone.has(g.pair)) delete g.pair;
}

function layoutGroups(items: HomeItemJson[], nameOf: NameOf): LayoutGroup[] {
  return groupsOf(items).map((g) => ({
    id: gid(g),
    zone: g.zone,
    pair: g.pair,
    collapsed: g.collapsed,
    gaps: g.gaps,
    items: g.items.flatMap((i) => (i.kind === "group" ? [] : [{ path: i.path, name: nameOf(i.path) }])),
  }));
}

/** The partner of a group in a valid pair, and whether `id` is the left one. */
export function partnerOf(items: HomeItemJson[], id: string, nameOf: NameOf) {
  const pairs = resolvePairs(layoutGroups(items, nameOf));
  const leftId = pairs.has(id) ? id : [...pairs].find(([, r]) => r === id)?.[0];
  if (!leftId) return null;
  const other = leftId === id ? pairs.get(id)! : leftId;
  const g = groupsOf(items).find((x) => gid(x) === other);
  return g ? { group: g, isLeft: leftId === id, pairs } : null;
}

/** A group's places: members in order, with its empty places (paired groups only) kept. */
export type Place = HomeItemJson | null;
export function placesOf(g: GroupJson): Place[] {
  const empty = new Set(g.gaps ?? []);
  const out: Place[] = [];
  for (let k = 0, i = 0; i < g.items.length; k++) out.push(empty.has(k) ? null : g.items[i++]);
  return out;
}
export function setPlaces(g: GroupJson, places: Place[], paired: boolean) {
  let end = places.length;
  while (end > 0 && !places[end - 1]) end--;
  const kept = places.slice(0, end);
  g.items = kept.filter((x): x is HomeItemJson => !!x);
  if (paired) g.gaps = kept.flatMap((x, k) => (x ? [] : [k]));
  else delete g.gaps;
}
const pad = (a: Place[], n: number) => {
  while (a.length < n) a.push(null);
};

/** Pairs stored exactly as Home shows them (a new pair lined up by name, places empty on both
 * sides gone); groups without a pair keep no empty places. */
export function normalizePlaces(items: HomeItemJson[], nameOf: NameOf) {
  const byId = new Map(groupsOf(items).map((g) => [gid(g), g]));
  const lay = new Map(layoutGroups(items, nameOf).map((g) => [g.id, g]));
  const paired = new Set<string>();
  for (const [l, r] of resolvePairs([...lay.values()])) {
    const [left, right] = [byId.get(l)!, byId.get(r)!];
    const objs = new Map([...left.items, ...right.items].flatMap((i) => (i.kind === "group" ? [] : [[i.path, i] as const])));
    const p = pairPlaces(lay.get(l)!, lay.get(r)!);
    setPlaces(left, p.l.map((x) => (x ? objs.get(x) ?? null : null)), true);
    setPlaces(right, p.r.map((x) => (x ? objs.get(x) ?? null : null)), true);
    paired.add(l).add(r);
  }
  for (const g of groupsOf(items)) if (!paired.has(gid(g))) delete g.gaps;
}

/**
 * Moves the tile at `path` to `target`. Returns false when nothing changes (the array may then
 * have been tidied, but holds the same arrangement).
 */
export function moveItem(items: HomeItemJson[], path: string, target: DropTarget, nameOf: NameOf, newId = newGroupId): boolean {
  normalizePlaces(items, nameOf);
  const all = groupsOf(items);
  const holds = (g: GroupJson, p: string) => g.items.some((i) => i.kind !== "group" && i.path === p);
  const isAt = (x: Place, p: string) => !!x && x.kind !== "group" && x.path === p;
  if (target.kind === "tile" && target.path === path) return false;
  const from = all.find((g) => holds(g, path)) ?? null;
  const into =
    target.kind === "group"
      ? all.find((g) => gid(g) === target.id)
      : target.kind === "place"
        ? all.find((g) => gid(g) === target.group)
        : target.kind === "tile"
          ? all.find((g) => holds(g, target.path))
          : undefined;
  if (target.kind === "loose" && !from) return false; // already loose
  // Dropped on its own group's free space: it stays where it is.
  if (target.kind === "group" && into && into === from) return false;
  const pair = into ? partnerOf(items, gid(into), nameOf) : null;
  // A group's free space or a place, in a half of the pair it is already in, changes nothing.
  if (target.kind === "group" && pair && pair.group === from) return false;

  // Take it out. In a paired group its place stays, empty.
  let moved: HomeItemJson;
  let fromPlaces: Place[] = [];
  let src = -1;
  if (from) {
    const fromPair = partnerOf(items, gid(from), nameOf);
    fromPlaces = placesOf(from);
    src = fromPlaces.findIndex((x) => isAt(x, path));
    moved = fromPlaces[src]!;
    if (fromPair) fromPlaces[src] = null;
    else fromPlaces.splice(src, 1);
    if (from !== into) setPlaces(from, fromPlaces, !!fromPair);
  } else {
    const at = items.findIndex((i) => i.kind !== "group" && i.path === path);
    if (at < 0) return false;
    [moved] = items.splice(at, 1);
  }

  if (into) {
    const P = into === from ? fromPlaces : placesOf(into);
    const k = target.kind === "place" ? target.index : target.kind === "tile" ? P.findIndex((x) => isAt(x, target.path)) : -1;
    if (pair) {
      // One rule for a pair: a place is a course and the one opposite it.
      const O = placesOf(pair.group);
      if (into === from) {
        // Within one half: the two places trade, each with what is opposite it. Nothing else moves.
        if (k < 0) return false;
        P[src] = moved;
        const n = Math.max(P.length, O.length, k + 1);
        pad(P, n);
        pad(O, n);
        [P[src], P[k]] = [P[k], P[src]];
        [O[src], O[k]] = [O[k], O[src]];
        setPlaces(pair.group, O, true);
        setPlaces(into, P, true);
      } else if (pair.group === from) {
        // Onto the other half: it moves opposite the place it was dropped on, trading with
        // whatever was there. This is how two courses with different names become partners.
        if (k < 0) return false;
        pad(fromPlaces, k + 1);
        fromPlaces[src] = fromPlaces[k];
        fromPlaces[k] = moved;
        setPlaces(from, fromPlaces, true);
      } else {
        // From outside the pair: into an empty place, or a new place (empty opposite).
        if (k >= 0 && !P[k]) {
          pad(P, k);
          P[k] = moved;
        } else if (k >= 0) {
          P.splice(k, 0, moved);
          pad(O, k);
          O.splice(k, 0, null);
          setPlaces(pair.group, O, true);
        } else {
          pad(P, Math.max(P.length, O.length));
          P.push(moved);
        }
        setPlaces(into, P, true);
      }
    } else {
      // It takes that tile's place; moving forwards, it lands after it.
      if (k >= 0) P.splice(into === from && src <= k ? k + 1 : k, 0, moved);
      else P.push(moved);
      setPlaces(into, P, false);
    }
  } else if (target.kind === "loose") {
    items.splice(items.indexOf(from!) + 1, 0, moved);
  } else if (target.kind === "tile") {
    const ti = items.findIndex((i) => i.kind !== "group" && i.path === target.path);
    if (ti < 0) return false;
    const t = items[ti];
    if (target.side === "into" && t.kind !== "group") {
      items[ti] = { kind: "group", id: newId(), name: makeGroupName(nameOf(t.path), nameOf(path)), items: [t, moved], zone: "center" };
    } else items.splice(target.side === "before" ? ti : ti + 1, 0, moved);
  } else return false;
  dropEmptyGroups(items);
  normalizePlaces(items, nameOf);
  return true;
}

/** Moves a group to a zone, before another group (or to the end). A pair stays left and right:
 * dropping one half on the other side swaps the two. */
export function moveCluster(items: HomeItemJson[], id: string, zone: Zone, before: string | null, nameOf: NameOf): boolean {
  const g = groupsOf(items).find((x) => gid(x) === id);
  if (!g) return false;
  const p = partnerOf(items, id, nameOf);
  let mover = g;
  if (p) {
    const now = p.isLeft ? "left" : "right";
    const side = zone === "center" ? now : zone;
    g.zone = side;
    p.group.zone = side === "left" ? "right" : "left";
    mover = side === "left" ? g : p.group;
    const hit = before ? [...p.pairs].find(([l, r]) => l === before || r === before) : undefined;
    if (hit) before = hit[0];
  } else g.zone = zone;
  if (before !== gid(mover)) {
    items.splice(items.indexOf(mover), 1);
    const bi = before ? items.findIndex((x) => x.kind === "group" && gid(x) === before) : -1;
    if (bi >= 0) items.splice(bi, 0, mover);
    else items.push(mover);
  }
  return true;
}

/** Runs `edit` on one group (its partner passed along), then tidies. False when there is no such group. */
export function editGroup(
  items: HomeItemJson[],
  id: string,
  nameOf: NameOf,
  edit: (g: GroupJson, partner: GroupJson | null) => void,
): boolean {
  const g = groupsOf(items).find((x) => gid(x) === id);
  if (!g) return false;
  edit(g, partnerOf(items, id, nameOf)?.group ?? null);
  dropEmptyGroups(items);
  normalizePlaces(items, nameOf);
  return true;
}

export const toggleCollapse = (items: HomeItemJson[], id: string, nameOf: NameOf) =>
  editGroup(items, id, nameOf, (g, partner) => {
    const next = !g.collapsed;
    g.collapsed = next;
    if (partner) partner.collapsed = next;
  });

/** Pairs two groups: the first goes left (unless it sits right), lined up by name once. */
export function pairWith(items: HomeItemJson[], id: string, otherId: string, nameOf: NameOf): boolean {
  const o = groupsOf(items).find((x) => gid(x) === otherId);
  if (!o || otherId === id) return false;
  return editGroup(items, id, nameOf, (g) => {
    for (const x of groupsOf(items)) {
      if (x === g || x === o || x.pair === gid(g) || x.pair === gid(o)) delete x.pair;
    }
    g.pair = gid(o);
    o.pair = gid(g);
    delete g.gaps;
    delete o.gaps;
    if (g.zone === "right") o.zone = "left";
    else {
      g.zone = "left";
      o.zone = "right";
    }
    g.collapsed = false;
    o.collapsed = false;
  });
}

/** Turns a group one place clockwise (1) or anticlockwise (-1); a pair turns together. */
export const rotateGroup = (items: HomeItemJson[], id: string, dir: 1 | -1, nameOf: NameOf) =>
  editGroup(items, id, nameOf, (g, partner) => {
    const turn = <T,>(a: T[]) => (a.length < 2 ? a : dir === 1 ? [a[a.length - 1], ...a.slice(0, -1)] : [...a.slice(1), a[0]]);
    if (!partner) {
      g.items = turn(g.items);
      return;
    }
    const [P, O] = [placesOf(g), placesOf(partner)];
    const n = Math.max(P.length, O.length);
    pad(P, n);
    pad(O, n);
    setPlaces(g, turn(P), true);
    setPlaces(partner, turn(O), true);
  });

export const unpair = (items: HomeItemJson[], id: string, nameOf: NameOf) =>
  editGroup(items, id, nameOf, (g, partner) => {
    delete g.pair;
    if (partner) delete partner.pair;
  });

/** The group goes; its members become loose where it was. */
export const ungroup = (items: HomeItemJson[], id: string, nameOf: NameOf) =>
  editGroup(items, id, nameOf, (g, partner) => {
    if (partner) delete partner.pair;
    items.splice(items.indexOf(g), 1, ...g.items);
  });

export const renameGroup = (items: HomeItemJson[], id: string, name: string, nameOf: NameOf) =>
  !!name.trim() &&
  editGroup(items, id, nameOf, (g) => {
    g.name = name.trim();
  });

