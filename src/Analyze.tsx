import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { api } from "./api";
import { NoteArea, noteAreaAt, screenOf, subscribeCanvas } from "./canvasAnchor";
import { capturePaintedArea } from "./pageCapture";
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
  return PROMPT[action];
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
        175,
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
  const els = hide.filter((el): el is HTMLElement => !!el);
  const prev = els.map((el) => el.style.visibility);
  els.forEach((el) => (el.style.visibility = "hidden"));
  let pngB64: string;
  try {
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    // CSS pixels → physical via devicePixelRatio.
    const dpr = window.devicePixelRatio || 1;
    if (IS_MAC) {
      // macOS: no desktop capture (that needs Screen Recording access). WebKit paints this
      // part of the window's page instead, at the screen's resolution.
      pngB64 = await api.captureViewRegion(rect.x, rect.y, rect.w, rect.h, dpr);
    } else {
      const sx = Math.round((window.screenX + rect.x) * dpr);
      const sy = Math.round((window.screenY + rect.y) * dpr);
      const sw = Math.max(1, Math.round(rect.w * dpr));
      const sh = Math.max(1, Math.round(rect.h * dpr));
      pngB64 = await api.captureScreenRegion(sx, sy, sw, sh);
    }
  } finally {
    els.forEach((el, i) => (el.style.visibility = prev[i] ?? ""));
  }
  const filePath = await api.stageAnalyzePng(pngB64);
  return { pngB64, filePath, previewUrl: `data:image/png;base64,${pngB64}` };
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
  onSelectArea?: (rect: AnalyzeRect) => void;
}) {
  const [rect, setRect] = useState<Rect | null>(null);
  const rectRef = useRef(rect);
  rectRef.current = rect;
  /** Selection in note units; kept so zoom/pan move the frame with the ink. */
  const areaRef = useRef<NoteArea | null>(null);
  const [drag, setDrag] = useState<"new" | "move" | "n" | "s" | "e" | "w" | "nw" | "ne" | "sw" | "se" | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");
  const origin = useRef<{ x: number; y: number; rect: Rect } | null>(null);
  const overlayRef = useRef<HTMLDivElement>(null);
  const dragRef = useRef(drag);
  dragRef.current = drag;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onCancel();
      } else if (e.key === "Enter" && mode === "selectArea" && onSelectArea && rectRef.current) {
        if (rectRef.current.w >= MIN && rectRef.current.h >= MIN) {
          e.preventDefault();
          onSelectArea(rectRef.current);
        }
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onCancel, mode, onSelectArea]);

  /** What is under the overlay at a point: the note the wheel and pan drags go to. */
  const under = (x: number, y: number): Element | null => {
    const el = overlayRef.current;
    if (!el) return null;
    el.style.pointerEvents = "none";
    const hit = document.elementFromPoint(x, y);
    el.style.pointerEvents = "";
    return hit;
  };

  // The wheel moves and zooms the note underneath, so the area can be framed before or after selecting.
  useEffect(() => {
    document.body.classList.add("analyzing");
    return () => document.body.classList.remove("analyzing");
  }, []);

  useEffect(() => {
    const el = overlayRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if ((e.target as Element | null)?.closest?.(".analyze-actions") && !isMod(e)) return;
      e.preventDefault();
      const t = under(e.clientX, e.clientY);
      if (!t) return;
      const fwd = new WheelEvent("wheel", {
        bubbles: true,
        cancelable: true,
        composed: true,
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
      if (!t.dispatchEvent(fwd) || isMod(e)) return;
      // Nothing took it (a page view, a list): scroll what is under the pointer, as the wheel would.
      for (let s: Element | null = t; s && s !== document.body; s = s.parentElement) {
        const o = getComputedStyle(s).overflowY;
        if ((o === "auto" || o === "scroll") && s.scrollHeight > s.clientHeight + 1) {
          const k = e.deltaMode === 1 ? 33 : e.deltaMode === 2 ? s.clientHeight : 1;
          s.scrollBy({ top: (e.shiftKey ? 0 : e.deltaY) * k, left: (e.shiftKey ? e.deltaY : e.deltaX) * k });
          return;
        }
      }
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, []);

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

  const clampRect = (r: Rect): Rect => {
    const maxW = window.innerWidth;
    const maxH = window.innerHeight;
    let { x, y, w, h } = r;
    if (w < 0) {
      x += w;
      w = -w;
    }
    if (h < 0) {
      y += h;
      h = -h;
    }
    x = Math.max(0, Math.min(x, maxW - MIN));
    y = Math.max(0, Math.min(y, maxH - MIN));
    w = Math.max(MIN, Math.min(w, maxW - x));
    h = Math.max(MIN, Math.min(h, maxH - y));
    return { x, y, w, h };
  };

  /** Screen rect plus a note-space anchor when the selection sits on a canvas. */
  const putRect = (r: Rect, clamp = true) => {
    const next = clamp ? clampRect(r) : r;
    setRect(next);
    areaRef.current = next.w >= MIN && next.h >= MIN ? noteAreaAt(next) : null;
  };

  // While idle, keep the frame glued to the note (same idea as pinned QuickAsk cards).
  useLayoutEffect(() => {
    const sync = () => {
      if (dragRef.current) return;
      const a = areaRef.current;
      if (!a) return;
      const at = screenOf(a);
      if (!at) return;
      setRect(at.rect);
    };
    sync();
    return subscribeCanvas(sync);
  }, []);

  const onPointerDown = (e: React.PointerEvent) => {
    if ((e.button === 1 || e.button === 2) && !busy && !drag) {
      e.preventDefault();
      panUnder(e.nativeEvent);
      return;
    }
    if (e.button !== 0 || busy) return;
    const t = e.target as HTMLElement;
    if (t.closest(".analyze-actions, .analyze-grip, .analyze-hint")) return;
    e.preventDefault();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    const start = { x: e.clientX, y: e.clientY };
    origin.current = { x: start.x, y: start.y, rect: { x: start.x, y: start.y, w: 0, h: 0 } };
    setDrag("new");
    areaRef.current = null;
    setRect({ x: start.x, y: start.y, w: 0, h: 0 });
    setErr("");
  };

  const onPointerMove = (e: React.PointerEvent) => {
    if (!drag || !origin.current) return;
    const o = origin.current;
    if (drag === "new") {
      putRect({ x: o.x, y: o.y, w: e.clientX - o.x, h: e.clientY - o.y });
      return;
    }
    if (drag === "move") {
      const dx = e.clientX - o.x;
      const dy = e.clientY - o.y;
      putRect({ ...o.rect, x: o.rect.x + dx, y: o.rect.y + dy });
      return;
    }
    let { x, y, w, h } = o.rect;
    const dx = e.clientX - o.x;
    const dy = e.clientY - o.y;
    if (drag.includes("e")) w = o.rect.w + dx;
    if (drag.includes("s")) h = o.rect.h + dy;
    if (drag.includes("w")) {
      x = o.rect.x + dx;
      w = o.rect.w - dx;
    }
    if (drag.includes("n")) {
      y = o.rect.y + dy;
      h = o.rect.h - dy;
    }
    putRect({ x, y, w, h });
  };

  const onPointerUp = () => {
    setDrag(null);
    origin.current = null;
  };

  const beginAdjust = (e: React.PointerEvent, mode: NonNullable<typeof drag>) => {
    if (!rect || e.button !== 0 || busy) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    origin.current = { x: e.clientX, y: e.clientY, rect: { ...rect } };
    setDrag(mode);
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
    setBusy(true);
    setErr("");
    try {
      // Hide the overlay chrome so it isn't in the shot, then capture the desktop under the selection.
      const shot = await captureArea(rect, [overlayRef.current]);
      onCapture({ action, ...shot, rect: { ...rect } });
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
      setBusy(false);
    }
  };

  const ready = !!rect && rect.w >= MIN && rect.h >= MIN && !drag;

  return (
    <div
      ref={overlayRef}
      className="analyze-overlay"
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onMouseDown={(e) => {
        if (e.button === 1) e.preventDefault();
      }}
      onContextMenu={(e) => e.preventDefault()}
    >
      {!rect && <div className="analyze-dim" />}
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
      {rect && (
        <div
          className="analyze-sel"
          style={{ left: rect.x, top: rect.y, width: rect.w, height: rect.h }}
          onPointerDown={(e) => beginAdjust(e, "move")}
        >
          {(["n", "s", "e", "w", "nw", "ne", "sw", "se"] as const).map((g) => (
            <div key={g} className={`analyze-grip ${g}`} onPointerDown={(e) => beginAdjust(e, g)} />
          ))}
          {ready && (
            <div
              className={`analyze-actions${rect.y + rect.h + 54 > window.innerHeight ? (rect.y < 54 ? " inside" : " above") : ""}`}
              onPointerDown={(e) => e.stopPropagation()}
            >
              {mode === "selectArea" ? (
                <>
                  <button
                    type="button"
                    className="btn analyze-act"
                    onClick={() => {
                      if (rect && onSelectArea) onSelectArea(rect);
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
        </div>
      )}
      {err && <div className="analyze-err">{err}</div>}
      {busy && <div className="analyze-busy">Capturing…</div>}
    </div>
  );
}
