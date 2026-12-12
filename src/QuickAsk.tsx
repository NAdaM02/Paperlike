import { useCoverNative } from "./nativeCover";
import { memo, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, type SavedQuickCard } from "./api";
import { AnalyzeAction, AnalyzeIcon, analyzeLabel, AnalyzeMark, analyzePrompt, AnalyzeRect, areaOnScreen, captureArea, visiblePart } from "./Analyze";
import { NoteArea, screenOf, subscribeCanvas } from "./canvasAnchor";
import { FOLD_MARK_SIZE } from "./group";
import { noteText } from "./brief";
import { renderNoteArea, type AreaMap } from "./noteRender";
import { selectedNoteArea } from "./canvasAnchor";
import { askInBackground, CHAT_HOSTS, CHAT_NAME, ChatError, ChatHost, defaultHost, privateChats, setDefaultHost, setPrivateChats, subscribeDefaultHost } from "./chat";
import { ChecklistPanel } from "./Checklist";
import { ModelPicker } from "./ModelPicker";
import { toggleCalendar, useCalendarAvailable } from "./CalendarPane";
import { messages } from "./copy/messages";
import { bindings, CONTROLS_EVENT, formatChord } from "./controls";
import { dismiss, fail, finish, track } from "./activity";
import { ActivityIndicator } from "./ActivityIndicator";
import { StreamingAnswer, ThoughtsText, thinkingStep, TurnItem } from "./cards/AnswerView";
import { HostLogo, IcAnalyzeMarker, IcCalc, IcCalendar, IcCheck, IcChevron, IcChevronUp, IcClose, IcCopy, IcHistory, IcImage, IcIncognito, IcPin, IcScan, IcSend, IcSpark, IcStop, IcWide } from "./icons";
import { IS_MAC, isMod, keyLabel } from "./platform";

/** Added to the first message of a conversation; the chat sites have no other place for it. */
const BRIEFLY =
  "Answer briefly by default: a few sentences or a short list. Keep formulas and symbols in their original notation; LaTeX is fine. Say when the given context does not settle the answer.";

/* Text last selected in the note; the quick field and Ctrl+K take it as context. */
let noteSelection = "";

/** The text last selected in the note (empty when none). */
export function currentNoteSelection(): string {
  return noteSelection;
}

/** Tracks the note selection. Selections in the quick field, card or chat pane are ignored. */
export function useNoteSelection() {
  useEffect(() => {
    const onSel = () => {
      const sel = document.getSelection();
      const node = sel?.anchorNode;
      if (!node) return;
      const el = node instanceof Element ? node : node.parentElement;
      if (!el || el.closest(".qa-field, .qa-card, .ask-pane, .calc-card, .analyze-overlay") || !el.closest(".app-frame")) return;
      noteSelection = (sel?.toString() ?? "").trim().slice(0, 4000);
    };
    document.addEventListener("selectionchange", onSel);
    return () => document.removeEventListener("selectionchange", onSel);
  }, []);
}

export type QuickTurn = {
  role: "user" | "model";
  text: string;
  /** The model's visible reasoning, when the site showed it. */
  thinking?: string;
  images?: string[];
  imagePaths?: string[];
};

export type QuickSeed = {
  id: number;
  question: string;
  selection: string;
  /** Analyze screenshot attached to the first question. */
  imagePath?: string;
  /** All Analyze images when there are several (overview plus tiles of a large area). */
  imagePaths?: string[];
  /** Pixel <-> note mapping of the Analyze images. */
  areaMap?: AreaMap;
  imagePreview?: string;
  analyze?: AnalyzeAction;
  /** Analyze › Custom: the capture is attached to the first question the user types. */
  custom?: boolean;
  collapsed?: boolean;
  /** Screen area the capture came from: the card opens beside it, and Rescan captures it again. */
  anchor?: AnalyzeRect;
  /** The same area in note coordinates, when it was over a canvas: Rescan follows it there. */
  area?: NoteArea | null;
  /** Reopen a past session chat. */
  prior?: { host: ChatHost; turns: QuickTurn[]; url?: string | null };
  /** Where the card was when it closed; reopening puts it back there. */
  place?: CardPlace;
};

/** A pinned card's place and size in note units, measured from its area. `h` is null while it grows with the answer. */
type CardRel = { side: "right" | "left"; gap: number; oy: number; w: number; h: number | null };

/** Where a card was: pinned beside its area at a note zoom, or free on the screen. */
export type CardPlace =
  | { pinned: true; rel: CardRel; zBase: number }
  | { pinned: false; x: number; y: number; w: number; h: number | null };

/** Build a note-saved card from a live pinned QuickAsk, or null when it should not persist. */
export function toSavedQuickCard(input: {
  id: number;
  question: string;
  selection: string;
  host: ChatHost;
  turns: QuickTurn[];
  url: string | null;
  analyze?: AnalyzeAction;
  custom?: boolean;
  collapsed?: boolean;
  imagePreview?: string;
  imagePath?: string;
  anchor?: AnalyzeRect;
  area?: NoteArea | null;
  areaMap?: AreaMap;
  place?: CardPlace;
}): SavedQuickCard | null {
  const place = input.place;
  if (!place || !place.pinned) return null;
  const preview = input.imagePreview;
  const imagePngB64 =
    preview && preview.startsWith("data:image/png;base64,")
      ? preview.slice("data:image/png;base64,".length)
      : undefined;
  return {
    id: input.id,
    question: input.question,
    selection: input.selection,
    host: input.host,
    turns: input.turns,
    url: input.url,
    analyze: input.analyze,
    custom: input.custom,
    ...(input.collapsed ? { collapsed: true } : null),
    imagePreview: preview,
    imagePngB64,
    anchor: input.anchor,
    area: input.area ?? null,
    ...(input.areaMap ? { areaMap: input.areaMap } : null),
    place,
  };
}

/** Turn a note-saved card back into a QuickSeed (re-stages the PNG when possible). */
export async function seedFromSavedQuickCard(card: SavedQuickCard): Promise<QuickSeed> {
  let imagePath: string | undefined;
  const b64 = card.imagePngB64 ?? (card.imagePreview?.startsWith("data:image/png;base64,")
    ? card.imagePreview.slice("data:image/png;base64,".length)
    : undefined);
  if (b64) {
    try {
      imagePath = await api.stageAnalyzePng(b64);
    } catch {
      imagePath = undefined;
    }
  }
  const host = (["claude", "chatgpt", "gemini"].includes(card.host) ? card.host : "chatgpt") as ChatHost;
  const turns: QuickTurn[] = [];
  for (const t of card.turns) {
    if (t.images?.length) {
      const staged: string[] = [];
      for (const img of t.images) {
        if (img.startsWith("data:image/png;base64,")) {
          try {
            const p = await api.stageAnalyzePng(img.slice("data:image/png;base64,".length));
            staged.push(p);
          } catch {
            /* ignore */
          }
        }
      }
      turns.push({
        role: t.role,
        text: t.text,
        thinking: t.thinking,
        images: t.images,
        imagePaths: staged.length ? staged : undefined,
      });
    } else {
      turns.push({
        role: t.role,
        text: t.text,
        thinking: t.thinking,
      });
    }
  }
  return {
    id: card.id,
    question: card.question,
    selection: card.selection,
    imagePreview: card.imagePreview,
    imagePath,
    analyze: card.analyze as AnalyzeAction | undefined,
    custom: card.custom,
    collapsed: card.collapsed ?? false,
    anchor: card.anchor,
    area: card.area ?? null,
    areaMap: card.areaMap,
    place: card.place,
    prior: { host, turns, url: card.url ?? null },
  };
}

export type QuickHistoryEntry = {
  id: number;
  question: string;
  selection: string;
  host: ChatHost;
  turns: QuickTurn[];
  url: string | null;
  at: number;
  imagePreview?: string;
  analyze?: AnalyzeAction;
  imagePath?: string;
  custom?: boolean;
  collapsed?: boolean;
  anchor?: AnalyzeRect;
  area?: NoteArea | null;
  place?: CardPlace;
};

const historyListeners = new Set<() => void>();
let sessionHistory: QuickHistoryEntry[] = [];

export function subscribeQuickHistory(fn: () => void): () => void {
  historyListeners.add(fn);
  return () => {
    historyListeners.delete(fn);
  };
}

function sameChat(a: QuickHistoryEntry, b: QuickHistoryEntry): boolean {
  if (a.id === b.id) return true;
  // Reopening from history used to mint a new id; collapse those duplicates.
  if (a.analyze !== b.analyze) return false;
  if (a.question !== b.question) return false;
  if ((a.imagePreview ?? "") !== (b.imagePreview ?? "")) return false;
  if (a.turns.length !== b.turns.length) return false;
  return a.turns.every(
    (t, i) =>
      t.role === b.turns[i]?.role &&
      t.text === b.turns[i]?.text &&
      (t.images?.length ?? 0) === (b.turns[i]?.images?.length ?? 0),
  );
}

function pushHistory(entry: QuickHistoryEntry) {
  sessionHistory = [entry, ...sessionHistory.filter((h) => !sameChat(h, entry))].slice(0, 40);
  historyListeners.forEach((fn) => fn());
}

export function recordQuickHistory(entry: QuickHistoryEntry) {
  if (!entry.turns.some((t) => t.role === "user")) return;
  pushHistory(entry);
}

/** Questions go one at a time across all cards: the hidden chat views are shared, and a new
 *  question in a view stops the one it is answering. */
let askQueue: Promise<void> = Promise.resolve();
let asking = 0;
function takeTurn(): Promise<() => void> {
  let release = () => {};
  const done = new Promise<void>((r) => (release = r));
  const wait = askQueue;
  askQueue = wait.then(() => done);
  return wait.then(() => release);
}
/** The card whose chat each model's hidden view shows now. */
const viewOwner: Partial<Record<ChatHost, number>> = {};

const transcript = (turns: QuickTurn[]) =>
  turns
    .map((t) => {
      const label = t.role === "user" ? "I asked" : "You answered";
      const content = t.text || (t.images?.length ? "[Attached image]" : "");
      return `${label}:\n${content}`;
    })
    .join("\n\n");

/** The small "Quick question" field in the header, with calculator / history / analyze. */
export function QuickAskField({
  onAsk,
  onCalc,
  onAnalyze,
  disabled = false,
}: {
  onAsk: (seed: QuickSeed) => void;
  onCalc?: () => void;
  onAnalyze?: () => void;
  disabled?: boolean;
}) {
  const [q, setQ] = useState("");
  const [histOpen, setHistOpen] = useState(false);
  const [hist, setHist] = useState(sessionHistory);
  const [host, setHost] = useState<ChatHost>(defaultHost);
  const [modelsOpen, setModelsOpen] = useState(false);
  // Wide while focused or the model menu is open; a short delay on blur stops the
  // width from jumping when focus moves between the input and the model button.
  const [fieldWide, setFieldWide] = useState(false);
  const [analyzeKeys, setAnalyzeKeys] = useState(() => bindings().analyze.map(formatChord));
  useEffect(() => {
    const on = () => setAnalyzeKeys(bindings().analyze.map(formatChord));
    window.addEventListener(CONTROLS_EVENT, on);
    return () => window.removeEventListener(CONTROLS_EVENT, on);
  }, []);
  const [listOpen, setListOpen] = useState(false);
  const calendarOn = useCalendarAvailable();
  const wrapRef = useRef<HTMLDivElement>(null);
  const fieldRef = useRef<HTMLFormElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const modelBtnRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const modelsOpenRef = useRef(modelsOpen);
  modelsOpenRef.current = modelsOpen;
  const wideCloseTimer = useRef(0);
  const keepFieldWide = () => {
    window.clearTimeout(wideCloseTimer.current);
    setFieldWide(true);
  };
  const releaseFieldWide = () => {
    window.clearTimeout(wideCloseTimer.current);
    wideCloseTimer.current = window.setTimeout(() => {
      if (modelsOpenRef.current) return;
      if (fieldRef.current?.contains(document.activeElement)) return;
      setFieldWide(false);
    }, 30);
  };

  useEffect(() => {
    return subscribeQuickHistory(() => setHist([...sessionHistory]));
  }, []);

  // The card and the Ask pane change the model too; show what the next question uses.
  useEffect(() => subscribeDefaultHost(() => setHost(defaultHost())), []);

  useCoverNative(histOpen || modelsOpen, ".qa-hist, .qa-models");
  useEffect(() => {
    if (!histOpen && !modelsOpen) return;
    const onDoc = (e: MouseEvent) => {
      if (wrapRef.current?.contains(e.target as Node)) return;
      setHistOpen(false);
      setModelsOpen(false);
    };
    document.addEventListener("mousedown", onDoc);
    return () => document.removeEventListener("mousedown", onDoc);
  }, [histOpen, modelsOpen]);

  // Keyboard users land on the current model when the menu opens.
  useEffect(() => {
    if (!modelsOpen) return;
    keepFieldWide();
    menuRef.current?.querySelector<HTMLButtonElement>('[aria-selected="true"]')?.focus();
  }, [modelsOpen]);

  useEffect(() => {
    if (modelsOpen) return;
    releaseFieldWide();
  }, [modelsOpen]);

  useEffect(() => () => window.clearTimeout(wideCloseTimer.current), []);

  // Scrolling over the model button steps through the models (no request is sent from here).
  const disabledRef = useRef(disabled);
  disabledRef.current = disabled;
  useEffect(() => {
    const btn = modelBtnRef.current;
    if (!btn) return;
    const order = ["claude", "chatgpt", "gemini"] as const;
    let acc = 0;
    const onWheel = (e: WheelEvent) => {
      if (isMod(e)) return;
      e.preventDefault();
      e.stopPropagation();
      if (disabledRef.current) return;
      const d = Math.abs(e.deltaY) >= Math.abs(e.deltaX) ? e.deltaY : e.deltaX;
      acc += e.deltaMode === 1 ? d * 33 : d;
      if (Math.abs(acc) < 40) return;
      const dir = acc > 0 ? 1 : -1;
      acc = 0;
      const now = Math.max(0, order.indexOf(defaultHost()));
      const next = order[(now + dir + order.length) % order.length];
      setDefaultHost(next);
      setHost(next);
    };
    btn.addEventListener("wheel", onWheel, { passive: false });
    return () => btn.removeEventListener("wheel", onWheel);
  }, []);

  const menuLeft = () => {
    const btn = modelBtnRef.current?.getBoundingClientRect();
    const wrap = wrapRef.current?.getBoundingClientRect();
    return btn && wrap ? Math.max(0, btn.left - wrap.left - 6) : 0;
  };

  const pickModel = (h: ChatHost) => {
    setDefaultHost(h);
    setHost(h);
    setModelsOpen(false);
    inputRef.current?.focus();
  };

  const onMenuKey = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const items = [...(menuRef.current?.querySelectorAll<HTMLButtonElement>("button") ?? [])];
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const next = (at + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
      items[next]?.focus();
    } else if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      setModelsOpen(false);
      modelBtnRef.current?.focus();
    }
  };

  return (
    <div className="qa-wrap" ref={wrapRef}>
      <div className="qa-tools" data-tour="quick-tools">
        <ActivityIndicator />
        {onCalc && (
          <button
            type="button"
            className="btn icon qa-tool"
            title="Calculator"
            aria-label="Calculator"
            disabled={disabled}
            onClick={onCalc}
          >
            <IcCalc size={15} />
          </button>
        )}
        <div className="qa-checklist-anchor">
          <button
            type="button"
            className={`btn icon qa-tool qa-checklist-btn${listOpen ? " is-on" : ""}`}
            title={messages.checklistTitle}
            aria-label={messages.checklistTitle}
            aria-expanded={listOpen}
            onClick={() => setListOpen((o) => !o)}
          >
            <IcCheck size={15} />
          </button>
          {listOpen && <ChecklistPanel onClose={() => setListOpen(false)} />}
        </div>
        {calendarOn && (
          <button
            type="button"
            className="btn icon qa-tool"
            title="Google Calendar"
            aria-label="Google Calendar"
            onClick={toggleCalendar}
          >
            <IcCalendar size={15} />
          </button>
        )}
        {onAnalyze && (
          <button
            type="button"
            className="btn icon qa-tool"
            title={analyzeKeys.length ? `Analyze an area of the screen (${analyzeKeys.join(", ")})` : "Analyze an area of the screen"}
            aria-label="Analyze"
            disabled={disabled}
            onClick={onAnalyze}
          >
            <IcScan size={15} />
          </button>
        )}
      </div>
      <form data-tour="quick-ask"
        ref={fieldRef}
        className={`qa-field ${fieldWide || modelsOpen ? "open" : ""}`}
        title={disabled ? "Ask stays off after the trial. You can still view and export notes." : keyLabel("Quick answer in a card (Ctrl+K). Text selected in the note goes along.")}
        onFocus={keepFieldWide}
        onBlur={releaseFieldWide}
        onSubmit={(e) => {
          e.preventDefault();
          if (disabled || !q.trim()) return;
          const question = q.trim();
          setQ("");
          setHistOpen(false);
          // Objects selected on the canvas go along as an image rendered from the note
          // (selected text already goes along as text).
          const area = noteSelection ? null : selectedNoteArea();
          if (!area) {
            onAsk({ id: Date.now(), question, selection: noteSelection });
            return;
          }
          void renderNoteArea(area)
            .catch(() => null)
            .then((r) =>
              onAsk({
                id: Date.now(),
                question,
                selection: noteSelection,
                ...(r
                  ? {
                      imagePath: r.filePaths[0],
                      imagePaths: r.filePaths,
                      imagePreview: `data:image/png;base64,${r.previewB64}`,
                      areaMap: r.map,
                      anchor: screenOf(area)?.rect,
                      area,
                    }
                  : null),
              }),
            );
        }}
      >
        <button
          ref={modelBtnRef}
          type="button"
          className={`qa-model ${modelsOpen ? "on" : ""}`}
          title={`Asking ${CHAT_NAME[host]}. Click or scroll to change the model.`}
          aria-label={`Model: ${CHAT_NAME[host]}`}
          aria-haspopup="listbox"
          aria-expanded={modelsOpen}
          disabled={disabled}
          onClick={() => {
            setHistOpen(false);
            setModelsOpen((v) => !v);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" && !modelsOpen) {
              e.preventDefault();
              setHistOpen(false);
              setModelsOpen(true);
            }
          }}
        >
          <HostLogo host={host} size={15} />
          <IcChevron size={10} />
        </button>
        <input
          ref={inputRef}
          value={q}
          disabled={disabled}
          placeholder="Quick question…"
          spellCheck={false}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              setQ("");
              setHistOpen(false);
              e.currentTarget.blur();
            }
          }}
        />
        <kbd>{IS_MAC ? "⌘K" : "Ctrl K"}</kbd>
      </form>
      {modelsOpen && (
        <div
          className="qa-models"
          role="listbox"
          aria-label="Model"
          ref={menuRef}
          onKeyDown={onMenuKey}
          // Lined up under the picker, which sits after the tool buttons.
          style={{ left: menuLeft() }}
        >
          {CHAT_HOSTS.map((h) => (
            <button
              key={h}
              type="button"
              role="option"
              aria-selected={h === host}
              className={`qa-models-item ${h === host ? "on" : ""}`}
              onClick={() => pickModel(h)}
            >
              <HostLogo host={h} size={16} />
              <span>{CHAT_NAME[h]}</span>
              {h === host && <IcCheck size={13} />}
            </button>
          ))}
        </div>
      )}
      <button
        type="button"
        className={`btn icon qa-tool ${histOpen ? "on" : ""}`}
        title="Quick question history (this session)"
        aria-label="Quick question history"
        aria-expanded={histOpen}
        disabled={disabled}
        onClick={() => {
          setModelsOpen(false);
          setHistOpen((v) => !v);
        }}
      >
        <IcHistory size={15} />
      </button>
      {histOpen && (
        <div className="qa-hist" role="listbox" aria-label="Session history">
          {!hist.length && <div className="qa-hist-empty">No quick questions yet this session.</div>}
          {hist.map((h) => {
            const label = h.analyze ? analyzeLabel(h.analyze) : h.question;
            return (
              <button
                key={h.id}
                type="button"
                className="qa-hist-item"
                role="option"
                onClick={() => {
                  setHistOpen(false);
                  // Keep the same history id so closing the card updates the
                  // entry instead of appending a duplicate.
                  onAsk({
                    id: h.id,
                    question: h.question,
                    selection: h.selection,
                    imagePreview: h.imagePreview,
                    imagePath: h.imagePath,
                    analyze: h.analyze,
                    custom: h.custom,
                    anchor: h.anchor,
                    area: h.area,
                    place: h.place,
                    prior: { host: h.host, turns: h.turns, url: h.url },
                  });
                }}
              >
                {h.imagePreview && <img src={h.imagePreview} alt="" className="qa-hist-thumb" />}
                <span className="qa-hist-q">{label}</span>
                <span className="qa-hist-meta">{CHAT_NAME[h.host]}</span>
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

/** Focus the header field from anywhere. */
export function focusQuickField() {
  const input = document.querySelector<HTMLInputElement>(".qa-field input");
  input?.focus();
  input?.select();
}

type Turn = QuickTurn;

type CardSize = { w: number; h: number };
type Edge = "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";
const RESIZE_EDGES: Edge[] = ["n", "s", "e", "w", "ne", "nw", "se", "sw"];
/** Smallest card that shows the header controls and the input row without clipping. */
const MIN_W = 360;
const MIN_H = 200;

const GAP = 14;
const EDGE = 8;

/**
 * Where a card of width `w` goes beside the area: right of it, else left of it. When neither side
 * fits the card, it narrows to the roomier side (down to MIN_W) instead of covering the area.
 */
function besideArea(a: AnalyzeRect, w: number, _askW: number): { side: "right"; x: number; w: number } {
  return { side: "right", x: a.x + a.w + GAP, w };
}

/** The size the card was last resized to; every new card opens at it. */
function savedCardSize(): CardSize | null {
  try {
    const v = JSON.parse(localStorage.getItem("pl.quick.size") ?? "null") as CardSize | null;
    return v && v.w >= MIN_W && v.h >= MIN_H ? v : null;
  } catch {
    return null;
  }
}

const TEXT_K_KEY = "paperlike.quickTextSize";
const TEXT_K_MIN = 0.75;
const TEXT_K_MAX = 2;
function readTextK(): number {
  try {
    const v = Number(localStorage.getItem(TEXT_K_KEY));
    if (v >= TEXT_K_MIN && v <= TEXT_K_MAX) return v;
  } catch {
    /* ignore */
  }
  return 1;
}

type PendingImage = {
  id: string;
  filePath: string;
  previewUrl: string;
  /** A rendered area: every image (overview and tiles) and its note mapping. */
  filePaths?: string[];
  map?: AreaMap;
};

async function processImageFile(file: File | Blob): Promise<{ filePath: string; previewUrl: string }> {
  let b64: string;
  let previewUrl: string;
  if (file.type === "image/png") {
    previewUrl = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result as string);
      reader.onerror = () => reject(new Error("Failed to read image file"));
      reader.readAsDataURL(file);
    });
    b64 = previewUrl.replace(/^data:image\/png;base64,/, "");
  } else {
    previewUrl = await new Promise<string>((resolve, reject) => {
      const url = URL.createObjectURL(file);
      const img = new Image();
      img.onload = () => {
        URL.revokeObjectURL(url);
        try {
          const canvas = document.createElement("canvas");
          canvas.width = img.naturalWidth || img.width || 1;
          canvas.height = img.naturalHeight || img.height || 1;
          const ctx = canvas.getContext("2d");
          if (!ctx) {
            reject(new Error("Canvas context unavailable"));
            return;
          }
          ctx.drawImage(img, 0, 0);
          resolve(canvas.toDataURL("image/png"));
        } catch (err) {
          reject(err);
        }
      };
      img.onerror = () => {
        URL.revokeObjectURL(url);
        reject(new Error("Failed to load image"));
      };
      img.src = url;
    });
    b64 = previewUrl.replace(/^data:image\/png;base64,/, "");
  }
  const filePath = await api.stageAnalyzePng(b64);
  return { filePath, previewUrl };
}

type QuickAskComposerProps = {
  busy: boolean;
  name: string;
  host: ChatHost;
  hasTurns: boolean;
  custom?: boolean;
  anchor?: AnalyzeRect;
  analyze?: AnalyzeAction;
  area?: NoteArea | null;
  cardRef: React.RefObject<HTMLDivElement | null>;
  onSend: (question: string, images: PendingImage[]) => void;
  onStop: () => void;
  onRescanErr: (err: string) => void;
};

const QuickAskComposer = memo(function QuickAskComposer({
  busy,
  name,
  host,
  hasTurns,
  custom,
  anchor,
  analyze,
  area,
  cardRef,
  onSend,
  onStop,
  onRescanErr,
}: QuickAskComposerProps) {
  const [follow, setFollow] = useState("");
  const [pendingImages, setPendingImages] = useState<PendingImage[]>([]);
  const [isDragging, setIsDragging] = useState(false);
  const [rescanning, setRescanning] = useState(false);
  const [priv, setPriv] = useState(privateChats);
  const dragCount = useRef(0);
  const fileInputRef = useRef<HTMLInputElement>(null);

  const handleAddFiles = async (files: (File | Blob)[]) => {
    for (const file of files) {
      try {
        const { filePath, previewUrl } = await processImageFile(file);
        setPendingImages((cur) => [
          ...cur,
          {
            id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
            filePath,
            previewUrl,
          },
        ]);
      } catch (err) {
        onRescanErr(err instanceof Error ? err.message : String(err));
      }
    }
  };

  const sendFollow = () => {
    const q = follow.trim();
    if ((!q && pendingImages.length === 0) || busy) return;
    setFollow("");
    const attaching = [...pendingImages];
    setPendingImages([]);
    onSend(q, attaching);
  };

  const rescan = async () => {
    if (!anchor || !(analyze || custom) || busy || rescanning) return;
    onRescanErr("");
    const at = areaOnScreen(anchor, area);
    const a = at && visiblePart(at.rect, at.clip);
    // A note area renders from the note, so it needn't be on screen; a screen capture does.
    if (!a && !area) {
      onRescanErr("The marked area isn't on screen. Scroll back to it, then rescan.");
      return;
    }
    setRescanning(true);
    try {
      const c = cardRef.current?.getBoundingClientRect();
      const over = !!a && !!c && c.left < a.x + a.w && c.right > a.x && c.top < a.y + a.h && c.bottom > a.y;
      const next = await captureArea(a ?? anchor, over ? [cardRef.current] : [], area);
      setPendingImages((cur) => [
        ...cur,
        {
          id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
          filePath: next.filePath,
          previewUrl: next.previewUrl,
          filePaths: next.filePaths,
          map: next.map,
        },
      ]);
    } catch (e) {
      onRescanErr(e instanceof Error ? e.message : String(e));
    } finally {
      setRescanning(false);
    }
  };

  return (
    <form
      className={`qa-foot ${isDragging ? "drop-active" : ""}`}
      onSubmit={(e) => {
        e.preventDefault();
        sendFollow();
      }}
      onDragEnter={(e) => {
        if (e.dataTransfer.types.includes("Files")) {
          e.preventDefault();
          dragCount.current++;
          setIsDragging(true);
        }
      }}
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes("Files")) {
          e.preventDefault();
          e.dataTransfer.dropEffect = "copy";
        }
      }}
      onDragLeave={(e) => {
        e.preventDefault();
        dragCount.current--;
        if (dragCount.current <= 0) {
          dragCount.current = 0;
          setIsDragging(false);
        }
      }}
      onDrop={(e) => {
        e.preventDefault();
        dragCount.current = 0;
        setIsDragging(false);
        const files = Array.from(e.dataTransfer.files).filter((f) =>
          f.type.startsWith("image/") || /\.(png|jpe?g|webp|gif)$/i.test(f.name),
        );
        if (files.length > 0) {
          void handleAddFiles(files);
        }
      }}
      onPaste={(e) => {
        const items = e.clipboardData?.items;
        if (!items) return;
        const imageFiles: File[] = [];
        for (let i = 0; i < items.length; i++) {
          const item = items[i];
          if (item.type.startsWith("image/")) {
            const file = item.getAsFile();
            if (file) imageFiles.push(file);
          }
        }
        if (imageFiles.length > 0) {
          e.preventDefault();
          void handleAddFiles(imageFiles);
        }
      }}
    >
      {pendingImages.length > 0 && (
        <div className="qa-pending-images">
          {pendingImages.map((img) => (
            <div key={img.id} className="qa-pending-thumb">
              <img src={img.previewUrl} alt="Attachment" />
              <button
                type="button"
                className="qa-pending-thumb-remove"
                title="Remove image"
                aria-label="Remove image"
                onClick={() => setPendingImages((cur) => cur.filter((p) => p.id !== img.id))}
              >
                <IcClose size={10} />
              </button>
            </div>
          ))}
        </div>
      )}
      <div className="qa-foot-row">
        <button
          type="button"
          className="qa-note qa-recapture"
          disabled={!anchor || !(analyze || custom) || busy || rescanning}
          title={
            !anchor
              ? "No screen area associated with this question"
              : busy
                ? "Wait for the answer to finish"
                : "Recapture the marked area again and attach it to your question"
          }
          onClick={() => void rescan()}
        >
          <IcScan size={13} /> {rescanning ? "Capturing…" : "Recapture"}
        </button>
        <button
          type="button"
          className="btn icon qa-attach-btn"
          title="Attach image (PNG, JPG, WEBP, GIF)"
          aria-label="Attach image"
          disabled={busy}
          onClick={() => fileInputRef.current?.click()}
        >
          <IcImage size={15} />
        </button>
        <input
          ref={fileInputRef}
          type="file"
          accept="image/png,image/jpeg,image/webp,image/gif"
          multiple
          style={{ display: "none" }}
          onChange={(e) => {
            const files = e.target.files ? Array.from(e.target.files) : [];
            if (files.length > 0) void handleAddFiles(files);
            e.target.value = "";
          }}
        />
        <button
          type="button"
          className={`qa-note icon-only ${priv ? "on" : ""}`}
          aria-label="Private"
          aria-pressed={priv}
          title={
            priv
              ? `New chats are private: ${host === "claude" ? "incognito" : "temporary"} in ${name}, kept out of its history. Click to keep them.`
              : `New chats are kept in ${name}'s history. Click to make them private.`
          }
          onClick={() =>
            setPriv((v) => {
              setPrivateChats(!v);
              return !v;
            })
          }
        >
          <IcIncognito size={13} />
        </button>
        <textarea
          rows={1}
          value={follow}
          autoFocus
          placeholder={hasTurns ? "Follow up…" : custom ? `Ask ${name} about this area…` : `Ask ${name}…`}
          onChange={(e) => setFollow(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              if (follow.trim() || pendingImages.length > 0) {
                e.preventDefault();
                sendFollow();
              }
            }
          }}
        />
        {busy ? (
          <button className="btn icon" type="button" title="Stop" onClick={onStop}>
            <IcStop size={13} />
          </button>
        ) : (
          <button
            className="btn icon"
            type="submit"
            title="Send (Enter)"
            disabled={!follow.trim() && pendingImages.length === 0}
          >
            <IcSend size={14} />
          </button>
        )}
      </div>
    </form>
  );
});

/**
 * Floating card with the answer and a follow-up line. The question goes to a supported chat site
 * through the web login, in a view kept out of sight; the reply is read back as it is written.
 */
export const QuickAskCard = memo(function QuickAskCard({
  seed,
  initialHost,
  notePath,
  noteTitle,
  beforeAsk,
  onHost,
  onOpenPanel,
  onClose,
  onPinnedPersist,
  onChangeArea,
  stack = 0,
}: {
  seed: QuickSeed;
  /** Plain cards already open: a new one opens a step down and left of them. */
  stack?: number;
  initialHost: ChatHost;
  notePath?: string;
  noteTitle?: string;
  beforeAsk?: () => Promise<void>;
  onHost: (host: ChatHost) => void;
  /** Continue in the Ask pane: the conversation's address when there is one, else the question. */
  onOpenPanel: (host: ChatHost, question: string, url: string | null) => void;
  onClose: () => void;
  /** Write or clear this card on the open note while it is pinned. */
  onPinnedPersist?: (card: SavedQuickCard | null, id: number) => void;
  /** Re-mark the analyzed area on canvas. */
  onChangeArea?: () => void;
}) {
  const [host, setHost] = useState<ChatHost>(seed.prior?.host ?? initialHost);
  const [turns, setTurns] = useState<Turn[]>(seed.prior?.turns ?? []);
  const [live, setLive] = useState("");
  /** The model's reasoning for the question being answered, as the site shows it. */
  const [thinking, setThinking] = useState("");
  const [collapsed, setCollapsed] = useState<boolean>(seed.collapsed ?? false);
  const [selected, setSelected] = useState(false);
  const markerRef = useRef<HTMLDivElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ text: string; signin: boolean; limit?: boolean } | null>(null);
  // The note toggle gave way to Recapture; a stored "on" must not keep sending the note unseen.
  const useNote = false;
  const [pos, setPos] = useState<{ x: number; y: number } | null>(() =>
    seed.place && !seed.place.pinned ? { x: seed.place.x, y: seed.place.y } : null,
  );
  const [size, setSize] = useState<CardSize | null>(() => {
    const p = seed.place;
    if (p && !p.pinned) return p.h != null ? { w: p.w, h: p.h } : null;
    return savedCardSize();
  });
  /** A narrower width for this card only, when the saved size doesn't fit beside the area. */
  const [fitW, setFitW] = useState<number | null>(() =>
    seed.place && !seed.place.pinned && seed.place.h == null ? seed.place.w : null,
  );
  /** Pinned: it sits on the note beside its area until it is moved or resized. */
  const [pinned, setPinned] = useState(() => (seed.place ? seed.place.pinned : !!seed.area?.w));
  const pinnedRef = useRef(pinned);
  pinnedRef.current = pinned;
  /** Another card's question is being answered; this one goes next. */
  const [waiting, setWaiting] = useState(false);
  const [copied, setCopied] = useState(false);
  const [url, setUrl] = useState<string | null>(seed.prior?.url ?? null);
  /** The latest capture of the area; Rescan replaces it. */
  const [shot] = useState(seed.imagePreview);
  const [rescanErr, setRescanErr] = useState("");
  const liveRef = useRef("");
  const throttleTimerRef = useRef<number | null>(null);
  const lastLiveUpdateRef = useRef<number>(0);

  const setLiveThrottled = useCallback((t: string) => {
    liveRef.current = t;
    const now = performance.now();
    const elapsed = now - lastLiveUpdateRef.current;
    if (elapsed >= 50) {
      if (throttleTimerRef.current !== null) {
        clearTimeout(throttleTimerRef.current);
        throttleTimerRef.current = null;
      }
      lastLiveUpdateRef.current = now;
      setLive(t);
    } else if (throttleTimerRef.current === null) {
      throttleTimerRef.current = window.setTimeout(() => {
        throttleTimerRef.current = null;
        lastLiveUpdateRef.current = performance.now();
        setLive(liveRef.current);
      }, 50 - elapsed);
    }
  }, []);
  const shotRef = useRef(shot);
  shotRef.current = shot;
  const abortRef = useRef<AbortController | null>(null);
  /** Bumped by every question; only the newest one may end the wait or show its error. */
  const reqRef = useRef(0);
  const busyRef = useRef(false);
  const startedRef = useRef(false);
  const bodyRef = useRef<HTMLDivElement>(null);
  const cardRef = useRef<HTMLDivElement>(null);
  /** Text size in the card, its own setting: zooming the note leaves it alone. */
  const [textK, setTextK] = useState(readTextK);
  const [zoomTip, setZoomTip] = useState(false);
  const zoomTipTimer = useRef(0);
  // Wheel with the middle button held sizes the card's text; ctrl + wheel / pinch zooms the canvas underneath.
  useEffect(() => {
    const card = cardRef.current;
    if (!card) return;
    const onWheel = (e: WheelEvent) => {
      if (!isMod(e) && (e.buttons & 4) === 0) return;
      if (isMod(e)) {
        card.style.pointerEvents = "none";
        const hit = document.elementFromPoint(e.clientX, e.clientY);
        card.style.pointerEvents = "";
        if (hit && !card.contains(hit)) {
          e.preventDefault();
          e.stopPropagation();
          hit.dispatchEvent(new WheelEvent("wheel", e));
          return;
        }
      }
      e.preventDefault();
      e.stopPropagation();
      const step = Math.exp(-e.deltaY * (e.deltaMode === 1 ? 0.04 : 0.0012));
      setTextK((k) => {
        const next = Math.round(Math.min(TEXT_K_MAX, Math.max(TEXT_K_MIN, k * step)) * 100) / 100;
        try {
          localStorage.setItem(TEXT_K_KEY, String(next));
        } catch {
          /* ignore */
        }
        return next;
      });
      setZoomTip(true);
      window.clearTimeout(zoomTipTimer.current);
      zoomTipTimer.current = window.setTimeout(() => setZoomTip(false), 900);
    };
    // Holding the middle button over the text is for sizing, not the browser's autoscroll.
    const onDown = (e: MouseEvent) => {
      if (e.button === 1) e.preventDefault();
    };
    card.addEventListener("wheel", onWheel, { passive: false });
    card.addEventListener("mousedown", onDown);
    return () => {
      card.removeEventListener("wheel", onWheel);
      card.removeEventListener("mousedown", onDown);
      window.clearTimeout(zoomTipTimer.current);
    };
  }, []);
  const noteSent = useRef(false);
  /** Host of the conversation the next question continues; null starts a new one. */
  const convo = useRef<ChatHost | null>(seed.prior ? seed.prior.host : null);
  const turnsRef = useRef(turns);
  turnsRef.current = turns;
  const hostRef = useRef(host);
  hostRef.current = host;
  const urlRef = useRef(url);
  urlRef.current = url;
  const name = CHAT_NAME[host];
  /** The card was switched to a site that has not been sent anything yet. */
  const [unsent, setUnsent] = useState(false);
  const unsentRef = useRef(false);
  unsentRef.current = unsent;

  useEffect(
    () => () => {
      if (throttleTimerRef.current !== null) {
        clearTimeout(throttleTimerRef.current);
        throttleTimerRef.current = null;
      }
      abortRef.current?.abort();
      void api.quickRelease();
      const cur = turnsRef.current;
      if (cur.length) {
        recordQuickHistory({
          id: seed.id,
          question: seed.question,
          selection: seed.selection,
          host: hostRef.current,
          turns: cur,
          url: urlRef.current,
          at: Date.now(),
          imagePreview: shotRef.current,
          analyze: seed.analyze,
          imagePath: imageRef.current,
          custom: seed.custom,
          collapsed,
          anchor: seed.anchor,
          area: seed.area,
          place: placeNow(),
        });
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [seed.id, seed.question, seed.selection, seed.analyze],
  );

  /**
   * The card's place and size in note units, measured from the area: it sits on the note like
   * something drawn there, so panning, zooming and window resizes keep it where it was put.
   * `h` is null while the card grows with its answer.
   */
  /** The image this card asks about: the first capture, then the latest rescan. */
  const imageRef = useRef<string | undefined>(seed.imagePath);
  /** Pixel <-> note mapping of the latest rendered capture (kept with the pinned card). */
  const areaMapRef = useRef<AreaMap | undefined>(seed.areaMap);
  const relRef = useRef<CardRel | null>(seed.place?.pinned ? seed.place.rel : null);
  /** Note zoom when the card was first placed: its text is 100% there and scales with the note from it. */
  const zBaseRef = useRef<number | null>(seed.place?.pinned ? seed.place.zBase : null);
  const freeRef = useRef<CardPlace | null>(seed.place && !seed.place.pinned ? seed.place : null);

  /** Remember where the card is (screen px) relative to the area, as shown at `r` and zoom `z`. */
  const pin = (c: { x: number; y: number; w: number; h: number }, r: AnalyzeRect, z: number, fixedH: boolean) => {
    if (!(z > 0)) return;
    if (zBaseRef.current == null) zBaseRef.current = z;
    const side = c.x + c.w / 2 >= r.x + r.w / 2 ? "right" : "left";
    relRef.current = {
      side,
      gap: (side === "right" ? c.x - (r.x + r.w) : r.x - (c.x + c.w)) / z,
      oy: (c.y - r.y) / z,
      w: c.w / z,
      h: fixedH ? c.h / z : null,
    };
  };

  /** Re-pin after the card was dragged or resized, from where the area is now. */
  const repin = (c: { x: number; y: number; w: number; h: number }, fixedH: boolean) => {
    const area = seed.area;
    const at = area && screenOf(area);
    if (!area || !at || !area.w) return;
    pin(c, at.rect, at.rect.w / area.w, fixedH);
  };

  // A pinned card travels and scales with its area like something drawn on the note. It is
  // hidden while that note isn't shown, and the edges of the note's view cut it like the page.
  // Layout height is cached from ResizeObserver — never read offsetHeight on the pan/zoom path
  // (that forced a reflow for every card on every camera tick).
  const layoutHRef = useRef(0);
  useLayoutEffect(() => {
    const area = seed.area;
    const target = collapsed ? markerRef.current : cardRef.current;
    if (!area || !area.w || !pinned || !target) return;
    const place = () => {
      const rel = relRef.current;
      if (!rel || !pinnedRef.current || target.classList.contains("resizing")) return;
      const at = screenOf(area);
      if (!at) {
        target.style.display = "none";
        return;
      }
      const r = at.rect;
      const z = r.w / area.w;
      // Laid out once at the zoom it was pinned at, then scaled as a whole like a picture on the
      // note: width, height, wrapping and text keep their proportions at every zoom.
      const base = zBaseRef.current || z;
      const k = z / base;
      const lw = Math.max(MIN_W, rel.w * base);
      const w = lw * k;
      const x = rel.side === "right" ? r.x + r.w + rel.gap * z : r.x - rel.gap * z - w;
      const y = r.y + rel.oy * z;
      target.style.display = "";
      target.style.left = `${x}px`;
      target.style.top = `${y}px`;
      target.style.right = "auto";
      if (!collapsed) {
        target.style.width = `${lw}px`;
        target.style.maxWidth = "none";
        target.style.maxHeight = "none";
        if (rel.h != null) target.style.height = `${Math.max(MIN_H, rel.h * base)}px`;
        target.style.transformOrigin = "0 0";
        target.style.transform = `scale(${k})`;
        const c = at.clip;
        let layoutH = layoutHRef.current;
        if (!(layoutH > 0)) {
          layoutH = target.offsetHeight;
          layoutHRef.current = layoutH;
        }
        const h = layoutH * k;
        const it = Math.max(0, c.top - y);
        const il = Math.max(0, c.left - x);
        const ib = Math.max(0, y + h - c.bottom);
        const ir = Math.max(0, x + w - c.right);
        const gone = it + ib >= h || il + ir >= w;
        target.style.visibility = gone ? "hidden" : "";
        // inset() is measured on the unscaled card.
        target.style.clipPath = !gone && (it || il || ib || ir) ? `inset(${it / k}px ${ir / k}px ${ib / k}px ${il / k}px)` : "";
      } else {
        // Same size as a collapsed fold's marker: note units, scaled with the note.
        const s = FOLD_MARK_SIZE * z;
        target.style.width = `${FOLD_MARK_SIZE}px`;
        target.style.height = `${FOLD_MARK_SIZE}px`;
        target.style.transformOrigin = "0 0";
        target.style.transform = `scale(${z})`;
        target.style.clipPath = "";
        const c = at.clip;
        const it = Math.max(0, c.top - y);
        const il = Math.max(0, c.left - x);
        const ib = Math.max(0, y + s - c.bottom);
        const ir = Math.max(0, x + s - c.right);
        const gone = it + ib >= s || il + ir >= s;
        target.style.visibility = gone ? "hidden" : "";
      }
    };
    place();
    let ro: ResizeObserver | undefined;
    if (!collapsed) {
      ro = new ResizeObserver((entries) => {
        const entry = entries[0];
        const box = entry?.borderBoxSize?.[0];
        layoutHRef.current = box?.blockSize ?? entry?.contentRect.height ?? target.offsetHeight;
        place();
      });
      ro.observe(target);
    }
    const off = subscribeCanvas(place);
    return () => {
      ro?.disconnect();
      off();
    };
  }, [seed.area, pinned, collapsed]);

  /** Moving or resizing frees a pinned card: it stays where it is put, over everything. */
  const unpin = () => {
    if (!pinnedRef.current) return;
    pinnedRef.current = false;
    setPinned(false);
    const card = cardRef.current;
    if (card) {
      const c = card.getBoundingClientRect();
      const fixedH = !!card.style.height;
      card.style.clipPath = "";
      card.style.visibility = "";
      card.style.transform = "";
      card.style.transformOrigin = "";
      card.style.maxWidth = "";
      card.style.maxHeight = "";
      card.style.width = `${c.width}px`;
      if (fixedH) card.style.height = `${c.height}px`;
      card.style.left = `${c.left}px`;
      card.style.top = `${c.top}px`;
      setPos({ x: c.left, y: c.top });
      freeRef.current = { pinned: false, x: c.left, y: c.top, w: c.width, h: fixedH ? c.height : null };
    }
  };

  /** Pin a free card back onto the note, where it is now and at the current zoom. */
  const pinAgain = () => {
    const card = cardRef.current;
    const area = seed.area;
    const at = area && screenOf(area);
    if (pinnedRef.current || !card || !area || !at || !area.w) return;
    const c = card.getBoundingClientRect();
    zBaseRef.current = null;
    pin({ x: c.left, y: c.top, w: c.width, h: c.height }, at.rect, at.rect.w / area.w, !!card.style.height);
    pinnedRef.current = true;
    setPinned(true);
  };

  /** Remember where a free card is, for reopening it from history. */
  const rememberFree = () => {
    const card = cardRef.current;
    if (!card) return;
    const c = card.getBoundingClientRect();
    freeRef.current = { pinned: false, x: c.left, y: c.top, w: c.width, h: card.style.height ? c.height : null };
  };

  const placeNow = (): CardPlace | undefined => {
    const rel = relRef.current;
    const zBase = zBaseRef.current;
    if (pinnedRef.current && rel && zBase) return { pinned: true, rel, zBase };
    return freeRef.current ?? undefined;
  };

  const persistRef = useRef(onPinnedPersist);
  persistRef.current = onPinnedPersist;
  const persistPinned = () => {
    const fn = persistRef.current;
    if (!fn) return;
    const saved = toSavedQuickCard({
      id: seed.id,
      question: seed.question,
      selection: seed.selection,
      host: hostRef.current,
      turns: turnsRef.current,
      url: urlRef.current,
      analyze: seed.analyze,
      custom: seed.custom,
      collapsed,
      imagePreview: shotRef.current,
      imagePath: imageRef.current,
      anchor: seed.anchor,
      area: seed.area,
      areaMap: areaMapRef.current,
      place: placeNow(),
    });
    fn(saved, seed.id);
  };

  // Keep the note's copy of a pinned card in step (place, turns, host, capture).
  useEffect(() => {
    if (!pinned) {
      persistRef.current?.(null, seed.id);
      return;
    }
    const t = window.setTimeout(persistPinned, 200);
    return () => window.clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pinned, turns, host, url, shot, seed.id, collapsed]);

  /** The card clicked last is on top of the others. */
  const toFront = () => {
    document.querySelectorAll(".qa-card.front, .qa-marker.front").forEach((el) => el.classList.remove("front"));
    (cardRef.current ?? markerRef.current)?.classList.add("front");
  };

  // Report the answer in the header's activity indicator; a closed card leaves it.
  const activityId = `card-${seed.id}`;
  useEffect(() => {
    if (busy) {
      track(activityId, {
        kind: "ai",
        title: `${name} · ${seed.analyze ? analyzeLabel(seed.analyze) : "Question"}`,
        open: () => {
          setCollapsed(false);
          requestAnimationFrame(toFront);
        },
      });
    } else if (error) fail(activityId, error.text);
    else finish(activityId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [busy, error]);
  useEffect(() => () => dismiss(activityId), [activityId]);

  const prevAnchorRef = useRef(seed.anchor);
  useLayoutEffect(() => {
    if (seed.anchor && seed.area && prevAnchorRef.current !== seed.anchor) {
      prevAnchorRef.current = seed.anchor;
      const target = cardRef.current ?? markerRef.current;
      const w = size?.w ?? (fitW ?? 400);
      const h = size?.h ?? (layoutHRef.current || 300);
      const askW = target ? parseFloat(getComputedStyle(target).getPropertyValue("--ask-w")) || 0 : 0;
      const spot = besideArea(seed.anchor, w, askW);
      const x = spot.x;
      const y = Math.max(EDGE, Math.min(seed.anchor.y, window.innerHeight - Math.min(h, 320) - EDGE));
      setPos({ x, y });
      if (pinnedRef.current && seed.area.w) {
        pin({ x, y, w: spot.w, h }, seed.anchor, seed.anchor.w / seed.area.w, !!size);
      }
      persistPinned();
    }
  }, [seed.anchor, seed.area]);

  const startMarkerDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const marker = markerRef.current;
    if (!marker) return;
    e.preventDefault();
    setSelected(true);
    toFront();

    const startX = e.clientX;
    const startY = e.clientY;
    const rect = marker.getBoundingClientRect();
    const ox = rect.left;
    const oy = rect.top;
    let moved = false;
    const askW = parseFloat(getComputedStyle(marker).getPropertyValue("--ask-w")) || 0;

    marker.setPointerCapture(e.pointerId);

    const onMove = (ev: PointerEvent) => {
      const dx = ev.clientX - startX;
      const dy = ev.clientY - startY;
      if (!moved && Math.hypot(dx, dy) > 3) {
        moved = true;
        marker.classList.add("dragging");
      }
      if (!moved) return;

      const nextX = Math.max(4, Math.min(ox + dx, window.innerWidth - askW - 32));
      const nextY = Math.max(4, Math.min(oy + dy, window.innerHeight - 32));

      marker.style.left = `${nextX}px`;
      marker.style.top = `${nextY}px`;
      if (pinnedRef.current) {
        const cardW = size?.w ?? (fitW ?? 400);
        const cardH = size?.h ?? (layoutHRef.current || 300);
        repin({ x: nextX, y: nextY, w: cardW, h: cardH }, !!size?.h);
      } else {
        setPos({ x: nextX, y: nextY });
      }
    };

    const onUp = (ev: PointerEvent) => {
      marker.removeEventListener("pointermove", onMove);
      marker.removeEventListener("pointerup", onUp);
      marker.removeEventListener("pointercancel", onUp);
      marker.classList.remove("dragging");

      if (!moved) {
        if (!ev.ctrlKey && !ev.metaKey) {
          setCollapsed(false);
        }
      } else {
        if (pinnedRef.current) {
          persistPinned();
        } else {
          rememberFree();
        }
      }
    };

    marker.addEventListener("pointermove", onMove);
    marker.addEventListener("pointerup", onUp);
    marker.addEventListener("pointercancel", onUp);
  };

  useEffect(() => {
    if (!selected || !collapsed) return;
    const onKey = (e: KeyboardEvent) => {
      const ae = document.activeElement as HTMLElement | null;
      if (ae && (ae.tagName === "INPUT" || ae.tagName === "TEXTAREA" || ae.isContentEditable)) return;
      if (e.key === "Delete" || e.key === "Backspace") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      } else if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        e.stopPropagation();
        setCollapsed(false);
      } else if (e.key === "Escape") {
        setSelected(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selected, collapsed, onClose]);

  useEffect(() => {
    if (!selected || !collapsed) return;
    const onDown = (e: PointerEvent) => {
      if (markerRef.current && !markerRef.current.contains(e.target as Node)) {
        setSelected(false);
      }
    };
    window.addEventListener("pointerdown", onDown);
    return () => window.removeEventListener("pointerdown", onDown);
  }, [selected, collapsed]);

  // An Analyze card opens just right of the captured area, so the answer sits next to what it is
  // about. A card reopened from history goes back where it was; plain questions fan out.
  useLayoutEffect(() => {
    toFront();
    const a = seed.anchor;
    const card = cardRef.current;
    if (seed.place || !card) return;
    if (!a) {
      if (stack) {
        const r = card.getBoundingClientRect();
        setPos({ x: Math.max(EDGE, r.left - 28 * stack), y: Math.min(window.innerHeight - 160, r.top + 28 * stack) });
      }
      return;
    }
    const r = card.getBoundingClientRect();
    const askW = parseFloat(getComputedStyle(card).getPropertyValue("--ask-w")) || 0;
    const spot = besideArea(a, r.width, askW);
    if (spot.w < Math.floor(r.width)) setFitW(spot.w);
    const x = spot.x;
    const y = Math.max(EDGE, Math.min(a.y, window.innerHeight - Math.min(r.height, 320) - EDGE));
    setPos({ x, y });
    if (seed.area?.w) {
      pin({ x, y, w: spot.w, h: r.height }, a, a.w / seed.area.w, !!size);
      // Place is ready; write the pin into the note on the next tick.
      window.setTimeout(() => persistPinned(), 0);
    }
    // once, when the card opens
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  /** Follow the newest text only while the reader is at the bottom; scrolling up to reread stops it. */
  const stickRef = useRef(true);
  useEffect(() => {
    const el = bodyRef.current;
    if (el && stickRef.current) el.scrollTop = el.scrollHeight;
  }, [turns, live, thinking, error]);

  const ask = async (
    question: string,
    selection = "",
    via: ChatHost = host,
    files?: string[],
    images?: string[],
  ) => {
    if ((!question.trim() && !files?.length) || busyRef.current) return;
    const req = ++reqRef.current;
    const current = () => reqRef.current === req;
    busyRef.current = true;
    setError(null);
    setBusy(true);
    setUnsent(false);
    if (throttleTimerRef.current !== null) {
      clearTimeout(throttleTimerRef.current);
      throttleTimerRef.current = null;
    }
    liveRef.current = "";
    setLive("");
    setThinking("");
    stickRef.current = true;
    const fresh = convo.current !== via;
    if (fresh) noteSent.current = false;
    const parts: string[] = [];
    if (useNote && notePath && !noteSent.current && !files?.length) {
      try {
        await beforeAsk?.().catch(() => {});
        const text = noteText(await api.loadNote(notePath));
        if (text.trim()) parts.push(`My note "${noteTitle || "Untitled"}":\n"""\n${text.slice(0, 20000)}\n"""`);
        noteSent.current = true;
      } catch {
        /* answer without the note */
      }
    }
    // Selection is only extra context text — not the note file. Don't imply a note is attached.
    if (selection) parts.push(`Context:\n"""\n${selection}\n"""`);
    if (question.trim()) parts.push(question.trim());
    if (fresh) parts.push(BRIEFLY);
    setTurns((cur) => [
      ...(fresh ? [] : cur),
      {
        role: "user",
        text: question.trim(),
        ...(images && images.length ? { images } : null),
        ...(files && files.length ? { imagePaths: files } : null),
      },
    ]);
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    // One question at a time across cards: this one waits while another is being answered.
    if (asking++ > 0) setWaiting(true);
    const turn = takeTurn();
    const release = await new Promise<(() => void) | null>((done) => {
      ctrl.signal.addEventListener("abort", () => done(null), { once: true });
      void turn.then(done);
    });
    if (current()) setWaiting(false);
    if (!release) {
      asking--;
      void turn.then((r) => r());
      if (current()) {
        setBusy(false);
        busyRef.current = false;
        abortRef.current = null;
      }
      return;
    }
    // The model's view may show another card's chat now: go back to this one's, or, with no
    // address to go back to (a private chat), start over with the conversation so far.
    let prompt = parts.join("\n\n");
    let anew = fresh;
    const resume = fresh ? null : urlRef.current;
    if (!fresh && !resume && viewOwner[via] !== undefined && viewOwner[via] !== seed.id) {
      const before = turnsRef.current.slice(0, -1);
      anew = true;
      prompt = `Our conversation so far:\n"""\n${transcript(before)}\n"""\n\n${prompt}\n\n${BRIEFLY}`;
    }
    viewOwner[via] = seed.id;
    let soFar = "";
    try {
      const reply = await askInBackground({
        host: via,
        text: prompt,
        fresh: anew,
        resume,
        signal: ctrl.signal,
        filePaths: files,
        onThinking: (t) => {
          if (current()) setThinking(t);
        },
        onText: (t) => {
          if (!current()) return;
          // A blank poll, or a scrape that is only "Claude is responding…", must
          // not replace an answer that is already on screen. The status row below
          // the transcript stays up for the whole wait.
          const status =
            /^(?:(?:\S+\s+){0,4}is (?:responding|thinking|typing|writing|working)|responding|thinking|typing|writing|just now)[.…]*$/i;
          if (!t.trim() || t.split(/\n+/).every((line) => !line.trim() || status.test(line.trim()))) return;
          soFar = t;
          setLiveThrottled(t);
        },
      });
      // A run that a newer question replaced ends with an empty "done"; it must not
      // clear the waiting row of the question that is still being answered.
      if (throttleTimerRef.current !== null) {
        clearTimeout(throttleTimerRef.current);
        throttleTimerRef.current = null;
      }
      if (!current()) return;
      convo.current = via;
      setUrl(reply.url);
      const text = (reply.text || soFar || liveRef.current).trim();
      if (text) setTurns((cur) => [...cur, { role: "model", text, ...(reply.thinking ? { thinking: reply.thinking } : null) }]);
    } catch (e) {
      if (!current()) return;
      if (e instanceof ChatError && e.url) setUrl(e.url);
      setError({
        text: e instanceof Error ? e.message : String(e),
        signin: e instanceof ChatError && e.code === "signin",
        limit: e instanceof ChatError && e.limit,
      });
      convo.current = null;
    } finally {
      asking--;
      release();
      if (throttleTimerRef.current !== null) {
        clearTimeout(throttleTimerRef.current);
        throttleTimerRef.current = null;
      }
      liveRef.current = "";
      if (current()) {
        setLive("");
        setThinking("");
        setBusy(false);
        busyRef.current = false;
        abortRef.current = null;
      }
    }
  };

  useEffect(() => {
    if (seed.prior || seed.custom) return;
    // Custom: the capture waits for the question the user types.
    // Started from a timer the cleanup cancels: Strict Mode mounts twice in development, and a question
    // sent on the first mount is aborted by the simulated unmount, with nothing left to send it again.
    const timer = window.setTimeout(() => {
      if (startedRef.current) return;
      startedRef.current = true;
      const q = seed.analyze ? analyzePrompt(seed.analyze) : seed.question;
      const files = seed.imagePaths?.length ? seed.imagePaths : seed.imagePath ? [seed.imagePath] : undefined;
      void ask(q, seed.selection, host, files);
    }, 0);
    return () => window.clearTimeout(timer);
    // once per seed; the card is keyed by it
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const handleSend = useCallback(
    (question: string, images: PendingImage[]) => {
      // After switching sites the new chat has seen nothing: it gets the capture and what was said.
      const carry = unsentRef.current && turnsRef.current.length > 0;
      const first = (!!seed.custom && !turnsRef.current.some((t) => t.role === "user")) || carry;
      const firstFiles = seed.imagePaths?.length ? seed.imagePaths : imageRef.current ? [imageRef.current] : [];
      const earlier = carry ? `Our earlier conversation, with another assistant:\n"""\n${transcript(turnsRef.current)}\n"""` : "";
      const filePaths = [
        ...(first ? firstFiles : []),
        ...images.flatMap((a) => (a.filePaths?.length ? a.filePaths : [a.filePath])),
      ];
      const previewUrls = images.map((a) => a.previewUrl);
      if (images.length > 0) {
        imageRef.current = images[images.length - 1].filePath;
        const mapped = images.filter((a) => a.map).pop();
        if (mapped) areaMapRef.current = mapped.map;
      }
      void ask(question, earlier, hostRef.current, filePaths.length ? filePaths : undefined, previewUrls.length ? previewUrls : undefined);
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [seed.custom],
  );

  const handleStop = useCallback(() => {
    abortRef.current?.abort();
  }, []);

  /** Switching sites sends nothing: the new one starts a fresh chat with the next question
   *  (or with "Ask {name} this"), and gets the capture and what was said so far. */
  const switchHost = (next: ChatHost) => {
    if (next === host || busyRef.current) return;
    setHost(next);
    onHost(next);
    setUrl(null);
    setError(null);
    convo.current = null;
    setUnsent(true);
  };

  /** Ask the site this card was switched to what the card was about: the latest capture of
   *  the area with its prompt, or the last question with its context. */
  const askSwitched = (via: ChatHost = host) => {
    const image = imageRef.current;
    const last = [...turns].reverse().find((t) => t.role === "user")?.text ?? seed.question;
    const q = seed.analyze && image ? analyzePrompt(seed.analyze) : last;
    void ask(q, seed.selection, via, image ? [image] : undefined);
  };

  /** Out of messages on this site: try the same question on another one (asked for, not automatic). */
  const askElsewhere = (next: ChatHost) => {
    switchHost(next);
    askSwitched(next);
  };

  /** Scrolling over the model tabs walks through them; the request goes out once the wheel settles. */
  const hostsRef = useRef<HTMLDivElement>(null);
  const [wheelHost, setWheelHost] = useState<ChatHost | null>(null);
  const wheelRef = useRef({ acc: 0, timer: 0, at: null as ChatHost | null });
  const switchRef = useRef(switchHost);
  switchRef.current = switchHost;
  const hostRef2 = useRef(host);
  hostRef2.current = host;
  useEffect(() => {
    const el = hostsRef.current;
    if (!el) return;
    const order = ["claude", "chatgpt", "gemini"] as const;
    const onWheel = (e: WheelEvent) => {
      if (isMod(e) || (e.buttons & 4) !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      if (busyRef.current) return;
      const w = wheelRef.current;
      const d = Math.abs(e.deltaY) >= Math.abs(e.deltaX) ? e.deltaY : e.deltaX;
      w.acc += e.deltaMode === 1 ? d * 33 : d;
      if (Math.abs(w.acc) < 40) return;
      const dir = w.acc > 0 ? 1 : -1;
      w.acc = 0;
      const from = order.indexOf(w.at ?? hostRef2.current);
      const to = order[(Math.max(0, from) + dir + order.length) % order.length];
      w.at = to;
      setWheelHost(to);
      window.clearTimeout(w.timer);
      w.timer = window.setTimeout(() => {
        const pick = w.at;
        w.at = null;
        w.acc = 0;
        setWheelHost(null);
        if (pick) switchRef.current(pick);
      }, 450);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      el.removeEventListener("wheel", onWheel);
      window.clearTimeout(wheelRef.current.timer);
    };
    // The header is not mounted while the card is collapsed; attach again when it returns.
  }, [collapsed]);

  const startDrag = (e: React.PointerEvent<HTMLElement>) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest("button")) return;
    const card = cardRef.current;
    if (!card) return;
    e.preventDefault();
    const r = card.getBoundingClientRect();
    const dx = e.clientX - r.left;
    const dy = e.clientY - r.top;
    const head = e.currentTarget;
    head.setPointerCapture(e.pointerId);
    // The chat pane is a native view drawn over everything, so the card stays left of it.
    const askW = parseFloat(getComputedStyle(card).getPropertyValue("--ask-w")) || 0;
    const move = (ev: PointerEvent) => {
      const x = Math.max(4, Math.min(ev.clientX - dx, window.innerWidth - askW - r.width - 4));
      const y = Math.max(4, Math.min(ev.clientY - dy, window.innerHeight - 60));
      if (pinnedRef.current) {
        // A pinned card moves to a new spot on the note and stays pinned there.
        card.style.left = `${x}px`;
        card.style.top = `${y}px`;
        const c = card.getBoundingClientRect();
        repin({ x: c.left, y: c.top, w: c.width, h: c.height }, !!card.style.height);
        return;
      }
      setPos({ x, y });
    };
    const up = () => {
      if (!pinnedRef.current) rememberFree();
      head.removeEventListener("pointermove", move);
      head.removeEventListener("pointerup", up);
      head.removeEventListener("pointercancel", up);
    };
    head.addEventListener("pointermove", move);
    head.addEventListener("pointerup", up);
    head.addEventListener("pointercancel", up);
  };

  /** Drag any edge or corner. The card stays inside the window and left of the Ask pane. */
  const startResize = (edge: Edge) => (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const card = cardRef.current;
    if (!card) return;
    e.preventDefault();
    e.stopPropagation();
    const r = card.getBoundingClientRect();
    const askW = parseFloat(getComputedStyle(card).getPropertyValue("--ask-w")) || 0;
    const maxR = window.innerWidth - askW - 4;
    const maxB = window.innerHeight - 4;
    const sx = e.clientX;
    const sy = e.clientY;
    let next = { x: r.left, y: r.top, w: r.width, h: r.height };
    const handle = e.currentTarget;
    handle.setPointerCapture(e.pointerId);
    card.classList.add("resizing");
    // A pinned card is scaled with the note; its layout size is the screen size over that scale.
    const k = pinnedRef.current && r.width ? r.width / card.offsetWidth : 1;
    // Written straight to the element while dragging: re-rendering the answer at 240 Hz stutters.
    const apply = () => {
      card.style.left = `${next.x}px`;
      card.style.top = `${next.y}px`;
      card.style.right = "auto";
      card.style.width = `${next.w / k}px`;
      card.style.height = `${next.h / k}px`;
    };
    const move = (ev: PointerEvent) => {
      const dx = ev.clientX - sx;
      const dy = ev.clientY - sy;
      let { left, top, right, bottom } = { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
      if (edge.includes("e")) right = Math.min(maxR, Math.max(left + MIN_W, r.right + dx));
      if (edge.includes("w")) left = Math.max(4, Math.min(right - MIN_W, r.left + dx));
      if (edge.includes("s")) bottom = Math.min(maxB, Math.max(top + MIN_H, r.bottom + dy));
      if (edge.startsWith("n")) top = Math.max(4, Math.min(bottom - MIN_H, r.top + dy));
      next = { x: left, y: top, w: right - left, h: bottom - top };
      apply();
    };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", up);
      card.classList.remove("resizing");
      if (pinnedRef.current) {
        repin({ x: next.x, y: next.y, w: next.w, h: next.h }, true);
        return;
      }
      const sz = { w: Math.round(next.w), h: Math.round(next.h) };
      setPos({ x: next.x, y: next.y });
      setSize(sz);
      setFitW(null);
      rememberFree();
      localStorage.setItem("pl.quick.size", JSON.stringify(sz));
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", up);
  };

  /** Double-click an edge: back to the default size. */
  const resetSize = () => {
    const card = cardRef.current;
    if (card) {
      card.style.width = "";
      card.style.height = "";
      const c = card.getBoundingClientRect();
      if (pinnedRef.current) repin({ x: c.left, y: c.top, w: c.width, h: c.height }, false);
      else rememberFree();
    }
    setSize(null);
    setFitW(null);
    localStorage.removeItem("pl.quick.size");
  };

  const lastAnswer = [...turns].reverse().find((t) => t.role === "model")?.text ?? "";
  const firstQuestion =
    (turns.find((t) => t.role === "user" && t.text.trim())?.text ?? seed.question) ||
    (seed.analyze ? analyzeLabel(seed.analyze) : "Image query");
  /** What the Ask pane's box gets when the chat has no address to open (a private one). */
  const carried = turns.some((t) => t.role === "model")
    ? `${transcript(turns)}\n\n`
    : firstQuestion;

  if (collapsed) {
    return (
      <div
        ref={markerRef}
        className={`qa-marker${selected ? " selected" : ""}`}
        role="button"
        tabIndex={0}
        data-qid={seed.id}
        title="Analyze window (collapsed) — click to expand, drag to move"
        aria-label="Analyze window (collapsed)"
        onPointerDownCapture={toFront}
        style={{
          ...(pos ? { left: pos.x, top: pos.y } : null),
        }}
        onPointerDown={startMarkerDrag}
        onKeyDown={(e) => {
          if (e.key === "Delete" || e.key === "Backspace") {
            e.preventDefault();
            e.stopPropagation();
            onClose();
          } else if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            e.stopPropagation();
            setCollapsed(false);
          } else if (e.key === "Escape") {
            setSelected(false);
          }
        }}
      >
        <div className={`fold-mark${selected ? " selected" : ""}`}>
          <IcAnalyzeMarker size={22} />
        </div>
      </div>
    );
  }

  return (
    <>
    {seed.anchor && <AnalyzeMark rect={seed.anchor} area={seed.area} />}
    <div
      ref={cardRef}
      className={`qa-card${pinned ? " is-pinned" : ""}`}
      data-qid={seed.id}
      onPointerDownCapture={toFront}
      style={{
        ...(pos ? { left: pos.x, top: pos.y, right: "auto" } : null),
        ...(size ? { width: size.w, height: size.h } : null),
        ...(fitW ? { width: fitW } : null),
        ["--qa-k" as string]: textK,
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          onClose();
        }
      }}
    >
      {RESIZE_EDGES.map((edge) => (
        <div
          key={edge}
          className={`qa-rz qa-rz-${edge}`}
          aria-hidden
          title={edge.length === 2 ? "Drag to resize. Double-click for the default size." : undefined}
          onPointerDown={startResize(edge)}
          onDoubleClick={resetSize}
        />
      ))}
      <header className="qa-head" onPointerDown={startDrag}>
        <IcSpark size={14} />
        <div className="qa-hosts" role="tablist" ref={hostsRef} title="Scroll to switch models">
          {(["claude", "chatgpt", "gemini"] as const).map((h) => (
            <button
              key={h}
              type="button"
              role="tab"
              aria-selected={host === h}
              className={(wheelHost ?? host) === h ? "on" : ""}
              disabled={busy && host !== h}
              title={host === h ? CHAT_NAME[h] : `Ask ${CHAT_NAME[h]} instead`}
              aria-label={CHAT_NAME[h]}
              onClick={() => switchHost(h)}
            >
              <HostLogo host={h} size={14} />
            </button>
          ))}
        </div>
        <ModelPicker
          host={host}
          busy={busy}
          canOpen={() => asking === 0}
          refresh={turns.filter((t) => t.role === "model").length}
        />
        <div className="spacer" />
        {!!seed.area?.w && (
          <button
            className={`btn icon qa-pin${pinned ? " is-on" : ""}`}
            title={pinned ? "Pinned to the note. Click to unpin." : "Not pinned. Click to pin to the note."}
            aria-pressed={pinned}
            onClick={() => (pinned ? unpin() : pinAgain())}
          >
            <IcPin size={13} />
          </button>
        )}
        <div className="qa-head-actions">
          {onChangeArea && (seed.anchor || seed.analyze || seed.custom) && (
            <button
              className="btn icon"
              type="button"
              title="Change area"
              aria-label="Change area"
              onClick={onChangeArea}
            >
              <IcScan size={14} />
            </button>
          )}
          {(seed.anchor || seed.analyze || seed.custom) && (
            <button
              className="btn icon"
              type="button"
              title="Collapse"
              aria-label="Collapse"
              onClick={() => setCollapsed(true)}
            >
              <IcChevronUp size={14} />
            </button>
          )}
          <button
            className="btn icon"
            type="button"
            title={copied ? "Copied" : "Copy the answer"}
            disabled={!lastAnswer}
            onClick={() =>
              void navigator.clipboard.writeText(lastAnswer).then(() => {
                setCopied(true);
                window.setTimeout(() => setCopied(false), 1200);
              })
            }
          >
            {copied ? <span className="qa-ok"><IcCheck size={14} /></span> : <IcCopy size={14} />}
          </button>
          <button
            className="btn icon"
            type="button"
            title={
              url
                ? "Continue this chat in the Ask panel"
                : turns.length > 1
                  ? "Continue in the Ask panel (a new chat that starts with this conversation)"
                  : "Ask in the Ask panel"
            }
            onClick={() => onOpenPanel(host, url ? firstQuestion : carried, url)}
          >
            <IcWide size={14} />
          </button>
          <button className="btn icon" type="button" title="Close (Esc)" onClick={onClose}>
            <IcClose size={14} />
          </button>
        </div>
      </header>

      <div
        className="qa-body"
        ref={bodyRef}
        onScroll={(e) => {
          const el = e.currentTarget;
          stickRef.current = el.scrollHeight - el.scrollTop - el.clientHeight < 32;
        }}
      >
        {zoomTip && (
          <span className="qa-zoom-tip" aria-live="polite">
            {Math.round(textK * 100)}%
          </span>
        )}
        {shot && (
          <div className="qa-shot">
            <img src={shot} alt="Captured area" />
            {seed.analyze && (
              <span className="qa-shot-tag">
                <AnalyzeIcon action={seed.analyze} size={12} />
                {analyzeLabel(seed.analyze)}
              </span>
            )}
          </div>
        )}
        {rescanErr && <div className="qa-error"><p>{rescanErr}</p></div>}
        {seed.selection && !seed.imagePreview && (
          <div className="qa-sel" title={seed.selection}>
            “{seed.selection.length > 120 ? `${seed.selection.slice(0, 120)}…` : seed.selection}”
          </div>
        )}
        {turns.map((t, i) => (
          <TurnItem key={i} turn={t} />
        ))}
        {unsent && !busy && turns.length > 0 && (
          <div className="qa-unsent">
            <span>Not sent to {name} yet.</span>
            <button type="button" className="btn" onClick={() => askSwitched()}>
              Ask {name} this
            </button>
          </div>
        )}
        {busy && (
          <div className="qa-turn-a" role="status" aria-live="polite">
            {live.trim() ? (
              <StreamingAnswer live={live} thinking={thinking} name={name} />
            ) : (
              <div className="qa-pending">
                <span className="qa-pending-head">
                  <IcSpark size={14} />
                  <span className="qa-shimmer">
                    {waiting ? messages.quickWaiting : thinking ? thinkingStep(thinking) || `${name} is thinking` : `${name} is responding`}
                  </span>
                </span>
                {thinking.includes("\n") && <ThoughtsText text={thinking} live className="qa-pending-thoughts" />}
              </div>
            )}
          </div>
        )}
        {error && (
          <div className="qa-error">
            <p>{error.text}</p>
            {error.limit ? (
              <div className="qa-error-acts">
                {CHAT_HOSTS.filter((h) => h !== host).map((h) => (
                  <button key={h} className="btn" type="button" onClick={() => askElsewhere(h)}>
                    Ask {CHAT_NAME[h]} instead
                  </button>
                ))}
              </div>
            ) : (
              <button className="btn" type="button" onClick={() => onOpenPanel(host, firstQuestion, error.signin ? null : url)}>
                {error.signin ? `Sign in to ${name}` : "Open the Ask panel"}
              </button>
            )}
          </div>
        )}
      </div>

      <QuickAskComposer
        busy={busy}
        name={name}
        host={host}
        hasTurns={turns.length > 0}
        custom={seed.custom}
        anchor={seed.anchor}
        analyze={seed.analyze}
        area={seed.area}
        cardRef={cardRef}
        onSend={handleSend}
        onStop={handleStop}
        onRescanErr={setRescanErr}
      />
    </div>
    </>
  );
});
