import { CanvasObject, NoteDocument, newId } from "./api";
import { fileChipBox } from "./fileChip";
import { pdfSize } from "./pdfLayout";

export const PAGE_W = 794;
export const PAGE_H = 1123;
export const PAGE_GAP = 48;

export type Paged = {
  size: "A4";
  orientation: "portrait" | "landscape";
  count: number;
  gap: number;
  autoGrow?: boolean;
};

export type Rect = { x: number; y: number; w: number; h: number };

export function defaultPaged(count = 1): Paged {
  return { size: "A4", orientation: "portrait", count: Math.max(1, count), gap: PAGE_GAP };
}

export function pagedOf(canvas: NoteDocument["canvas"] | null | undefined): Paged | null {
  const raw = canvas?.paged;
  if (!raw || typeof raw !== "object") return null;
  const orientation = raw.orientation === "landscape" ? "landscape" : "portrait";
  const count = typeof raw.count === "number" && Number.isFinite(raw.count) ? Math.max(1, Math.floor(raw.count)) : 1;
  const gap = typeof raw.gap === "number" && Number.isFinite(raw.gap) && raw.gap >= 0 ? raw.gap : PAGE_GAP;
  return { size: "A4", orientation, count, gap, ...(raw.autoGrow ? { autoGrow: true } : {}) };
}

export function pageSize(p: Paged): { w: number; h: number } {
  return p.orientation === "landscape" ? { w: PAGE_H, h: PAGE_W } : { w: PAGE_W, h: PAGE_H };
}

export function pageRect(p: Paged, i: number): Rect {
  const { w, h } = pageSize(p);
  return { x: 0, y: i * (h + p.gap), w, h };
}

export function pageAt(p: Paged, x: number, y: number): number {
  const { w, h } = pageSize(p);
  if (x < 0 || x > w || y < 0) return -1;
  const step = h + p.gap;
  const i = Math.floor(y / step);
  if (i < 0 || i >= p.count) return -1;
  return y <= i * step + h ? i : -1;
}

export function pagesBounds(p: Paged): Rect {
  const { w, h } = pageSize(p);
  return { x: 0, y: 0, w, h: p.count * h + Math.max(0, p.count - 1) * p.gap };
}

export function nearestPage(p: Paged, _x: number, y: number): { index: number; rect: Rect } {
  const { h } = pageSize(p);
  const step = h + p.gap;
  const approx = Math.round((y - h / 2) / step);
  const index = Math.max(0, Math.min(p.count - 1, approx));
  return { index, rect: pageRect(p, index) };
}

export function clampToPage(p: Paged, x: number, y: number): { x: number; y: number } {
  const { rect } = nearestPage(p, x, y);
  return {
    x: Math.max(rect.x, Math.min(rect.x + rect.w, x)),
    y: Math.max(rect.y, Math.min(rect.y + rect.h, y)),
  };
}

/** Shift an object so its bounding box center (or box when smaller than page) stays inside `pageIdx`. */
export function clampObjectToPage<T extends CanvasObject>(o: T, b: Rect, p: Paged, pageIdx: number): T {
  const r = pageRect(p, Math.max(0, Math.min(p.count - 1, pageIdx)));
  const dx =
    b.w <= r.w
      ? Math.max(r.x - b.x, Math.min(r.x + r.w - (b.x + b.w), 0))
      : Math.max(r.x - (b.x + b.w / 2), Math.min(r.x + r.w - (b.x + b.w / 2), 0));
  const dy =
    b.h <= r.h
      ? Math.max(r.y - b.y, Math.min(r.y + r.h - (b.y + b.h), 0))
      : Math.max(r.y - (b.y + b.h / 2), Math.min(r.y + r.h - (b.y + b.h / 2), 0));
  if (dx === 0 && dy === 0) return o;
  if (o.type === "group") {
    return {
      ...o,
      x: o.x + dx,
      y: o.y + dy,
      ...(o.marker_x != null ? { marker_x: o.marker_x + dx } : {}),
      ...(o.marker_y != null ? { marker_y: o.marker_y + dy } : {}),
    };
  }
  return { ...o, x: o.x + dx, y: o.y + dy };
}

export function pagesClipPath(p: Paged): string {
  const parts: string[] = [];
  for (let i = 0; i < p.count; i++) {
    const r = pageRect(p, i);
    parts.push(`M${r.x} ${r.y}H${r.x + r.w}V${r.y + r.h}H${r.x}Z`);
  }
  return parts.join("");
}

function approxBBox(o: CanvasObject, heights?: Record<string, number>): Rect {
  if (o.type === "text") {
    const h = Math.max(heights?.[o.id] ?? 40, o.min_height ?? 0);
    return { x: o.x, y: o.y, w: o.width, h };
  }
  if (o.type === "image") return { x: o.x, y: o.y, w: o.width, h: o.height };
  if (o.type === "file") {
    const b = fileChipBox(o);
    return { x: o.x, y: o.y, w: b.w, h: b.h };
  }
  if (o.type === "pdf") {
    const s = pdfSize(o);
    return { x: o.x, y: o.y, w: s.w, h: s.h };
  }
  if (o.type === "group") {
    return { x: o.x, y: o.y, w: o.width, h: Math.max(120, o.min_height ?? 120) };
  }
  const it = o.item;
  if (it.kind === "shape") return { x: o.x, y: o.y, w: it.w || 1, h: it.h || 1 };
  const pts =
    it.kind === "stroke"
      ? [...it.points, ...(it.parts ?? []).flat()]
      : [it.tail, it.head, it.c1, it.c2, ...(it.shaft ?? [])];
  if (!pts.length) return { x: o.x, y: o.y, w: 1, h: 1 };
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (const [px, py] of pts) {
    minX = Math.min(minX, px);
    minY = Math.min(minY, py);
    maxX = Math.max(maxX, px);
    maxY = Math.max(maxY, py);
  }
  return { x: o.x + minX, y: o.y + minY, w: Math.max(1, maxX - minX), h: Math.max(1, maxY - minY) };
}

export function objectCenter(o: CanvasObject, heights?: Record<string, number>): { x: number; y: number } {
  const b = approxBBox(o, heights);
  return { x: b.x + b.w / 2, y: b.y + b.h / 2 };
}

function objectPageIndex(p: Paged, o: CanvasObject, heights?: Record<string, number>): number {
  const c = objectCenter(o, heights);
  const direct = pageAt(p, c.x, c.y);
  return direct >= 0 ? direct : nearestPage(p, c.x, c.y).index;
}

export function shiftObjectY(o: CanvasObject, dy: number): CanvasObject {
  if (dy === 0) return o;
  if (o.type === "group" && o.marker_y != null) {
    return { ...o, y: o.y + dy, marker_y: o.marker_y + dy };
  }
  return { ...o, y: o.y + dy };
}

function prefixOf(o: CanvasObject): string {
  switch (o.type) {
    case "text": return "t";
    case "image": return "i";
    case "drawing": return "d";
    case "group": return "g";
    case "pdf": return "p";
    case "file": return "f";
  }
}

export function cloneObject(o: CanvasObject, id: string): CanvasObject {
  return { ...structuredClone(o), id };
}

export function hasObjectsOnPage(doc: NoteDocument, index: number, heights?: Record<string, number>): boolean {
  const p = pagedOf(doc.canvas);
  if (!p) return false;
  return doc.canvas.objects.some((o) => objectPageIndex(p, o, heights) === index);
}

export function appendPages(doc: NoteDocument, delta = 1): NoteDocument {
  const p = pagedOf(doc.canvas);
  if (!p || delta <= 0) return doc;
  return {
    ...doc,
    canvas: { ...doc.canvas, paged: { ...p, count: p.count + delta } },
  };
}

export function insertPage(doc: NoteDocument, at: number, heights?: Record<string, number>): NoteDocument {
  const p = pagedOf(doc.canvas);
  if (!p) return doc;
  const clamped = Math.max(0, Math.min(p.count, at));
  const step = pageSize(p).h + p.gap;
  const objects = doc.canvas.objects.map((o) =>
    objectPageIndex(p, o, heights) >= clamped ? shiftObjectY(o, step) : o,
  );
  return {
    ...doc,
    canvas: { ...doc.canvas, paged: { ...p, count: p.count + 1 }, objects },
  };
}

export function deletePage(doc: NoteDocument, index: number, heights?: Record<string, number>): NoteDocument {
  const p = pagedOf(doc.canvas);
  if (!p || p.count <= 1 || index < 0 || index >= p.count) return doc;
  const step = pageSize(p).h + p.gap;
  const removed = new Set<string>();
  for (const o of doc.canvas.objects) {
    if (objectPageIndex(p, o, heights) === index) removed.add(o.id);
  }
  const objects = doc.canvas.objects
    .filter((o) => !removed.has(o.id))
    .map((o) => {
      const shifted = objectPageIndex(p, o, heights) > index ? shiftObjectY(o, -step) : o;
      if (shifted.type === "group") {
        const children = shifted.children.filter((id) => !removed.has(id));
        return children.length === shifted.children.length ? shifted : { ...shifted, children };
      }
      return shifted;
    });
  return {
    ...doc,
    canvas: { ...doc.canvas, paged: { ...p, count: p.count - 1 }, objects },
  };
}

export function duplicatePage(doc: NoteDocument, index: number, heights?: Record<string, number>): NoteDocument {
  const p = pagedOf(doc.canvas);
  if (!p || index < 0 || index >= p.count) return doc;
  const step = pageSize(p).h + p.gap;
  const onPage = doc.canvas.objects.filter((o) => objectPageIndex(p, o, heights) === index);
  const idMap = new Map<string, string>();
  for (const o of onPage) idMap.set(o.id, newId(prefixOf(o)));

  const clones = onPage.map((o) => {
    const c = shiftObjectY(cloneObject(o, idMap.get(o.id)!), step);
    if (c.type === "group") {
      return { ...c, children: c.children.filter((cid) => idMap.has(cid)).map((cid) => idMap.get(cid)!) };
    }
    return c;
  });

  const shifted = doc.canvas.objects.map((o) =>
    objectPageIndex(p, o, heights) > index ? shiftObjectY(o, step) : o,
  );
  return {
    ...doc,
    canvas: {
      ...doc.canvas,
      paged: { ...p, count: p.count + 1 },
      objects: [...shifted, ...clones],
    },
  };
}
