/**
 * Variable-width pen outline, in the style of perfect-freehand:
 * thinning 0.5, round caps, a short taper at each end when `taperEnds` is set.
 * Highlighter passes `taperEnds = false`: full width, with straight ends.
 * The same math lives in `src-tauri/src/export.rs` (`mod ink`). Keep them together.
 */

export type Pt = [number, number];

const THINNING = 0.5;
const CAP_STEPS = 8;
const MIN_RADIUS = 0.01;
/** Weight of a new pen sample. The rest stays with the previous point. */
const SAMPLE_NEW = 0.72;

function clamp01(p: number): number {
  if (!Number.isFinite(p)) return 0.5;
  if (p < 0) return 0;
  if (p > 1) return 1;
  return p;
}

/** Radius at `pressure` before taper. At 0.5 this is half of `size`. */
export function strokeRadius(size: number, pressure: number): number {
  const p = clamp01(pressure);
  return size * (0.5 - THINNING * (0.5 - p));
}

/**
 * Hit-test width for a stroke. Pressure strokes use the fattest sample so the
 * eraser still meets the wide parts. Missing pressure keeps `width`.
 */
export function pressureHitWidth(width: number, pressure?: number[]): number {
  if (!pressure?.length) return width;
  let maxP = 0;
  for (const p of pressure) if (p > maxP) maxP = p;
  return width * (0.5 + clamp01(maxP));
}

function easeStart(t: number): number {
  return t * (2 - t);
}

function easeEnd(t: number): number {
  const u = t - 1;
  return u * u * u + 1;
}

function unit(dx: number, dy: number): Pt {
  const len = Math.hypot(dx, dy);
  if (len < 1e-9) return [1, 0];
  return [dx / len, dy / len];
}

/** Semicircle from the left of `outward` around to the right, excluding the endpoints. */
function semicircle(center: Pt, outward: Pt, radius: number): Pt[] {
  const mid = Math.atan2(outward[1], outward[0]);
  const start = mid + Math.PI / 2;
  const out: Pt[] = [];
  for (let s = 1; s < CAP_STEPS; s++) {
    const a = start - (Math.PI * s) / CAP_STEPS;
    out.push([center[0] + Math.cos(a) * radius, center[1] + Math.sin(a) * radius]);
  }
  return out;
}

/** The parts of a stroke outline: both edges in stroke order, plus the end caps. */
export type OutlineSides = { left: Pt[]; right: Pt[]; endCap: Pt[]; startCap: Pt[] };

/**
 * Filled polygon for a pressure stroke. Empty and single-point input return [].
 * The ring is closed: the last point repeats the first.
 */
export function strokeOutline(
  points: Pt[],
  pressures: number[] | undefined,
  baseWidth: number,
  taperEnds = true,
): Pt[] {
  const s = strokeOutlineSides(points, pressures, baseWidth, taperEnds);
  if (!s) return [];
  const poly: Pt[] = [...s.left, ...s.endCap, ...s.right.slice().reverse(), ...s.startCap];
  if (poly.length < 3) return [];
  poly.push([poly[0][0], poly[0][1]]);
  return poly;
}

/** The ring of `strokeOutline` as a canvas path, without building an SVG string. */
export function traceOutline(ctx: CanvasPath, s: OutlineSides): void {
  const { left, right, endCap, startCap } = s;
  ctx.moveTo(left[0][0], left[0][1]);
  for (let i = 1; i < left.length; i++) ctx.lineTo(left[i][0], left[i][1]);
  for (const p of endCap) ctx.lineTo(p[0], p[1]);
  for (let i = right.length - 1; i >= 0; i--) ctx.lineTo(right[i][0], right[i][1]);
  for (const p of startCap) ctx.lineTo(p[0], p[1]);
  ctx.closePath();
}

/** Edges and caps of `strokeOutline`; null where that returns []. */
export function strokeOutlineSides(
  points: Pt[],
  pressures: number[] | undefined,
  baseWidth: number,
  taperEnds = true,
): OutlineSides | null {
  const n = points.length;
  if (n < 2 || !(baseWidth > 0)) return null;
  const run: number[] = new Array(n);
  run[0] = 0;
  for (let i = 1; i < n; i++) {
    run[i] = run[i - 1] + Math.hypot(points[i][0] - points[i - 1][0], points[i][1] - points[i - 1][1]);
  }
  const total = run[n - 1];
  if (!(total > 1e-6)) return null;
  const taper = taperEnds ? Math.min(baseWidth, total / 2) : 0;
  const left: Pt[] = [];
  const right: Pt[] = [];
  const radii: number[] = [];
  for (let i = 0; i < n; i++) {
    const prev = points[Math.max(0, i - 1)];
    const next = points[Math.min(n - 1, i + 1)];
    const [dx, dy] = unit(next[0] - prev[0], next[1] - prev[1]);
    const px = -dy;
    const py = dx;
    const p = pressures && i < pressures.length ? clamp01(pressures[i]) : 0.5;
    let radius = strokeRadius(baseWidth, p);
    const ts = run[i] < taper ? easeStart(run[i] / taper) : 1;
    const te = total - run[i] < taper ? easeEnd((total - run[i]) / taper) : 1;
    radius = Math.max(MIN_RADIUS, radius * Math.min(ts, te));
    radii.push(radius);
    const [x, y] = points[i];
    left.push([x + px * radius, y + py * radius]);
    right.push([x - px * radius, y - py * radius]);
  }
  return {
    left,
    right,
    endCap: taperEnds
      ? semicircle(
          points[n - 1],
          unit(points[n - 1][0] - points[n - 2][0], points[n - 1][1] - points[n - 2][1]),
          radii[n - 1],
        )
      : [],
    startCap: taperEnds
      ? semicircle(points[0], unit(points[0][0] - points[1][0], points[0][1] - points[1][1]), radii[0])
      : [],
  };
}

/** Every run of a stroke. `parts` are extra marker runs kept in the same object. */
export function strokeRuns(points: Pt[], parts?: Pt[][]): Pt[][] {
  const runs: Pt[][] = [];
  if (points.length >= 2) runs.push(points);
  for (const part of parts ?? []) if (part.length >= 2) runs.push(part);
  return runs;
}

/**
 * One filled path for every marker run. Separate path elements would each
 * multiply, so a crossing left by an erase would go darker than the rest.
 */
export function markerOutlinePath(runs: Pt[][], width: number): string {
  let d = "";
  for (const run of runs) {
    const ring = strokeOutline(run, undefined, width, false);
    if (ring.length >= 3) d += `${outlinePath(ring)} `;
  }
  return d.trim();
}

/** SVG path for a filled outline. */
export function outlinePath(pts: Pt[]): string {
  if (pts.length < 3) return "";
  let d = `M ${pts[0][0]} ${pts[0][1]}`;
  for (let i = 1; i < pts.length; i++) d += ` L ${pts[i][0]} ${pts[i][1]}`;
  return `${d} Z`;
}

/**
 * Light blend of a new pen sample onto the stroke. Drops the sample when it
 * lands within `minDist` canvas pixels of the previous kept point.
 * `pressure` is updated only when that array is passed (pen pressure on).
 */
export function pushPenSample(
  pts: Pt[],
  pressure: number[] | undefined,
  x: number,
  y: number,
  nextPressure: number | null,
  minDist = 0.5,
): boolean {
  if (!pts.length) {
    pts.push([x, y]);
    if (pressure && nextPressure != null) pressure.push(clamp01(nextPressure));
    return true;
  }
  const prev = pts[pts.length - 1];
  const px = prev[0] * (1 - SAMPLE_NEW) + x * SAMPLE_NEW;
  const py = prev[1] * (1 - SAMPLE_NEW) + y * SAMPLE_NEW;
  if (Math.hypot(px - prev[0], py - prev[1]) < minDist) return false;
  pts.push([px, py]);
  if (pressure) {
    const pp = pressure.length ? pressure[pressure.length - 1] : 0.5;
    const raw = nextPressure == null ? pp : nextPressure;
    pressure.push(clamp01(pp * (1 - SAMPLE_NEW) + clamp01(raw) * SAMPLE_NEW));
  }
  return true;
}

/** One light 1-2-1 pass. Endpoints stay put. Pressure stays aligned when present. */
export function smoothInk(pts: Pt[], pressure?: number[]): { pts: Pt[]; pressure?: number[] } {
  if (pts.length < 3) return { pts, pressure };
  const pr = pressure && pressure.length === pts.length ? pressure : undefined;
  const next: Pt[] = [pts[0]];
  const nextP = pr ? [pr[0]] : undefined;
  for (let i = 1; i < pts.length - 1; i++) {
    next.push([
      (pts[i - 1][0] + 2 * pts[i][0] + pts[i + 1][0]) / 4,
      (pts[i - 1][1] + 2 * pts[i][1] + pts[i + 1][1]) / 4,
    ]);
    if (nextP && pr) nextP.push((pr[i - 1] + 2 * pr[i] + pr[i + 1]) / 4);
  }
  next.push(pts[pts.length - 1]);
  if (nextP && pr) nextP.push(pr[pr.length - 1]);
  return { pts: next, pressure: nextP };
}

/** What the live-ink canvas drew last: a filled outline, or a stroked centre line. */
export type LiveInkGeom =
  | { kind: "fill"; sides: OutlineSides }
  | { kind: "line"; pts: Pt[]; cap: CanvasLineCap };

/** First index where two point lists differ; -1 when they are equal. */
function firstDiff(a: Pt[], b: Pt[]): number {
  const n = Math.min(a.length, b.length);
  for (let i = 0; i < n; i++) if (a[i][0] !== b[i][0] || a[i][1] !== b[i][1]) return i;
  return a.length === b.length ? -1 : n;
}

/**
 * Stroke-space box holding every edge that differs between two frames of the live stroke,
 * old and new. null: nothing changed. "all": repaint the whole canvas.
 * A line's box still needs half the line width around it.
 */
export function liveInkDirty(
  prev: LiveInkGeom,
  next: LiveInkGeom,
): { x1: number; y1: number; x2: number; y2: number } | "all" | null {
  const box = { x1: Infinity, y1: Infinity, x2: -Infinity, y2: -Infinity };
  const grow = (pts: Pt[], from: number) => {
    for (let i = Math.max(0, from); i < pts.length; i++) {
      const [x, y] = pts[i];
      if (x < box.x1) box.x1 = x;
      if (x > box.x2) box.x2 = x;
      if (y < box.y1) box.y1 = y;
      if (y > box.y2) box.y2 = y;
    }
  };
  if (prev.kind === "line" && next.kind === "line") {
    if (prev.cap !== next.cap) return "all";
    const k = firstDiff(prev.pts, next.pts);
    if (k < 0) return null;
    // A curve segment reaches back to the midpoint before its control point.
    grow(prev.pts, k - 2);
    grow(next.pts, k - 2);
    return box;
  }
  if (prev.kind !== "fill" || next.kind !== "fill") return "all";
  const a = prev.sides;
  const b = next.sides;
  const kl = firstDiff(a.left, b.left);
  const kr = firstDiff(a.right, b.right);
  const k = kl < 0 ? kr : kr < 0 ? kl : Math.min(kl, kr);
  const capsMoved = firstDiff(a.endCap, b.endCap) >= 0;
  const startMoved = firstDiff(a.startCap, b.startCap) >= 0;
  if (k < 0 && !capsMoved && !startMoved) return null;
  if (k >= 0 || capsMoved) {
    // From the last unchanged edge point on, around the end cap.
    const from = k >= 0 ? k - 1 : Math.min(a.left.length, b.left.length) - 1;
    for (const s of [a, b]) {
      grow(s.left, from);
      grow(s.right, from);
      grow(s.endCap, 0);
    }
  }
  if (k === 0 || startMoved) {
    for (const s of [a, b]) {
      grow(s.startCap, 0);
      grow(s.left.slice(0, 1), 0);
      grow(s.right.slice(0, 1), 0);
    }
  }
  return box;
}
