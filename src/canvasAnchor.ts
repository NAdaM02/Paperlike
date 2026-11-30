/**
 * Lets screen overlays stick to a spot in a note: canvas editors register their view, and an
 * area captured on screen can be turned into note coordinates and back as the view pans or zooms.
 */
import type { AnalyzeRect } from "./Analyze";

type Cam = { x: number; y: number; z: number };

type Entry = {
  /** The note shown; areas only map back into the same note. */
  key: string;
  wrap: HTMLElement;
  cam: () => Cam;
  /** The visible objects overlapping an area, for rendering it (media is read by key in Rust). */
  content?: (area: { x: number; y: number; w: number; h: number }) => AreaContent;
  /** Box around the objects selected on this canvas, in note units, or null. */
  selection?: () => { x: number; y: number; w: number; h: number } | null;
  /**
   * Show `area` at zoom `z`, centred in the view (or from its top-left corner when it
   * is larger). Returns a function that puts the camera back; null on locked previews.
   */
  frame?: (area: { x: number; y: number; w: number; h: number }, z: number) => (() => void) | null;
  /** Whether `frame` can move the view now. */
  movable?: () => boolean;
};

export type AreaContent = { objects: unknown[] };

/** An area in note coordinates. */
export type NoteArea = { key: string; x: number; y: number; w: number; h: number };

const entries = new Set<Entry>();
const listeners = new Set<() => void>();

/** One paint's worth of wrap/cam/clip reads, shared by every pinned card's place(). */
type ViewSnap = { left: number; top: number; b: DOMRect; c: Cam; clip: DOMRect };
let viewSnapGen = 0;
let viewSnap = new Map<string, ViewSnap>();
let notifyRaf = 0;

const flushListeners = () => {
  notifyRaf = 0;
  viewSnapGen++;
  viewSnap.clear();
  listeners.forEach((fn) => fn());
};

/** Coalesce bursty pan/zoom notifies into one listener pass per frame. */
const notify = () => {
  if (!listeners.size) return;
  if (notifyRaf) return;
  notifyRaf = requestAnimationFrame(flushListeners);
};

export function registerCanvas(entry: Entry): () => void {
  entries.add(entry);
  notify();
  return () => {
    entries.delete(entry);
    notify();
  };
}

/** A registered view moved (pan, zoom). Cheap when nothing listens. */
export function canvasMoved() {
  if (listeners.size) notify();
}

/** Runs `fn` whenever a view moves, scrolls or resizes, or an editor comes or goes. */
export function subscribeCanvas(fn: () => void): () => void {
  listeners.add(fn);
  if (listeners.size === 1) {
    window.addEventListener("scroll", notify, true);
    window.addEventListener("resize", notify);
  }
  return () => {
    listeners.delete(fn);
    if (!listeners.size) {
      window.removeEventListener("scroll", notify, true);
      window.removeEventListener("resize", notify);
      if (notifyRaf) {
        cancelAnimationFrame(notifyRaf);
        notifyRaf = 0;
      }
    }
  };
}

const inside = (r: DOMRect, x: number, y: number) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;

/** The note area under a screen rect, when its center is over a canvas. */
export function noteAreaAt(rect: AnalyzeRect): NoteArea | null {
  const cx = rect.x + rect.w / 2;
  const cy = rect.y + rect.h / 2;
  for (const e of entries) {
    const b = e.wrap.getBoundingClientRect();
    if (!inside(b, cx, cy)) continue;
    const c = e.cam();
    return {
      key: e.key,
      x: (rect.x - b.left - e.wrap.clientLeft - c.x) / c.z,
      y: (rect.y - b.top - e.wrap.clientTop - c.y) / c.z,
      w: rect.w / c.z,
      h: rect.h / c.z,
    };
  }
  return null;
}

/** A shown note view, read live: points convert between screen and note as it pans, zooms or scrolls. */
export type NoteView = {
  /** The note shown; "" for a plain scrolling box (see scrollViewAt). */
  key: string;
  /** Whether the view pans and zooms by itself (a canvas, not a locked page). */
  movable: boolean;
  el: HTMLElement;
  toNote: (x: number, y: number) => { x: number; y: number };
  toScreen: (x: number, y: number) => { x: number; y: number };
  /** The visible box of the view (its scroll box for a page view). */
  clip: () => DOMRect;
};

function viewOf(e: Entry): NoteView {
  const origin = () => {
    const b = e.wrap.getBoundingClientRect();
    return { left: b.left + e.wrap.clientLeft, top: b.top + e.wrap.clientTop, c: e.cam() };
  };
  return {
    key: e.key,
    movable: !!e.movable?.(),
    el: e.wrap,
    toNote: (x, y) => {
      const { left, top, c } = origin();
      return { x: (x - left - c.x) / c.z, y: (y - top - c.y) / c.z };
    },
    toScreen: (x, y) => {
      const { left, top, c } = origin();
      return { x: left + c.x + x * c.z, y: top + c.y + y * c.z };
    },
    clip: () => clipBox(e.wrap),
  };
}

/** The note view under a screen point, if any. */
export function noteViewAt(x: number, y: number): NoteView | null {
  for (const e of entries) {
    if (inside(e.wrap.getBoundingClientRect(), x, y)) return viewOf(e);
  }
  return null;
}

/**
 * The nearest scrolling box around `el`, as a view whose units are its content pixels:
 * a spot keeps its place on the content as the box scrolls (a page view, a list).
 */
export function scrollViewAt(el: Element | null): NoteView | null {
  const scrolls = (o: string) => o === "auto" || o === "scroll";
  for (let s = el; s && s !== document.body; s = s.parentElement) {
    const st = getComputedStyle(s);
    if (!((scrolls(st.overflowY) && s.scrollHeight > s.clientHeight + 1) || (scrolls(st.overflowX) && s.scrollWidth > s.clientWidth + 1))) continue;
    const box = s as HTMLElement;
    const origin = () => {
      const b = box.getBoundingClientRect();
      return { left: b.left + box.clientLeft - box.scrollLeft, top: b.top + box.clientTop - box.scrollTop };
    };
    return {
      key: "",
      movable: false,
      el: box,
      toNote: (x, y) => {
        const o = origin();
        return { x: x - o.left, y: y - o.top };
      },
      toScreen: (x, y) => {
        const o = origin();
        return { x: x + o.left, y: y + o.top };
      },
      clip: () => {
        const b = box.getBoundingClientRect();
        return new DOMRect(b.left + box.clientLeft, b.top + box.clientTop, box.clientWidth, box.clientHeight);
      },
    };
  }
  return null;
}

/** The view showing `area` (the one it sits in when several show its note). */
export function noteViewOf(area: NoteArea): NoteView | null {
  let best: Entry | null = null;
  for (const e of entries) {
    if (e.key !== area.key) continue;
    const v = viewOf(e);
    const p = v.toScreen(area.x + area.w / 2, area.y + area.h / 2);
    if (inside(e.wrap.getBoundingClientRect(), p.x, p.y)) return v;
    best ??= e;
  }
  return best ? viewOf(best) : null;
}

/** What an area of a shown note contains, from the editor that shows it. */
export function areaContent(area: NoteArea): AreaContent | null {
  for (const e of entries) {
    if (e.key === area.key && e.content) return e.content(area);
  }
  return null;
}

/** The note area around the objects selected on a shown canvas, if any. */
export function selectedNoteArea(): NoteArea | null {
  for (const e of entries) {
    const b = e.selection?.();
    if (b) return { key: e.key, ...b };
  }
  return null;
}

/** The nearest scrolling ancestor, or the view itself; marks are clipped to it. */
function clipBox(wrap: HTMLElement): DOMRect {
  for (let el = wrap.parentElement; el && el !== document.body; el = el.parentElement) {
    const o = getComputedStyle(el).overflowY;
    if (o === "auto" || o === "scroll") {
      const s = el.getBoundingClientRect();
      // A page view scrolls; a plain canvas fills its own box.
      if (s.height > wrap.getBoundingClientRect().height) return s;
      break;
    }
  }
  return wrap.getBoundingClientRect();
}

function snapOf(e: Entry): ViewSnap {
  let s = viewSnap.get(e.key);
  if (s) return s;
  const b = e.wrap.getBoundingClientRect();
  // The camera starts inside the border, as in noteAreaAt.
  s = { left: b.left + e.wrap.clientLeft, top: b.top + e.wrap.clientTop, b, c: e.cam(), clip: clipBox(e.wrap) };
  viewSnap.set(e.key, s);
  return s;
}

/** Like `screenOf`, but reads the camera now instead of the cached frame. */
export function liveScreenOf(area: NoteArea): { rect: AnalyzeRect; clip: DOMRect } | null {
  viewSnapGen++;
  viewSnap.clear();
  return screenOf(area);
}

/** Whether the view showing `key` can be moved by `frameNoteArea`. */
export function canFrameNote(key: string): boolean {
  for (const e of entries) if (e.key === key && e.frame && e.movable?.()) return true;
  return false;
}

/** Move the note's view to show `area` at zoom `z`; returns how to undo that, or null when the view can't move. */
export function frameNoteArea(area: NoteArea, z: number): (() => void) | null {
  for (const e of entries) {
    if (e.key !== area.key || !e.frame || !e.movable?.()) continue;
    const undo = e.frame(area, z);
    if (undo) return undo;
  }
  return null;
}

/** Where a note area is on screen now, and the visible box it is clipped to; null when its note isn't shown. */
export function screenOf(area: NoteArea): { rect: AnalyzeRect; clip: DOMRect } | null {
  let best: { rect: AnalyzeRect; clip: DOMRect } | null = null;
  for (const e of entries) {
    if (e.key !== area.key) continue;
    const { left, top, b, c, clip } = snapOf(e);
    const rect = { x: left + c.x + area.x * c.z, y: top + c.y + area.y * c.z, w: area.w * c.z, h: area.h * c.z };
    const hit = { rect, clip };
    // Several page editors can show one note; prefer the one the area sits in.
    if (inside(b, rect.x + rect.w / 2, rect.y + rect.h / 2)) return hit;
    best ??= hit;
  }
  return best;
}
