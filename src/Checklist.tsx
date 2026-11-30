import { useEffect, useLayoutEffect, useRef, useState } from "react";
import "@fontsource-variable/newsreader/opsz.css";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { api, Settings } from "./api";
import { messages } from "./copy/messages";
import { IcClose } from "./icons";
import { keyLabel } from "./platform";

/** One row: a task with a checkbox, or a plain note line. */
type Item = { id: string; text: string; done: boolean; note?: boolean };

const newItemId = () => Math.random().toString(36).slice(2, 10);

function parseList(raw: string): Item[] {
  try {
    const v = JSON.parse(raw) as { items?: unknown };
    if (!Array.isArray(v.items)) return [];
    return v.items
      .filter((i): i is Item => !!i && typeof (i as Item).id === "string" && typeof (i as Item).text === "string")
      .map((i) => ({ id: i.id, text: i.text, done: !!i.done, ...(i.note ? { note: true } : {}) }));
  } catch {
    return [];
  }
}

function moveItem(list: Item[], from: number, to: number): Item[] {
  if (from === to || from < 0 || to < 0 || to >= list.length) return list;
  const next = list.slice();
  const [it] = next.splice(from, 1);
  next.splice(to, 0, it);
  return next;
}

const Tick = () => (
  <svg viewBox="0 0 20 20" width="20" height="20" aria-hidden>
    <circle className="cl-ring" cx="10" cy="10" r="8.6" />
    <path className="cl-tick" d="M6.2 10.4 8.8 13l5-5.6" />
  </svg>
);

const Grip = () => (
  <svg viewBox="0 0 10 16" width="10" height="16" aria-hidden>
    {[3, 8, 13].map((y) => (
      <g key={y}>
        <circle cx="3" cy={y} r="1.15" />
        <circle cx="7" cy={y} r="1.15" />
      </g>
    ))}
  </svg>
);

/** An eraser pass across a row: slanted up-down strokes from right to left, a little different each time. */
function scribblePath(w: number, h: number): string {
  let x = w - 4;
  let top = Math.random() < 0.5;
  const pts = [`M${x.toFixed(1)} ${(h * (top ? 0.8 : 0.2)).toFixed(1)}`];
  while (x > -4) {
    x -= 8 + Math.random() * 6;
    const y = h * (top ? 0.12 + Math.random() * 0.1 : 0.78 + Math.random() * 0.1);
    pts.push(`L${x.toFixed(1)} ${y.toFixed(1)}`);
    top = !top;
  }
  return pts.join(" ");
}

const ERASE_MS = 520;
const POS_KEY = "pl.checklist.pos";

type PanelPos = { left: number; top: number };

function clampPanelPos(left: number, top: number, el: HTMLElement): PanelPos {
  const margin = 8;
  const w = el.offsetWidth || 320;
  const h = el.offsetHeight || 200;
  // A docked pane is a native page that would hide the panel: stay left of it.
  const askW = parseFloat(getComputedStyle(el).getPropertyValue("--ask-w")) || 0;
  return {
    left: Math.max(margin, Math.min(left, window.innerWidth - askW - w - margin)),
    top: Math.max(margin, Math.min(top, window.innerHeight - h - margin)),
  };
}

/** App-wide checklist under the top-right tools. Saved as Markdown (Settings → Files picks the path). */
export function ChecklistPanel({ onClose }: { onClose: () => void }) {
  const [items, setItems] = useState<Item[] | null>(null);
  const [draft, setDraft] = useState("");
  const [err, setErr] = useState("");
  const [dragId, setDragId] = useState<string | null>(null);
  const [erasing, setErasing] = useState<Record<string, { d: string; w: number; h: number; left: number; top: number }>>({});
  // Always open at the default location under the checklist button.
  const [panelPos, setPanelPos] = useState<PanelPos | null>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    try {
      localStorage.removeItem(POS_KEY);
    } catch {
      /* ignore */
    }
  }, []);
  const addRef = useRef<HTMLInputElement>(null);
  const rowEls = useRef(new Map<string, HTMLDivElement>());
  const latest = useRef<Item[] | null>(null);
  const saveTimer = useRef(0);

  const flush = () => {
    window.clearTimeout(saveTimer.current);
    saveTimer.current = 0;
    const list = latest.current;
    if (!list) return;
    api
      .checklistSave(JSON.stringify({ version: 1, items: list }, null, 2))
      .then(() => setErr(""))
      .catch(() => setErr(messages.checklistSaveFailed));
  };
  const flushRef = useRef(flush);
  flushRef.current = flush;

  useEffect(() => {
    let alive = true;
    api
      .checklistLoad()
      .then((raw) => {
        if (!alive) return;
        const list = parseList(raw);
        latest.current = list;
        setItems(list);
      })
      .catch(() => alive && setItems([]));
    const onSettings = () => {
      // Path may have changed. Load the new file; if it is empty and we still have
      // items open, keep them and write them to the new path so nothing is lost.
      window.clearTimeout(saveTimer.current);
      saveTimer.current = 0;
      const kept = latest.current;
      api
        .checklistLoad()
        .then((raw) => {
          if (!alive) return;
          const list = parseList(raw);
          if (list.length === 0 && kept && kept.length > 0) {
            latest.current = kept;
            setItems(kept);
            flushRef.current();
          } else {
            latest.current = list;
            setItems(list);
          }
        })
        .catch(() => alive && setItems([]));
    };
    window.addEventListener("paperlike-settings-changed", onSettings);
    return () => {
      alive = false;
      window.removeEventListener("paperlike-settings-changed", onSettings);
    };
  }, []);
  // Closing the panel saves what is still waiting.
  useEffect(() => () => {
    if (saveTimer.current) flushRef.current();
  }, []);

  const change = (next: Item[]) => {
    setItems(next);
    latest.current = next;
    window.clearTimeout(saveTimer.current);
    saveTimer.current = window.setTimeout(() => flushRef.current(), 400);
  };
  const current = () => latest.current ?? items ?? [];

  // Stay open while panning or clicking the note; only Esc / the close control / the toolbar toggle dismiss it.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const add = (note: boolean) => {
    const text = draft.trim();
    if (!text || !items) return;
    change([...current(), { id: newItemId(), text, done: false, ...(note ? { note: true } : {}) }]);
    setDraft("");
  };
  const update = (id: string, patch: Partial<Item>) => change(current().map((x) => (x.id === id ? { ...x, ...patch } : x)));
  const drop = (id: string) => change(current().filter((x) => x.id !== id));
  /* Deleting erases only the text (zig-zag mask), then folds the row away. */
  const remove = (id: string) => {
    const el = rowEls.current.get(id);
    if (!el || erasing[id] || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return drop(id);
    const row = el.getBoundingClientRect();
    const ta = el.querySelector("textarea");
    const box = (ta ?? el).getBoundingClientRect();
    const w = Math.max(1, box.width);
    const h = Math.max(1, box.height);
    setErasing((m) => ({
      ...m,
      [id]: { d: scribblePath(w, h), w, h, left: box.left - row.left, top: box.top - row.top },
    }));
    window.setTimeout(() => {
      el.style.height = `${row.height}px`;
      el.classList.add("folding");
      requestAnimationFrame(() => (el.style.height = "0px"));
    }, ERASE_MS);
    window.setTimeout(() => {
      drop(id);
      setErasing((m) => {
        const { [id]: _gone, ...rest } = m;
        return rest;
      });
    }, ERASE_MS + 200);
  };
  const shift = (id: string, by: number) => {
    const list = current();
    const i = list.findIndex((x) => x.id === id);
    change(moveItem(list, i, i + by));
  };

  /* Drag the grip to reorder: the row follows the pointer, the others make room, the order is saved on drop. */
  const startDrag = (id: string, e: React.PointerEvent<HTMLButtonElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const list = current();
    const from = list.findIndex((x) => x.id === id);
    const dragged = rowEls.current.get(id);
    if (from < 0 || !dragged) return;
    const handle = e.currentTarget;
    handle.setPointerCapture(e.pointerId);
    (document.activeElement as HTMLElement | null)?.blur?.();
    const slots = list.map((x) => {
      const r = rowEls.current.get(x.id)?.getBoundingClientRect();
      return { id: x.id, mid: r ? r.top + r.height / 2 : 0 };
    });
    const start = dragged.getBoundingClientRect();
    const h = start.height;
    const startY = e.clientY;
    let to = from;
    setDragId(id);
    const move = (ev: PointerEvent) => {
      const dy = ev.clientY - startY;
      dragged.style.transform = `translateY(${dy}px)`;
      const center = start.top + h / 2 + dy;
      to = 0;
      slots.forEach((sl, i) => {
        if (i !== from && sl.mid < center) to++;
      });
      slots.forEach((sl, i) => {
        if (i === from) return;
        const el = rowEls.current.get(sl.id);
        if (!el) return;
        const off = i > from && i <= to ? -h : i < from && i >= to ? h : 0;
        el.style.transform = off ? `translateY(${off}px)` : "";
      });
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      rowEls.current.forEach((el) => {
        el.style.transition = "none";
        el.style.transform = "";
      });
      if (to !== from) change(moveItem(current(), from, to));
      setDragId(null);
      requestAnimationFrame(() =>
        requestAnimationFrame(() => rowEls.current.forEach((el) => (el.style.transition = ""))),
      );
      flushRef.current();
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  };

  const tasks = items?.filter((i) => !i.note) ?? [];
  const doneCount = tasks.filter((i) => i.done).length;
  const left = tasks.length - doneCount;

  // Opened under its button: take that spot as a fixed place at once, so the top bar (which clips
  // at its edges) never cuts it off, moved left of a docked pane if it would reach into it.
  useLayoutEffect(() => {
    const el = panelRef.current;
    if (!el || panelPos) return;
    const r = el.getBoundingClientRect();
    setPanelPos(clampPanelPos(r.left, r.top, el));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Keep a remembered spot on screen when the window is resized.
  useEffect(() => {
    const onResize = () => {
      const el = panelRef.current;
      if (!el || !panelPos) return;
      const next = clampPanelPos(panelPos.left, panelPos.top, el);
      if (next.left !== panelPos.left || next.top !== panelPos.top) {
        setPanelPos(next);
        localStorage.setItem(POS_KEY, JSON.stringify(next));
      }
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [panelPos]);

  /** Drag the grey header to move the panel; the spot is remembered. */
  const startPanelDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest("button")) return;
    const el = panelRef.current;
    if (!el) return;
    e.preventDefault();
    const start = el.getBoundingClientRect();
    const origin = panelPos ?? { left: start.left, top: start.top };
    // First drag: switch from under-the-button layout to a fixed screen spot.
    if (!panelPos) {
      const placed = clampPanelPos(start.left, start.top, el);
      setPanelPos(placed);
      localStorage.setItem(POS_KEY, JSON.stringify(placed));
    }
    const ox = e.clientX - origin.left;
    const oy = e.clientY - origin.top;
    el.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => {
      const next = clampPanelPos(ev.clientX - ox, ev.clientY - oy, el);
      setPanelPos(next);
    };
    const up = (ev: PointerEvent) => {
      el.releasePointerCapture(ev.pointerId);
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
      const next = clampPanelPos(ev.clientX - ox, ev.clientY - oy, el);
      setPanelPos(next);
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  };

  return (
    <div
      className={`checklist${dragId ? " is-dragging" : ""}${panelPos ? " is-placed" : ""}`}
      ref={panelRef}
      role="dialog"
      aria-label={messages.checklistTitle}
      style={panelPos ? { left: panelPos.left, top: panelPos.top } : undefined}
    >
      <svg className="checklist-mottle" aria-hidden>
        <filter id="cl-rough" x="-4%" y="-4%" width="108%" height="108%">
          <feTurbulence type="fractalNoise" baseFrequency="0.09" numOctaves="4" seed="4" result="t" />
          <feDisplacementMap in="SourceGraphic" in2="t" scale="5" xChannelSelector="R" yChannelSelector="G" />
        </filter>
        {/* Ink soaked into rag paper: a soft bleed around the letters and ink that is a little
            thinner in places, instead of jagged edges. */}
        <filter id="cl-ink" x="-2%" y="-10%" width="104%" height="120%">
          <feTurbulence type="fractalNoise" baseFrequency="0.35" numOctaves="2" seed="11" result="g" />
          <feDisplacementMap in="SourceGraphic" in2="g" scale="0.6" xChannelSelector="R" yChannelSelector="G" result="d" />
          <feGaussianBlur in="d" stdDeviation="0.45" result="bleed" />
          <feComponentTransfer in="bleed" result="halo">
            <feFuncA type="linear" slope="0.35" />
          </feComponentTransfer>
          <feMerge result="inked">
            <feMergeNode in="halo" />
            <feMergeNode in="d" />
          </feMerge>
          <feTurbulence type="fractalNoise" baseFrequency="0.06 0.12" numOctaves="2" seed="5" result="w" />
          <feComponentTransfer in="w" result="wear">
            <feFuncA type="linear" slope="0.5" intercept="0.68" />
          </feComponentTransfer>
          <feComposite in="inked" in2="wear" operator="in" />
        </filter>
      </svg>
      <div
        className="checklist-head"
        title="Drag to move"
        onPointerDown={startPanelDrag}
        ref={(el) => {
          // The paper starts under the header; its height depends on the title's wrap.
          if (el) el.parentElement?.style.setProperty("--cl-head", `${el.offsetHeight}px`);
        }}
      >
        <div className="checklist-titles">
          <span className="checklist-title">{messages.checklistTitle}</span>
          {items && tasks.length > 0 && <span className="checklist-count">{messages.checklistLeft(left)}</span>}
        </div>
        {doneCount > 0 && (
          <button
            type="button"
            className="checklist-clear"
            onClick={() => change(current().filter((i) => !(i.done && !i.note)))}
          >
            {messages.checklistClearDone(doneCount)}
          </button>
        )}
        <button type="button" className="checklist-close" title="Close (Esc)" aria-label="Close" onClick={onClose}>
          <IcClose size={13} />
        </button>
      </div>
      <div className="checklist-list">
        {items && !items.length && <p className="checklist-empty">{messages.checklistEmpty}</p>}
        {items?.map((it) => (
          <div
            key={it.id}
            ref={(el) => {
              if (el) rowEls.current.set(it.id, el);
              else rowEls.current.delete(it.id);
            }}
            className={`checklist-row${it.note ? " note" : ""}${it.done ? " done" : ""}${dragId === it.id ? " lifted" : ""}${erasing[it.id] ? " erasing" : ""}`}
          >
            {erasing[it.id] && (
              <svg
                className="checklist-erase"
                viewBox={`0 0 ${erasing[it.id].w} ${erasing[it.id].h}`}
                width={erasing[it.id].w}
                height={erasing[it.id].h}
                style={{ left: erasing[it.id].left, top: erasing[it.id].top }}
                aria-hidden
              >
                <defs>
                  <mask id={`cl-erase-${it.id}`} maskUnits="userSpaceOnUse" x={0} y={0} width={erasing[it.id].w} height={erasing[it.id].h}>
                    <rect width={erasing[it.id].w} height={erasing[it.id].h} fill="#fff" />
                    <path
                      className="checklist-erase-stroke"
                      d={erasing[it.id].d}
                      pathLength={1}
                      style={{ strokeWidth: Math.max(12, erasing[it.id].h * 0.7) }}
                    />
                  </mask>
                </defs>
              </svg>
            )}
            <button
              type="button"
              className="checklist-grip"
              title={keyLabel("Drag to reorder (Alt+↑/↓ while editing)")}
              aria-label="Reorder"
              onPointerDown={(e) => startDrag(it.id, e)}
            >
              <Grip />
            </button>
            {it.note ? (
              <span className="checklist-bullet" aria-hidden />
            ) : (
              <button
                type="button"
                role="checkbox"
                aria-checked={it.done}
                className="checklist-check"
                aria-label={it.done ? "Mark as not done" : "Mark as done"}
                onClick={() => update(it.id, { done: !it.done })}
              >
                <Tick />
              </button>
            )}
            <textarea
              rows={1}
              value={it.text}
              spellCheck={false}
              style={
                erasing[it.id]
                  ? { maskImage: `url(#cl-erase-${it.id})`, WebkitMaskImage: `url(#cl-erase-${it.id})` }
                  : undefined
              }
              onChange={(e) => update(it.id, { text: e.target.value })}
              onKeyDown={(e) => {
                if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
                  e.preventDefault();
                  const ta = e.currentTarget;
                  shift(it.id, e.key === "ArrowUp" ? -1 : 1);
                  requestAnimationFrame(() => ta.focus());
                  return;
                }
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  addRef.current?.focus();
                }
              }}
              onBlur={(e) => {
                if (!e.currentTarget.value.trim()) drop(it.id);
              }}
            />
            <button type="button" className="checklist-del" title="Delete" aria-label="Delete" onClick={() => remove(it.id)}>
              <IcClose size={11} />
            </button>
          </div>
        ))}
      </div>
      <form
        className="checklist-add"
        onSubmit={(e) => {
          e.preventDefault();
          add(false);
        }}
      >
        <button
          type="button"
          className="checklist-plus"
          title={messages.checklistAdd}
          aria-label={messages.checklistAdd}
          onClick={() => {
            if (draft.trim()) add(false);
            addRef.current?.focus();
          }}
        >
          +
        </button>
        <input
          ref={addRef}
          value={draft}
          autoFocus
          title={messages.checklistHint}
          placeholder={messages.checklistAdd}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && e.shiftKey) {
              e.preventDefault();
              add(true);
            }
          }}
        />
      </form>
      {(err || (draft && !items?.length)) && <div className={`checklist-hint${err ? " warn" : ""}`}>{err || messages.checklistHint}</div>}
    </div>
  );
}

/* ── Settings › Files ── */

export function ChecklistSettings({ settings, onSave }: { settings: Settings; onSave: (next: Settings) => Promise<void> }) {
  const path = (settings.checklist_path ?? "").trim();
  const pick = async () => {
    const picked = await saveDialog({
      defaultPath: path || "checklist.md",
      filters: [{ name: "Markdown", extensions: ["md"] }],
      title: messages.checklistFilePickTitle,
    }).catch(() => null);
    if (typeof picked !== "string" || !picked) return;
    const next = picked.toLowerCase().endsWith(".md") ? picked : `${picked}.md`;
    await onSave({ ...settings, checklist_path: next });
  };
  const useDefault = async () => {
    if (!path) return;
    await onSave({ ...settings, checklist_path: null });
  };
  return (
    <div className="checklist-file-box">
      <div className="git-sync-folder">
        <span className="git-sync-path" title={path || undefined}>
          {path || messages.checklistFileDefault}
        </span>
        <button className="btn outline" type="button" onClick={() => void pick()}>
          {path ? messages.checklistFileChange : messages.checklistFilePick}
        </button>
        {path ? (
          <button className="btn outline" type="button" onClick={() => void useDefault()}>
            {messages.checklistFileUseDefault}
          </button>
        ) : null}
      </div>
      <span className="settings-hint">{messages.checklistFileHint}</span>
    </div>
  );
}
