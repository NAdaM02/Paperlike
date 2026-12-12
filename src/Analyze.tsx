import { withProfile } from "./prompts";
import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { api } from "./api";
import {
  liveScreenOf,
  NoteArea,
  noteAreaAt,
  NoteView,
  noteViewAt,
  noteViewOf,
  screenOf,
  scrollViewAt,
  selectedNoteArea,
  subscribeCanvas,
} from "./canvasAnchor";
import { capturePaintedArea, withCaptureMode } from "./pageCapture";
import { AreaMap } from "./noteRender";
import { CHAT_NAME, ChatHost, defaultHost, setDefaultHost } from "./chat";
import { messages } from "./copy/messages";
import { HostLogo, IcAsk, IcClose, IcExplain, IcScan, IcSolve, IcVerify } from "./icons";
import { IS_MAC, isMod } from "./platform";

export type AnalyzeAction = "explain" | "solve" | "factcheck";

export type AnalyzeResult = AnalyzeShot & {
  /** "custom": no preset prompt; the user writes the question. */
  action: AnalyzeAction | "custom";
  /** The captured area, in CSS pixels of the window. */
  rect: AnalyzeRect;
  /** The same area in note coordinates, when it was over a canvas. */
  area?: NoteArea | null;
};

export type AnalyzeRect = { x: number; y: number; w: number; h: number };
type Rect = AnalyzeRect;

export type AnalyzeShot = {
  pngB64: string;
  /** The image shown as the preview (the overview when the area was tiled). */
  filePath: string;
  previewUrl: string;
  /** Every image to attach: one, or an overview plus tiles for a large area. */
  filePaths?: string[];
  /** Pixel <-> note mapping, when the images were rendered from the note. */
  map?: AreaMap;
};

const MIN = 24;

const PROMPT: Record<AnalyzeAction, string> = {
  explain: "Explain what is shown in this image clearly and briefly. Keep formulas in their original notation.",
  solve: "Solve the problem shown in this image. Show the main steps, keep the original notation, and give the final answer.",
  factcheck:
    "Verify the claims or work shown in this image. Identify for yourself each mistake, missing unit, or wrong step and locate where it is. For wrong facts, list the corrections. For wrong reasoning, explain step by step how to correct my work. If everything is correct, say so briefly. Otherwise, begin with \"Corrections:\", start directly with the first mistake, and explain each correction clearly.",
};

export function analyzePrompt(action: AnalyzeAction): string {
  // About me and the answer language follow the prompt, so it still starts with its own words.
  return withProfile(PROMPT[action]);
}

/** First words of each prompt, current and earlier wordings, so a sent prompt reads back as its action. */
const PROMPT_START: [AnalyzeAction, string][] = [
  ["explain", "Explain what is shown in this image"],
  ["solve", "Solve the problem shown in this image"],
  ["factcheck", "Verify the claims or work shown in this image"],
];

/** The action a sent question is the prompt of (also after a rescan's lead-in), or null. */
export function promptAction(text: string): { action: AnalyzeAction; rescan: boolean } | null {
  const rescan = text.startsWith("I changed the area;");
  const body = rescan ? text.slice(text.indexOf(".") + 1).trim() : text.trim();
  const hit = PROMPT_START.find(([, start]) => body.startsWith(start));
  return hit ? { action: hit[0], rescan } : null;
}

const LABEL: Record<AnalyzeAction, string> = { explain: "Explain", solve: "Solve", factcheck: "Verify" };

/** The button name of an action ("factcheck" is kept as the key so older history still reads). */
export function analyzeLabel(action: AnalyzeAction): string {
  return LABEL[action];
}

export function AnalyzeIcon({ action, size = 14 }: { action: AnalyzeAction; size?: number }) {
  if (action === "explain") return <IcExplain size={size} />;
  if (action === "solve") return <IcSolve size={size} />;
  return <IcVerify size={size} />;
}

/** Where an Analyze area is on screen now: it follows its note while the view moves. */
export function areaOnScreen(rect: AnalyzeRect, area?: NoteArea | null): { rect: AnalyzeRect; clip: DOMRect | null } | null {
  if (!area) return { rect, clip: null };
  return screenOf(area);
}

/** The visible part of an area (inside its view and the window), or null when none of it shows. */
export function visiblePart(rect: AnalyzeRect, clip: DOMRect | null): AnalyzeRect | null {
  const l = Math.max(rect.x, clip?.left ?? 0, 0);
  const t = Math.max(rect.y, clip?.top ?? 0, 0);
  const r = Math.min(rect.x + rect.w, clip?.right ?? Infinity, window.innerWidth);
  const b = Math.min(rect.y + rect.h, clip?.bottom ?? Infinity, window.innerHeight);
  return r - l >= MIN && b - t >= MIN ? { x: l, y: t, w: r - l, h: b - t } : null;
}

/** Dashed outline around the area an open answer is about. It sits just outside the area,
 *  so it is never in a capture, and it follows the note when the area was on a canvas. */
export const AnalyzeMark = memo(function AnalyzeMark({ rect, area }: { rect: AnalyzeRect; area?: NoteArea | null }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const PAD = 4;
    const place = () => {
      const at = areaOnScreen(rect, area);
      if (!at) {
        el.style.display = "none";
        return;
      }
      const L = at.rect.x - PAD;
      const T = at.rect.y - PAD;
      const W = at.rect.w + PAD * 2;
      const H = at.rect.h + PAD * 2;
      let inset = "";
      if (at.clip) {
        const c = at.clip;
        const it = Math.max(0, c.top - T);
        const il = Math.max(0, c.left - L);
        const ib = Math.max(0, T + H - c.bottom);
        const ir = Math.max(0, L + W - c.right);
        if (it + ib >= H || il + ir >= W) {
          el.style.display = "none";
          return;
        }
        if (it || il || ib || ir) inset = `inset(${it}px ${ir}px ${ib}px ${il}px)`;
      }
      el.style.display = "";
      el.style.left = `${L}px`;
      el.style.top = `${T}px`;
      el.style.width = `${W}px`;
      el.style.height = `${H}px`;
      el.style.clipPath = inset;
    };
    place();
    return area ? subscribeCanvas(place) : undefined;
  }, [rect, area]);
  return <div ref={ref} className="analyze-mark" aria-hidden />;
});

/**
 * Image(s) of `rect` (CSS pixels of the window) for the chat. Over a note, the area is
 * the page as painted — folds, type and ink — at a resolution high enough to read.
 * `area` is used when the selection has already been mapped into the note (it can be
 * brought back on screen). Otherwise the display under `rect` is captured, with `hide`
 * elements made invisible.
 */
export async function captureArea(
  rect: AnalyzeRect,
  hide: (HTMLElement | null | undefined)[] = [],
  area?: NoteArea | null,
): Promise<AnalyzeShot> {
  const target = area ?? noteAreaAt(rect);
  if (target) {
    try {
      const r = await capturePaintedArea(
        target,
        300,
        hide.filter((el): el is HTMLElement => !!el),
      );
      if (r) {
        return {
          pngB64: r.previewB64,
          filePath: r.filePaths[0],
          filePaths: r.filePaths,
          previewUrl: `data:image/png;base64,${r.previewB64}`,
          map: r.map,
        };
      }
    } catch (e) {
      console.warn("Rendering the area from the note failed; capturing the screen instead.", e);
    }
  }
  return captureScreen(rect, hide);
}

async function captureScreen(rect: AnalyzeRect, hide: (HTMLElement | null | undefined)[]): Promise<AnalyzeShot> {
  const pngB64 = await withCaptureMode(() => {
    // CSS pixels → physical via devicePixelRatio.
    const dpr = window.devicePixelRatio || 1;
    // macOS: no desktop capture (that needs Screen Recording access). WebKit paints this
    // part of the window's page instead, at the screen's resolution.
    if (IS_MAC) return api.captureViewRegion(rect.x, rect.y, rect.w, rect.h, dpr);
    const sx = Math.round((window.screenX + rect.x) * dpr);
    const sy = Math.round((window.screenY + rect.y) * dpr);
    const sw = Math.max(1, Math.round(rect.w * dpr));
    const sh = Math.max(1, Math.round(rect.h * dpr));
    return api.captureScreenRegion(sx, sy, sw, sh);
  }, hide.filter((el): el is HTMLElement => !!el));
  const filePath = await api.stageAnalyzePng(pngB64);
  return { pngB64, filePath, previewUrl: `data:image/png;base64,${pngB64}` };
}

type Drag = "new" | "move" | "n" | "s" | "e" | "w" | "nw" | "ne" | "sw" | "se";

/** Dragging this close to a note's edge scrolls it, up to EDGE_MAX px a frame. */
const EDGE = 36;
const EDGE_MAX = 24;

/** Positive size (a drag can go either way), at least MIN. */
function normRect(r: Rect): Rect {
  let { x, y, w, h } = r;
  if (w < 0) {
    x += w;
    w = -w;
  }
  if (h < 0) {
    y += h;
    h = -h;
  }
  return { x, y, w: Math.max(MIN, w), h: Math.max(MIN, h) };
}

/** Kept inside the window (a frame that is not on a note). */
function clampToWindow(r: Rect): Rect {
  const W = window.innerWidth;
  const H = window.innerHeight;
  const x = Math.max(0, Math.min(r.x, W - MIN));
  const y = Math.max(0, Math.min(r.y, H - MIN));
  return { x, y, w: Math.max(MIN, Math.min(r.w, W - x)), h: Math.max(MIN, Math.min(r.h, H - y)) };
}

/** A note-unit rect on screen now. */
function screenRect(view: NoteView, r: Rect): Rect {
  const a = view.toScreen(r.x, r.y);
  const b = view.toScreen(r.x + r.w, r.y + r.h);
  return { x: a.x, y: a.y, w: b.x - a.x, h: b.y - a.y };
}

/** `r` cut to `clip` and the window, or null when none of it shows. */
function cutTo(r: Rect, clip: DOMRect): Rect | null {
  const x1 = Math.max(r.x, clip.left, 0);
  const y1 = Math.max(r.y, clip.top, 0);
  const x2 = Math.min(r.x + r.w, clip.right, window.innerWidth);
  const y2 = Math.min(r.y + r.h, clip.bottom, window.innerHeight);
  return x2 - x1 >= 2 && y2 - y1 >= 2 ? { x: x1, y: y1, w: x2 - x1, h: y2 - y1 } : null;
}

/** Send a wheel to `target` as if it came from the user; when nothing handles it (a page
 *  view, a list), scroll the nearest scrolling box, as the wheel would. */
function wheelInto(target: Element, e: WheelEventInit & { clientX?: number; clientY?: number }) {
  const fwd = new WheelEvent("wheel", { bubbles: true, cancelable: true, composed: true, deltaMode: 0, ...e });
  if (!target.dispatchEvent(fwd) || isMod(fwd)) return;
  const dx = fwd.deltaX;
  const dy = fwd.deltaY;
  for (let s: Element | null = target; s && s !== document.body; s = s.parentElement) {
    const st = getComputedStyle(s);
    const scrolls = (o: string) => o === "auto" || o === "scroll";
    if ((scrolls(st.overflowY) && s.scrollHeight > s.clientHeight + 1) || (scrolls(st.overflowX) && s.scrollWidth > s.clientWidth + 1)) {
      const k = fwd.deltaMode === 1 ? 33 : fwd.deltaMode === 2 ? s.clientHeight : 1;
      s.scrollBy({ top: (fwd.shiftKey ? 0 : dy) * k, left: (fwd.shiftKey ? dy : dx) * k });
      return;
    }
  }
}

/** The dim layer with the selection cut out. One window-sized layer, whatever the frame's size,
 *  so a frame zoomed far past the window never makes a huge painted shadow. */
function dimHole(r: Rect): string {
  const W = window.innerWidth;
  const H = window.innerHeight;
  const x1 = Math.max(0, Math.min(W, r.x));
  const y1 = Math.max(0, Math.min(H, r.y));
  const x2 = Math.max(0, Math.min(W, r.x + r.w));
  const y2 = Math.max(0, Math.min(H, r.y + r.h));
  return `polygon(evenodd, 0 0, ${W}px 0, ${W}px ${H}px, 0 ${H}px, 0 0, ${x1}px ${y1}px, ${x2}px ${y1}px, ${x2}px ${y2}px, ${x1}px ${y2}px, ${x1}px ${y1}px)`;
}

/**
 * Firefox-style area capture: drag a rectangle, adjust grips, then Explain / Solve / Verify.
 * Captures the physical screen under the selection (what's visually on the display).
 */
export function AnalyzeOverlay({
  onCancel,
  onCapture,
  mode = "capture",
  onSelectArea,
}: {
  onCancel: () => void;
  onCapture?: (result: AnalyzeResult) => void;
  mode?: "capture" | "selectArea";
  onSelectArea?: (rect: AnalyzeRect, area: NoteArea | null) => void;
}) {
  const [rect, setRect] = useState<Rect | null>(null);
  const rectRef = useRef(rect);
  rectRef.current = rect;
  /**
   * What the frame is pinned to, and the frame in its units: a canvas (note units, so pan
   * and zoom move the frame with the ink) or a scrolling box such as a page view (content
   * pixels). Null off both: the frame stays on the screen. It is drawn inside the view.
   */
  const viewRef = useRef<NoteView | null>(null);
  const areaRef = useRef<NoteArea | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);
  const [err, setErr] = useState("");
  /**
   * The drag in progress. Over a note its start and the frame it adjusts are kept in note
   * units, so scrolling or zooming during the drag extends the frame instead of carrying it.
   */
  const dragAt = useRef<{
    kind: Drag;
    view: NoteView | null;
    /** Pointer start: note units with a view, else screen. */
    start: { x: number; y: number };
    /** The frame when the drag began, in the same units. */
    base: Rect;
    pointer: { x: number; y: number; type: string };
    /** A new frame not yet dragged far enough: a click or pen tap keeps the old frame. */
    armed: boolean;
  } | null>(null);
  const overlayRef = useRef<HTMLDivElement>(null);
  const actionsRef = useRef<HTMLDivElement>(null);
  const actSideRef = useRef<"below" | "above" | "inside">("below");
  const smallRef = useRef(false);

  /** The view a frame starting at a screen point pins to (see viewRef). */
  const viewAt = (x: number, y: number): NoteView | null => {
    const v = noteViewAt(x, y);
    if (v?.movable) return v;
    return scrollViewAt(under(x, y)) ?? v;
  };

  /** The frame as an area of the note, for the capture and the card; null off a note. */
  const noteArea = (): NoteArea | null => {
    const a = areaRef.current;
    if (a?.key) return a;
    const r = rectRef.current;
    const vis = r && visiblePart(r, viewRef.current?.clip() ?? null);
    return vis ? noteAreaAt(vis) : null;
  };

  /** Show the frame `r` (screen) and remember it in the units of `view`. */
  const place = (r: Rect, view: NoteView | null) => {
    const next = view ? normRect(r) : clampToWindow(normRect(r));
    setRect(next);
    viewRef.current = view;
    if (view) {
      const p = view.toNote(next.x, next.y);
      const q = view.toNote(next.x + next.w, next.y + next.h);
      areaRef.current = { key: view.key, x: p.x, y: p.y, w: q.x - p.x, h: q.y - p.y };
    } else areaRef.current = null;
  };

  const updateDrag = () => {
    const d = dragAt.current;
    if (!d) return;
    const { view, kind, pointer: p } = d;
    const s = view ? view.toScreen(d.start.x, d.start.y) : d.start;
    const base = view ? screenRect(view, d.base) : d.base;
    if (kind === "new") {
      if (d.armed) {
        if (Math.hypot(p.x - s.x, p.y - s.y) < (p.type === "mouse" ? 4 : 8)) return;
        d.armed = false;
      }
      place({ x: s.x, y: s.y, w: p.x - s.x, h: p.y - s.y }, view);
      return;
    }
    const dx = p.x - s.x;
    const dy = p.y - s.y;
    let { x, y, w, h } = base;
    if (kind === "move") {
      x += dx;
      y += dy;
    } else {
      if (kind.includes("e")) w += dx;
      if (kind.includes("s")) h += dy;
      if (kind.includes("w")) {
        x += dx;
        w -= dx;
      }
      if (kind.includes("n")) {
        y += dy;
        h -= dy;
      }
    }
    place({ x, y, w, h }, view);
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onCancel();
      } else if (e.key === "Enter" && mode === "selectArea" && onSelectArea && rectRef.current) {
        if (rectRef.current.w >= MIN && rectRef.current.h >= MIN) {
          e.preventDefault();
          onSelectArea(rectRef.current, noteArea());
        }
      } else if (e.key.startsWith("Arrow") && rectRef.current && !dragAt.current && !busyRef.current) {
        // Arrows move the frame; with Alt they grow or shrink it from the right/bottom edge. Shift: 10 px.
        e.preventDefault();
        const d = e.shiftKey ? 10 : 1;
        const dx = e.key === "ArrowLeft" ? -d : e.key === "ArrowRight" ? d : 0;
        const dy = e.key === "ArrowUp" ? -d : e.key === "ArrowDown" ? d : 0;
        const r = rectRef.current;
        placeRef.current(e.altKey ? { ...r, w: r.w + dx, h: r.h + dy } : { ...r, x: r.x + dx, y: r.y + dy }, viewRef.current);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onCancel, mode, onSelectArea]);
  const placeRef = useRef(place);
  placeRef.current = place;

  /** What is under the overlay at a point: the note the wheel and pan drags go to. */
  const under = (x: number, y: number): Element | null => {
    const el = overlayRef.current;
    if (!el) return null;
    el.style.pointerEvents = "none";
    const hit = document.elementFromPoint(x, y);
    el.style.pointerEvents = "";
    return hit;
  };

  useEffect(() => {
    document.body.classList.add("analyzing");
    return () => document.body.classList.remove("analyzing");
  }, []);

  // The wheel moves and zooms the note underneath, so the area can be framed before, during or after selecting.
  useEffect(() => {
    const el = overlayRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if ((e.target as Element | null)?.closest?.(".analyze-actions") && !isMod(e)) return;
      e.preventDefault();
      const t = under(e.clientX, e.clientY);
      if (!t) return;
      wheelInto(t, {
        clientX: e.clientX,
        clientY: e.clientY,
        screenX: e.screenX,
        screenY: e.screenY,
        deltaX: e.deltaX,
        deltaY: e.deltaY,
        deltaZ: e.deltaZ,
        deltaMode: e.deltaMode,
        ctrlKey: e.ctrlKey,
        shiftKey: e.shiftKey,
        altKey: e.altKey,
        metaKey: e.metaKey,
        buttons: e.buttons,
      });
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, []);

  // Dragging near the edge of the note scrolls it, faster the further out the pointer is.
  useEffect(() => {
    if (!drag) return;
    let raf = 0;
    const tick = () => {
      raf = requestAnimationFrame(tick);
      const d = dragAt.current;
      if (!d?.view || d.armed) return;
      const c = d.view.clip();
      const { x, y } = d.pointer;
      const v = (dist: number) => Math.min(EDGE_MAX, (EDGE_MAX / 2) * ((EDGE - dist) / EDGE));
      const vx = x < c.left + EDGE ? -v(x - c.left) : x > c.right - EDGE ? v(c.right - x) : 0;
      const vy = y < c.top + EDGE ? -v(y - c.top) : y > c.bottom - EDGE ? v(c.bottom - y) : 0;
      if (vx || vy) {
        wheelInto(d.view.el, { clientX: (c.left + c.right) / 2, clientY: (c.top + c.bottom) / 2, deltaX: vx, deltaY: vy });
      }
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [drag]);

  /** Right or middle drag pans the note under the overlay. It goes to the note as a middle-button
   *  press, which pans whatever tool is on; the note then holds the pointer until release. */
  const panUnder = (e: PointerEvent) => {
    const t = under(e.clientX, e.clientY);
    if (!t) return;
    t.dispatchEvent(
      new PointerEvent("pointerdown", {
        bubbles: true,
        cancelable: true,
        composed: true,
        pointerId: e.pointerId,
        pointerType: e.pointerType,
        isPrimary: e.isPrimary,
        clientX: e.clientX,
        clientY: e.clientY,
        screenX: e.screenX,
        screenY: e.screenY,
        button: 1,
        buttons: 4,
      }),
    );
  };

  // Objects selected on the note when Analyze opens: start with a frame around them.
  useLayoutEffect(() => {
    if (mode !== "capture") return;
    const a = selectedNoteArea();
    const at = a && screenOf(a);
    const vis = a && at && visiblePart(at.rect, at.clip);
    if (!a || !at || !vis) return;
    const v = noteViewOf(a);
    if (v?.movable) {
      viewRef.current = v;
      areaRef.current = a;
      setRect(at.rect);
    } else place(at.rect, viewAt(vis.x + vis.w / 2, vis.y + vis.h / 2));
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once, on open
  }, []);

  // The frame stays on the note while it pans, zooms or scrolls; a drag keeps extending from
  // where it started. A capture zooms the view in and back; the frame waits for it.
  const sync = () => {
    if (busyRef.current) return;
    if (dragAt.current) {
      updateDrag();
      return;
    }
    const a = areaRef.current;
    const v = viewRef.current;
    if (!a || !v) return;
    if (v.el.isConnected) setRect(screenRect(v, a));
    else {
      // The view went away (the note re-rendered): find the note again.
      const at = a.key ? screenOf(a) : null;
      if (at) setRect(at.rect);
      viewRef.current = a.key ? noteViewOf(a) : null;
      if (!viewRef.current) areaRef.current = null;
    }
  };
  const syncRef = useRef(sync);
  syncRef.current = sync;
  // Rendered in the same frame the note moved in, so the frame never trails the ink while zooming.
  useLayoutEffect(() => subscribeCanvas(() => flushSync(() => syncRef.current())), []);

  const beginDrag = (e: React.PointerEvent, kind: Drag) => {
    if (e.button !== 0 || busyRef.current) return;
    if (kind !== "new" && !rectRef.current) return;
    e.preventDefault();
    e.stopPropagation();
    overlayRef.current?.setPointerCapture(e.pointerId);
    const area = areaRef.current;
    const view = kind === "new" ? viewAt(e.clientX, e.clientY) : area ? viewRef.current : null;
    const start = view ? view.toNote(e.clientX, e.clientY) : { x: e.clientX, y: e.clientY };
    const base: Rect =
      kind === "new" ? { x: 0, y: 0, w: 0, h: 0 } : view && area ? { x: area.x, y: area.y, w: area.w, h: area.h } : { ...rectRef.current! };
    dragAt.current = { kind, view, start, base, pointer: { x: e.clientX, y: e.clientY, type: e.pointerType }, armed: kind === "new" };
    setDrag(kind);
    setErr("");
  };

  const onPointerDown = (e: React.PointerEvent) => {
    if ((e.button === 1 || e.button === 2) && !busy && !drag) {
      e.preventDefault();
      panUnder(e.nativeEvent);
      return;
    }
    if ((e.target as HTMLElement).closest(".analyze-actions, .analyze-hint")) return;
    beginDrag(e, "new");
  };

  const onPointerMove = (e: React.PointerEvent) => {
    const d = dragAt.current;
    if (!d) return;
    d.pointer = { x: e.clientX, y: e.clientY, type: e.pointerType };
    updateDrag();
  };

  const onPointerUp = () => {
    dragAt.current = null;
    setDrag(null);
  };

  // The model that answers; click or scroll the logo to switch. It is the app-wide default.
  const [host, setHost] = useState<ChatHost>(defaultHost);
  const wheelAt = useRef(0);
  const stepHost = (d: number) => {
    const order: ChatHost[] = ["claude", "chatgpt", "gemini"];
    const next = order[(order.indexOf(host) + d + order.length) % order.length];
    setHost(next);
    setDefaultHost(next);
  };

  const run = async (action: AnalyzeAction | "custom") => {
    if (!rect || rect.w < MIN || rect.h < MIN || busy || !onCapture) return;
    // Over a note the area is rendered from the note (zoomed in, then the view goes back);
    // elsewhere the part of the frame inside the window is captured from the screen.
    const area = noteArea();
    const shotRect = visiblePart(rect, viewRef.current?.clip() ?? null) ?? rect;
    busyRef.current = true;
    setBusy(true);
    setErr("");
    try {
      const shot = await captureArea(shotRect, [overlayRef.current], area);
      const at = area ? liveScreenOf(area) : null;
      onCapture({ action, ...shot, rect: at ? at.rect : { ...shotRect }, area });
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
      busyRef.current = false;
      setBusy(false);
      syncRef.current();
    }
  };

  const ready = !!rect && rect.w >= MIN && rect.h >= MIN && !drag;
  // Drawn inside its note view (never over the bars around it) and the window. Sides cut
  // off there show no border or grips; the area itself still reaches past them.
  const clip = viewRef.current?.clip() ?? new DOMRect(0, 0, window.innerWidth, window.innerHeight);
  const shown = rect && cutTo(rect, clip);
  const cut = shown
    ? {
        n: shown.y > rect.y + 0.5,
        s: shown.y + shown.h < rect.y + rect.h - 0.5,
        w: shown.x > rect.x + 0.5,
        e: shown.x + shown.w < rect.x + rect.w - 0.5,
      }
    : null;
  // Side grips hide on a small frame. The two thresholds keep them from flickering while zooming.
  const side = shown ? Math.min(shown.w, shown.h) : 0;
  const small = !!shown && side < (smallRef.current ? 104 : 90);
  smallRef.current = small;

  // The buttons sit under the frame, above it, or inside it, and always within the window.
  // They keep their side while it still fits, so zooming doesn't make them jump around.
  const [actW, setActW] = useState(0);
  useLayoutEffect(() => {
    const w = actionsRef.current?.offsetWidth ?? 0;
    if (w && w !== actW) setActW(w);
  });
  let actions: { left: number; top: number } | null = null;
  if (shown && ready) {
    const H = 38;
    const gap = 10;
    const tops = {
      below: shown.y + shown.h + gap,
      above: shown.y - gap - H,
      inside: Math.max(shown.y + 8, shown.y + shown.h - H - 12),
    };
    const fits = {
      below: tops.below + H <= Math.min(window.innerHeight, clip.bottom) - 4,
      above: tops.above >= Math.max(0, clip.top) + 4,
      inside: true,
    };
    const prev = actSideRef.current;
    const at = prev !== "inside" && fits[prev] ? prev : fits.below ? "below" : fits.above ? "above" : "inside";
    actSideRef.current = at;
    const left = Math.min(Math.max(8, shown.x + shown.w / 2 - actW / 2), window.innerWidth - actW - 8);
    actions = { left, top: tops[at] };
  }

  return (
    <div
      ref={overlayRef}
      className={`analyze-overlay${drag ? " dragging" : ""}`}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onMouseDown={(e) => {
        if (e.button === 1) e.preventDefault();
      }}
      onContextMenu={(e) => e.preventDefault()}
    >
      <div className="analyze-dim" style={shown ? { clipPath: dimHole(shown) } : undefined} />
      <div className="analyze-hint">
        {messages.analyzeHint}
        <button
          type="button"
          className="btn icon"
          title="Cancel"
          onPointerDown={(e) => e.stopPropagation()}
          onClick={onCancel}
        >
          <IcClose size={14} />
        </button>
      </div>
      {rect && shown && cut && (
        <div
          className={`analyze-sel${small ? " small" : ""}${(Object.keys(cut) as (keyof typeof cut)[]).filter((k) => cut[k]).map((k) => ` cut-${k}`).join("")}`}
          style={{ left: shown.x, top: shown.y, width: shown.w, height: shown.h }}
          onPointerDown={(e) => beginDrag(e, "move")}
        >
          {(["n", "s", "e", "w"] as const).map((g) =>
            cut[g] ? null : <div key={`edge-${g}`} className={`analyze-edge ${g}`} onPointerDown={(e) => beginDrag(e, g)} />,
          )}
          {(["nw", "ne", "sw", "se", "n", "s", "e", "w"] as const).map((g) =>
            [...g].some((k) => cut[k as keyof typeof cut]) || (small && g.length === 1) ? null : (
              <div key={g} className={`analyze-grip ${g}`} onPointerDown={(e) => beginDrag(e, g)} />
            ),
          )}
        </div>
      )}
      {actions && (
        <div
          ref={actionsRef}
          className="analyze-actions"
          style={{ left: actions.left, top: actions.top, visibility: actW ? undefined : "hidden" }}
          onPointerDown={(e) => e.stopPropagation()}
        >
          {mode === "selectArea" ? (
            <>
              <button
                type="button"
                className="btn analyze-act"
                onClick={() => {
                  if (rect && onSelectArea) onSelectArea(rect, noteArea());
                }}
              >
                <IcScan size={14} />
                Change area
              </button>
              <span className="analyze-sep" aria-hidden="true" />
              <button
                type="button"
                className="btn analyze-close"
                onClick={onCancel}
                title="Cancel (Esc)"
                aria-label="Cancel"
              >
                <IcClose size={14} />
                Cancel
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                className="btn analyze-host"
                disabled={busy}
                title={`${CHAT_NAME[host]} answers. Click or scroll to switch.`}
                aria-label={`Model: ${CHAT_NAME[host]}`}
                onClick={() => stepHost(1)}
                onWheel={(e) => {
                  const now = performance.now();
                  if (now - wheelAt.current < 140 || !e.deltaY) return;
                  wheelAt.current = now;
                  stepHost(e.deltaY > 0 ? 1 : -1);
                }}
              >
                <HostLogo host={host} size={15} />
              </button>
              {(["explain", "solve", "factcheck"] as const).map((a) => (
                <button key={a} type="button" className="btn analyze-act" disabled={busy} onClick={() => void run(a)}>
                  <AnalyzeIcon action={a} />
                  {analyzeLabel(a)}
                </button>
              ))}
              <button
                type="button"
                className="btn analyze-act"
                disabled={busy}
                title="Attach this area and write your own question"
                onClick={() => void run("custom")}
              >
                <IcAsk size={14} />
                Custom
              </button>
              <span className="analyze-sep" aria-hidden="true" />
              <button
                type="button"
                className="btn analyze-close"
                onClick={onCancel}
                title="Close (Esc)"
                aria-label="Close"
              >
                <IcClose size={14} />
                Close
              </button>
            </>
          )}
        </div>
      )}
      {err && <div className="analyze-err">{err}</div>}
      {busy && <div className="analyze-busy">Capturing…</div>}
    </div>
  );
}
