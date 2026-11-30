// Orbit Home layout (specs/ui-flows.md §1.2): which zone each group sits in, how wide the zones
// are, and where each tile of a group sits on its ring. Pure, so it is tested without a DOM.

export type Zone = "left" | "center" | "right";
export type Mode = "wide" | "medium" | "narrow" | "plain";

export type Item = { path: string; name: string };

export type LayoutGroup = {
  id: string;
  zone?: string | null;
  pair?: string | null;
  collapsed?: boolean;
  /** Paired groups: indices of empty places. None/undefined until the pair is laid out once. */
  gaps?: number[] | null;
  /** Member paths and names, in stored order. */
  items: Item[];
};

export type ClusterView = {
  id: string;
  zone: Zone;
  collapsed: boolean;
  /** The partner group, when this one is half of a valid pair. */
  partner: string | null;
  /** Each place's member path; null is an empty place (a pair keeps both halves lined up). */
  places: (string | null)[];
  /** Top-left of each place's tile inside the group's box. */
  pos: { x: number; y: number }[];
  w: number;
  h: number;
  /** Widest the name pill in the middle can be without reaching the tiles. */
  hub: number;
  count: number;
};

export type HomeLayout = {
  mode: Mode;
  gap: number;
  tileH: number;
  left: ClusterView[];
  right: ClusterView[];
  center: ClusterView[];
  /** path → the course at the same place in the paired group. */
  partners: Map<string, string>;
  /** path → the name to show (the paired Exercises side drops " – Exercise"). */
  names: Map<string, string>;
};

const SUFFIX = /\s+[-–]\s+(exercises?|tutorials?)\s*$/i;

/** The course a notebook is about, as `gnotebook::course_key` reads it. */
export function courseKey(name: string): string {
  return name.trim().replace(SUFFIX, "").trim().toLowerCase();
}

/** Same gap the tile grid uses for this tile size. */
export function tileGap(tile: number): number {
  return Math.round(Math.min(22, Math.max(12, tile * 0.11)));
}

/** A tile's height for its width: padding, a 4:3 cover, the name. */
export function tileHeight(tile: number): number {
  return Math.round((tile - 20) * 0.75) + 52;
}

export const CLUSTER_PAD = 16;
export const COL_GAP = 28;
export const OUTER_PAD = 30;
const SUN_MIN = 260;

/**
 * Tile centres around the middle of a group, in units of one tile (its larger side) plus gap,
 * clockwise from the top. Up to 10 sit on one ring, wide enough that neighbours never
 * overlap; more fill rings outwards.
 */
export function ringPlaces(n: number): { x: number; y: number }[] {
  if (n <= 0) return [];
  const known = RINGS.get(n);
  if (known) return known;
  const ring = (m: number, r: number, turn: number) =>
    Array.from({ length: m }, (_, i) => {
      const a = -Math.PI / 2 + ((i + turn) * 2 * Math.PI) / m;
      return { x: r * Math.cos(a), y: r * Math.sin(a) };
    });
  const layout = (s: number) => {
    if (n <= 10) return ring(n, s * (n <= 1 ? 1.1 : Math.max(1.1, 1.25 / (2 * Math.sin(Math.PI / n)))), 0);
    const out: { x: number; y: number }[] = [];
    for (let r = 1.3, no = 0; out.length < n; r += 1.2, no++) {
      const cap = Math.max(1, Math.floor(Math.PI / Math.asin(Math.min(1, 0.625 / r))));
      out.push(...ring(Math.min(cap, n - out.length), r * s, no % 2 ? 0.5 : 0));
    }
    return out;
  };
  // Two tiles are apart when one axis is at least a whole unit apart; grow the rings until all are.
  const apart = (p: { x: number; y: number }[]) =>
    p.every((a, i) => p.slice(i + 1).every((b) => Math.max(Math.abs(a.x - b.x), Math.abs(a.y - b.y)) >= 1));
  let s = 1;
  let p = layout(s);
  while (!apart(p) && s < 3) p = layout((s += 0.02));
  RINGS.set(n, p);
  return p;
}
const RINGS = new Map<number, { x: number; y: number }[]>();

/** A group's box and the top-left of each place's tile; the name sits in the middle. */
export function ringBox(n: number, tile: number) {
  const gap = tileGap(tile);
  const th = tileHeight(tile);
  // One unit for both directions, so the ring is a circle whatever the tile's proportions.
  const unit = Math.max(tile, th) + gap;
  const centres = ringPlaces(n).map((p) => ({ x: p.x * unit, y: p.y * unit }));
  const halfW = Math.max(tile * 0.75, ...centres.map((c) => Math.abs(c.x))) + tile / 2;
  const halfH = Math.max(th * 0.5, ...centres.map((c) => Math.abs(c.y))) + th / 2;
  const w = Math.round(2 * (halfW + CLUSTER_PAD));
  const h = Math.round(2 * (halfH + CLUSTER_PAD));
  const pos = centres.map((c) => ({ x: Math.round(w / 2 + c.x - tile / 2), y: Math.round(h / 2 + c.y - th / 2) }));
  const nearest = Math.min(...centres.map((c) => Math.hypot(c.x, c.y)));
  const hub = n ? Math.max(80, Math.round(2 * (nearest - Math.max(tile, th) / 2) - 8)) : 160;
  return { w, h, pos, hub };
}

/** A group's places: its members in order, with empty places at the `gaps` indices. */
export function expandPlaces(paths: string[], gaps: number[] = []): (string | null)[] {
  const empty = new Set(gaps);
  const out: (string | null)[] = [];
  for (let k = 0, i = 0; i < paths.length; k++) out.push(empty.has(k) ? null : paths[i++]);
  return out;
}

/** Valid pairs: both groups exist and name each other. Returns left id → right id. */
export function resolvePairs(groups: LayoutGroup[]): Map<string, string> {
  const byId = new Map(groups.map((g) => [g.id, g]));
  const out = new Map<string, string>();
  const done = new Set<string>();
  for (const g of groups) {
    if (done.has(g.id) || !g.pair) continue;
    const p = byId.get(g.pair);
    if (!p || p.pair !== g.id || p.id === g.id) continue;
    done.add(g.id).add(p.id);
    // The one stored as right goes right; otherwise the earlier one goes left.
    if (g.zone === "right" && p.zone !== "right") out.set(p.id, g.id);
    else out.set(g.id, p.id);
  }
  return out;
}

/** One place in a pair: a course on the left, its partner on the right, or only one of them. */
export type Slot = { l: string | null; r: string | null };

/**
 * Lines a pair up by course name, for its first layout: partners share a place, a course without
 * one gets a place of its own with an empty place opposite.
 */
export function mergePair(left: Item[], right: Item[]): Slot[] {
  const free = new Map<string, number[]>();
  right.forEach((r, i) => {
    const k = courseKey(r.name);
    free.set(k, [...(free.get(k) ?? []), i]);
  });
  const partnerAt = new Map<number, number>();
  left.forEach((l, i) => {
    const j = free.get(courseKey(l.name))?.shift();
    if (j !== undefined) partnerAt.set(i, j);
  });
  const matched = new Set(partnerAt.values());
  const slots: Slot[] = [];
  let ri = 0;
  const rightOnlyUpTo = (end: number) => {
    for (; ri < end; ri++) if (!matched.has(ri)) slots.push({ l: null, r: right[ri].path });
  };
  left.forEach((l, i) => {
    const j = partnerAt.get(i);
    if (j === undefined) return void slots.push({ l: l.path, r: null });
    if (j >= ri) {
      rightOnlyUpTo(j);
      ri = j + 1;
    }
    slots.push({ l: l.path, r: right[j].path });
  });
  rightOnlyUpTo(right.length);
  return slots;
}

/**
 * The places of a pair, the same number on both sides; a place empty on both sides goes. Stored
 * places are used as they are; a pair without them is lined up by name.
 */
export function pairPlaces(left: LayoutGroup, right: LayoutGroup): { l: (string | null)[]; r: (string | null)[] } {
  let l: (string | null)[];
  let r: (string | null)[];
  if (left.gaps == null || right.gaps == null) {
    const slots = mergePair(left.items, right.items);
    l = slots.map((s) => s.l);
    r = slots.map((s) => s.r);
  } else {
    l = expandPlaces(left.items.map((i) => i.path), left.gaps);
    r = expandPlaces(right.items.map((i) => i.path), right.gaps);
  }
  const L: (string | null)[] = [];
  const R: (string | null)[] = [];
  for (let k = 0; k < Math.max(l.length, r.length); k++) {
    const [a, b] = [l[k] ?? null, r[k] ?? null];
    if (a || b) {
      L.push(a);
      R.push(b);
    }
  }
  return { l: L, r: R };
}

/** How a landscape Home is asked to arrange itself: Continue between the sides ("wide"), or on
 * top with the sides beside each other ("medium"). The sides never stack on a landscape Home;
 * the tiles shrink instead. "auto" (portrait) picks by width. */
export type Arrange = "wide" | "medium" | "auto";

/** Which zones exist for the Home area's width, given how wide the side groups are. */
export function layoutMode(width: number, leftW: number, rightW: number, arrange: Arrange = "auto"): Mode {
  const usable = Math.max(0, width - 2 * OUTER_PAD);
  if (!leftW && !rightW) return "plain";
  if (arrange !== "auto") return arrange;
  const sides = (leftW ? 1 : 0) + (rightW ? 1 : 0);
  if (leftW + rightW + sides * COL_GAP + SUN_MIN <= usable) return "wide";
  if (leftW + rightW + (sides - 1) * COL_GAP <= usable) return "medium";
  return "narrow";
}

/** The whole Home: zones, groups with their rings, partners and names to show. */
export function buildHome(groups: LayoutGroup[], width: number, tile: number, arrange: Arrange = "auto"): HomeLayout {
  const pairs = resolvePairs(groups);
  const rightOf = new Map([...pairs].map(([l, r]) => [r, l]));
  const zoneOf = (g: LayoutGroup): Zone =>
    pairs.has(g.id) ? "left" : rightOf.has(g.id) ? "right" : g.zone === "left" || g.zone === "right" ? g.zone : "center";
  const byId = new Map(groups.map((g) => [g.id, g]));
  const partners = new Map<string, string>();
  const names = new Map<string, string>();
  const view = (g: LayoutGroup, places: (string | null)[], partner: string | null, collapsed: boolean): ClusterView => {
    const box = ringBox(places.length, tile);
    return { id: g.id, zone: zoneOf(g), collapsed, partner, places, pos: box.pos, w: box.w, h: box.h, hub: box.hub, count: g.items.length };
  };
  const left: ClusterView[] = [];
  const right: ClusterView[] = [];
  const center: ClusterView[] = [];
  // Pairs first, so each pair's halves start at the same height.
  for (const g of groups) {
    const rid = pairs.get(g.id);
    if (!rid) continue;
    const r = byId.get(rid)!;
    const p = pairPlaces(g, r);
    const collapsed = !!(g.collapsed || r.collapsed);
    left.push(view(g, p.l, r.id, collapsed));
    right.push(view(r, p.r, g.id, collapsed));
    const nameOf = new Map([...g.items, ...r.items].map((i) => [i.path, i.name]));
    p.l.forEach((a, k) => {
      const b = p.r[k];
      if (!a || !b) return;
      partners.set(a, b).set(b, a);
      const bName = nameOf.get(b) ?? "";
      const short = bName.replace(SUFFIX, "").trim();
      if (short !== bName && courseKey(short) === courseKey(nameOf.get(a) ?? "")) names.set(b, short);
    });
  }
  for (const g of groups) {
    if (pairs.has(g.id) || rightOf.has(g.id)) continue;
    const v = view(g, g.items.map((i) => i.path), null, !!g.collapsed);
    const z = zoneOf(g);
    (z === "left" ? left : z === "right" ? right : center).push(v);
  }
  const widest = (list: ClusterView[]) => Math.max(0, ...list.map((c) => (c.collapsed ? 170 : c.w)));
  const mode = layoutMode(width, widest(left), widest(right), arrange);
  return { mode, gap: tileGap(tile), tileH: tileHeight(tile), left, right, center, partners, names };
}

/** A soft hue from a name, for a folded group's bubble. */
export function nameHue(name: string): number {
  let h = 0;
  for (const c of name) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return h % 360;
}
