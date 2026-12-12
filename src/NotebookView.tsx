import { markdownBlocks } from "./mdBlocks";
import { ReactNode, RefObject, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { actionsFor, ActionId, isCapturing, keyChord, mouseChord } from "./controls";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { MoodlePane } from "./MoodlePane";
import {
  finishMoodleDrag,
  moodleDragSnapshot,
  setMoodleFileInserter,
  subscribeMoodleDrag,
  type MoodleDragGhost,
} from "./moodleBridge";
import katex from "katex";
import { MathfieldElement } from "mathlive";
import "mathlive/fonts.css";
import { QuickAskField, QuickSeed } from "./QuickAsk";
import {
  api,
  CanvasObject,
  FileObject,
  HomeTile,
  GifHit,
  GroupObject,
  ImageObject,
  newId,
  NoteDocument,
  NoteListItem,
  NotePayload,
  NotebookInfo,
  SeparatorEntry,
  NotebookUiState,
  PaperStyle,
  PdfObject,
  pdfNumberingDefault,
  resolveAutoHideMode,
  SavedQuickCard,
  Separators,
  Settings,
  TextObject,
} from "./api";
import { AutoHideSelector } from "./AutoHideSelector";
import { CanvasEditor, CanvasViewApi, objectBBox, Tool } from "./CanvasEditor";
import { DrawOptionsPop, ToolWheel } from "./toolWheel";
import { GifPicker } from "./gifPicker";
import { collapsedIds, placeNew } from "./group";
import { messages } from "./copy/messages";
import { fail, finish, track, update } from "./activity";
import { relativeDay, useToday } from "./relativeDate";
import { pdfAspects, pdfPlacement } from "./pdfDoc";
import { pdfSize } from "./pdfLayout";
import { FoldSections, LazyPdfStatic, type FoldSection, type PageOnly } from "./render/pdfStatic";
import { imageSizeOf, importMedia, Imported, MediaInfo, mediaUrl, pickMedia, putMedia } from "./media";

/** An imported PDF and its page shapes, ready to place. */
type PlacedPdf = Imported & { aspects: number[] };

const infoOf = (m: Imported): MediaInfo => ({ mime: m.mime, size: m.size });
import { quizHistoryOf, setOpenQuizNote, withQuiz } from "./quizHistory";
import { openStudyMenu } from "./StudyMenu";
import { ERASER_SIZES, EraserMode, EraserSize } from "./eraser";
import { CustomColorPicker, pushColorHistory } from "./colorPicker";
import {
  BULLET_GLYPHS,
  DEFAULT_FONT,
  DEFAULT_SIZE,
  FONT_SIZES,
  MAX_FONT_SIZE,
  MIN_FONT_SIZE,
  stepFontSize,
  FONTS,
  FormatState,
  htmlToBlocks,
  mathHtml,
  blocksPlainText,
  readFormatState,
  readFormatStateFromContent,
  renderMathInto,
} from "./richtext";
import {
  insertBlockHtmlAtSelection,
  insertHtmlAtSelection,
  restoreSelection,
  SavedSelection,
  saveSelection,
  applyToAllContent,
  normalizeDecorations,
  setFontFamily,
  setFontSize,
  setHighlight,
  setTextColor,
} from "./formatting";
import {
  ConfirmDialog,
  ConfirmState,
  ContextMenu,
  MenuItem,
  Modal,
  PromptDialog,
  PromptState,
  coverGradient,
  fitImage,
} from "./ui";
import {
  IcArrow,
  IcAttach,
  IcEllipse,
  IcLine,
  IcArrowFree,
  IcArrowStraight,
  IcTipDrawn,
  IcTipOpen,
  IcTipFull,
  IcBodySingle,
  IcBodyDouble,
  IcRect,
  IcAsk,
  IcBook,
  IcCalendar,
  IcCheck,
  IcChevron,
  IcChevronUp,
  IcClose,
  IcCollapse,
  IcCursor,
  IcDoc,
  IcEraseArea,
  IcEraser,
  IcEraseShape,
  IcExport,
  IcExportMulti,
  IcFullscreen,
  IcEye,
  IcHighlighter,
  IcHome,
  IcLasso,
  IcLast,
  IcImage,
  IcGif,
  IcMedia,
  IcPdf,
  IcFold,
  IcMath,
  IcMix,
  IcMoon,
  IcPen,
  IcPlus,
  IcRedo,
  IcRename,
  IcSave,
  IcSearch,
  IcSettings,
  IcSpark,
  IcSun,
  IcTable,
  IcTrash,
  IcUndo,
} from "./icons";
import {
  hasOpenedNotebookInSession,
  getNotebookSession,
  recordNotebookSession,
} from "./session";
import { FILE_CHIP_H, IMAGE_EXTS, fileExt, makeFileObject } from "./fileChip";
import { IS_MAC, isMod, keyLabel } from "./platform";
import { quitCancel, quitStep } from "./quitSteps";
import { A4_LANDSCAPE, sheetOf } from "./pageSheet";
import { appendPages, clampObjectToPage, defaultPaged, nearestPage, pagedOf, pageRect, pageSize, type Paged } from "./paged";

type Ribbon = "File" | "Edit" | "Draw" | "View";
const RIBBON_ORDER: Ribbon[] = ["File", "Edit", "Draw", "View"];

/** Canvas y at the top of the viewport is `-cam.y / cam.z`. Past this, the title hides. */
const TITLE_AUTOHIDE_Y = 48;
/** Stay hidden until the view is this close to the top, so the row does not flicker. */
const TITLE_AUTOSHOW_Y = 24;
/** Shared title hysteresis: hide past hideAt, stay hidden until back under showAt. */
function axisAway(prev: boolean, pos: number, hideAt: number, showAt: number) {
  return prev ? pos > showAt : pos > hideAt;
}

/** When content comes within this pad (px) outside the sidebar, trigger auto-collapse. */
const SIDE_AUTOHIDE_PAD = 80;
/** Content must move past this offset border before the sidebar will unhide, eliminating jitter. */
const SIDE_AUTOSHOW_PAD = 135;
/** Animation cooldown (ms) so rapid flip-flops during CSS transition are prevented. */
const SIDE_COOLDOWN_MS = 280;

export function sortNotesList(notes: NoteListItem[], sort: string = "name"): NoteListItem[] {
  const list = [...notes];
  const byName = (a: NoteListItem, b: NoteListItem) =>
    a.title.localeCompare(b.title, "hu", { numeric: true, sensitivity: "base" });
  /** chrono emits ns-precision RFC3339; truncate to ms so Date.parse is reliable. */
  const ts = (iso: string) => {
    if (!iso) return 0;
    const t = Date.parse(iso.replace(/(\.\d{3})\d+/, "$1"));
    return Number.isFinite(t) ? t : 0;
  };
  list.sort((a, b) => {
    if (sort.startsWith("name")) {
      const c = byName(a, b);
      return sort === "name_desc" ? -c : c;
    }
    const ta = ts(a.created);
    const tb = ts(b.created);
    if (ta !== tb) {
      // created = oldest→newest (top→bottom); created_desc = newest first (later toward top)
      return sort === "created_desc" ? tb - ta : ta - tb;
    }
    return byName(a, b);
  });
  return list;
}

export function getTopContentCam(
  objects: CanvasObject[] | undefined,
  heights: Record<string, number>,
): { x: number; y: number; z: number } {
  if (!objects || objects.length === 0) {
    return { x: 60, y: 40, z: 1 };
  }
  let minY = Infinity;
  let minX = Infinity;
  for (const o of objects) {
    const b = objectBBox(o, heights);
    minY = Math.min(minY, b.y);
    minX = Math.min(minX, b.x);
  }
  if (!Number.isFinite(minY)) {
    return { x: 60, y: 40, z: 1 };
  }
  return {
    x: Number.isFinite(minX) && minX < 60 ? 60 - minX : 60,
    y: 40 - minY,
    z: 1,
  };
}

const PDF_ZOOM_MIN = 0.4;
const PDF_ZOOM_MAX = 10;

/** Which sheet point sits under the cursor, so a zoom keeps that point still. */
function pdfZoomAnchor(sc: HTMLElement, clientX: number, clientY: number) {
  const els = Array.from(sc.querySelectorAll<HTMLElement>(":scope > .pdf-page"));
  if (!els.length) return null;
  let index = 0;
  let best = Infinity;
  els.forEach((el, i) => {
    const r = el.getBoundingClientRect();
    const dx = clientX < r.left ? r.left - clientX : clientX > r.right ? clientX - r.right : 0;
    const dy = clientY < r.top ? r.top - clientY : clientY > r.bottom ? clientY - r.bottom : 0;
    const d = dx + dy;
    if (d < best) {
      best = d;
      index = i;
    }
  });
  const r = els[index].getBoundingClientRect();
  return {
    index,
    fx: r.width > 0 ? (clientX - r.left) / r.width : 0.5,
    fy: r.height > 0 ? (clientY - r.top) / r.height : 0.5,
    clientX,
    clientY,
  };
}
const PDF_TITLE_PT = 15;
const PDF_TITLE_GAP = 20;
const PDF_TITLE_BLOCK = PDF_TITLE_PT * (96 / 72) + PDF_TITLE_GAP;

const LOCAL_DATE = new Intl.DateTimeFormat(undefined, {
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
});
const LOCAL_DATETIME = new Intl.DateTimeFormat(undefined, {
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
});

/* ── drawing preferences (app-wide, survive restarts) ── */

const DRAW_PREFS_KEY = "paperlike-draw-prefs";
const LAST_TOOL_COLORS_KEY = "pl.tool.lastColors";
const DRAW_WIDTHS = [0.5, 1, 2, 4, 8];

/** A note's name without the folder and the `.note`/`.notp` ending. */
const noteStem = (p: string) => p.replace(/^.*[\\/]/, "").replace(/\.(note|notp)$/i, "");

/** Where a note was last looked at, from the saved UI state of its notebook. */
function savedCam(ui: { cams?: Record<string, [number, number, number]> } | undefined, notePath: string): { x: number; y: number; z: number } | null {
  const c = ui?.cams?.[noteStem(notePath)];
  return c && c.every(Number.isFinite) && c[2] > 0 ? { x: c[0], y: c[1], z: c[2] } : null;
}
/** Button label for a stroke width (0.5 reads as a half). */
const widthLabel = (w: number) => (w === 0.5 ? "½" : String(w));
/** null = theme ink (dark on light paper, light on dark paper). */
const PEN_QUICK_COLORS: (string | null)[] = [null, "#d64545", "#3f7fd6", "#4caf6d", "#e8853d"];

const HL_WIDTHS = [8, 14, 22];
const HL_COLORS = ["#ffe066", "#9be38f", "#8ccfff", "#ffadd6", "#ffc078"];

type LastToolColors = { pen?: string; highlighter?: string; text?: string };

function loadLastToolColors(): LastToolColors {
  try {
    const p = JSON.parse(localStorage.getItem(LAST_TOOL_COLORS_KEY) ?? "{}") as LastToolColors;
    const hex = (c: unknown) => (typeof c === "string" && /^#[0-9a-f]{3,8}$/i.test(c) ? c : undefined);
    return { pen: hex(p.pen), highlighter: hex(p.highlighter), text: hex(p.text) };
  } catch {
    return {};
  }
}

function isDefaultPenColor(c: string | null): boolean {
  if (c == null) return true;
  return PEN_QUICK_COLORS.some((d) => d != null && d.toLowerCase() === c.toLowerCase());
}

function isDefaultHlColor(c: string): boolean {
  return HL_COLORS.some((d) => d.toLowerCase() === c.toLowerCase());
}

type DrawPrefs = {
  color: string | null;
  width: number;
  eraserMode: EraserMode;
  eraserSize: EraserSize;
  hlColor: string;
  hlWidth: number;
  hlOpacity: number;
  arrowMode: "free" | "straight";
  arrowHead: "drawn" | "open" | "full";
  arrowBody: "single" | "double";
};

type ArrowPrefs = Pick<DrawPrefs, "arrowMode" | "arrowHead" | "arrowBody">;
const ARROW_CHOICES: { [K in keyof ArrowPrefs]: [ArrowPrefs[K], ReactNode, string][] } = {
  arrowMode: [
    ["free", <IcArrowFree key="f" />, "Free: follows your stroke"],
    ["straight", <IcArrowStraight key="s" />, "Straight: a dragged line"],
  ],
  arrowHead: [
    ["drawn", <IcTipDrawn key="d" />, "Hand-drawn tip"],
    ["open", <IcTipOpen key="o" />, "Open tip"],
    ["full", <IcTipFull key="f" />, "Filled tip"],
  ],
  arrowBody: [
    ["single", <IcBodySingle key="s" />, "Single line"],
    ["double", <IcBodyDouble key="d" />, "Double line, like ⇒"],
  ],
};

/** Area / Shape eraser, as icons. Also shown with the ink tools: the pen's eraser end and a
 *  held right-click erase from them too. */
function EraserModeSeg({ mode, pick }: { mode: EraserMode; pick: (mode: EraserMode) => void }) {
  const opts: [EraserMode, React.ReactNode, string][] = [
    ["area", <IcEraseArea key="a" size={16} />, "Area: erase only what is under the eraser ring"],
    ["shape", <IcEraseShape key="s" size={16} />, "Shape: remove every whole stroke or shape the eraser touches"],
  ];
  return (
    <div className="seg" title="Eraser mode (Shift+E toggles)">
      {opts.map(([m, icon, hint]) => (
        <button
          key={m}
          type="button"
          className={`btn icon ${mode === m ? "active" : ""}`}
          title={hint}
          aria-label={hint}
          aria-pressed={mode === m}
          onClick={() => pick(m)}
        >
          {icon}
        </button>
      ))}
    </div>
  );
}

function ArrowOptions({ prefs, pick }: { prefs: ArrowPrefs; pick: (patch: Partial<ArrowPrefs>) => void }) {
  return (
    <>
      {(Object.keys(ARROW_CHOICES) as (keyof ArrowPrefs)[]).map((k) => (
        <div key={k} className="seg">
          {ARROW_CHOICES[k].map(([v, icon, hint]) => (
            <button key={v} className={`btn icon-opt ${prefs[k] === v ? "active" : ""}`} title={hint} aria-label={hint} onClick={() => pick({ [k]: v })}>
              {icon}
            </button>
          ))}
        </div>
      ))}
    </>
  );
}

function loadDrawPrefs(): DrawPrefs {
  const base: DrawPrefs = {
    color: null,
    width: 2,
    eraserMode: "area",
    eraserSize: "M",
    hlColor: HL_COLORS[0],
    hlWidth: 14,
    hlOpacity: 0.4,
    arrowMode: "free",
    arrowHead: "drawn",
    arrowBody: "single",
  };
  try {
    const p = JSON.parse(localStorage.getItem(DRAW_PREFS_KEY) ?? "{}") as Partial<DrawPrefs>;
    return {
      color: typeof p.color === "string" ? p.color : null,
      width: DRAW_WIDTHS.includes(p.width as number) ? (p.width as number) : base.width,
      eraserMode: p.eraserMode === "shape" ? "shape" : "area",
      eraserSize: p.eraserSize && p.eraserSize in ERASER_SIZES ? p.eraserSize : base.eraserSize,
      hlColor: typeof p.hlColor === "string" ? p.hlColor : base.hlColor,
      hlWidth: HL_WIDTHS.includes(p.hlWidth as number) ? (p.hlWidth as number) : base.hlWidth,
      hlOpacity: typeof p.hlOpacity === "number" ? Math.min(0.72, Math.max(0.15, p.hlOpacity)) : base.hlOpacity,
      arrowMode: p.arrowMode === "straight" ? "straight" : "free",
      arrowHead: p.arrowHead === "open" || p.arrowHead === "full" ? p.arrowHead : "drawn",
      arrowBody: p.arrowBody === "double" ? "double" : "single",
    };
  } catch {
    return base;
  }
}

function themeInk(theme: string): string {
  return theme === "dark" ? "#ece7df" : "#23201c";
}

/* ── text formatting defaults (app-wide, survive restarts) ── */

const TEXT_PREFS_KEY = "paperlike-text-prefs";

/** The typing style new text starts with. color null = theme ink. */
type TextPrefs = { font: string; size: number; color: string | null; hl: string };

function loadTextPrefs(): TextPrefs {
  const base: TextPrefs = { font: DEFAULT_FONT, size: DEFAULT_SIZE, color: null, hl: "#ffe066" };
  const isHex = (c: unknown): c is string => typeof c === "string" && /^#[0-9a-f]{3,8}$/i.test(c);
  try {
    const p = JSON.parse(localStorage.getItem(TEXT_PREFS_KEY) ?? "{}") as Partial<TextPrefs>;
    return {
      font: typeof p.font === "string" && p.font.trim() ? p.font : base.font,
      size: typeof p.size === "number" && p.size >= 5 && p.size <= 200 ? p.size : base.size,
      color: isHex(p.color) ? p.color : null,
      hl: isHex(p.hl) ? p.hl : base.hl,
    };
  } catch {
    return base;
  }
}

/** Rebindable tool actions (see controls.ts) and the tool each one picks. */
const TOOL_ACTIONS: Partial<Record<ActionId, Tool>> = {
  "tool.select": "select",
  "tool.lasso": "lasso",
  "tool.pen": "pen",
  "tool.highlighter": "highlighter",
  "tool.smart": "smart",
  "tool.eraser": "eraser",
  "tool.rect": "rect",
  "tool.ellipse": "ellipse",
  "tool.line": "line",
  "tool.arrow": "arrow",
};

/**
 * Case-insensitive matches of `q` in the editor's text windows, in reading order
 * (top-to-bottom, then left-to-right). Matches never span two paragraphs or table cells.
 */
function findRanges(q: string): Range[] {
  const wins = [...document.querySelectorAll<HTMLElement>(".editor-pane .canvas-world .text-window .content")];
  wins.sort((a, b) => {
    const ra = a.getBoundingClientRect();
    const rb = b.getBoundingClientRect();
    return Math.abs(ra.top - rb.top) > 4 ? ra.top - rb.top : ra.left - rb.left;
  });
  const out: Range[] = [];
  for (const root of wins) {
    const nodes: { node: Text; start: number }[] = [];
    let text = "";
    let lastBlock: Element | null = null;
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
      acceptNode: (n) =>
        n.parentElement?.closest(".pl-math") ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT,
    });
    for (let n = walker.nextNode() as Text | null; n; n = walker.nextNode() as Text | null) {
      const block = n.parentElement?.closest(".p, p, li, td, th, h1, h2, h3") ?? root;
      if (lastBlock && block !== lastBlock) text += "\u0000";
      lastBlock = block;
      nodes.push({ node: n, start: text.length });
      text += n.data;
    }
    const hay = text.toLowerCase();
    const locate = (pos: number, end: boolean) => {
      for (let i = nodes.length - 1; i >= 0; i--) {
        const { node, start } = nodes[i];
        if (end ? start < pos : start <= pos) return { node, offset: pos - start };
      }
      return null;
    };
    for (let i = hay.indexOf(q); i >= 0; i = hay.indexOf(q, i + q.length)) {
      const a = locate(i, false);
      const b = locate(i + q.length, true);
      if (!a || !b) continue;
      const r = document.createRange();
      r.setStart(a.node, a.offset);
      r.setEnd(b.node, b.offset);
      out.push(r);
    }
  }
  return out;
}

export function huDate(iso: string): string {
  const d = new Date(iso);
  return isNaN(d.getTime()) ? "" : LOCAL_DATE.format(d);
}
export function huDateTime(iso: string): string {
  const d = new Date(iso);
  return isNaN(d.getTime()) ? "" : LOCAL_DATETIME.format(d);
}

type Props = {
  mode: "notebook" | "standalone";
  path: string;
  settings: Settings;
  onSettings: (s: Settings) => void;
  onHome: () => void;
  homeTiles: HomeTile[];
  onSwitch: (path: string, kind: "notebook" | "note") => void;
  onToast: (m: string) => void;
  /** Currently open note path (driven by app navigation history). */
  activeNotePath?: string;
  /** First note settled after opening a notebook — sync into history without pushing. */
  onNoteOpened?: (notePath: string) => void;
  /** User chose another note in the sidebar — push history. */
  onNoteUserOpen?: (notePath: string) => void;
  initialFind?: string;
  /** Opened from Home's Export…: show the export dialog for every note as soon as the list is here. */
  initialExport?: boolean;
  onOpenSettings: () => void;
  /** Customer trial is over: read and navigate, do not edit. */
  expired?: boolean;
  onQuickAsk: (seed: QuickSeed) => void;
  onCalc?: () => void;
  onAnalyze?: () => void;
  /** Hands the parent a way to save the open note right now. */
  onRegisterSave?: (save: (() => Promise<void>) | null) => void;
  /** Pinned Analyze cards loaded with the note (restore into open cards). */
  onQuickCardsLoaded?: (notePath: string, cards: SavedQuickCard[]) => void;
  /** Hands the parent a way to write/clear a pinned card on the open note. */
  onRegisterQuickPersist?: (write: ((card: SavedQuickCard | null, id: number) => void) | null) => void;
  /** A floating Moodle window is already open, so this view must not open a second one. */
  moodleHeld?: boolean;
  /** Dock the floating window back beside this notebook's note. */
  moodleDock?: { path: string; n: number } | null;
  /** Detach Moodle for this notebook into the floating window. */
  onFloatMoodle?: (name: string, preservePage: boolean) => void;
  /** Called after a scratch note is moved into Notes or a notebook. */
  onScratchKept?: (newPath: string, notebookDir: string | null) => void;
  /** Called after a note is converted between `.note` and `.notp`. */
  onNoteConverted?: (newPath: string) => void;
};

/** chrono strftime patterns offered for "Add today"; the first is the default. */
const TODAY_FORMATS = ["%Y-%m-%d", "%Y-%m-%d (%a)", "%d.%m.%Y", "%m-%d", "%m.%d"];
/** Typed after the date so the rest of the title can follow straight away. */
const TODAY_GAP = "  ";

/** Live preview of a strftime pattern (only the specifiers used above). */
function fmtToday(d: Date, f: string): string {
  const p2 = (n: number) => String(n).padStart(2, "0");
  return f
    .replace(/%Y/g, String(d.getFullYear()))
    .replace(/%m/g, p2(d.getMonth() + 1))
    .replace(/%d/g, p2(d.getDate()))
    .replace(/%a/g, d.toLocaleDateString("en-US", { weekday: "short" }));
}

/** The file part of a staged citation name: "<note> <n> - <media file>.pdf". */
function citedPdfName(title: string): string {
  const file = (title.split(/[/\\]/).pop() ?? title).trim();
  const part = file.includes(" - ") ? file.slice(file.lastIndexOf(" - ") + 3) : file;
  return part.toLowerCase();
}

function mediaFile(media: string): string {
  return (media.split(/[/\\]/).pop() ?? media).toLowerCase();
}

function isScratchEmpty(doc: NoteDocument, title: string): boolean {
  if (title.trim()) return false;
  for (const o of doc.canvas.objects) {
    if (o.type !== "text") return false;
    if (blocksPlainText(o.blocks).trim()) return false;
    if (o.blocks.some((b) => b.kind === "table" || b.runs.some((r) => Boolean(r.math)))) return false;
  }
  return true;
}

export function NotebookView({
  mode,
  path,
  settings,
  onSettings,
  onHome,
  homeTiles,
  onSwitch,
  onToast,
  activeNotePath,
  onNoteOpened,
  onNoteUserOpen,
  initialFind,
  initialExport = false,
  onOpenSettings,
  expired = false,
  onQuickAsk,
  onCalc,
  onAnalyze,
  onRegisterSave,
  onQuickCardsLoaded,
  onRegisterQuickPersist,
  moodleHeld = false,
  moodleDock = null,
  onFloatMoodle,
  onScratchKept,
  onNoteConverted,
}: Props) {
  const today = useToday();
  const [info, setInfo] = useState<NotebookInfo | null>(null);
  const [moodleOpen, setMoodleOpen] = useState(false);
  const [tourAt, setTourAt] = useState("");
  const [moodlePreserve, setMoodlePreserve] = useState(false);
  const [moodleHint, setMoodleHint] = useState(false);
  /** Adds a file downloaded in the Moodle pane (docked or floating) to the open note. */
  const insertFileRef = useRef<(file: Imported) => void>(() => {});
  // Files dragged in from Explorer (Tauri delivers paths, not DOM drop events).
  const dropPathsRef = useRef<(paths: string[], at?: { x: number; y: number }) => void>(() => {});
  const [fileDrop, setFileDrop] = useState(false);
  useEffect(() => {
    let alive = true;
    let stop: (() => void) | undefined;
    void getCurrentWebview()
      .onDragDropEvent((ev) => {
        const p = ev.payload;
        if (p.type === "enter") {
          setFileDrop(p.paths.length > 0);
          return;
        }
        if (p.type === "over") return;
        setFileDrop(false);
        if (p.type !== "drop" || !p.paths.length) return;
        // Windows reports physical pixels. On macOS wry reports points (CSS pixels) even though
        // Tauri types them as PhysicalPosition, so dividing by the Retina scale would halve them.
        const dpr = IS_MAC ? 1 : window.devicePixelRatio || 1;
        const at = viewRef.current?.point(p.position.x / dpr, p.position.y / dpr);
        dropPathsRef.current(p.paths, at);
      })
      .then((un) => {
        if (alive) stop = un;
        else un();
      });
    return () => {
      alive = false;
      stop?.();
    };
  }, []);
  const [dragGhost, setDragGhost] = useState<MoodleDragGhost | null>(null);
  const dragLand = useRef<{ token: number; x: number; y: number } | null>(null);
  const dragReady = useRef<{ token: number; file: PlacedPdf; preview: string } | null>(null);
  const dragPrep = useRef(0);
  const dragPlaced = useRef(new Set<number>());
  const [note, setNote] = useState<NotePayload | null>(null);
  const sheet = sheetOf(note);
  const [dirty, setDirty] = useState(false);
  const [saveInFlight, setSaveInFlight] = useState(false);
  const [savedFlash, setSavedFlash] = useState(false);
  const savedFlashTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [openRibbons, setOpenRibbons] = useState<Set<Ribbon>>(() => new Set(["Edit"]));
  const [titleScrolledAway, setTitleScrolledAway] = useState(false);
  /** Keep the title open after a manual reveal until the canvas returns to the top. */
  const [titleHoldOpen, setTitleHoldOpen] = useState(false);
  const onRibbonTab = (r: Ribbon, e: React.MouseEvent) => {
    if (e.ctrlKey || e.metaKey) {
      setOpenRibbons((prev) => {
        const next = new Set(prev);
        if (next.has(r)) {
          if (next.size > 1) next.delete(r);
        } else {
          next.add(r);
        }
        return next;
      });
    } else {
      setOpenRibbons(new Set([r]));
    }
  };
  const [ui, setUi] = useState<NotebookUiState>({
    sort: "name",
    sidebar_width: 224,
    sidebar_collapsed: false,
  });
  const uiRef = useRef(ui);
  uiRef.current = ui;
  const [listFilter, setListFilter] = useState("");
  const noteListRef = useRef<HTMLUListElement>(null);
  const [switcher, setSwitcher] = useState(false);
  const [switchFilter, setSwitchFilter] = useState("");
  const [tool, setTool] = useState<Tool>("select");
  const [wheel, setWheel] = useState<{ x: number; y: number; at: number } | null>(null);
  const [drawPop, setDrawPop] = useState<{ x: number; y: number } | null>(null);
  const [gifOpen, setGifOpen] = useState(false);
  const [drawPrefs, setDrawPrefs] = useState<DrawPrefs>(loadDrawPrefs);
  const [lastToolColors, setLastToolColors] = useState<LastToolColors>(() => loadLastToolColors());
  const rememberToolColor = (toolKey: keyof LastToolColors, c: string | null | undefined) => {
    if (!c || !/^#[0-9a-f]{3,8}$/i.test(c)) return;
    if (toolKey === "pen" && isDefaultPenColor(c)) return;
    if (toolKey === "highlighter" && isDefaultHlColor(c)) return;
    if (toolKey === "text" && PALETTE.some((d) => d.toLowerCase() === c.toLowerCase())) return;
    setLastToolColors((prev) => {
      if (prev[toolKey]?.toLowerCase() === c.toLowerCase()) return prev;
      const next = { ...prev, [toolKey]: c };
      try {
        localStorage.setItem(LAST_TOOL_COLORS_KEY, JSON.stringify(next));
      } catch {
        /* ignore */
      }
      return next;
    });
  };
  const drawColor = drawPrefs.color ?? themeInk(settings.theme);
  const drawWidth = drawPrefs.width;
  const updateDrawPrefs = (patch: Partial<DrawPrefs>) =>
    setDrawPrefs((p) => {
      const next = { ...p, ...patch };
      try {
        localStorage.setItem(DRAW_PREFS_KEY, JSON.stringify(next));
      } catch {
        /* quota / private mode */
      }
      return next;
    });
  const viewRef = useRef<CanvasViewApi | null>(null);
  const [bulletStyle, setBulletStyle] = useState("disc");
  const [format, setFormat] = useState<FormatState | null>(null);
  const [mathEdit, setMathEdit] = useState<
    { target: HTMLElement; initial: string; isNew: boolean; id: number } | null
  >(null);
  const mathEditSeq = useRef(0);
  const mathInsertRef = useRef<() => void>(() => {});
  const [textPrefs, setTextPrefs] = useState<TextPrefs>(loadTextPrefs);
  const updateTextPrefs = (patch: Partial<TextPrefs>) =>
    setTextPrefs((p) => {
      const next = { ...p, ...patch };
      try {
        localStorage.setItem(TEXT_PREFS_KEY, JSON.stringify(next));
      } catch {
        /* quota / private mode */
      }
      return next;
    });
  const defaultFont = textPrefs.font;
  const defaultSize = textPrefs.size;
  const [sizeDraft, setSizeDraft] = useState<string | null>(null);
  /** What the text colour button shows and applies; "Default" shows as plain black/white. */
  const lastColor = textPrefs.color ?? (settings.theme === "dark" ? "#ffffff" : "#000000");
  const lastHl = textPrefs.hl;
  const [findOpen, setFindOpen] = useState(!!initialFind);
  const [findQ, setFindQ] = useState(initialFind ?? "");
  const [renaming, setRenaming] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [titleDraft, setTitleDraft] = useState("");
  const titleDraftRef = useRef(titleDraft);
  titleDraftRef.current = titleDraft;
  const titleInputRef = useRef<HTMLInputElement>(null);
  const [ctx, setCtx] = useState<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const [confirm, setConfirm] = useState<ConfirmState>(null);
  const [prompt, setPrompt] = useState<PromptState>(null);
  const [guard, setGuard] = useState<{ then: () => void; scratch?: boolean } | null>(null);
  const [sbDragging, setSbDragging] = useState(false);

  // export flow
  const [exportSel, setExportSel] = useState<Record<string, boolean> | null>(null);
  const [sepDrag, setSepDrag] = useState<{ id: string; to: number } | null>(null);
  const [sepEdit, setSepEdit] = useState<{ id: string; title: string } | null>(null);
  const sepDragRef = useRef(sepDrag);
  sepDragRef.current = sepDrag;
  const [exportOpts, setExportOpts] = useState<{
    multi: boolean;
    paths: string[];
  } | null>(null);
  const dragCheck = useRef<{ start: string; startVal: boolean } | null>(null);

  // pdf preview
  const [pdf, setPdf] = useState<{
    scale: number;
    page: number;
    /** Canvas area per sheet: `scale` canvas -> sheet, (`ox`, `oy`) its offset inside the margins
     *  below the title. `clip` pages (one PDF page each, or notes beside them) show only their `w` × `h` area.
     *  `only`: the objects and PDF pages this page draws, when PDF pages and notes are paged apart. */
    pages: {
      x: number;
      y: number;
      w: number;
      h: number;
      scale: number;
      ox: number;
      oy: number;
      clip: boolean;
      only: PageOnly | null;
      titleBlock: number;
      title?: string;
      /** A fold appendix sheet (after the note's pages): these folds, read-only. */
      sections?: FoldSection[];
    }[];
    /** Collapsed folds' labels (L1, ...), beside their markers. */
    foldLabels: Record<string, string>;
  } | null>(null);
  const [pdfZoom, setPdfZoom] = useState(1);
  const pdfZoomRef = useRef(1);
  const pdfPreviewRef = useRef<HTMLDivElement>(null);
  const pdfScrollRef = useRef<HTMLDivElement>(null);
  const pdfZoomAnchorRef = useRef<ReturnType<typeof pdfZoomAnchor>>(null);

  useEffect(() => {
    if (!pdf || !note) return;
    // Fold appendix sheets come last; pages for grown content go before them.
    const mainCount = pdf.pages.findIndex((p) => p.sections);
    const mainEnd = mainCount < 0 ? pdf.pages.length : mainCount;
    const last = pdf.pages[mainEnd - 1];
    // Slide pages already cover everything (Rust adds pages for loose notes too).
    if (!last || last.clip) return;
    const span = (sheet.h - 2 * sheet.margin - last.titleBlock) / last.scale;
    const floor = last.y + span;
    let maxBottom = floor;
    const hidden = collapsedIds(note.doc.canvas.objects);
    for (const o of note.doc.canvas.objects) {
      if (hidden.has(o.id)) continue;
      if (o.type === "text" && !blocksPlainText(o.blocks).trim()) continue;
      if (o.type === "group" && o.collapsed) {
        maxBottom = Math.max(maxBottom, (o.marker_y ?? o.y) + 28);
        continue;
      }
      const b = objectBBox(o, heightsRef.current);
      maxBottom = Math.max(maxBottom, b.y + b.h);
    }
    if (maxBottom <= floor + 0.5) return;
    const full = (sheet.h - 2 * sheet.margin) / last.scale;
    const extra: typeof pdf.pages = [];
    let y = floor;
    for (let guard = 0; maxBottom - y > 0.5 && guard < 30; guard++) {
      extra.push({ ...last, y, h: full, titleBlock: 0, title: undefined });
      y += full;
    }
    if (extra.length) setPdf((p) => (p ? { ...p, pages: [...p.pages.slice(0, mainEnd), ...extra, ...p.pages.slice(mainEnd)] } : p));
  }, [note, pdf]);

  // undo/redo
  const past = useRef<NoteDocument[]>([]);
  const future = useRef<NoteDocument[]>([]);
  const lastSnap = useRef({ t: 0, key: "" });
  const heightsRef = useRef<Record<string, number>>({});
  const noteRef = useRef<NotePayload | null>(null);
  noteRef.current = note;
  const dirtyRef = useRef(false);
  dirtyRef.current = dirty;
  const closingRef = useRef(false);
  const camRef = useRef<{ x: number; y: number; z: number; w: number; h: number } | null>(null);
  const titleAwayRef = useRef(false);
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const exportDirRef = useRef("");
  const pdfCamZ = useRef<number | null>(null);
  const pdfScrollWant = useRef<{ page: number; frac: number } | null>(null);
  const restoreCamRef = useRef<{ x: number; y: number; z: number } | null>(null);
  /** When a note was last loaded: the view takes a moment to settle on its position, which is not saved before. */
  const loadedAtRef = useRef(0);
  const expiredRef = useRef(expired);
  expiredRef.current = expired;
  const savingRef = useRef(false);
  const saveAgainRef = useRef(false);
  /** Set while the open note's file is renamed or deleted: a save then would write the old path. */
  const holdSaveRef = useRef(false);

  const patchSettings = (partial: Partial<Settings>) => {
    const next = { ...settingsRef.current, ...partial };
    settingsRef.current = next;
    onSettings(next);
    void api.saveSettings(next).catch((e) => onToast(String(e)));
  };

  const noteOpen = !!note;
  // 3-mode auto-collapse configuration
  const titleMode = resolveAutoHideMode(settings.title_autohide_mode, settings.title_auto_hide, "dynamic");
  const sideMode = resolveAutoHideMode(settings.sidebar_autohide_mode, settings.sidebar_auto_hide, "none");

  // Mode 2 ("dynamic"): content proximity / scroll position
  const [sideScrolledAway, setSideScrolledAway] = useState(false);

  // Manual hold-open state (revealed via click/tab)
  const [sideHoldOpen, setSideHoldOpen] = useState(false);

  // Mode 3 ("hover"): mouse hover state with 220ms exit grace period
  const [sideHoverActive, setSideHoverActive] = useState(false);
  const [titleHoverActive, setTitleHoverActive] = useState(false);
  const sideHoverTimer = useRef<number | null>(null);
  const titleHoverTimer = useRef<number | null>(null);

  const sideAwayRef = useRef(false);
  const sideHoverRef = useRef(false);
  const titleHoverRef = useRef(false);
  const lastSideToggleTime = useRef(0);
  const sideWidthRef = useRef(ui.sidebar_width);
  sideWidthRef.current = ui.sidebar_width;
  const titleHideOn = noteOpen && titleMode === "dynamic";
  const titleAutoHideRef = useRef(titleHideOn);
  titleAutoHideRef.current = titleHideOn;

  useEffect(() => {
    return () => {
      if (sideHoverTimer.current) window.clearTimeout(sideHoverTimer.current);
      if (titleHoverTimer.current) window.clearTimeout(titleHoverTimer.current);
    };
  }, []);

  // Re-evaluated when the editor commits a camera change and when focus moves,
  // instead of polling every frame.
  const checkTitleAway = useCallback(() => {
    if (!titleAutoHideRef.current) return;
    const cam = camRef.current;
    // A canvas point (x, y) is drawn at (cam.x + x*cam.z, cam.y + y*cam.z).
    // The viewport's top edge is therefore canvas y = -cam.y / cam.z.
    const top = cam && cam.z > 0 ? -cam.y / cam.z : 0;
    const prev = titleAwayRef.current;
    const editingTitle = !!document.activeElement?.closest(".note-title-row");
    const hoveringTitle = titleHoverRef.current;
    if (editingTitle || hoveringTitle) {
      return;
    }
    const away = axisAway(prev, top, TITLE_AUTOHIDE_Y, TITLE_AUTOSHOW_Y);
    if (away !== prev) {
      titleAwayRef.current = away;
      setTitleScrolledAway(away);
    }
  }, []);

  const sideAutoRef = useRef(sideMode === "dynamic");
  sideAutoRef.current = sideMode === "dynamic";
  const sideHideOn = noteOpen && sideMode === "dynamic";
  const sideAutoHideRef = useRef(sideHideOn);
  sideAutoHideRef.current = sideHideOn;
  /** Away when note elements sit under the list, with a slightly bigger detection range
   *  for closing when content is close, and offset hide/unhide borders so it does not jitter. */
  const checkSideAway = useCallback(() => {
    if (!sideAutoHideRef.current) return;
    const cam = camRef.current;
    const n = noteRef.current;
    if (!cam || cam.z <= 0 || !n) return;

    const editingSide = !!document.activeElement?.closest(".sidebar, .sidebar-slot, .sidebar-reveal");
    const hoveringSide = sideHoverRef.current;
    if (editingSide || hoveringSide) {
      return;
    }

    const prev = sideAwayRef.current;
    const now = performance.now();
    if (now - lastSideToggleTime.current < SIDE_COOLDOWN_MS) {
      return;
    }

    const left = -cam.x / cam.z;
    const viewTop = -cam.y / cam.z;
    const viewBottom = (-cam.y + (cam.h || window.innerHeight)) / cam.z;

    // Hysteresis with offset borders:
    // Closing uses SIDE_AUTOHIDE_PAD (80px), while unhiding requires content
    // to clear SIDE_AUTOSHOW_PAD (135px), preventing jitter around the collapse border.
    const pad = (prev ? SIDE_AUTOSHOW_PAD : SIDE_AUTOHIDE_PAD) / cam.z;
    const right = left + sideWidthRef.current / cam.z + pad;
    let under = false;
    for (const o of n.doc.canvas.objects) {
      const b = objectBBox(o, heightsRef.current);
      const inViewY = b.y + b.h > viewTop - 40 / cam.z && b.y < viewBottom + 40 / cam.z;
      if (inViewY && b.x + b.w > left && b.x < right) {
        under = true;
        break;
      }
    }
    const away = under;
    if (away !== prev) {
      lastSideToggleTime.current = now;
      sideAwayRef.current = away;
      setSideScrolledAway(away);
    }
  }, []);

  const onSideHoverEnter = useCallback(() => {
    sideHoverRef.current = true;
    if (sideHoverTimer.current) {
      window.clearTimeout(sideHoverTimer.current);
      sideHoverTimer.current = null;
    }
    setSideHoverActive(true);
  }, []);

  const onSideHoverLeave = useCallback(() => {
    sideHoverRef.current = false;
    if (sideHoverTimer.current) window.clearTimeout(sideHoverTimer.current);
    sideHoverTimer.current = window.setTimeout(() => {
      const editingSide = !!document.activeElement?.closest(".sidebar, .sidebar-slot, .sidebar-reveal");
      const popoverOpen = !!document.querySelector(".sidebar-slot .autohide-popover");
      if (!editingSide && !popoverOpen) {
        setSideHoverActive(false);
      }
    }, 220);
    if (sideMode === "dynamic") {
      checkSideAway();
    }
  }, [sideMode, checkSideAway]);

  const onTitleHoverEnter = useCallback(() => {
    titleHoverRef.current = true;
    if (titleHoverTimer.current) {
      window.clearTimeout(titleHoverTimer.current);
      titleHoverTimer.current = null;
    }
    setTitleHoverActive(true);
  }, []);

  const onTitleHoverLeave = useCallback(() => {
    titleHoverRef.current = false;
    if (titleHoverTimer.current) window.clearTimeout(titleHoverTimer.current);
    titleHoverTimer.current = window.setTimeout(() => {
      const editingTitle = !!document.activeElement?.closest(".note-title-row, .note-title-slot");
      const popoverOpen = !!document.querySelector(".note-title-slot .autohide-popover");
      if (!editingTitle && !popoverOpen) {
        setTitleHoverActive(false);
      }
    }, 220);
    if (titleMode === "dynamic") {
      checkTitleAway();
    }
  }, [titleMode, checkTitleAway]);

  const checkChromeAway = useCallback(() => {
    checkTitleAway();
    checkSideAway();
  }, [checkTitleAway, checkSideAway]);
  useEffect(() => {
    if (!titleHideOn) {
      titleAwayRef.current = false;
      setTitleScrolledAway(false);
      return;
    }
    checkTitleAway();
    const onFocus = () => checkTitleAway();
    document.addEventListener("focusin", onFocus);
    document.addEventListener("focusout", onFocus);
    return () => {
      document.removeEventListener("focusin", onFocus);
      document.removeEventListener("focusout", onFocus);
    };
  }, [titleHideOn, checkTitleAway]);

  useEffect(() => {
    if (!sideHideOn) {
      sideAwayRef.current = false;
      setSideScrolledAway(false);
      return;
    }
    checkSideAway();
    const onFocus = () => checkSideAway();
    document.addEventListener("focusin", onFocus);
    document.addEventListener("focusout", onFocus);
    return () => {
      document.removeEventListener("focusin", onFocus);
      document.removeEventListener("focusout", onFocus);
    };
  }, [sideHideOn, checkSideAway, note?.path, note?.doc.canvas.objects]);

  useEffect(() => {
    if (!titleScrolledAway) setTitleHoldOpen(false);
  }, [titleScrolledAway]);

  useEffect(() => {
    if (!sideScrolledAway) setSideHoldOpen(false);
  }, [sideScrolledAway]);

  /** True while undo/redo is writing the document, so the blur-commit cannot clobber it or clear redo. */
  const applyingHist = useRef(false);

  /** `base`: the document to keep instead of the current one, for edits sent before this one
   *  that the note does not show yet (pen strokes saved together; see inkQueue.ts). */
  const snapshot = useCallback((key: string, coalesceMs = 0, base?: (doc: NoteDocument) => NoteDocument) => {
    if (applyingHist.current) return;
    const n = noteRef.current;
    if (!n) return;
    const now = Date.now();
    if (coalesceMs && lastSnap.current.key === key && now - lastSnap.current.t < coalesceMs) {
      lastSnap.current.t = now;
      return;
    }
    // Edits replace objects instead of changing them, so the old document
    // stays intact and history can hold it by reference. A deep copy of a large
    // note took tens of milliseconds and megabytes on every stroke.
    past.current.push(base ? base(n.doc) : n.doc);
    if (past.current.length > 200) past.current.shift();
    future.current = [];
    lastSnap.current = { t: now, key };
  }, []);

  const applyDoc = (doc: NoteDocument) => {
    const n = noteRef.current;
    if (!n) return;
    applyingHist.current = true;
    (document.activeElement as HTMLElement | null)?.blur();
    setNote({ ...n, doc });
    setDirty(true);
    applyingHist.current = false;
  };

  const undo = useCallback(() => {
    const prev = past.current.pop();
    const n = noteRef.current;
    if (!prev || !n) return;
    future.current.push(n.doc);
    lastSnap.current = { t: 0, key: "" };
    applyDoc(prev);
  }, []);

  const redo = useCallback(() => {
    const next = future.current.pop();
    const n = noteRef.current;
    if (!next || !n) return;
    past.current.push(n.doc);
    lastSnap.current = { t: 0, key: "" };
    applyDoc(next);
  }, []);

  const noteChanged = (n: NotePayload) => {
    noteRef.current = n;
    dirtyRef.current = true;
    setNote(n);
    setDirty(true);
  };

  const updateNote = useCallback((fn: (n: NotePayload) => NotePayload) => {
    if (applyingHist.current || noteRef.current?.read_only) return;
    setNote((prev) => (prev ? fn(prev) : prev));
    setDirty(true);
  }, []);


  /* ── loading ── */
  const loadNoteAt = useCallback(
    async (p: string, cameraTarget?: { x: number; y: number; z: number } | null) => {
      const n = await api.loadNote(p);
      past.current = [];
      future.current = [];
      heightsRef.current = {};
      const targetCam =
        cameraTarget ??
        (pagedOf(n.doc.canvas) ? null : getTopContentCam(n.doc.canvas.objects, heightsRef.current));
      restoreCamRef.current = targetCam;
      loadedAtRef.current = Date.now();
      setNote(n);
      setTitleDraft(n.display_title);
      setDirty(false);
      setPdf(null);
      // Restore pinned Analyze cards saved with this note (missing/empty is fine).
      onQuickCardsLoaded?.(p, Array.isArray(n.doc.canvas.quickCards) ? n.doc.canvas.quickCards : []);
    },
    [onQuickCardsLoaded],
  );

  const notebookReadyRef = useRef(false);
  useEffect(() => {
    notebookReadyRef.current = false;
    (async () => {
      try {
        if (mode === "standalone") {
          setInfo(null);
          await loadNoteAt(path);
          return;
        }
        const nb = await api.openNotebook(path);
        setInfo(nb);
        const nui = await api.getNotebookUi(path);
        const sortOrder = nui.sort || "name";
        setUi({
          ...nui,
          sort: sortOrder,
          sidebar_width: nui.sidebar_width || 224,
        });
        exportDirRef.current = nui.last_export_dir || settingsRef.current.last_export_dir || "";

        const isFirstOpenInSession = !hasOpenedNotebookInSession(path);
        let target: string | undefined;
        let initialCamera: { x: number; y: number; z: number } | null = null;

        if (activeNotePath) {
          target = activeNotePath;
          const session = getNotebookSession(path);
          // Where this note was left: this session's view of it, else the saved one.
          initialCamera =
            session?.noteCams?.[activeNotePath] ??
            (session?.lastNotePath === activeNotePath ? session.lastCam : undefined) ??
            savedCam(nui, activeNotePath);
        } else if (isFirstOpenInSession) {
          // First time this notebook is opened since starting the app: the note that was open last
          // time, where it was being looked at. A notebook never opened before starts at its top note.
          const remembered = nui.last_note ? nb.notes.find((x) => noteStem(x.path) === nui.last_note) : undefined;
          if (remembered) {
            target = remembered.path;
            initialCamera = savedCam(nui, remembered.path);
          } else {
            const sorted = sortNotesList(nb.notes, sortOrder);
            target = sorted[0]?.path;
            initialCamera = null; // will be calculated as top-of-content in loadNoteAt
          }
        } else {
          // Returning in same session: take user to the last opened note, at the last open position.
          const session = getNotebookSession(path);
          if (session?.lastNotePath && nb.notes.some((x) => x.path === session.lastNotePath)) {
            target = session.lastNotePath;
            initialCamera = session.lastCam ?? null;
          } else {
            const sorted = sortNotesList(nb.notes, sortOrder);
            target = sorted[0]?.path;
            initialCamera = null;
          }
        }

        if (target) {
          await loadNoteAt(target, initialCamera);
          notebookReadyRef.current = true;
          onNoteOpened?.(target);
          recordNotebookSession(path, {
            lastNotePath: target,
            lastCam: initialCamera ?? restoreCamRef.current ?? undefined,
          });
        } else {
          setNote(null);
          recordNotebookSession(path, {});
        }
      } catch (e) {
        onToast(String(e));
      }
    })();
    // Only re-open when notebook/mode changes — note switches are handled below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mode, path, loadNoteAt, onToast]);

  // Persist session state when leaving the notebook
  useEffect(() => {
    return () => {
      if (mode === "notebook" && noteRef.current?.path) {
        const curCam = camRef.current ? { x: camRef.current.x, y: camRef.current.y, z: camRef.current.z } : undefined;
        recordNotebookSession(path, {
          lastNotePath: noteRef.current.path,
          lastCam: curCam,
          noteCams: curCam ? { [noteRef.current.path]: curCam } : undefined,
        });
      }
    };
  }, [mode, path]);

  const refreshInfo = useCallback(async () => {
    if (mode !== "notebook") return null;
    const nb = await api.openNotebook(path);
    setInfo(nb);
    return nb;
  }, [mode, path]);

  /* ── Sync github: open/close drive the delayed sync; a pull reloads what changed ── */
  const openNotePath = note?.path;
  useEffect(() => {
    if (!openNotePath) return;
    void api.gitSyncNoteOpened(openNotePath).catch(() => {});
    return () => {
      void api.gitSyncNoteClosed(openNotePath).catch(() => {});
    };
  }, [openNotePath]);
  useEffect(() => {
    const norm = (p: string) => p.replace(/\//g, "\\").toLowerCase();
    const un = listen<string[]>("git-sync-changed", (e) => {
      const changed = e.payload.map(norm);
      const base = `${norm(path)}\\`;
      if (mode === "notebook" && changed.some((p) => p.startsWith(base))) void refreshInfo().catch(() => {});
      const cur = noteRef.current?.path;
      if (cur && !dirtyRef.current && changed.includes(norm(cur))) void loadNoteAt(cur).catch(() => {});
    });
    return () => {
      void un.then((f) => f());
    };
  }, [mode, path, refreshInfo, loadNoteAt]);

  /* ── saving ── */
  /** Saves the open note; false when the write failed (the edits then go to recovery). */
  const save = useCallback(async (): Promise<boolean> => {
    const n = noteRef.current;
    if (!n || n.read_only) return true;
    setSaveInFlight(true);
    try {
      const objects = n.doc.canvas.objects.filter((o) => !(o.type === "pdf" && o.pending));
      // Media goes by key: Rust copies the bytes from wherever it has them.
      const saved = await api.saveNote({ ...n, doc: { ...n.doc, canvas: { ...n.doc.canvas, objects } } });
      const cur = noteRef.current;
      if (!cur || cur.path !== n.path) return true;
      // Keep any edits that landed while the write was in flight.
      const stillDirty = cur.doc !== n.doc || cur.media !== n.media;
      setNote({ ...cur, ...saved });
      dirtyRef.current = stillDirty;
      setDirty(stillDirty);
      if (!stillDirty) {
        await api.clearRecovery(n.path);
        setSavedFlash(true);
        if (savedFlashTimer.current) clearTimeout(savedFlashTimer.current);
        savedFlashTimer.current = setTimeout(() => setSavedFlash(false), 2000);
      }
      setInfo((prev) => {
        if (!prev) return prev;
        return {
          ...prev,
          notes: prev.notes.map((item) =>
            item.path === saved.path
              ? { ...item, modified: saved.modified, created: saved.created }
              : item,
          ),
        };
      });
      return true;
    } catch (e) {
      onToast(`Save failed: ${e}`);
      api.writeRecovery(n.path, n).catch(() => {});
      return false;
    } finally {
      setSaveInFlight(false);
    }
  }, [onToast]);

  useEffect(() => {
    if (dirty) setSavedFlash(false);
  }, [dirty]);

  useEffect(
    () => () => {
      if (savedFlashTimer.current) clearTimeout(savedFlashTimer.current);
    },
    [],
  );

  /** Immediate autosave with in-flight coalescing (no 5s wait). */
  const flushSave = useCallback(async () => {
    if (savingRef.current || holdSaveRef.current) {
      saveAgainRef.current = true;
      return;
    }
    savingRef.current = true;
    try {
      do {
        saveAgainRef.current = false;
        await save();
      } while (saveAgainRef.current && !holdSaveRef.current);
    } finally {
      savingRef.current = false;
    }
  }, [save]);

  /** Holds autosave and waits out a write in flight, so the file can move. */
  const holdSaves = async () => {
    holdSaveRef.current = true;
    while (savingRef.current) await new Promise((r) => setTimeout(r, 25));
  };
  const releaseSaves = () => {
    holdSaveRef.current = false;
    const again = saveAgainRef.current;
    saveAgainRef.current = false;
    if ((again || dirtyRef.current) && settingsRef.current.autosave && !expiredRef.current) void flushSave();
  };

  useEffect(() => {
    onRegisterSave?.(async () => {
      if (dirtyRef.current && noteRef.current) await save();
    });
    return () => onRegisterSave?.(null);
  }, [onRegisterSave, save]);

  // Parent writes pinned Analyze cards onto the open note (or clears one).
  useEffect(() => {
    const write = (card: SavedQuickCard | null, id: number) => {
      if (noteRef.current?.read_only) return;
      updateNote((n) => {
        const cur = Array.isArray(n.doc.canvas.quickCards) ? n.doc.canvas.quickCards : [];
        const next = card ? [...cur.filter((c) => c.id !== card.id), card] : cur.filter((c) => c.id !== id);
        const canvas = { ...n.doc.canvas };
        if (next.length) canvas.quickCards = next;
        else delete canvas.quickCards;
        return { ...n, doc: { ...n.doc, canvas } };
      });
    };
    onRegisterQuickPersist?.(write);
    return () => onRegisterQuickPersist?.(null);
  }, [onRegisterQuickPersist, updateNote]);

  // Marked quizzes are kept on the note they covered (Study → Review results).
  const quizNotePath = note?.path;
  const quizNoteTitle = note ? note.display_title || note.title || "Untitled" : "";
  const quizList = note?.doc.canvas.quizHistory;
  useEffect(() => {
    if (!quizNotePath) {
      setOpenQuizNote(null);
      return;
    }
    setOpenQuizNote({
      path: quizNotePath,
      title: quizNoteTitle,
      history: quizHistoryOf(quizList),
      write: (record, id) => {
        if (noteRef.current?.read_only) return;
        updateNote((n) => {
          const next = withQuiz(n.doc.canvas.quizHistory, record, id);
          const canvas = { ...n.doc.canvas };
          if (next.length) canvas.quizHistory = next;
          else delete canvas.quizHistory;
          return { ...n, doc: { ...n.doc, canvas } };
        });
      },
    });
    return () => setOpenQuizNote(null);
  }, [quizNotePath, quizNoteTitle, quizList, updateNote]);

  /* Auto-save, or without it a recovery copy, shortly after the last edit. */
  useEffect(() => {
    if (!expired) return;
    dirtyRef.current = false;
    setDirty(false);
  }, [expired]);

  // The write waits for a pause in the work: serializing the note on the main thread mid-stroke
  // stalled the ink. Any edit or pointer press restarts the wait, and a press in progress
  // (writing, erasing, dragging) always holds it back.
  const AUTOSAVE_IDLE_MS = 5000;
  const pointerHeld = useRef(false);
  const lastPointerAt = useRef(0);
  useEffect(() => {
    const bump = () => {
      lastPointerAt.current = performance.now();
    };
    const down = () => {
      pointerHeld.current = true;
      lastPointerAt.current = performance.now();
    };
    const up = (e: PointerEvent) => {
      lastPointerAt.current = performance.now();
      if (e.buttons === 0) pointerHeld.current = false;
    };
    window.addEventListener("pointerdown", down, true);
    window.addEventListener("pointerup", up, true);
    window.addEventListener("pointercancel", up, true);
    window.addEventListener("keydown", bump, true);
    window.addEventListener("input", bump, true);
    return () => {
      window.removeEventListener("pointerdown", down, true);
      window.removeEventListener("pointerup", up, true);
      window.removeEventListener("pointercancel", up, true);
      window.removeEventListener("keydown", bump, true);
      window.removeEventListener("input", bump, true);
    };
  }, []);

  useEffect(() => {
    if (!dirty || !note || note.read_only || expired) return;
    const run = () => {
      const idleFor = performance.now() - lastPointerAt.current;
      if (pointerHeld.current || idleFor < AUTOSAVE_IDLE_MS) {
        id = window.setTimeout(run, pointerHeld.current ? 300 : AUTOSAVE_IDLE_MS - idleFor);
        return;
      }
      if (settings.autosave) void flushSave();
      else api.writeRecovery(note.path, note).catch(() => {});
    };
    let id = window.setTimeout(run, AUTOSAVE_IDLE_MS);
    return () => window.clearTimeout(id);
  }, [dirty, note, settings.autosave, flushSave, expired]);

  // Leaving the app (hidden, focus elsewhere, unloading) writes pending edits at once.
  // Switching notes, closing the window, exports and Ctrl+S already save first.
  useEffect(() => {
    const flushNow = () => {
      const n = noteRef.current;
      if (!dirtyRef.current || !n || n.read_only || expiredRef.current) return;
      if (settings.autosave) void flushSave();
      else api.writeRecovery(n.path, n).catch(() => {});
    };
    const onVisibility = () => {
      if (document.visibilityState === "hidden") flushNow();
    };
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("blur", flushNow);
    window.addEventListener("beforeunload", flushNow);
    return () => {
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("blur", flushNow);
      window.removeEventListener("beforeunload", flushNow);
    };
  }, [settings.autosave, flushSave]);

  /* leave guard: save / discard / cancel (and Keep / Delete / Cancel for quick notes) */
  const guarded = useCallback(
    (action: () => void, notSaved?: () => void) => {
      if (expiredRef.current) {
        dirtyRef.current = false;
        action();
        return;
      }
      const cur = noteRef.current;
      if (cur?.scratch) {
        if (isScratchEmpty(cur.doc, titleDraftRef.current)) {
          dirtyRef.current = false;
          setDirty(false);
          void api.discardScratchNote(cur.path).catch(() => {});
          action();
          return;
        }
        setGuard({ scratch: true, then: action });
        return;
      }
      if (!dirtyRef.current || !cur) {
        action();
        return;
      }
      if (settings.autosave) {
        save().then((ok) => (ok ? action() : notSaved?.()));
        return;
      }
      setGuard({ then: action });
    },
    [settings.autosave, save],
  );

  /* Closing the window goes through the same guard.
   * After a save, re-issue close() so the tray can hide and a known update can prompt. */
  useEffect(() => {
    const win = getCurrentWindow();
    let off: (() => void) | undefined;
    let gone = false;
    const w = window as Window & { __plCloseForDirty?: boolean };
    win
      .onCloseRequested((e) => {
        // Always cancel. This listener destroys the window on return, which
        // races App's installer spawn and also turns tray X into a real quit.
        e.preventDefault();
        // App's close listener waits while this is set: set it afresh on every close, so a
        // flag left from an earlier close can't hold up this one.
        w.__plCloseForDirty = false;
        if (expiredRef.current || closingRef.current) return;
        const cur = noteRef.current;
        if (!cur) return;
        const closeWin = () => {
          w.__plCloseForDirty = false;
          closingRef.current = true;
          void win.close().finally(() => window.setTimeout(() => (closingRef.current = false), 300));
        };
        // Closing hid the window. When Paperlike stays open (a question, or a save that
        // failed), show it again: otherwise the question is invisible and Paperlike keeps
        // running hidden. The flag stays set, so the rest of quitting doesn't go ahead.
        const stay = (reason: string) => {
          quitCancel(reason);
          void win
            .show()
            .then(() => win.setFocus())
            .catch(() => {});
        };
        if (cur.scratch) {
          if (isScratchEmpty(cur.doc, titleDraftRef.current)) {
            void api.discardScratchNote(cur.path).catch(() => {});
            closeWin();
            return;
          }
          w.__plCloseForDirty = true;
          stay("asking whether to keep the scratch note");
          setGuard({ scratch: true, then: closeWin });
          return;
        }
        if (!dirtyRef.current) return;
        w.__plCloseForDirty = true;
        if (settings.autosave) quitStep("page: saving the note");
        else stay("asking whether to save the note");
        guarded(closeWin, () => stay("the note could not be saved"));
      })
      .then((u) => (gone ? u() : (off = u)));
    return () => {
      gone = true;
      w.__plCloseForDirty = false;
      off?.();
    };
  }, [guarded, settings.autosave]);

  /* History back/forward changed the active note. While the notebook is still opening, the opening
     itself loads it (at its saved view); loading it here too would show it from the top. */
  useEffect(() => {
    if (mode !== "notebook" || !activeNotePath || !notebookReadyRef.current) return;
    if (noteRef.current?.path === activeNotePath) return;
    guarded(() => {
      const cam = getNotebookSession(path)?.noteCams?.[activeNotePath] ?? savedCam(uiRef.current, activeNotePath);
      void loadNoteAt(activeNotePath, cam);
    });
  }, [activeNotePath, mode, loadNoteAt, guarded, path]);

  /* ── keyboard ── */
  useEffect(() => {
    const inNoteText = () => {
      const ae = document.activeElement as HTMLElement | null;
      return !!ae?.isContentEditable && !!ae.closest(".canvas-wrap");
    };
    const onKey = (e: KeyboardEvent) => {
      if (isCapturing()) return;
      const chord = keyChord(e);
      const act = actionsFor(chord, ["note"])[0];
      if (act) {
        if (act === "rename" && !noteRef.current) return;
        e.preventDefault();
        noteActionRef.current(act);
        return;
      }
      if (isMod(e) && !e.altKey && (e.key === "-" || e.code === "Minus") && inNoteText()) {
        e.preventDefault();
        execRef.current("strikeThrough");
      } else if (isMod(e) && !e.altKey && !e.shiftKey && (e.key === "=" || e.code === "Equal") && inNoteText()) {
        e.preventDefault();
        execRef.current("subscript");
      } else if (isMod(e) && e.shiftKey && (e.key === "=" || e.key === "+" || e.code === "Equal") && inNoteText()) {
        e.preventDefault();
        execRef.current("superscript");
      } else if (isMod(e) && e.key === " " && inNoteText()) {
        e.preventDefault();
        execRef.current("removeFormat");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [save, undo, redo, mode]);

  /* Thumb buttons: bottom = undo, top = redo. Only this view (a note) is mounted. */
  useEffect(() => {
    // Extra mouse buttons run whatever note action they are bound to (Settings, Controls).
    const run = (e: MouseEvent) => {
      if (isCapturing()) return;
      const act = actionsFor(mouseChord(e), ["note", "canvas"])[0];
      if (!act) return;
      e.preventDefault();
      e.stopPropagation();
      noteActionRef.current(act);
    };
    const swallow = (e: Event) => {
      const b = (e as MouseEvent).button;
      if (b === 3 || b === 4) {
        e.preventDefault();
        e.stopPropagation();
      }
    };
    // Keep the webview from treating the back thumb button as history navigation.
    history.pushState({ owThumb: 1 }, "");
    const onPop = () => history.pushState({ owThumb: 1 }, "");
    window.addEventListener("mousedown", run, true);
    window.addEventListener("mouseup", swallow, true);
    window.addEventListener("auxclick", swallow, true);
    window.addEventListener("popstate", onPop);
    return () => {
      window.removeEventListener("mousedown", run, true);
      window.removeEventListener("mouseup", swallow, true);
      window.removeEventListener("auxclick", swallow, true);
      window.removeEventListener("popstate", onPop);
    };
  }, [undo, redo]);

  /* Draw tool keys (Excalidraw-style single letters by default, rebindable in Settings,
   * Controls). A key that types text only counts while not typing anywhere. */
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      // Ctrl/Alt/Win chords and keys like F13 (mouse buttons mapped in Logi Options+) never type text.
      const types = !e.ctrlKey && !e.altKey && !e.metaKey && (e.key.length === 1 || e.key === "Escape");
      const ae = document.activeElement as HTMLElement | null;
      if (types && ae && (ae.isContentEditable || ae.tagName === "INPUT" || ae.tagName === "TEXTAREA" || ae.tagName === "SELECT")) return;
      if (document.querySelector(".modal-backdrop, .math-pop")) return;
      if (e.key === "Escape" && types) {
        if (tool !== "select") setTool("select");
        return;
      }
      const act = actionsFor(keyChord(e), ["canvas"])[0];
      if (!act || !noteRef.current) return;
      if (TOOL_ACTIONS[act] && types) {
        // Letters belong to text whenever anything is selected or focus is outside the bare canvas.
        if (canvasSelRef.current.length) return;
        if (ae && ae !== document.body && !ae.classList.contains("canvas-wrap")) return;
      }
      e.preventDefault();
      noteActionRef.current(act);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [tool]);

  /** Runs a rebindable note action (keyboard or mouse button). Rebuilt every render, so state is fresh. */
  const noteActionRef = useRef<(id: ActionId) => void>(() => {});
  noteActionRef.current = (id: ActionId) => {
    if (expiredRef.current && (id === "save" || id === "undo" || id === "redo" || id === "newNote")) return;
    const t = TOOL_ACTIONS[id];
    if (t) {
      setTool(t);
      if (t !== "select") setOpenRibbons((prev) => (prev.has("Draw") ? prev : new Set<Ribbon>(["Draw"])));
      return;
    }
    switch (id) {
      case "save":
        void save();
        return;
      case "undo":
        undo();
        return;
      case "redo":
        redo();
        return;
      case "find":
        setFindOpen(true);
        setTimeout(() => document.querySelector<HTMLInputElement>(".find-bar input")?.focus(), 40);
        return;
      case "newNote":
        if (mode === "notebook") createNote();
        return;
      case "math":
        mathInsertRef.current();
        return;
      case "rename": {
        const n = noteRef.current;
        if (n) {
          setRenaming(n.path);
          setRenameDraft(n.display_title);
        }
        return;
      }
      case "width.down":
      case "width.up": {
        const dir = id === "width.up" ? 1 : -1;
        const step = (list: number[], cur: number) => {
          const i = Math.max(0, list.indexOf(cur));
          return list[Math.max(0, Math.min(list.length - 1, i + dir))];
        };
        setDrawPrefs((p) => {
          const next =
            tool === "highlighter"
              ? { ...p, hlWidth: step(HL_WIDTHS, p.hlWidth) }
              : { ...p, width: step(DRAW_WIDTHS, p.width) };
          localStorage.setItem(DRAW_PREFS_KEY, JSON.stringify(next));
          return next;
        });
        return;
      }
      case "eraser.mode":
        setDrawPrefs((p) => {
          const next: DrawPrefs = { ...p, eraserMode: p.eraserMode === "area" ? "shape" : "area" };
          localStorage.setItem(DRAW_PREFS_KEY, JSON.stringify(next));
          return next;
        });
        return;
    }
  };

  /* ── notes list ── */
  const sortedNotes = useMemo(() => {
    if (!info?.notes) return [] as NoteListItem[];
    return sortNotesList(info.notes, ui.sort || "name");
  }, [info, ui.sort]);

  const exportAsked = useRef(false);
  useEffect(() => {
    if (!initialExport || exportAsked.current || !info?.notes) return;
    exportAsked.current = true;
    if (!sortedNotes.length) onToast("This notebook has no notes to export.");
    else setExportOpts({ multi: sortedNotes.length > 1, paths: sortedNotes.map((n) => n.path) });
  }, [initialExport, info, sortedNotes]);

  const sepKey = (ui.sort || "name") as keyof Separators;
  const seps = info?.separators?.[sepKey] ?? [];

  const persistUi = async (next: NotebookUiState) => {
    setUi(next);
    if (mode === "notebook") await api.setNotebookUi(path, next);
  };

  /** Saves which note is open and where it is being looked at, so the notebook reopens there. */
  const lastViewSaved = useRef("");
  const saveView = useCallback(() => {
    const n = noteRef.current;
    const cam = camRef.current;
    if (mode !== "notebook" || !n?.path || !cam || ![cam.x, cam.y, cam.z].every(Number.isFinite)) return;
    if (Date.now() - loadedAtRef.current < 1500) return;
    const rounded: [number, number, number] = [Math.round(cam.x), Math.round(cam.y), Math.round(cam.z * 1000) / 1000];
    const stem = noteStem(n.path);
    const key = `${path}|${stem}|${rounded.join(",")}`;
    if (key === lastViewSaved.current) return;
    lastViewSaved.current = key;
    setUi((u) => ({ ...u, last_note: stem, cams: { ...u.cams, [stem]: rounded } }));
    void api.setNotebookView(path, stem, rounded).catch(() => {});
  }, [mode, path]);
  useEffect(() => {
    if (mode !== "notebook") return;
    const timer = window.setInterval(saveView, 4000);
    window.addEventListener("pagehide", saveView);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("pagehide", saveView);
      saveView();
    };
  }, [mode, saveView]);

  const openNote = (p: string) =>
    guarded(async () => {
      if (mode === "notebook" && noteRef.current?.path) {
        const curCam = camRef.current ? { x: camRef.current.x, y: camRef.current.y, z: camRef.current.z } : undefined;
        recordNotebookSession(path, {
          lastNotePath: noteRef.current.path,
          lastCam: curCam,
          noteCams: curCam ? { [noteRef.current.path]: curCam } : undefined,
        });
      }

      const session = getNotebookSession(path);
      const targetCam = session?.noteCams?.[p] ?? savedCam(uiRef.current, p);

      await loadNoteAt(p, targetCam);
      if (mode === "notebook") {
        const stem = noteStem(p);
        persistUi({ ...ui, last_note: stem });
        onNoteUserOpen?.(p);
        recordNotebookSession(path, {
          lastNotePath: p,
          lastCam: restoreCamRef.current ?? undefined,
        });
      }
    });

  const createNote = (paged = false) =>
    guarded(async () => {
      if (expiredRef.current || mode !== "notebook") return;
      if (mode === "notebook" && noteRef.current?.path) {
        const curCam = camRef.current ? { x: camRef.current.x, y: camRef.current.y, z: camRef.current.z } : undefined;
        recordNotebookSession(path, {
          lastNotePath: noteRef.current.path,
          lastCam: curCam,
          noteCams: curCam ? { [noteRef.current.path]: curCam } : undefined,
        });
      }
      const item = await api.createNote(path, paged);
      await refreshInfo();
      await loadNoteAt(item.path);
      onNoteUserOpen?.(item.path);
      recordNotebookSession(path, {
        lastNotePath: item.path,
        lastCam: restoreCamRef.current ?? undefined,
      });
      if (titleAwayRef.current) setTitleHoldOpen(true);
      if (settingsRef.current.title_collapsed) patchSettings({ title_collapsed: false });
      setTimeout(() => document.querySelector<HTMLInputElement>(".note-title-row input.title")?.focus(), 60);
    });

  const renameBusyRef = useRef<{ path: string; next: string | null } | null>(null);
  const commitRename = async (notePath: string, title: string): Promise<void> => {
    setRenaming(null);
    const label = title || "Untitled";
    if (renameBusyRef.current?.path === notePath) {
      renameBusyRef.current.next = label;
      return;
    }
    renameBusyRef.current = { path: notePath, next: null };
    const open = noteRef.current?.path === notePath;
    setInfo((prev) => prev && { ...prev, notes: prev.notes.map((x) => (x.path === notePath ? { ...x, display_title: label } : x)) });
    if (open) await holdSaves();
    try {
      const newPath = await api.renameNote(notePath, label);
      const cur = noteRef.current;
      if (cur?.path === notePath) {
        // Point the open note at its new file before any save can run.
        const moved = { ...cur, path: newPath };
        noteRef.current = moved;
        setNote(moved);
      }
      if (open) releaseSaves();
      const queued = renameBusyRef.current?.next;
      renameBusyRef.current = null;
      if (queued != null && queued !== label) return commitRename(newPath, queued);
      await refreshInfo();
      if (noteRef.current?.path === newPath) {
        const n = await api.loadNote(newPath);
        setNote((c) =>
          c?.path === newPath ? { ...c, title: n.title, display_title: n.display_title, empty_named: n.empty_named, modified: n.modified, scratch: n.scratch } : c,
        );
        setTitleDraft(n.display_title);
      }
    } catch (e) {
      renameBusyRef.current = null;
      if (open) releaseSaves();
      onToast(String(e));
      void refreshInfo().catch(() => {});
    }
  };

  const keepScratch = async (destDir: string | null = null): Promise<boolean> => {
    const cur = noteRef.current;
    if (!cur?.scratch) return false;
    try {
      if (dirtyRef.current) {
        const ok = await save();
        if (!ok) return false;
      }
      await holdSaves();
      const newPath = await api.keepScratchNote(cur.path, destDir);
      if (noteRef.current?.path === cur.path) {
        const moved = { ...noteRef.current, path: newPath, scratch: false };
        noteRef.current = moved;
        setNote(moved);
      }
      releaseSaves();
      onScratchKept?.(newPath, destDir);
      return true;
    } catch (e) {
      releaseSaves();
      onToast(String(e));
      return false;
    }
  };

  const convertNote = async (targetPath: string, toPaged: boolean) => {
    if (expiredRef.current) return;
    const isOpen = noteRef.current?.path === targetPath;
    try {
      if (isOpen && dirtyRef.current) {
        const ok = await save();
        if (!ok) return;
      }
      if (isOpen) await holdSaves();
      const newPath = await api.convertNoteKind(targetPath, toPaged);
      if (isOpen && noteRef.current?.path === targetPath) {
        const cur = noteRef.current;
        const nextPaged = toPaged ? pagedOf(cur.doc.canvas) ?? defaultPaged(1) : undefined;
        let nextDoc = { ...cur.doc, canvas: { ...cur.doc.canvas } };
        let clippedWide = false;
        if (toPaged && nextPaged) {
          let minX = Infinity;
          let minY = Infinity;
          for (const o of cur.doc.canvas.objects) {
            const b = objectBBox(o, heightsRef.current);
            minX = Math.min(minX, b.x);
            minY = Math.min(minY, b.y);
          }
          const dx = Number.isFinite(minX) && minX < 0 ? Math.round(-minX + 24) : 0;
          const dy = Number.isFinite(minY) && minY < 0 ? Math.round(-minY + 24) : 0;
          const shiftedObjs =
            dx || dy
              ? cur.doc.canvas.objects.map((o) =>
                  o.type === "group"
                    ? {
                        ...o,
                        x: o.x + dx,
                        y: o.y + dy,
                        ...(o.marker_x != null ? { marker_x: o.marker_x + dx } : {}),
                        ...(o.marker_y != null ? { marker_y: o.marker_y + dy } : {}),
                      }
                    : { ...o, x: o.x + dx, y: o.y + dy },
                )
              : cur.doc.canvas.objects;
          let maxBottom = 0;
          let maxRight = 0;
          for (const o of shiftedObjs) {
            const b = objectBBox(o, heightsRef.current);
            maxBottom = Math.max(maxBottom, b.y + b.h);
            maxRight = Math.max(maxRight, b.x + b.w);
          }
          const ps = pageSize(nextPaged);
          if (maxRight > ps.w) clippedWide = true;
          const step = ps.h + nextPaged.gap;
          const count = Math.max(1, maxBottom > ps.h ? Math.ceil((maxBottom + nextPaged.gap) / step) : 1);
          nextDoc = { ...nextDoc, canvas: { ...nextDoc.canvas, objects: shiftedObjs, paged: { ...nextPaged, count } } };
        } else {
          delete nextDoc.canvas.paged;
        }
        const loaded = await api.loadNote(newPath);
        const nextNote = {
          ...cur,
          ...loaded,
          doc: toPaged ? nextDoc : loaded.doc,
        };
        noteRef.current = nextNote;
        setNote(nextNote);
        if (toPaged) {
          setDirty(true);
          dirtyRef.current = true;
          releaseSaves();
          await save();
        } else {
          releaseSaves();
        }
        onNoteConverted?.(newPath);
        if (clippedWide) onToast("Some objects are wider than A4 and were clipped at the page edge.");
      } else {
        if (isOpen) releaseSaves();
      }
      if (mode === "notebook") await refreshInfo();
    } catch (e) {
      if (isOpen) releaseSaves();
      onToast(String(e));
    }
  };

  /** Enter, Escape and the blur that follows all end one sidebar rename: only the first counts. */
  const sidebarRenameRef = useRef<string | null>(null);
  sidebarRenameRef.current = renaming;
  const finishSidebarRename = (item: NoteListItem, keep: boolean) => {
    if (sidebarRenameRef.current !== item.path) return;
    sidebarRenameRef.current = null;
    const t = renameDraft.trim();
    if (keep && t !== (item.display_title || "").trim()) void commitRename(item.path, t);
    else setRenaming(null);
  };

  const deleteNote = (item: NoteListItem) => {
    setConfirm({
      title: `Delete "${item.display_title || "Untitled"}"?`,
      message: "The note is moved to the Recycle Bin.",
      okLabel: "Delete",
      danger: true,
      onOk: async () => {
        const order = sortedNotes.map((x) => x.path);
        const idx = order.indexOf(item.path);
        const neighbour = order[idx + 1] ?? order[idx - 1];
        const open = noteRef.current?.path === item.path;
        setInfo((prev) => prev && { ...prev, notes: prev.notes.filter((x) => x.path !== item.path) });
        if (open) {
          await holdSaves();
          // Edits to a note being deleted are dropped, never written back over the delete.
          saveAgainRef.current = false;
          dirtyRef.current = false;
          setDirty(false);
        }
        try {
          await Promise.all([api.deleteNote(item.path), open ? (neighbour ? loadNoteAt(neighbour) : Promise.resolve(setNote(null))) : null]);
          void api.clearRecovery(item.path).catch(() => {});
        } catch (e) {
          onToast(String(e));
        } finally {
          if (open) releaseSaves();
          void refreshInfo().catch(() => {});
        }
      },
    });
  };

  const freshSepId = () => `sep-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;

  const normalizeSeps = (list: SeparatorEntry[]) =>
    list.map((s, i) => ({
      after: s.after ?? "",
      id: s.id || `legacy-${i}-${s.after}`,
      title: (s.title ?? "").toUpperCase(),
    }));

  const writeSeparators = async (next: SeparatorEntry[]) => {
    if (!info) return;
    const all = structuredClone(info.separators);
    all[sepKey] = next;
    await api.saveSeparators(info.path, all);
    setInfo({ ...info, separators: all });
  };

  const currentSeps = () => normalizeSeps(seps);

  const addSeparator = (afterTitle: string) => {
    void writeSeparators([...currentSeps(), { after: afterTitle, id: freshSepId(), title: "" }]);
  };

  const removeSeparator = (id: string) => {
    void writeSeparators(currentSeps().filter((s) => s.id !== id));
  };

  const retitleSeparator = (id: string, title: string) => {
    const next = title.toUpperCase();
    void writeSeparators(currentSeps().map((s) => (s.id === id ? { ...s, title: next } : s)));
  };

  /* ── formatting ── */

  /**
   * The last caret position inside a text window. Ribbon controls must not
   * steal focus; we restore this before applying formatting to a selection.
   */
  const savedSel = useRef<SavedSelection | null>(null);
  /** Canvas object ids currently selected (from CanvasEditor). */
  const canvasSelRef = useRef<string[]>([]);
  /** Last stroke or shape. The ribbon restyles it until the next click or stroke. */
  const liveDrawRef = useRef<string | null>(null);
  const onLiveDraw = useCallback((id: string | null) => {
    liveDrawRef.current = id;
  }, []);
  /** Canvas-highlight edit mode: one text box selected, ribbon edits apply to the whole box. */
  const [highlightedTextId, setHighlightedTextId] = useState<string | null>(null);
  /** True while programmatically applying format to a highlighted box (ignore transient focus). */
  const formatLockRef = useRef(false);
  /** True while a ribbon control is handling a click (don't clear savedSel). */
  const ribbonLive = useRef(false);

  const getHighlightedContent = useCallback((): HTMLElement | null => {
    const id = highlightedTextId;
    if (!id || !canvasSelRef.current.includes(id)) return null;
    const win = document.querySelector(
      `[data-oid="${CSS.escape(id)}"]`,
    ) as HTMLElement | null;
    if (!win?.classList.contains("selected")) return null;
    return win.querySelector(".content") as HTMLElement | null;
  }, [highlightedTextId]);

  /**
   * Whole-window format target: purple canvas-highlight (top bar / move /
   * marquee of a single text window). DOM focus must not drop this mode.
   */
  const windowFormatContent = (): HTMLElement | null => getHighlightedContent();

  useEffect(() => {
    const onSelChange = () => {
      if (ribbonLive.current || formatLockRef.current) return;
      const ae = document.activeElement as HTMLElement | null;
      const inContent = !!ae?.closest?.(".content");
      // Box-select mode stays until the user clicks inside the text (onTextEditStart).
      const highlighted = getHighlightedContent();
      if (highlighted) {
        setFormat(readFormatStateFromContent(highlighted));
        savedSel.current = null;
        return;
      }
      if (inContent) {
        const saved = saveSelection();
        if (saved) {
          savedSel.current = saved;
          setFormat(readFormatState(saved.content));
        } else {
          setFormat(null);
        }
        return;
      }
      setFormat(null);
      savedSel.current = null;
    };
    document.addEventListener("selectionchange", onSelChange);
    return () => document.removeEventListener("selectionchange", onSelChange);
  }, [getHighlightedContent]);

  /** Capture the in-text selection before a ribbon control runs. */
  const keepTextSelection = () => {
    ribbonLive.current = true;
    const saved = saveSelection();
    if (saved) savedSel.current = saved;
  };

  const endRibbon = useCallback(() => {
    requestAnimationFrame(() => {
      ribbonLive.current = false;
    });
  }, []);

  const refreshHighlightedFormat = useCallback(() => {
    if (ribbonLive.current || formatLockRef.current) return;
    const ae = document.activeElement as HTMLElement | null;
    if (ae?.closest?.(".content")) return;
    const highlighted = getHighlightedContent();
    if (highlighted) {
      setFormat(readFormatStateFromContent(highlighted));
      savedSel.current = null;
    } else if (!ae?.closest?.(".content")) {
      setFormat(null);
      savedSel.current = null;
    }
  }, [getHighlightedContent]);

  /** True for the click that entered type mode; canvas selection must not restore the wash. */
  const typingClickRef = useRef(false);

  const onCanvasSelection = useCallback(
    (ids: string[]) => {
      canvasSelRef.current = ids;
      if (formatLockRef.current) return;
      if (typingClickRef.current) {
        typingClickRef.current = false;
        setHighlightedTextId(null);
        refreshHighlightedFormat();
        return;
      }
      if (ids.length === 1) {
        const o = noteRef.current?.doc.canvas.objects.find((x) => x.id === ids[0]);
        setHighlightedTextId(o?.type === "text" ? ids[0] : null);
      } else {
        setHighlightedTextId(null);
      }
      refreshHighlightedFormat();
    },
    [refreshHighlightedFormat],
  );

  const onTextEditStart = useCallback((_id: string) => {
    if (formatLockRef.current) return;
    typingClickRef.current = true;
    setHighlightedTextId(null);
    requestAnimationFrame(() => {
      typingClickRef.current = false;
    });
  }, []);

  const onWindowSelect = useCallback((id: string) => {
    typingClickRef.current = false;
    const o = noteRef.current?.doc.canvas.objects.find((x) => x.id === id);
    setHighlightedTextId(o?.type === "text" ? id : null);
  }, []);

  const applyHighlightedFormat = (content: HTMLElement, fn: () => boolean | void) => {
    formatLockRef.current = true;
    keepTextSelection();
    snapshot("format", 400);
    applyToAllContent(content, fn);
    const oid = content.closest("[data-oid]")?.getAttribute("data-oid");
    if (oid) setHighlightedTextId(oid);
    setFormat(readFormatStateFromContent(content));
    content.dispatchEvent(new Event("input", { bubbles: true }));
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        formatLockRef.current = false;
        endRibbon();
      });
    });
  };

  useEffect(() => {
    const onDbl = (e: MouseEvent) => {
      const math = (e.target as HTMLElement | null)?.closest?.(".pl-math") as HTMLElement | null;
      if (math) {
        e.preventDefault();
        e.stopPropagation();
        snapshot("math");
        setMathEdit({
          target: math,
          initial: math.dataset.tex ?? "",
          isNew: false,
          id: ++mathEditSeq.current,
        });
      }
    };
    document.addEventListener("dblclick", onDbl, true);
    return () => document.removeEventListener("dblclick", onDbl, true);
  }, [snapshot]);

  const withSelection = (label: string, fn: (content: HTMLElement) => boolean | void): void => {
    const win = windowFormatContent();
    if (win) {
      applyHighlightedFormat(win, () => fn(win));
      return;
    }
    keepTextSelection();
    const saved = savedSel.current;
    if (!restoreSelection(saved)) {
      onToast("Click into a text window first");
      return;
    }
    const content = saved!.content;
    snapshot("format", 400);
    const collapsed = window.getSelection()?.isCollapsed ?? true;
    const ok = fn(content);
    // Collapsed caret: execCommand sets the typing default (Word). Don't demand a range.
    if (ok === false && !collapsed) {
      onToast(`Select some text to ${label}`);
      return;
    }
    normalizeDecorations(content);
    savedSel.current = saveSelection() ?? savedSel.current;
    if (savedSel.current) restoreSelection(savedSel.current);
    setFormat(readFormatState(content));
    content.dispatchEvent(new Event("input", { bubbles: true }));
  };

  /** Range → that text; caret → next typed characters; window chrome → whole box. */
  const applyLiveFormat = (fn: () => boolean | void): boolean => {
    const win = windowFormatContent();
    if (win) {
      applyHighlightedFormat(win, fn);
      return true;
    }

    const saved = savedSel.current;
    if (!saved || !saved.content.isConnected) {
      endRibbon();
      return false;
    }
    const active = saved;
    if (!restoreSelection(active)) {
      setFormat(null);
      endRibbon();
      return false;
    }
    const content = active.content;
    snapshot("format", 400);
    const ok = fn();
    if (ok === false) {
      endRibbon();
      return false;
    }
    savedSel.current = saveSelection() ?? saved;
    if (savedSel.current) restoreSelection(savedSel.current);
    setFormat(readFormatState(content));
    content.dispatchEvent(new Event("input", { bubbles: true }));
    endRibbon();
    return true;
  };

  /** Font: whole window when canvas-highlighted; else caret/selection (typing default). */
  const changeFont = (font: string) => {
    updateTextPrefs({ font });
    applyLiveFormat(() => setFontFamily(font));
  };

  /** Size: whole window when canvas-highlighted; else caret/selection (typing default). */
  const changeSize = (pt: number) => {
    const size = Math.max(MIN_FONT_SIZE, Math.min(MAX_FONT_SIZE, pt));
    updateTextPrefs({ size });
    setSizeDraft(null);
    applyLiveFormat(() => setFontSize(size));
  };

  /** Text colour: sticky default + apply to selection when present.
   *  null = theme ink (black on light/mix pages, white on dark). */
  const changeColor = (c: string | null) => {
    const color =
      c ?? (settings.theme === "dark" ? "#ffffff" : "#000000");
    // Re-applying the shown default (the main button) keeps new text on theme ink.
    updateTextPrefs({ color: c === null || (textPrefs.color === null && c === lastColor) ? null : c });
    if (c) rememberToolColor("text", c);
    applyLiveFormat(() => setTextColor(c, color));
  };

  /** Highlight: sticky default (when non-null) + apply / clear on selection. */
  const changeHighlight = (c: string | null) => {
    if (c) updateTextPrefs({ hl: c });
    applyLiveFormat(() => setHighlight(c));
  };

  const changeSizeRef = useRef(changeSize);
  changeSizeRef.current = changeSize;
  const formatRef = useRef(format);
  formatRef.current = format;
  const defaultSizeRef = useRef(defaultSize);
  defaultSizeRef.current = defaultSize;
  const bulletStyleRef = useRef(bulletStyle);
  bulletStyleRef.current = bulletStyle;

  const fontWrapRef = useRef<HTMLDivElement>(null);
  const sizeStepperRef = useRef<HTMLDivElement>(null);
  const bulletStyleRefEl = useRef<HTMLSelectElement>(null);
  const toggleWheelRef = useRef<HTMLDivElement>(null);

  const restyleBullets = (style: string) => {
    setBulletStyle(style);
    const win = windowFormatContent();
    if (win) {
      snapshot("bullets", 400);
      const bulleted = [...win.querySelectorAll<HTMLElement>(":scope > div.p")].filter(
        (p) => p.dataset.bullet,
      );
      if (!bulleted.length) return;
      bulleted.forEach((p) => {
        p.dataset.bullet = style;
        p.dataset.glyph = BULLET_GLYPHS[style] ?? "•";
      });
      win.dispatchEvent(new Event("input", { bubbles: true }));
      setFormat(readFormatStateFromContent(win));
      return;
    }
    keepTextSelection();
    const saved = savedSel.current;
    if (!saved || !restoreSelection(saved)) return;
    const el = saved.content;
    const sel = window.getSelection();
    if (!sel?.anchorNode) return;
    const paras = new Set<HTMLElement>();
    const collect = (node: Node | null) => {
      let n: Node | null = node;
      while (n && n !== el) {
        if (n instanceof HTMLElement && n.classList.contains("p")) {
          paras.add(n);
          return;
        }
        n = n.parentNode;
      }
    };
    collect(sel.anchorNode);
    collect(sel.focusNode);
    if (!sel.isCollapsed) {
      el.querySelectorAll(":scope > div.p").forEach((p) => {
        if (sel.containsNode(p, true)) paras.add(p as HTMLElement);
      });
    }
    const bulleted = [...paras].filter((p) => p.dataset.bullet);
    if (!bulleted.length) return;
    snapshot("bullets", 400);
    bulleted.forEach((p) => {
      p.dataset.bullet = style;
      p.dataset.glyph = BULLET_GLYPHS[style] ?? "•";
    });
    el.dispatchEvent(new Event("input", { bubbles: true }));
    if (savedSel.current) restoreSelection(savedSel.current);
  };
  const restyleBulletsRef = useRef(restyleBullets);
  restyleBulletsRef.current = restyleBullets;

  /* Scroll-wheel over size / bullet / toggle buttons (Edit ribbon open). */
  useEffect(() => {
    if (!openRibbons.has("Edit")) return;
    const sizeEl = sizeStepperRef.current;
    const bulletEl = bulletStyleRefEl.current;
    const toggleEl = toggleWheelRef.current;

    const onSizeWheel = (e: WheelEvent) => {
      e.preventDefault();
      e.stopPropagation();
      keepTextSelection();
      const cur = formatRef.current?.size ?? defaultSizeRef.current;
      // Scroll up → larger, scroll down → smaller (same feel as zoom)
      changeSizeRef.current(stepFontSize(cur, e.deltaY > 0 ? -1 : 1));
    };

    const onBulletWheel = (e: WheelEvent) => {
      e.preventDefault();
      e.stopPropagation();
      const keys = Object.keys(BULLET_GLYPHS);
      let i = keys.indexOf(bulletStyleRef.current);
      if (i < 0) i = 0;
      const dir = e.deltaY > 0 ? 1 : -1;
      restyleBulletsRef.current(keys[(i + dir + keys.length) % keys.length]);
    };

    const onToggleWheel = (e: WheelEvent) => {
      const btn = (e.target as Element | null)?.closest?.("[data-toggle-cmd]") as HTMLElement | null;
      if (!btn) return;
      e.preventDefault();
      e.stopPropagation();
      const cmd = btn.dataset.toggleCmd;
      if (cmd) execRef.current(cmd);
    };

    sizeEl?.addEventListener("wheel", onSizeWheel, { passive: false });
    bulletEl?.addEventListener("wheel", onBulletWheel, { passive: false });
    toggleEl?.addEventListener("wheel", onToggleWheel, { passive: false });
    return () => {
      sizeEl?.removeEventListener("wheel", onSizeWheel);
      bulletEl?.removeEventListener("wheel", onBulletWheel);
      toggleEl?.removeEventListener("wheel", onToggleWheel);
    };
  }, [openRibbons]);

  const exec = (cmd: string, value?: string) =>
    withSelection(cmd, () => {
      document.execCommand("styleWithCSS", false, "false");
      document.execCommand(cmd, false, value);
    });
  const execRef = useRef(exec);
  execRef.current = exec;

  const applyBullets = (style: string) => {
    const win = windowFormatContent();
    if (win) {
      snapshot("bullets");
      win.querySelectorAll<HTMLElement>(":scope > div.p").forEach((p) => {
        p.dataset.bullet = style;
        p.dataset.glyph = BULLET_GLYPHS[style] ?? "•";
      });
      setFormat(readFormatStateFromContent(win));
      win.dispatchEvent(new Event("input", { bubbles: true }));
      return;
    }
    keepTextSelection();
    let saved = savedSel.current;
    if (!saved || !restoreSelection(saved)) {
      onToast("Click into a text window first");
      return;
    }
    const el = saved!.content;
    const sel = window.getSelection();
    if (!sel?.anchorNode) return;
    snapshot("bullets");
    const paras = new Set<HTMLElement>();
    const collect = (node: Node | null) => {
      let n: Node | null = node;
      while (n && n !== el) {
        if (n instanceof HTMLElement && n.classList.contains("p")) {
          paras.add(n);
          return;
        }
        n = n.parentNode;
      }
    };
    collect(sel.anchorNode);
    collect(sel.focusNode);
    // include paragraphs between anchor and focus
    if (!sel.isCollapsed) {
      el.querySelectorAll(":scope > div.p").forEach((p) => {
        if (sel.containsNode(p, true)) paras.add(p as HTMLElement);
      });
    }
    if (!paras.size) return;
    const anyWithout = [...paras].some((p) => p.dataset.bullet !== style);
    paras.forEach((p) => {
      if (anyWithout) {
        p.dataset.bullet = style;
        p.dataset.glyph = BULLET_GLYPHS[style] ?? "•";
      } else {
        delete p.dataset.bullet;
        delete p.dataset.glyph;
      }
    });
    el.dispatchEvent(new Event("input", { bubbles: true }));
  };

  const insertTable = (rows: number, cols: number) => {
    const n = noteRef.current;
    if (!n) return;
    const cellHtml = '<td contenteditable="true"><div class="p"><br></div></td>';
    const tableW = cols * 120;
    const html = `<table class="plt" data-borders="true" contenteditable="false" style="width:${tableW}px"><colgroup>${'<col style="width:120px">'.repeat(cols)}</colgroup><tbody>${`<tr>${cellHtml.repeat(cols)}</tr>`.repeat(rows)}</tbody></table><div class="p"><br></div>`;
    if (restoreSelection(savedSel.current)) {
      const el = savedSel.current!.content;
      snapshot("table");
      // Block-level insert — avoid nesting the table inside the caret's <div.p>
      // (that made the next commit drop the table and it "disappeared").
      insertBlockHtmlAtSelection(html);
      const table = el.querySelector("table.plt") as HTMLTableElement | null;
      const first = table?.querySelector("td") as HTMLElement | null;
      if (first) {
        const range = document.createRange();
        const target = first.querySelector(".p") ?? first;
        range.selectNodeContents(target);
        range.collapse(true);
        const sel = window.getSelection();
        sel?.removeAllRanges();
        sel?.addRange(range);
        el.focus({ preventScroll: true });
      }
      // Persist blocks + width immediately so a React sync can't wipe the DOM table.
      const win = el.closest(".text-window") as HTMLElement | null;
      const oid = win?.dataset.oid;
      if (oid) {
        const blocks = htmlToBlocks(el);
        const need = tableW + 24;
        noteChanged({
          ...n,
          doc: {
            ...n.doc,
            canvas: {
              ...n.doc.canvas,
              objects: n.doc.canvas.objects.map((o) =>
                o.id === oid && o.type === "text"
                  ? { ...o, blocks, width: Math.max(o.width, need) }
                  : o,
              ),
            },
          },
        });
      } else {
        el.dispatchEvent(new Event("input", { bubbles: true }));
      }
      return;
    }
    // no focused text window → create one containing the table, where the user is looking
    snapshot("table");
    const z = n.doc.canvas.objects.reduce((m, o) => Math.max(m, o.z), 0) + 1;
    const center = viewRef.current?.center() ?? { x: 120 + (cols * 120) / 2, y: 140 };
    const t: TextObject = {
      type: "text",
      id: newId("t"),
      x: Math.round(center.x - (cols * 120 + 24) / 2),
      y: Math.round(center.y - rows * 16),
      z,
      width: cols * 120 + 24,
      blocks: [
        {
          kind: "table",
          col_widths: Array(cols).fill(120),
          borders: true,
          rows: Array.from({ length: rows }, () => ({
            cells: Array.from({ length: cols }, () => ({
              blocks: [{ kind: "p" as const, indent: 0, bullet: null, align: "left", runs: [{ text: "" }] }],
            })),
          })),
        },
      ],
    };
    noteChanged({ ...n, doc: { ...n.doc, canvas: { ...n.doc.canvas, objects: [...n.doc.canvas.objects, t] } } });
  };

  /** Insert an empty chip at the caret and start editing it in place. */
  const insertMathChip = () => {
    snapshot("math");
    insertHtmlAtSelection(`${mathHtml("").replace('class="', 'id="__math_new" class="')}&nbsp;`);
    const chip = document.getElementById("__math_new");
    if (!chip) return;
    chip.removeAttribute("id");
    const parentColor = chip.closest<HTMLElement>("[style*='color']")?.style.color;
    if (parentColor) {
      chip.style.color = parentColor;
    }
    setMathEdit({ target: chip, initial: "", isNew: true, id: ++mathEditSeq.current });
  };

  const startMathInsert = () => {
    if (mathEdit) return;
    if (restoreSelection(savedSel.current)) {
      insertMathChip();
      return;
    }
    const content =
      getHighlightedContent() ??
      ((document.activeElement as HTMLElement | null)?.closest?.(".content") as HTMLElement | null);
    if (!content) {
      onToast("Click into a text window first");
      return;
    }
    // Whole-box selection makes the window non-editable until the next paint.
    setHighlightedTextId(null);
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        content.focus();
        const range = document.createRange();
        range.selectNodeContents(content);
        range.collapse(false);
        const sel = window.getSelection();
        sel?.removeAllRanges();
        sel?.addRange(range);
        savedSel.current = saveSelection();
        insertMathChip();
      });
    });
  };
  mathInsertRef.current = startMathInsert;

  /** Called by the inline editor when it closes. */
  const finishMathEdit = (commit: boolean) => {
    const edit = mathEdit;
    setMathEdit(null);
    if (!edit || !edit.target.isConnected) return;
    const chip = edit.target;
    const content = chip.closest(".content") as HTMLElement | null;
    const tex = (chip.dataset.tex ?? "").trim();
    // Caret goes right after the chip (past the space a new chip brings), so typing
    // or Ctrl+M continues on the same line, like after a symbol.
    const caret = document.createRange();
    const next = chip.nextSibling;
    if (edit.isNew && next instanceof Text && next.data.startsWith("\u00a0")) caret.setStart(next, 1);
    else caret.setStartAfter(chip);
    caret.collapse(true);
    if (!commit) {
      // revert: restore the original formula, or remove a freshly inserted chip
      if (edit.isNew || !edit.initial.trim()) {
        caret.setStartBefore(chip);
        caret.collapse(true);
        chip.remove();
      } else renderMathInto(chip, edit.initial);
    } else if (!tex) {
      caret.setStartBefore(chip);
      caret.collapse(true);
      chip.remove();
    }
    content?.dispatchEvent(new Event("input", { bubbles: true }));
    if (!content) return;
    requestAnimationFrame(() => {
      if (!content.isConnected || !caret.startContainer.isConnected) return;
      content.focus({ preventScroll: true });
      const sel = window.getSelection();
      sel?.removeAllRanges();
      sel?.addRange(caret);
      savedSel.current = saveSelection() ?? savedSel.current;
    });
  };

  /** Pen colour / width also restyle drawings selected with the Select tool (OneNote-style). */
  const restyleSelectedDrawings = (patch: { color?: string; width?: number; opacity?: number }) => {
    const ids = canvasSelRef.current;
    const n = noteRef.current;
    if (!n || !ids.length) return;
    if (!n.doc.canvas.objects.some((o) => o.type === "drawing" && ids.includes(o.id))) return;
    snapshot("restyle-drawing", 400);
    updateNote((cur) => ({
      ...cur,
      doc: {
        ...cur.doc,
        canvas: {
          ...cur.doc.canvas,
          objects: cur.doc.canvas.objects.map((o) => {
            if (o.type !== "drawing" || !ids.includes(o.id)) return o;
            if (patch.opacity != null && !(o.item.kind === "stroke" && o.item.highlighter)) return o;
            return { ...o, item: { ...o.item, ...patch } };
          }),
        },
      },
    }));
  };

  const pickDrawColor = (c: string | null) => {
    updateDrawPrefs({ color: c });
    rememberToolColor("pen", c);
    if (!canvasSelRef.current.length) return;
    restyleSelectedDrawings({ color: c ?? themeInk(settings.theme) });
  };

  const pickHlColor = (c: string | null) => {
    if (!c) return;
    updateDrawPrefs({ hlColor: c });
    rememberToolColor("highlighter", c);
    if (!canvasSelRef.current.length) return;
    restyleSelectedDrawings({ color: c });
  };

  /** Paint the current toolbar style onto the stroke or shape just drawn (not an automatic restyle). */
  const applyColorToLast = () => {
    const id = liveDrawRef.current;
    const n = noteRef.current;
    if (!id || !n) return;
    const target = n.doc.canvas.objects.find((o) => o.type === "drawing" && o.id === id);
    if (!target || target.type !== "drawing") return;
    const color = tool === "highlighter" ? drawPrefs.hlColor : (drawPrefs.color ?? themeInk(settings.theme));
    const width = tool === "highlighter" ? drawPrefs.hlWidth : drawPrefs.width;
    snapshot("restyle-drawing", 400);
    updateNote((cur) => ({
      ...cur,
      doc: {
        ...cur.doc,
        canvas: {
          ...cur.doc.canvas,
          objects: cur.doc.canvas.objects.map((o) => {
            if (o.type !== "drawing" || o.id !== id) return o;
            if (o.item.kind === "arrow") {
              const isLine = (o.item.head_style ?? "none") === "none" && (o.item.tail_style ?? "none") === "none";
              const item = { ...o.item, color, width };
              if (!isLine) {
                item.head_style = drawPrefs.arrowHead;
                if (drawPrefs.arrowBody === "double") item.body = "double";
                else delete item.body;
              }
              return { ...o, item };
            }
            return { ...o, item: { ...o.item, color, width } };
          }),
        },
      },
    }));
  };

  const paper: PaperStyle = note?.doc.canvas.paper ?? "dots";
  const setPaper = (p: PaperStyle) => {
    if (!noteRef.current || p === paper) return;
    snapshot("paper");
    updateNote((cur) => ({
      ...cur,
      doc: { ...cur.doc, canvas: { ...cur.doc.canvas, paper: p === "dots" ? undefined : p } },
    }));
  };

  const pickDrawWidth = (w: number) => {
    updateDrawPrefs({ width: w });
    if (!canvasSelRef.current.length) return;
    restyleSelectedDrawings({ width: w });
  };

  /** Scroll up = bigger, like the colour and font-size controls. */
  const wheelStep = <T,>(e: React.WheelEvent, values: readonly T[], current: T, apply: (v: T) => void) => {
    e.preventDefault();
    e.stopPropagation();
    const i = values.indexOf(current);
    if (i < 0) return;
    const next = values[Math.max(0, Math.min(values.length - 1, i + (e.deltaY < 0 ? 1 : -1)))];
    if (next !== current) apply(next);
  };

  const restyleSelectedArrows = (patch: { head_style?: string; body?: string }) => {
    const ids = canvasSelRef.current;
    const n = noteRef.current;
    if (!n || !ids.length) return;
    if (!n.doc.canvas.objects.some((o) => o.type === "drawing" && o.item.kind === "arrow" && ids.includes(o.id))) return;
    snapshot("restyle-arrow", 400);
    updateNote((cur) => ({
      ...cur,
      doc: {
        ...cur.doc,
        canvas: {
          ...cur.doc.canvas,
          objects: cur.doc.canvas.objects.map((o) => {
            if (o.type !== "drawing" || o.item.kind !== "arrow" || !ids.includes(o.id)) return o;
            const item = { ...o.item, ...patch };
            if (patch.body === "single") delete item.body;
            return { ...o, item };
          }),
        },
      },
    }));
  };

  const pickArrow = (patch: Partial<Pick<DrawPrefs, "arrowMode" | "arrowHead" | "arrowBody">>) => {
    updateDrawPrefs(patch);
    if (patch.arrowHead) restyleSelectedArrows({ head_style: patch.arrowHead });
    if (patch.arrowBody) restyleSelectedArrows({ body: patch.arrowBody });
  };

  const clampToPaged = <T extends CanvasObject>(obj: T, p: Paged | null): T => {
    if (!p) return obj;
    const ps = pageSize(p);
    let next: CanvasObject = obj;
    if (next.type === "image" && next.width > ps.w - 32) {
      const scale = (ps.w - 32) / next.width;
      next = {
        ...next,
        width: Math.max(1, Math.round(next.width * scale)),
        height: Math.max(1, Math.round(next.height * scale)),
      };
    }
    const b = objectBBox(next, heightsRef.current);
    const { index } = nearestPage(p, b.x + b.w / 2, b.y + b.h / 2);
    return clampObjectToPage(next, b, p, index) as T;
  };

  const insertImages = async () => {
    const n = noteRef.current;
    if (!n) return;
    const { items, failed } = await pickMedia("image", true);
    for (const name of failed) onToast(`Couldn't read ${name}`);
    if (!items.length) return;
    const sizes = await Promise.all(items.map((m) => imageSizeOf(mediaUrl(m.key)).catch(() => ({ width: 320, height: 220 }))));
    const latest = noteRef.current;
    if (!latest) return;
    snapshot("insert-image");
    const center = viewRef.current?.center() ?? { x: 360, y: 300 };
    let z = latest.doc.canvas.objects.reduce((m, o) => Math.max(m, o.z), 0);
    const media = { ...latest.media };
    let placed = [...latest.doc.canvas.objects];
    const box = (o: (typeof placed)[number]) => objectBBox(o, heightsRef.current);
    // Several pictures stack like PDF pages: one width, one under the other.
    const pagedCur = pagedOf(latest.doc.canvas);
    const first = fitImage(sizes[0].width, sizes[0].height);
    let top = center.y - first.height / 2;
    items.forEach((img, i) => {
      media[img.key] = infoOf(img);
      const width = first.width;
      const height = Math.max(1, Math.round((width * sizes[i].height) / Math.max(1, sizes[i].width)));
      const y = Math.round(top);
      top += height + 14;
      const obj = clampToPaged<ImageObject>(
        {
          type: "image",
          id: newId("i"),
          x: Math.round(center.x - width / 2),
          y,
          z: ++z,
          media: img.key,
          width,
          height,
        },
        pagedCur,
      );
      placed = placeNew(placed, obj, obj.x + obj.width / 2, obj.y + obj.height / 2, box);
    });
    noteChanged({ ...latest, media, doc: { ...latest.doc, canvas: { ...latest.doc.canvas, objects: placed } } });
  };

  const insertGif = async (hit: GifHit) => {
    setGifOpen(false);
    const n = noteRef.current;
    if (!n) return;
    onToast("Adding GIF…");
    try {
      const gif = await api.gifFetch(hit.url);
      const natural = hit.w > 0 && hit.h > 0 ? { width: hit.w, height: hit.h } : await imageSizeOf(mediaUrl(gif.key));
      const { width, height } = fitImage(natural.width || 240, natural.height || 180);
      const latest = noteRef.current;
      if (!latest) return;
      snapshot("insert-image");
      const center = viewRef.current?.center() ?? { x: 360, y: 300 };
      const z = latest.doc.canvas.objects.reduce((m, o) => Math.max(m, o.z), 0) + 1;
      const obj = clampToPaged<ImageObject>(
        {
          type: "image",
          id: newId("i"),
          x: Math.round(center.x - width / 2),
          y: Math.round(center.y - height / 2),
          z,
          media: gif.key,
          width,
          height,
        },
        pagedOf(latest.doc.canvas),
      );
      const box = (o: (typeof latest.doc.canvas.objects)[number]) => objectBBox(o, heightsRef.current);
      const placed = placeNew(latest.doc.canvas.objects, obj, obj.x + obj.width / 2, obj.y + obj.height / 2, box);
      noteChanged({
        ...latest,
        media: { ...latest.media, [gif.key]: infoOf(gif) },
        doc: { ...latest.doc, canvas: { ...latest.doc.canvas, objects: placed } },
      });
    } catch (e) {
      const text = (e instanceof Error ? e.message : typeof e === "string" ? e : "").trim();
      onToast(text || "Couldn't add that GIF.");
    }
  };

  /** Page shapes of imported PDFs; ones pdf.js can't read are reported and left out. */
  const withAspects = async (files: Imported[]): Promise<PlacedPdf[]> => {
    const out: PlacedPdf[] = [];
    for (const f of files) {
      try {
        out.push({ ...f, aspects: await pdfAspects(f.key, f.size) });
      } catch {
        onToast(`Couldn't read ${f.name || "that PDF"}`);
      }
    }
    return out;
  };

  const insertPdfs = async () => {
    if (!noteRef.current) return;
    const { items, failed } = await pickMedia("pdf", true);
    for (const name of failed) onToast(`Couldn't read ${name}`);
    if (!items.length) return;
    onToast(items.length > 1 ? "Reading PDFs…" : "Reading PDF…");
    const center = viewRef.current?.center() ?? { x: 360, y: 200 };
    const made = await withAspects(items);
    const latest = noteRef.current;
    if (!latest || !made.length) return;
    commitPdfs(latest, made, center);
  };

  const applyPdfsToPagedNote = (
    base: NotePayload,
    made: PlacedPdf[],
    center: { x: number; y: number },
    mode: "pages" | "object",
  ) => {
    const latest = noteRef.current ?? base;
    const p = pagedOf(latest.doc.canvas);
    if (!p) return;
    snapshot("insert-pdf");
    const ps = pageSize(p);
    const floor = latest.doc.canvas.objects.reduce((m, o) => Math.min(m, o.z), 0);
    const totalPdfPages = made.reduce((s, f) => s + f.aspects.length, 0);
    const media = { ...latest.media };
    if (mode === "object") {
      let z = floor - made.length;
      let placed = latest.doc.canvas.objects;
      const box = (o: (typeof placed)[number]) => objectBBox(o, heightsRef.current);
      const pageWidth = Math.min(620, Math.max(240, ps.w - 48));
      const { rect: pr } = nearestPage(p, center.x, center.y);
      let y = Math.max(pr.y + 16, Math.min(pr.y + pr.h - 120, Math.round(center.y)));
      for (const file of made) {
        media[file.key] = infoOf(file);
        const obj: PdfObject = {
          type: "pdf",
          id: newId("p"),
          x: Math.round(pr.x + (pr.w - pageWidth) / 2),
          y,
          z: ++z,
          media: file.key,
          pages: file.aspects.map((_, i) => i + 1),
          aspects: file.aspects,
          layout: "stack",
          pageWidth,
          gap: 14,
          numbering: pdfNumberingDefault(),
        };
        placed = placeNew(placed, obj, obj.x + pageWidth / 2, obj.y + 8, box);
        y += pdfSize(obj).h + 40;
      }
      noteChanged({ ...latest, media, doc: { ...latest.doc, canvas: { ...latest.doc.canvas, objects: placed } } });
      return;
    }
    const blankFirst = p.count === 1 && latest.doc.canvas.objects.length === 0;
    const startIdx = blankFirst ? 0 : p.count;
    const nextPaged = appendPages(latest.doc, blankFirst ? Math.max(0, totalPdfPages - 1) : totalPdfPages).canvas.paged!;
    const added: PdfObject[] = [];
    let z = floor - totalPdfPages;
    let idx = startIdx;
    for (const file of made) {
      media[file.key] = infoOf(file);
      for (let k = 0; k < file.aspects.length; k++) {
        const aspect = file.aspects[k] > 0 ? file.aspects[k] : 1.294;
        const r = pageRect(nextPaged, idx++);
        const pageWidth = r.h / r.w < aspect ? Math.max(1, Math.round(r.h / aspect)) : r.w;
        const h = pageWidth * aspect;
        added.push({
          type: "pdf",
          id: newId("p"),
          x: Math.round(r.x + (r.w - pageWidth) / 2),
          y: Math.round(r.y + (r.h - h) / 2),
          z: ++z,
          locked: true,
          hideNumbers: true,
          media: file.key,
          pages: [k + 1],
          aspects: [aspect],
          layout: "stack",
          pageWidth,
          gap: 14,
        });
      }
    }
    noteChanged({
      ...latest,
      media,
      doc: {
        ...latest.doc,
        canvas: { ...latest.doc.canvas, paged: nextPaged, objects: [...latest.doc.canvas.objects, ...added] },
      },
    });
  };

  const commitPdfs = (latest: NotePayload, made: PlacedPdf[], center: { x: number; y: number }) => {
    if (pagedOf(latest.doc.canvas)) {
      if (latest !== noteRef.current) noteChanged(latest);
      const count = made.reduce((s, f) => s + f.aspects.length, 0);
      setConfirm({
        title: "Add PDF to paged note",
        message: `Insert ${count === 1 ? "this PDF page" : `all ${count} PDF pages`} onto ${count === 1 ? "a new note page" : "new note pages"}, or keep as a single movable object?`,
        okLabel: "As pages",
        onOk: () => applyPdfsToPagedNote(latest, made, center, "pages"),
        altLabel: "As object",
        onAlt: () => applyPdfsToPagedNote(latest, made, center, "object"),
      });
      return;
    }
    snapshot("insert-pdf");
    const floor = latest.doc.canvas.objects.reduce((m, o) => Math.min(m, o.z), 0);
    let z = floor - made.length;
    let placed = latest.doc.canvas.objects;
    const media = { ...latest.media };
    const box = (o: (typeof placed)[number]) => objectBBox(o, heightsRef.current);
    let y = center.y;
    for (const file of made) {
      media[file.key] = infoOf(file);
      const pageWidth = 620;
      const obj: PdfObject = {
        type: "pdf",
        id: newId("p"),
        x: Math.round(center.x - pageWidth / 2),
        y: Math.round(y),
        z: ++z,
        media: file.key,
        pages: file.aspects.map((_, i) => i + 1),
        aspects: file.aspects,
        layout: "stack",
        pageWidth,
        gap: 14,
        numbering: pdfNumberingDefault(),
      };
      placed = placeNew(placed, obj, obj.x + pageWidth / 2, obj.y + 8, box);
      y += pdfSize(obj).h + 40;
    }
    noteChanged({ ...latest, media, doc: { ...latest.doc, canvas: { ...latest.doc.canvas, objects: placed } } });
  };

  /** Where a Moodle file opened with a click lands. Dragged files go through the drag session instead. */
  const insertAt = () => viewRef.current?.center() ?? { x: 360, y: 240 };

  const placePreparedPdf = (file: PlacedPdf, origin: { x: number; y: number }) => {
    const latest = noteRef.current;
    if (!latest || !file.aspects.length) return;
    if (pagedOf(latest.doc.canvas)) {
      commitPdfs(latest, [file], origin);
      return;
    }
    snapshot("insert-pdf");
    const pageWidth = 620;
    const floor = latest.doc.canvas.objects.reduce((m, o) => Math.min(m, o.z), 0);
    const obj: PdfObject = {
      type: "pdf",
      id: newId("p"),
      x: origin.x,
      y: origin.y,
      z: floor - 1,
      media: file.key,
      pages: file.aspects.map((_, i) => i + 1),
      aspects: file.aspects,
      layout: "stack",
      pageWidth,
      gap: 14,
      numbering: pdfNumberingDefault(),
    };
    const placed = placeNew(
      latest.doc.canvas.objects,
      obj,
      obj.x + pageWidth / 2,
      obj.y + 8,
      (o) => objectBBox(o, heightsRef.current),
    );
    noteChanged({
      ...latest,
      media: { ...latest.media, [file.key]: infoOf(file) },
      doc: { ...latest.doc, canvas: { ...latest.doc.canvas, objects: placed } },
    });
  };

  const pumpMoodleDrag = () => {
    const session = moodleDragSnapshot();
    if (!session) {
      setDragGhost(null);
      return;
    }
    const pageWidth = 620;
    let origin = dragLand.current?.token === session.token ? dragLand.current : null;
    if (session.client && viewRef.current && (!session.dropped || !origin)) {
      const p = viewRef.current.point(session.client.x, session.client.y);
      const next = { token: session.token, x: Math.round(p.x - pageWidth / 2), y: Math.round(p.y) };
      if (session.dropped) dragLand.current = next;
      origin = session.dropped ? dragLand.current : next;
    }
    const ready = dragReady.current?.token === session.token ? dragReady.current : null;
    if (!origin) {
      setDragGhost(null);
    } else {
      const aspects = ready?.file.aspects ?? Array.from({ length: session.pages }, () => session.aspect);
      setDragGhost({
        x: origin.x,
        y: origin.y,
        pageWidth,
        aspects,
        preview: ready?.preview || undefined,
      });
    }
    if (session.file && !ready && dragPrep.current !== session.token) {
      const token = session.token;
      const file = session.file;
      dragPrep.current = token;
      void (async () => {
        try {
          const placed = await pdfPlacement(file.key, file.size, pageWidth);
          if (moodleDragSnapshot()?.token !== token && dragLand.current?.token !== token) return;
          dragReady.current = { token, file: { ...file, aspects: placed.aspects }, preview: placed.preview };
          pumpMoodleDrag();
        } catch {
          if (moodleDragSnapshot()?.token === token) {
            finishMoodleDrag(token);
            onToast("Couldn't read that PDF.");
          }
        }
      })();
    }
    if (session.dropped && ready && origin && !dragPlaced.current.has(session.token)) {
      dragPlaced.current.add(session.token);
      const land = { x: origin.x, y: origin.y };
      finishMoodleDrag(session.token);
      placePreparedPdf(ready.file, land);
      setDragGhost(null);
    }
  };

  const insertFold = () => {
    const n = noteRef.current;
    if (!n) return;
    snapshot("fold");
    const center = viewRef.current?.center() ?? { x: 360, y: 280 };
    const z = n.doc.canvas.objects.reduce((m, o) => Math.max(m, o.z), 0) + 1;
    const g: GroupObject = {
      type: "group",
      id: newId("g"),
      x: Math.round(center.x - 170),
      y: Math.round(center.y - 36),
      z,
      width: 340,
      min_height: 96,
      collapsed: false,
      children: [],
    };
    noteChanged({ ...n, doc: { ...n.doc, canvas: { ...n.doc.canvas, objects: [...n.doc.canvas.objects, g] } } });
  };
  insertFileRef.current = (file) => void placeLocalFiles([file]);

  /** A Markdown answer (from the Study pane) as a text window where the user is looking. */
  const insertMarkdownRef = useRef<(md: string) => void>(() => {});
  insertMarkdownRef.current = (md) => {
    const n = noteRef.current;
    if (!n || !md.trim()) return;
    snapshot("markdown");
    const z = n.doc.canvas.objects.reduce((m, o) => Math.max(m, o.z), 0) + 1;
    const width = 420;
    const c = viewRef.current?.center() ?? { x: 240, y: 160 };
    const t: TextObject = { type: "text", id: newId("t"), x: Math.round(c.x - width / 2), y: Math.round(c.y - 80), z, width, blocks: markdownBlocks(md) };
    noteChanged({ ...n, doc: { ...n.doc, canvas: { ...n.doc.canvas, objects: [...n.doc.canvas.objects, t] } } });
  };
  useEffect(() => {
    const onMedia = (e: Event) => insertFileRef.current((e as CustomEvent<Imported>).detail);
    window.addEventListener("pl:insert-media", onMedia);
    return () => window.removeEventListener("pl:insert-media", onMedia);
  }, []);
  useEffect(() => {
    const on = (e: Event) => insertMarkdownRef.current(String((e as CustomEvent<string>).detail ?? ""));
    window.addEventListener("pl:insert-markdown", on);
    return () => window.removeEventListener("pl:insert-markdown", on);
  }, []);
  useEffect(() => {
    const on = (e: Event) => {
      const detail = (e as CustomEvent<{ title: string; done: (ok: boolean) => void }>).detail;
      const file = citedPdfName(detail?.title ?? "");
      const pdf = noteRef.current?.doc.canvas.objects.find((o) => o.type === "pdf" && mediaFile(o.media) === file);
      if (pdf && viewRef.current) viewRef.current.focus(pdf.id);
      detail?.done(!!pdf && !!viewRef.current);
    };
    window.addEventListener("pl:show-cited", on);
    return () => window.removeEventListener("pl:show-cited", on);
  }, []);
  useEffect(() => {
    // A search hit on a lecture PDF: bring that PDF into view.
    const on = (e: Event) => {
      const detail = (e as CustomEvent<{ key: string; done: (ok: boolean) => void }>).detail;
      const pdf = noteRef.current?.doc.canvas.objects.find((o) => o.type === "pdf" && o.media === detail?.key);
      if (pdf && viewRef.current) viewRef.current.focus(pdf.id);
      detail?.done(!!pdf && !!viewRef.current);
    };
    window.addEventListener("pl:show-pdf", on);
    return () => window.removeEventListener("pl:show-pdf", on);
  }, []);
  const placeFileRef = useRef<(file: Imported, notePath: string) => Promise<"saved" | "other" | "booting">>(async () => "other");
  useEffect(() => {
    const on = (e: Event) => {
      const detail = (e as CustomEvent<{ file: Imported; notePath: string; done: (answer: "saved" | "other" | "booting") => void }>).detail;
      if (!detail) return;
      void placeFileRef.current(detail.file, detail.notePath).then((ok) => detail.done(ok));
    };
    window.addEventListener("pl:place-file", on);
    return () => window.removeEventListener("pl:place-file", on);
  }, []);

  /** Files picked, dropped or pasted: pictures and PDFs as usual, anything else as a file chip. */
  const placeLocalFiles = async (picked: Imported[], at?: { x: number; y: number }) => {
    if (!picked.length) return;
    if (!noteRef.current) {
      onToast(messages.fileOpenNoteFirst);
      return;
    }
    const origin = at ?? insertAt();
    const pdfs: PlacedPdf[] = [];
    const made: { obj: ImageObject | FileObject; file: Imported; cx: number; cy: number }[] = [];
    let picW = 0;
    let picY = 0;
    let chipY = origin.y - FILE_CHIP_H / 2;
    for (const f of picked) {
      const ext = fileExt(f.name);
      if (f.mime === "application/pdf" || ext === "pdf") {
        try {
          pdfs.push({ ...f, aspects: await pdfAspects(f.key, f.size) });
          continue;
        } catch {
          // A PDF the viewer can't read is still kept, as a file.
        }
      }
      if (IMAGE_EXTS.includes(ext) || /^image\/(png|jpeg|gif|webp|bmp)$/.test(f.mime)) {
        try {
          const natural = await imageSizeOf(mediaUrl(f.key));
          // Several pictures stack like PDF pages: the first one's width, one under the other.
          const fit = fitImage(natural.width, natural.height);
          if (!picW) {
            picW = fit.width;
            picY = origin.y - fit.height / 2;
          }
          const width = picW;
          const height = Math.max(1, Math.round((width * natural.height) / Math.max(1, natural.width)));
          const x = Math.round(origin.x - width / 2);
          const y = Math.round(picY);
          picY += height + 14;
          const obj: ImageObject = { type: "image", id: newId("i"), x, y, z: 0, media: f.key, width, height };
          made.push({ obj, file: f, cx: x + width / 2, cy: y + height / 2 });
          continue;
        } catch {
          // Not a picture the editor can show: keep it as a file.
        }
      }
      const obj = makeFileObject(f.key, f.name, f.size, origin.x, chipY, 0);
      chipY += FILE_CHIP_H + 10;
      made.push({ obj, file: f, cx: obj.x + obj.width / 2, cy: obj.y + FILE_CHIP_H / 2 });
    }
    const latest = noteRef.current;
    if (!latest) return;
    let next = latest;
    if (made.length) {
      if (!pdfs.length) snapshot("insert-file");
      let z = latest.doc.canvas.objects.reduce((m, o) => Math.max(m, o.z), 0);
      const pagedCur = pagedOf(latest.doc.canvas);
      const media = { ...latest.media };
      let placed = latest.doc.canvas.objects;
      for (const m of made) {
        const obj = clampToPaged<CanvasObject>({ ...m.obj, z: ++z }, pagedCur);
        const ob = objectBBox(obj, heightsRef.current);
        media[m.file.key] = infoOf(m.file);
        placed = placeNew(placed, obj, pagedCur ? ob.x + ob.w / 2 : m.cx, pagedCur ? ob.y + ob.h / 2 : m.cy, (o) => objectBBox(o, heightsRef.current));
      }
      next = { ...latest, media, doc: { ...latest.doc, canvas: { ...latest.doc.canvas, objects: placed } } };
    }
    if (pdfs.length) commitPdfs(next, pdfs, { x: origin.x, y: made.length ? chipY + 20 : origin.y });
    else if (made.length) noteChanged(next);
  };
  placeFileRef.current = (file, notePath) => {
    const n = noteRef.current;
    const same = (a: string, b: string) => a.replace(/\//g, "\\").toLowerCase() === b.replace(/\//g, "\\").toLowerCase();
    const has = () => !!noteRef.current?.doc.canvas.objects.some((o) => "media" in o && o.media === file.key);
    if (!n) return Promise.resolve("booting");
    if (!same(n.path, notePath)) return Promise.resolve("other");
    if (n.read_only) return Promise.resolve("booting");
    if (has() && !dirtyRef.current) return Promise.resolve("saved");
    // Answer before the save, so a slow write is not mistaken for "this note is closed".
    void (async () => {
      if (!has()) await placeLocalFiles([file]);
      await flushSave();
    })();
    return Promise.resolve("booting");
  };
  const insertLocalPaths = async (paths: string[], at?: { x: number; y: number }) => {
    if (!paths.length) return;
    if (!noteRef.current) {
      onToast(messages.fileOpenNoteFirst);
      return;
    }
    if (expired) return;
    const read: Imported[] = [];
    for (const p of paths) {
      try {
        read.push(await importMedia(p));
      } catch (err) {
        onToast(messages.fileReadError(p.split(/[\\/]/).pop() || p, String(err)));
      }
    }
    await placeLocalFiles(read, at);
  };
  dropPathsRef.current = (paths, at) => void insertLocalPaths(paths, at);
  const insertFiles = async () => {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({ multiple: true, directory: false, title: messages.fileInsertTitle }).catch(() => null);
    await insertLocalPaths(Array.isArray(picked) ? picked : picked ? [picked] : []);
  };
  const pasteFiles = async (files: File[]) => {
    if (expired) return;
    const read: Imported[] = [];
    for (const f of files) {
      try {
        const name = f.name || "file";
        const stored = await putMedia(new Uint8Array(await f.arrayBuffer()), fileExt(name) || "bin");
        read.push({ ...stored, name });
      } catch (err) {
        onToast(messages.fileReadError(f.name || "file", String(err)));
      }
    }
    await placeLocalFiles(read);
  };

  const addToday = async (format?: string) => {
    const cur0 = noteRef.current;
    if (!cur0) return;
    const p = await api.addTodayTitle(cur0.path, format);
    const n = await api.loadNote(p);
    setNote((cur) => (cur ? { ...n, doc: cur.doc, media: cur.media } : n));
    // A file name can't end in spaces, so the gap lives only in the field, with the cursor after it.
    const draft = n.display_title + TODAY_GAP;
    setTitleDraft(draft);
    requestAnimationFrame(() => {
      const el = titleInputRef.current;
      if (!el) return;
      el.focus();
      el.setSelectionRange(draft.length, draft.length);
    });
    await refreshInfo();
  };

  /* ── PDF preview ── */
  const togglePdf = () => {
    const n = noteRef.current;
    if (!n) return;
    if (pdf) {
      exitPdf();
      return;
    }
    computePdf(true);
  };

  /** Leaving preview: put the free canvas where the preview was scrolled to. */
  const exitPdf = () => {
    try {
      const cam = camRef.current;
      const sc = document.querySelector<HTMLElement>(".pdf-scroll");
      if (pdf && cam && sc && pdf.pages.length) {
        const sr = sc.getBoundingClientRect();
        const cy = sr.top + sc.clientHeight / 2;
        const els = Array.from(sc.querySelectorAll<HTMLElement>(":scope > .pdf-page"));
        let idx = 0;
        let best = Infinity;
        els.forEach((el, i) => {
          const r = el.getBoundingClientRect();
          const d = cy < r.top ? r.top - cy : cy > r.bottom ? cy - r.bottom : 0;
          if (d < best) {
            best = d;
            idx = i;
          }
        });
        idx = Math.min(idx, pdf.pages.length - 1);
        const pg = pdf.pages[idx];
        const r = els[idx]?.getBoundingClientRect();
        if (pg && r) {
          const zView = pdfZoomRef.current || 1;
          const off = (cy - r.top) / zView;
          const cyCanvas = Math.min(pg.y + pg.h, Math.max(pg.y, pg.y + (off - sheet.margin - pg.titleBlock - pg.oy) / pg.scale));
          const cxCanvas = pg.x + (pg.clip ? pg.w / 2 : (sheet.w / 2 - sheet.margin) / pg.scale);
          const z = pdfCamZ.current ?? cam.z;
          restoreCamRef.current = { z, x: cam.w / 2 - cxCanvas * z, y: cam.h / 2 - cyCanvas * z };
        }
      }
    } catch {
      /* best effort */
    }
    setPdf(null);
    pdfZoomRef.current = 1;
    setPdfZoom(1);
  };

  /** Entering preview: scroll so the page under the canvas centre is in view. */
  useEffect(() => {
    const want = pdfScrollWant.current;
    if (!pdf || !want) return;
    let cancelled = false;
    // Two frames: the sheet pages exist, then layout has their real tops.
    // Direct-child only — a PDF on the page also uses .pdf-page inside the sheet.
    const id = requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        if (cancelled) return;
        pdfScrollWant.current = null;
        const sc = document.querySelector<HTMLElement>(".pdf-scroll");
        const els = sc?.querySelectorAll<HTMLElement>(":scope > .pdf-page");
        const pg = pdf.pages[want.page];
        const el = els?.[want.page];
        if (!sc || !el || !pg) return;
        const zView = pdfZoomRef.current || 1;
        const off = (sheet.margin + pg.titleBlock + pg.oy + want.frac * pg.h * pg.scale) * zView;
        sc.scrollTop += el.getBoundingClientRect().top - sc.getBoundingClientRect().top + off - sc.clientHeight / 2;
      });
    });
    return () => {
      cancelled = true;
      cancelAnimationFrame(id);
    };
  }, [pdf]);

  useEffect(() => {
    if (!pdf) restoreCamRef.current = null;
  }, [pdf]);

  const pdfZoomAcc = useRef(0);

  /** Ctrl+scroll and the ± buttons land on the next multiple of 10. */
  const stepPdfZoom = (dir: 1 | -1, clientX: number, clientY: number) => {
    const pct = Math.round(pdfZoomRef.current * 100);
    const min = Math.round(PDF_ZOOM_MIN * 100);
    const max = Math.round(PDF_ZOOM_MAX * 100);
    const next = dir > 0
      ? Math.min(max, Math.floor(pct / 10) * 10 + 10)
      : Math.max(min, pct % 10 === 0 ? pct - 10 : Math.floor(pct / 10) * 10);
    zoomPreview(next / 100, clientX, clientY);
  };

  const zoomPreview = (next: number, clientX: number, clientY: number) => {
    const sc = pdfScrollRef.current;
    const z = Math.min(PDF_ZOOM_MAX, Math.max(PDF_ZOOM_MIN, next));
    if (Math.abs(z - pdfZoomRef.current) < 0.0005) return;
    if (sc) pdfZoomAnchorRef.current = pdfZoomAnchor(sc, clientX, clientY);
    pdfZoomRef.current = z;
    setPdfZoom(z);
  };

  useLayoutEffect(() => {
    const anchor = pdfZoomAnchorRef.current;
    const sc = pdfScrollRef.current;
    if (!anchor || !sc) return;
    pdfZoomAnchorRef.current = null;
    const el = sc.querySelectorAll<HTMLElement>(":scope > .pdf-page")[anchor.index];
    if (!el) return;
    const r = el.getBoundingClientRect();
    sc.scrollLeft += r.left + anchor.fx * r.width - anchor.clientX;
    sc.scrollTop += r.top + anchor.fy * r.height - anchor.clientY;
  }, [pdfZoom]);

  useEffect(() => {
    if (!pdf) return;
    const el = pdfPreviewRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (!isMod(e)) return;
      e.preventDefault();
      pdfZoomAcc.current += e.deltaY;
      if (Math.abs(pdfZoomAcc.current) < 36) return;
      const dir: 1 | -1 = pdfZoomAcc.current > 0 ? -1 : 1;
      pdfZoomAcc.current = 0;
      stepPdfZoom(dir, e.clientX, e.clientY);
    };
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.key !== "0") return;
      const t = e.target;
      if (t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement) return;
      e.preventDefault();
      const sc = pdfScrollRef.current;
      const rect = sc?.getBoundingClientRect();
      zoomPreview(1, rect ? rect.left + rect.width / 2 : 0, rect ? rect.top + rect.height / 2 : 0);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    window.addEventListener("keydown", onKey);
    return () => {
      el.removeEventListener("wheel", onWheel);
      window.removeEventListener("keydown", onKey);
    };
  }, [pdf]);

  /** Portrait or landscape export pages for this note; the preview re-cuts once the note has it. */
  const togglePageOrientation = () => {
    if (!noteRef.current || expired) return;
    snapshot("pages");
    updateNote((cur) => {
      const next = sheetOf(cur) === A4_LANDSCAPE ? "portrait" : "landscape";
      return {
        ...cur,
        doc: { ...cur.doc, canvas: { ...cur.doc.canvas, page_orientation: next } },
      };
    });
  };
  const isLandscape = sheet === A4_LANDSCAPE;
  const lastLandscape = useRef(isLandscape);
  useEffect(() => {
    if (lastLandscape.current === isLandscape) return;
    lastLandscape.current = isLandscape;
    if (pdf) computePdf();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- re-cut only when the effective sheet flips
  }, [isLandscape]);

  /** Page cuts from Rust `compute_pdf_pages` — same path as export_pdf. */
  const computePdf = (entering = false) => {
    const n = noteRef.current;
    if (!n) return;
    const titleLabel = n.display_title || n.title || "Untitled";
    const cw = sheetOf(n).w - 2 * sheetOf(n).margin;
    void (async () => {
      try {
        if (dirtyRef.current) {
          const ok = await save();
          if (!ok) return;
        }
        const layout = await invoke<{
          pages: {
            x: number;
            y: number;
            w: number;
            h: number;
            scale: number;
            ox: number;
            oy: number;
            clip: boolean;
            ids?: string[];
            pdf_slots?: [number, number, number, number][];
            sections?: FoldSection[];
          }[];
          fold_labels: Record<string, string>;
        }>("compute_pdf_pages", {
          notePath: n.path,
        });
        const rects = layout.pages;
        if (!rects.length) return;
        const scale = rects[0].scale > 0 ? rects[0].scale : rects[0].w > 0 ? Math.min(1, cw / rects[0].w) : 1;
        const isPaged = !!pagedOf(n.doc.canvas);
        const pages = rects.map((r, i) => ({
          x: r.x,
          y: r.y,
          w: r.w,
          h: Math.max(1, r.h),
          scale: r.scale > 0 ? r.scale : scale,
          ox: r.ox ?? 0,
          oy: r.oy ?? 0,
          clip: !!r.clip,
          only: r.ids ? { ids: new Set(r.ids), pdfSlots: r.pdf_slots ?? [] } : null,
          titleBlock: !isPaged && i === 0 ? PDF_TITLE_BLOCK : 0,
          title: !isPaged && i === 0 ? titleLabel : undefined,
          ...(r.sections ? { sections: r.sections } : {}),
        }));
        // Fold appendix sheets are read-only: the camera never opens on one.
        const mainPages = pages.filter((p) => !p.sections).length || 1;
        let page = 0;
        if (entering === true) {
          const cam = camRef.current;
          pdfCamZ.current = cam?.z ?? null;
          if (cam && pages.length) {
            const cyCanvas = (cam.h / 2 - cam.y) / cam.z;
            let idx = pages.findIndex((p) => !p.sections && cyCanvas >= p.y && cyCanvas < p.y + p.h);
            if (idx < 0) idx = cyCanvas < pages[0].y ? 0 : mainPages - 1;
            const p = pages[idx];
            page = idx;
            pdfScrollWant.current = { page: idx, frac: Math.min(1, Math.max(0, (cyCanvas - p.y) / p.h)) };
          }
        }
        setPdf({ scale, page, pages, foldLabels: layout.fold_labels ?? {} });
      } catch (e) {
        onToast(String(e));
      }
    })();
  };

  /* ── export ── */
  const exportFolder = () => exportDirRef.current || settingsRef.current.last_export_dir || "";
  const rememberExportDir = (dir: string) => {
    if (!dir) return;
    exportDirRef.current = dir;
    if (mode === "notebook") {
      setUi((u) => {
        const next = { ...u, last_export_dir: dir };
        void api.setNotebookUi(path, next).catch((e) => onToast(String(e)));
        return next;
      });
    }
    if (settingsRef.current.last_export_dir !== dir) patchSettings({ last_export_dir: dir });
  };

  const runExport = async (
    paths: string[],
    format: string,
    opts: ExportChoices & { dest: string },
  ) => {
    const ext = format === "pdf" ? "pdf" : "md";
    const stemOf = (p: string) => noteStem(p) || "note";
    const job = `export-${Date.now()}`;
    /** The file to write: the dialog's path, or a numbered one when that name is taken and the user keeps both. */
    const chooseFile = async (want: string): Promise<string | null> => {
      if (!(await api.pathsExist([want])).length) return want;
      return new Promise((resolve) => {
        const base = want.replace(/\.[^.\\/]+$/, "");
        const keepBoth = async () => {
          for (let n = 2; n < 200; n++) {
            const candidate = `${base} (${n}).${ext}`;
            if (!(await api.pathsExist([candidate])).length) return resolve(candidate);
          }
          resolve(null);
        };
        setConfirm({
          title: "A file already exists",
          message: `${want.replace(/^.*[\\/]/, "")} is already there. Keep both adds a number. Replace overwrites it.`,
          okLabel: "Keep both",
          altLabel: "Replace",
          onOk: () => void keepBoth(),
          onAlt: () => resolve(want),
        });
      });
    };
    const cancelled = (e: unknown) => String(e).toLowerCase().includes("export cancelled");
    const reveal = (dest: string) => () => void api.revealPath(dest).catch(() => {});
    const done = (dest: string, detail: string, single = true) => {
      finish(job, {
        detail,
        open: reveal(dest),
        ...(single ? { also: { label: "Open", run: () => void api.openExported(dest).catch(() => {}) } } : {}),
      });
      onToast(`Exported ${dest}`);
    };
    const noteArgs = (notePath: string, dest: string) => ({
      notePath,
      dest,
      format,
      pageNumbers: opts.pageNumbers,
      titleHeader: opts.headers?.[notePath] ?? null,
      exportDate: opts.exportDate,
      geometryBlock: opts.geometry,
    });
    const stopExport = () => {
      void api.cancelExport().catch(() => {});
    };
    try {
      const openNote = noteRef.current;
      if (openNote && dirtyRef.current && paths.includes(openNote.path)) await save();
      if (paths.length === 1) {
        const stem = stemOf(paths[0]);
        const dest = await chooseFile(opts.dest);
        if (!dest) return;
        rememberExportDir(parentDir(dest));
        track(job, { kind: "export", title: `Export · ${stem}`, cancel: stopExport });
        await api.exportNote(noteArgs(paths[0], dest));
        done(dest, "Show in folder");
      } else if (opts.separate) {
        const dir = opts.dest;
        if (!dir) return;
        rememberExportDir(dir);
        const used = new Set<string>();
        const rows = paths.map((notePath) => {
          const stem = stemOf(notePath);
          let name = stem;
          let n = 2;
          while (used.has(name.toLowerCase())) name = `${stem} (${n++})`;
          used.add(name.toLowerCase());
          return { notePath, stem, dest: joinPath(dir, `${name}.${ext}`) };
        });
        const writeSeparate = async (finalRows: typeof rows) => {
          const stop = { v: false };
          track(job, {
            kind: "export",
            title: `Export · ${paths.length} notes`,
            detail: `0 / ${finalRows.length}`,
            progress: 0,
            cancel: () => {
              stop.v = true;
              stopExport();
            },
          });
          const failed: string[] = [];
          let first = "";
          let stopped = false;
          for (const [i, row] of finalRows.entries()) {
            if (stop.v) {
              stopped = true;
              break;
            }
            try {
              await api.exportNote(noteArgs(row.notePath, row.dest));
              first ||= row.dest;
            } catch (e) {
              if (cancelled(e)) {
                stopped = true;
                break;
              }
              failed.push(`${row.stem}: ${e}`);
            }
            update(job, { detail: `${i + 1} / ${finalRows.length}`, progress: (i + 1) / finalRows.length });
          }
          if (stopped) {
            finish(job, { detail: "Cancelled", ...(first ? { open: reveal(first) } : {}) });
            return;
          }
          const ok = finalRows.length - failed.length;
          if (!failed.length) done(first, `${ok} files · Show in folder`, false);
          else {
            fail(job, `${ok} exported, ${failed.length} failed: ${failed.join("; ")}`, first ? reveal(first) : undefined);
            onToast(`${ok} exported, ${failed.length} failed`);
          }
        };
        const existing = await api.pathsExist(rows.map((r) => r.dest));
        if (existing.length) {
          const exist = new Set(existing.map((p) => p.toLowerCase()));
          const names = existing.map((p) => p.replace(/^.*[\\/]/, "")).slice(0, 3);
          const extra = existing.length > 3 ? ` and ${existing.length - 3} more` : "";
          const keepBoth = () => {
            const taken = new Set(rows.map((r) => r.dest.toLowerCase()));
            return rows.map((r) => {
              if (!exist.has(r.dest.toLowerCase())) return r;
              taken.delete(r.dest.toLowerCase());
              let n = 2;
              let dest = "";
              do {
                dest = joinPath(dir, `${r.stem} (${n++}).${ext}`);
              } while (taken.has(dest.toLowerCase()) || exist.has(dest.toLowerCase()));
              taken.add(dest.toLowerCase());
              return { ...r, dest };
            });
          };
          setConfirm({
            title: existing.length === 1 ? "A file already exists" : `${existing.length} files already exist`,
            message: `${names.join(", ")}${extra}. Keep both adds a number. Replace overwrites them.`,
            okLabel: "Keep both",
            altLabel: "Replace",
            onOk: () => void writeSeparate(keepBoth()).catch((e) => {
              if (cancelled(e)) finish(job, { detail: "Cancelled" });
              else {
                fail(job, String(e));
                onToast(`Export failed: ${e}`);
              }
            }),
            onAlt: () => void writeSeparate(rows).catch((e) => {
              if (cancelled(e)) finish(job, { detail: "Cancelled" });
              else {
                fail(job, String(e));
                onToast(`Export failed: ${e}`);
              }
            }),
          });
          return;
        }
        await writeSeparate(rows);
      } else {
        // Multi-select → one merged file, in the note list's order.
        const dest = await chooseFile(opts.dest);
        if (!dest) return;
        rememberExportDir(parentDir(dest));
        track(job, { kind: "export", title: `Export · ${paths.length} notes`, cancel: stopExport });
        await api.exportNotesMerged({
          notePaths: paths,
          dest,
          format,
          pageNumbers: opts.pageNumbers,
          titleHeaders: opts.headers,
          exportDate: opts.exportDate,
          geometryBlock: opts.geometry,
        });
        done(dest, "Show in folder");
      }
    } catch (e) {
      if (cancelled(e)) {
        finish(job, { detail: "Cancelled" });
        return;
      }
      fail(job, String(e));
      onToast(`Export failed: ${e}`);
    }
  };

  /* ── find ── */
  const [findIdx, setFindIdx] = useState(0);
  const [findTotal, setFindTotal] = useState(0);
  const [findTick, setFindTick] = useState(0);
  /** Set by typing / Enter so the current match is panned into view (not on every note edit). */
  const findReveal = useRef(false);

  useEffect(() => {
    const reg = typeof Highlight !== "undefined" && "highlights" in CSS ? CSS.highlights : null;
    const q = findQ.trim().toLowerCase();
    const ranges = findOpen && q ? findRanges(q) : [];
    setFindTotal(ranges.length);
    const idx = Math.min(findIdx, Math.max(0, ranges.length - 1));
    if (reg) {
      if (ranges.length) {
        reg.set("pl-find", new Highlight(...ranges));
        reg.set("pl-find-current", new Highlight(ranges[idx]));
      } else {
        reg.delete("pl-find");
        reg.delete("pl-find-current");
      }
    }
    if (findReveal.current && ranges[idx]) {
      findReveal.current = false;
      viewRef.current?.reveal(ranges[idx].getBoundingClientRect());
    }
  }, [findQ, findOpen, note, pdf, findIdx, findTick]);

  const stepFind = (dir: 1 | -1) => {
    if (!findTotal) return;
    findReveal.current = true;
    setFindIdx((i) => (Math.min(i, findTotal - 1) + dir + findTotal) % findTotal);
    setFindTick((t) => t + 1);
  };

  /* ── sidebar resize ── */
  useEffect(() => {
    if (!sbDragging) return;
    const move = (e: MouseEvent) => {
      const w = Math.min(480, Math.max(140, e.clientX));
      setUi((u) => ({ ...u, sidebar_width: w }));
    };
    const up = () => {
      setSbDragging(false);
      setUi((u) => {
        if (mode === "notebook") api.setNotebookUi(path, u);
        return u;
      });
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
    return () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
  }, [sbDragging, mode, path]);

  const noMouseSteal = { onMouseDown: (e: React.MouseEvent) => e.preventDefault() };

  const switcherRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!switcher) return;
    const onDown = (e: MouseEvent) => {
      if (!switcherRef.current?.contains(e.target as Node)) setSwitcher(false);
    };
    document.addEventListener("mousedown", onDown, true);
    return () => document.removeEventListener("mousedown", onDown, true);
  }, [switcher]);

  const filteredTiles = homeTiles
    .flatMap((t) => (t.kind === "group" ? t.group_items ?? [] : [t]))
    .filter((t) => t.name.toLowerCase().includes(switchFilter.toLowerCase()));

  const visibleNotes = useMemo(() => {
    const f = listFilter.trim().toLowerCase();
    if (!f) return sortedNotes;
    return sortedNotes.filter((n) =>
      `${n.display_title || "Untitled"} ${n.title} ${huDate(n.created)}`.toLowerCase().includes(f),
    );
  }, [sortedNotes, listFilter]);

  const listWithSeps = useMemo(() => {
    const out: ({ kind: "note"; n: NoteListItem } | { kind: "sep"; id: string; after: string; title: string })[] = [];
    const filtering = !!listFilter.trim();
    const named = seps.map((s, i) => ({
      after: s.after ?? "",
      id: s.id || `legacy-${i}-${s.after}`,
      title: (s.title ?? "").toUpperCase(),
    }));
    if (filtering) return visibleNotes.map((n) => ({ kind: "note" as const, n }));
    const buckets = new Map<string, typeof named>();
    for (const s of named) {
      const key = visibleNotes.some((n) => n.title === s.after) ? s.after : "";
      const list = buckets.get(key) ?? [];
      list.push({ ...s, after: key });
      buckets.set(key, list);
    }
    for (const s of buckets.get("") ?? []) out.push({ kind: "sep", ...s });
    for (const n of visibleNotes) {
      out.push({ kind: "note", n });
      for (const s of buckets.get(n.title) ?? []) out.push({ kind: "sep", ...s });
    }
    return out;
  }, [visibleNotes, seps, listFilter]);

  const beginExportSelect = () => {
    const c: Record<string, boolean> = {};
    const firstSep = listWithSeps.findIndex((item) => item.kind === "sep");
    const above = firstSep < 0 ? sortedNotes : listWithSeps.slice(0, firstSep).flatMap((item) => (item.kind === "note" ? [item.n] : []));
    const picked = new Set((firstSep < 0 ? sortedNotes : above).map((n) => n.path));
    for (const n of sortedNotes) c[n.path] = picked.has(n.path);
    setExportSel(c);
    if (ui.sidebar_collapsed) persistUi({ ...ui, sidebar_collapsed: false });
  };

  const finishSepDrag = () => {
    const drag = sepDragRef.current;
    setSepDrag(null);
    if (!drag) return;
    const from = listWithSeps.findIndex((item) => item.kind === "sep" && item.id === drag.id);
    if (from < 0) return;
    const next = [...listWithSeps];
    const [moved] = next.splice(from, 1);
    let to = drag.to;
    if (to > from) to -= 1;
    to = Math.max(0, Math.min(next.length, to));
    next.splice(to, 0, moved);
    let after = "";
    const written: SeparatorEntry[] = [];
    for (const item of next) {
      if (item.kind === "note") after = item.n.title;
      else written.push({ after, id: item.id, title: item.title });
    }
    void writeSeparators(written);
  };

  /** Arrow keys in the note list / filter: open the previous or next visible note. */
  const stepNote = (dir: 1 | -1) => {
    const list = visibleNotes;
    if (!list.length) return;
    const i = list.findIndex((x) => x.path === note?.path);
    const next = i < 0 ? list[dir > 0 ? 0 : list.length - 1] : list[Math.max(0, Math.min(list.length - 1, i + dir))];
    if (next && next.path !== note?.path) openNote(next.path);
  };

  useEffect(() => {
    document.querySelector(".note-list .note-item.active")?.scrollIntoView({ block: "nearest" });
  }, [note?.path]);

  const pumpDragRef = useRef(pumpMoodleDrag);
  pumpDragRef.current = pumpMoodleDrag;
  useEffect(() => {
    setMoodleFileInserter((file) => insertFileRef.current(file));
    const offDrag = subscribeMoodleDrag(() => pumpDragRef.current());
    return () => {
      setMoodleFileInserter(null);
      offDrag();
    };
  }, []);

  useEffect(() => {
    if (expired || !moodleDock || moodleDock.path !== path || mode !== "notebook") return;
    setMoodlePreserve(true);
    setMoodleOpen(true);
  }, [moodleDock, path, mode, expired]);

  useEffect(() => {
    if (mode !== "notebook") return;
    let dead = false;
    invoke<boolean>("moodle_suggest", { path })
      .then((v) => {
        if (!dead) setMoodleHint(!!v);
      })
      .catch(() => {});
    return () => {
      dead = true;
    };
  }, [mode, path]);
  useEffect(() => {
    const sync = () => setTourAt(document.documentElement.dataset.tourAt ?? "");
    sync();
    window.addEventListener("paperlike-tour", sync);
    return () => window.removeEventListener("paperlike-tour", sync);
  }, []);
  const showMoodle =
    mode === "notebook" &&
    (typeof settings.moodle_enabled === "boolean"
      ? settings.moodle_enabled
      : moodleHint || localStorage.getItem("paperlike-moodle") === "1");
  useEffect(() => {
    if (!showMoodle) setMoodleOpen(false);
  }, [showMoodle]);

  const ribbonActionsCollapsed = settings.ribbon_actions_collapsed === true;
  const isTitleAutoHidden =
    titleMode === "hover"
      ? (!titleHoverActive && !titleHoldOpen)
      : titleMode === "dynamic"
      ? (titleScrolledAway && !titleHoldOpen)
      : false;
  const titleHidden = settings.title_collapsed === true || (!pdf && isTitleAutoHidden);
  const revealTitle = () => {
    if (settingsRef.current.title_collapsed) patchSettings({ title_collapsed: false });
    if (titleMode === "hover") setTitleHoverActive(true);
    if (titleMode === "dynamic" && titleScrolledAway) setTitleHoldOpen(true);
  };

  const isSideAutoHidden =
    sideMode === "hover"
      ? (!sideHoverActive && !sideHoldOpen)
      : sideMode === "dynamic"
      ? (sideScrolledAway && !sideHoldOpen)
      : false;
  const sideHidden = ui.sidebar_collapsed === true || (noteOpen && isSideAutoHidden);
  const revealSidebar = () => {
    if (ui.sidebar_collapsed) persistUi({ ...ui, sidebar_collapsed: false });
    if (sideMode === "hover") setSideHoverActive(true);
    if (sideMode === "dynamic" && sideScrolledAway) setSideHoldOpen(true);
  };
  const toggleFullscreen = () => {
    window.dispatchEvent(new Event("paperlike-toggle-fullscreen"));
  };

  const title = mode === "notebook" ? info?.name ?? "…" : note?.display_title || "Untitled note";

  return (
    <div className="nb-shell">
    <div className="notebook">
      {/* ── header ── */}
      <div className="nb-header">
        <button className="btn icon" data-tour="nb-home" title="Home" onClick={() => guarded(onHome)}>
          <IcHome size={17} />
        </button>
        <div style={{ position: "relative" }} ref={switcherRef}>
          <button
            className={`btn nb-title-btn${switcher ? " open" : ""}`}
            aria-expanded={switcher}
            onClick={() => setSwitcher((s) => !s)}
          >
            {title}
            <IcChevron size={13} />
          </button>
          {switcher && (
            <div className="popover nb-switcher">
              <input
                className="filter"
                autoFocus
                placeholder="Switch to…"
                value={switchFilter}
                onChange={(e) => setSwitchFilter(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") setSwitcher(false);
                  if (e.key === "Enter" && filteredTiles[0]) {
                    const t = filteredTiles[0];
                    setSwitcher(false);
                    guarded(() => onSwitch(t.path, t.kind === "note" ? "note" : "notebook"));
                  }
                }}
              />
              <div className="items">
                {filteredTiles.map((t) => (
                  <button
                    key={t.path}
                    onClick={() => {
                      setSwitcher(false);
                      guarded(() => onSwitch(t.path, t.kind === "note" ? "note" : "notebook"));
                    }}
                  >
                    <span className="thumb" style={{ background: coverGradient(t.name) }}>
                      {t.cover_png_base64 ? (
                        <img src={`data:image/png;base64,${t.cover_png_base64}`} alt="" />
                      ) : t.kind === "note" ? (
                        <IcDoc size={12} />
                      ) : (
                        <IcBook size={12} />
                      )}
                    </span>
                    {t.name || "Untitled"}
                  </button>
                ))}
                {!filteredTiles.length && <div className="muted small" style={{ padding: 10 }}>No matches</div>}
              </div>
            </div>
          )}
        </div>
        <div className="ribbon-tabs">
          {RIBBON_ORDER.map((r) => (
            <button
              key={r}
              data-tour={r === "File" ? "nb-file" : r === "Edit" ? "nb-edit" : r === "Draw" ? "nb-draw" : undefined}
              className={`tab ${openRibbons.has(r) ? "active" : ""}`}
              disabled={expired && (r === "Edit" || r === "Draw")}
              onClick={(e) => {
                if (expired && (r === "Edit" || r === "Draw")) return;
                onRibbonTab(r, e);
              }}
              title={keyLabel(`${r} tools (Ctrl+click to pin multiple)`)}
            >
              {r}
            </button>
          ))}
          <button
            className="btn icon ribbon-collapse"
            title={ribbonActionsCollapsed ? messages.showToolRow : messages.hideToolRow}
            aria-label={ribbonActionsCollapsed ? messages.showToolRow : messages.hideToolRow}
            aria-pressed={ribbonActionsCollapsed}
            aria-expanded={!ribbonActionsCollapsed}
            onClick={() => patchSettings({ ribbon_actions_collapsed: !ribbonActionsCollapsed })}
          >
            {ribbonActionsCollapsed ? <IcChevron size={14} /> : <IcChevronUp size={14} />}
          </button>
          <div className="ribbon-tab-sep" aria-hidden />
          <button
            data-tour="nb-pdf"
            className={`tab pdf-tab ${pdf ? "active" : ""}`}
            onClick={togglePdf}
            disabled={!note}
            title={!note ? messages.openNoteFirst : "PDF Preview"}
          >
            <IcEye size={15} />
            <span className="pdf-tab-label">PDF Preview</span>
          </button>
        </div>
        <div className="spacer" />
        {/* The tools on the right stay together: when the column is too narrow they move to a
            second row as one block, never past the column's edge. */}
        <div className="nb-head-end">
        <QuickAskField onAsk={onQuickAsk} onCalc={onCalc} onAnalyze={onAnalyze} disabled={expired} />
<button
          className="btn outline"
          data-tour="nb-ask"
          data-study-button
          title={expired ? messages.premiumOff : keyLabel("Ask, Quiz me, study sheets, quiz results and the AI to use (Ctrl+J)")}
          disabled={expired}
          onClick={(e) => openStudyMenu({ anchor: e.currentTarget.getBoundingClientRect() })}
        >
          <IcAsk size={15} /> <span className="tb-label">Study</span>
        </button>
        {(showMoodle || tourAt === "nb-moodle") && (
          <button
            data-tour="nb-moodle"
            className={`btn outline${moodleOpen || moodleHeld ? " active" : ""}`}
            title={expired ? messages.premiumOff : "TUM Moodle for this course"}
            disabled={expired}
            onClick={() => {
              if (expired) return;
              if (moodleHeld) {
                onFloatMoodle?.(info?.name || title, false);
                return;
              }
              setMoodlePreserve(false);
              setMoodleOpen((v) => !v);
            }}
          >
            Moodle
          </button>
        )}
        <button className="btn icon" title="Settings" aria-label="Settings" onClick={onOpenSettings}>
          <IcSettings size={16} />
        </button>
        </div>
      </div>

      {expired && <div className="expiry-banner">{messages.expiredBanner}</div>}

      {/* ── action bar ── */}
      <div className={`action-bar ${expired ? "expired" : ""} ${ribbonActionsCollapsed ? "is-collapsed" : ""}`}>
        {openRibbons.has("File") && (
          <div className="action-section">
            <label className="switch">
              <input
                type="checkbox"
                checked={settings.autosave}
                onChange={async (e) => {
                  const next = { ...settings, autosave: e.target.checked };
                  await api.saveSettings(next);
                  onSettings(next);
                }}
              />
              Auto-save
              <span className="track" />
            </label>
            <div className="sep" />
            <button
              className="btn"
              onClick={save}
              disabled={expired || !note || !dirty}
              title={
                expired
                  ? messages.expiredBanner
                  : !note
                    ? messages.openNoteFirst
                    : !dirty
                      ? messages.nothingToSave
                      : keyLabel("Save (Ctrl+S)")
              }
            >
              <IcSave size={15} /> Save
            </button>
            <button
              className="btn"
              disabled={!note}
              title={!note ? messages.openNoteFirst : undefined}
              onClick={() => note && setExportOpts({ multi: false, paths: [note.path] })}
            >
              <IcExport size={15} /> Export note
            </button>
            {note && !note.read_only && (
              <button
                className="btn"
                disabled={expired}
                title={pagedOf(note.doc.canvas) ? "Convert to a free-canvas note (.note)" : "Convert to a paged A4 note (.notp)"}
                onClick={() => void convertNote(note.path, !pagedOf(note.doc.canvas))}
              >
                <IcDoc size={15} /> {pagedOf(note.doc.canvas) ? "Convert to free note" : "Convert to paged note"}
              </button>
            )}
            {mode === "notebook" && (
              <button
                className="btn"
                disabled={!sortedNotes.length}
                title={!sortedNotes.length ? messages.noNotesToExport : "Notes above the first separator, or every note"}
                onClick={beginExportSelect}
              >
                <IcExportMulti size={15} /> Export multiple
              </button>
            )}
            <button
              className="btn"
              disabled={expired}
              title={expired ? messages.expiredBanner : messages.importMarkdownTitle}
              onClick={async () => {
                if (expired) return;
                const { open } = await import("@tauri-apps/plugin-dialog");
                const file = await open({ filters: [{ name: "Markdown", extensions: ["md"] }] });
                if (!file || Array.isArray(file)) return;
                const destDir = mode === "notebook" ? path : note ? note.path.replace(/[^\\/]+$/, "") : path;
                try {
                  const created = await api.importMarkdown(file, destDir);
                  if (mode === "notebook") await refreshInfo();
                  await loadNoteAt(created.path);
                  onToast(created.warnings.length ? `Imported. ${created.warnings.join(" ")}` : "Imported");
                } catch (e) {
                  onToast(String(e));
                }
              }}
            >
              Import Markdown
            </button>
          </div>
        )}

        {openRibbons.has("Edit") && (
          <div className="action-section" inert={expired || undefined}>
            <button className="btn icon" title={keyLabel("Undo (Ctrl+Z)")} onClick={undo} {...noMouseSteal}>
              <IcUndo size={15} />
            </button>
            <button className="btn icon" title={keyLabel("Redo (Ctrl+Y)")} onClick={redo} {...noMouseSteal}>
              <IcRedo size={15} />
            </button>
            <div className="sep" />
            <div ref={toggleWheelRef} className="toggle-wheel-group">
            <button
              className={`btn icon ${format?.bold ? "active" : ""}`}
              title={keyLabel("Bold (Ctrl+B) — scroll to toggle")}
              data-toggle-cmd="bold"
              onClick={() => exec("bold")}
              {...noMouseSteal}
            >
              <b>B</b>
            </button>
            <button
              className={`btn icon ${format?.italic ? "active" : ""}`}
              title={keyLabel("Italic (Ctrl+I) — scroll to toggle")}
              data-toggle-cmd="italic"
              onClick={() => exec("italic")}
              {...noMouseSteal}
            >
              <i>I</i>
            </button>
            <button
              className={`btn icon ${format?.underline ? "active" : ""}`}
              title={keyLabel("Underline (Ctrl+U) — scroll to toggle")}
              data-toggle-cmd="underline"
              onClick={() => exec("underline")}
              {...noMouseSteal}
            >
              <u>U</u>
            </button>
            <button
              className={`btn icon ${format?.strike ? "active" : ""}`}
              title={keyLabel("Strikethrough (Ctrl+-) — scroll to toggle")}
              data-toggle-cmd="strikeThrough"
              onClick={() => exec("strikeThrough")}
              {...noMouseSteal}
            >
              <s>S</s>
            </button>
            <button
              className={`btn icon script ${format?.sub ? "active" : ""}`}
              title={keyLabel("Subscript (Ctrl+=) — scroll to toggle")}
              data-toggle-cmd="subscript"
              onClick={() => exec("subscript")}
              {...noMouseSteal}
            >
              <span className="script-x">x</span>
              <span className="script-n low">2</span>
            </button>
            <button
              className={`btn icon script ${format?.sup ? "active" : ""}`}
              title={keyLabel("Superscript (Ctrl+Shift+=) — scroll to toggle")}
              data-toggle-cmd="superscript"
              onClick={() => exec("superscript")}
              {...noMouseSteal}
            >
              <span className="script-x">x</span>
              <span className="script-n high">2</span>
            </button>
            </div>
            <div className="sep" />
            <FontPicker
              wrapRef={fontWrapRef}
              value={format?.font ?? defaultFont}
              onPick={changeFont}
              onKeepSelection={keepTextSelection}
              onEndRibbon={endRibbon}
            />
            <div ref={sizeStepperRef} className="size-stepper" title="Font size — scroll to cycle">
              <button
                title="Smaller"
                onMouseDown={(e) => {
                  e.preventDefault();
                  keepTextSelection();
                }}
                onClick={() => changeSize((format?.size ?? defaultSize) - 1)}
              >
                −
              </button>
              <input
                className="size-value"
                value={sizeDraft ?? String(format?.size ?? defaultSize)}
                title="Font size in points — type a value and press Enter"
                onMouseDown={keepTextSelection}
                onChange={(e) => setSizeDraft(e.target.value.replace(/[^\d]/g, ""))}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    const pt = parseInt(sizeDraft ?? "");
                    if (pt >= MIN_FONT_SIZE && pt <= MAX_FONT_SIZE) changeSize(pt);
                    setSizeDraft(null);
                  } else if (e.key === "Escape") {
                    setSizeDraft(null);
                  }
                }}
                onBlur={() => {
                  const pt = parseInt(sizeDraft ?? "");
                  if (pt >= MIN_FONT_SIZE && pt <= MAX_FONT_SIZE) changeSize(pt);
                  setSizeDraft(null);
                }}
              />
              <button
                title="Larger"
                onMouseDown={(e) => {
                  e.preventDefault();
                  keepTextSelection();
                }}
                onClick={() => changeSize((format?.size ?? defaultSize) + 1)}
              >
                +
              </button>
              <button
                title="Pick a size"
                onMouseDown={(e) => {
                  e.preventDefault();
                  keepTextSelection();
                }}
                onClick={(e) =>
                  setCtx({
                    x: e.clientX,
                    y: e.clientY,
                    items: FONT_SIZES.map((s) => ({
                      label: `${s} pt`,
                      onClick: () => changeSize(s),
                    })),
                  })
                }
              >
                <IcChevron size={12} />
              </button>
            </div>
            {lastToolColors.text && !PALETTE.some((d) => d.toLowerCase() === lastToolColors.text!.toLowerCase()) && (
              <button
                type="button"
                className={`pen-sw last-sw ${(format?.color ?? lastColor).toLowerCase() === lastToolColors.text.toLowerCase() ? "on" : ""}`}
                style={{ background: lastToolColors.text }}
                title={`Last used ${lastToolColors.text}`}
                onMouseDown={(e) => {
                  e.preventDefault();
                  keepTextSelection();
                }}
                onClick={() => changeColor(lastToolColors.text!)}
              />
            )}
            <ColorControl
              glyph="A"
              title="Text colour"
              value={lastColor}
              current={format?.color}
              allowDefault
              onKeepSelection={keepTextSelection}
              onEndRibbon={endRibbon}
              onPick={changeColor}
            />
            <ColorControl
              glyph="▮"
              title="Text highlight colour"
              value={lastHl}
              current={format?.highlight ?? null}
              allowNone
              onKeepSelection={keepTextSelection}
              onEndRibbon={endRibbon}
              onPick={changeHighlight}
            />
            <button className="btn" title={keyLabel("Clear formatting (Ctrl+Space)")} onClick={() => exec("removeFormat")} {...noMouseSteal}>
              Clear
            </button>
            <div className="sep" />
            <button
              className={`btn ${format?.bullet ? "active" : ""}`}
              title="Toggle bullets"
              onClick={() => applyBullets(bulletStyle)}
              {...noMouseSteal}
            >
              {BULLET_GLYPHS[bulletStyle]} Bullets
            </button>
            <select
              ref={bulletStyleRefEl}
              value={bulletStyle}
              onChange={(e) => setBulletStyle(e.target.value)}
              title="Bullet style — scroll to cycle"
            >
              {Object.entries(BULLET_GLYPHS).map(([k, g]) => (
                <option key={k} value={k}>
                  {g} {k}
                </option>
              ))}
            </select>
            <div className="sep" />
            <TablePicker
              onKeepSelection={keepTextSelection}
              onEndRibbon={endRibbon}
              onInsert={(rows, cols) => {
                insertTable(rows, cols);
                endRibbon();
              }}
            />
            <button
              className="btn"
              title={keyLabel("Insert math (Ctrl+M)")}
              onClick={startMathInsert}
              {...noMouseSteal}
            >
              <IcMath size={15} /> Math
            </button>
            <button className="btn" title="Collapsible note — draw and type inside it" onClick={insertFold}>
              <IcFold size={15} /> Fold
            </button>
            <MediaMenu
              onPdf={insertPdfs}
              onImage={insertImages}
              onGif={() => setGifOpen(true)}
              onFile={() => void insertFiles()}
            />
          </div>
        )}

        {openRibbons.has("Draw") && (
          <div className="action-section draw-ribbon" inert={expired || undefined}>
            <div className="seg">
              {(
                [
                  ["select", <IcCursor key="c" size={15} />, "Select", "V / Esc"],
                  ["lasso", <IcLasso key="s" size={15} />, "Lasso", "S · draw around objects to select them"],
                ] as [Tool, React.ReactNode, string, string][]
              ).map(([t, icon, label, hint]) => (
                <button
                  key={t}
                  className={`btn ${tool === t ? "active" : ""}`}
                  title={`${label} (${hint})`}
                  onClick={() => setTool(t)}
                >
                  {icon}
                  <span className="small">{label}</span>
                </button>
              ))}
            </div>
            <div className="seg">
              {(
                [
                  ["pen", <IcPen key="p" size={15} />, "Pen", "P · Shift = straight · side button lassos · eraser end erases · hold right-click to erase"],
                  ["highlighter", <IcHighlighter key="h" size={15} />, "Marker", "H · Shift = straight · side button lassos · eraser end erases · hold right-click to erase"],
                  ["smart", <IcSpark key="g" size={15} />, "Smart", "G · lightly straightens lines and tidy shapes. Writing stays writing. Hold right-click to erase."],
                  ["eraser", <IcEraser key="e" size={15} />, "Eraser", "E · set mode and size here"],
                ] as [Tool, React.ReactNode, string, string][]
              ).map(([t, icon, label, hint]) => (
                <button
                  key={t}
                  className={`btn ${tool === t ? "active" : ""}`}
                  title={`${label} (${hint})`}
                  onClick={() => setTool(t)}
                >
                  {icon}
                  <span className="small">{label}</span>
                </button>
              ))}
            </div>
            <div className="seg">
              {(
                [
                  ["line", <IcLine key="l" size={15} />, "Line", "Line (L · Shift = 45° steps · hold right-click to erase)"],
                  ["arrow", <IcArrow key="a" size={15} />, "Arrow", "Arrow (A · Shift = 45° steps · hold right-click to erase)"],
                  ["rect", <IcRect key="r" size={15} />, "Rect", "Rectangle (R · Shift = square · hold right-click to erase)"],
                  ["ellipse", <IcEllipse key="o" size={15} />, "Ellipse", "Ellipse (O · Shift = circle · hold right-click to erase)"],
                ] as [Tool, React.ReactNode, string, string][]
              ).map(([t, icon, label, hint]) => (
                <button
                  key={t}
                  className={`btn ${tool === t ? "active" : ""}`}
                  title={hint}
                  onClick={() => setTool(t)}
                >
                  {icon}
                  <span className="small">{label}</span>
                </button>
              ))}
            </div>
            {tool === "eraser" && (
              <>
                <div className="sep" />
                <span className="lbl">Mode</span>
                <EraserModeSeg mode={drawPrefs.eraserMode} pick={(m) => updateDrawPrefs({ eraserMode: m })} />
                <div
                  className="seg"
                  title="Eraser size — scroll to change"
                  onWheel={(e) =>
                    wheelStep(e, Object.keys(ERASER_SIZES) as EraserSize[], drawPrefs.eraserSize, (v) =>
                      updateDrawPrefs({ eraserSize: v }),
                    )
                  }
                >
                  {(Object.keys(ERASER_SIZES) as EraserSize[]).map((s) => (
                    <button
                      key={s}
                      className={`btn eraser-size ${drawPrefs.eraserSize === s ? "active" : ""}`}
                      title={`Eraser size ${s}`}
                      onClick={() => updateDrawPrefs({ eraserSize: s })}
                    >
                      <span className="dot" style={{ width: ERASER_SIZES[s] * 0.75 + 3, height: ERASER_SIZES[s] * 0.75 + 3 }} />
                    </button>
                  ))}
                </div>
              </>
            )}
            {tool === "arrow" && (
              <>
                <div className="sep" />
                <ArrowOptions prefs={drawPrefs} pick={pickArrow} />
              </>
            )}
            <div className="sep" />
            {tool === "highlighter" ? (
              <>
                <div className="pen-swatches" title="Marker colour">
                  {HL_COLORS.map((c) => (
                    <button
                      key={c}
                      className={`pen-sw ${drawPrefs.hlColor.toLowerCase() === c ? "on" : ""}`}
                      style={{ background: c }}
                      title={c}
                      onClick={() => pickHlColor(c)}
                    />
                  ))}
                  {lastToolColors.highlighter && !isDefaultHlColor(lastToolColors.highlighter) && (
                    <button
                      className={`pen-sw last-sw ${drawPrefs.hlColor.toLowerCase() === lastToolColors.highlighter.toLowerCase() ? "on" : ""}`}
                      style={{ background: lastToolColors.highlighter }}
                      title={`Last used ${lastToolColors.highlighter}`}
                      onClick={() => pickHlColor(lastToolColors.highlighter!)}
                    />
                  )}
                </div>
                <ColorControl
                  glyph={<IcHighlighter size={12} />}
                  title="More marker colours"
                  value={drawPrefs.hlColor}
                  onKeepSelection={() => {}}
                  onEndRibbon={() => {}}
                  onPick={pickHlColor}
                />
                <span className="lbl">Width</span>
                <div
                  className="seg"
                  title={keyLabel("Marker width — scroll to change ([ ], Alt+F, Alt+G)")}
                  onWheel={(e) => wheelStep(e, HL_WIDTHS, drawPrefs.hlWidth, (v) => updateDrawPrefs({ hlWidth: v }))}
                >
                  {HL_WIDTHS.map((w, i) => (
                    <button
                      key={w}
                      className={`btn ${drawPrefs.hlWidth === w ? "active" : ""}`}
                      onClick={() => updateDrawPrefs({ hlWidth: w })}
                    >
                      {["S", "M", "L"][i]}
                    </button>
                  ))}
                </div>
                <button type="button" className="btn apply-last" title="Apply the current style to the last drawn stroke or shape" onClick={applyColorToLast}>
                  <IcLast size={12} />
                  Last
                </button>
                <label className="hl-opacity" title="How strong the marker is. It stays translucent, and crossing a stroke only darkens it a little.">
                  <span className="lbl">Ink</span>
                  <input
                    type="range"
                    min={15}
                    max={72}
                    step={1}
                    value={Math.round(drawPrefs.hlOpacity * 100)}
                    aria-label="Marker opacity"
                    onChange={(e) => {
                      const opacity = Number(e.target.value) / 100;
                      updateDrawPrefs({ hlOpacity: opacity });
                      restyleSelectedDrawings({ opacity });
                    }}
                  />
                  <span className="hl-opacity-val">{Math.round(drawPrefs.hlOpacity * 100)}%</span>
                </label>
              </>
            ) : (
              <>
                <div className="pen-swatches" title="Pen colour">
                  {PEN_QUICK_COLORS.map((c) => {
                    const hex = c ?? themeInk(settings.theme);
                    const on = c === null ? drawPrefs.color === null : drawPrefs.color?.toLowerCase() === c;
                    return (
                      <button
                        key={c ?? "auto"}
                        className={`pen-sw ${on ? "on" : ""}`}
                        style={{ background: hex }}
                        title={c === null ? "Ink (follows the theme)" : c}
                        onClick={() => pickDrawColor(c)}
                      />
                    );
                  })}
                  {lastToolColors.pen && !isDefaultPenColor(lastToolColors.pen) && (
                    <button
                      className={`pen-sw last-sw ${drawPrefs.color?.toLowerCase() === lastToolColors.pen.toLowerCase() ? "on" : ""}`}
                      style={{ background: lastToolColors.pen }}
                      title={`Last used ${lastToolColors.pen}`}
                      onClick={() => pickDrawColor(lastToolColors.pen!)}
                    />
                  )}
                </div>
                <ColorControl
                  glyph={<IcPen size={12} />}
                  title="More pen colours"
                  value={drawColor}
                  allowDefault
                  onKeepSelection={() => {}}
                  onEndRibbon={() => {}}
                  onPick={pickDrawColor}
                />
                <span className="lbl">Width</span>
                <div
                  className="seg"
                  title={keyLabel("Stroke width — scroll to change ([ ], Alt+F, Alt+G)")}
                  onWheel={(e) => wheelStep(e, DRAW_WIDTHS, drawWidth, pickDrawWidth)}
                >
                  {DRAW_WIDTHS.map((w) => (
                    <button
                      key={w}
                      className={`btn ${drawWidth === w ? "active" : ""}`}
                      onClick={() => pickDrawWidth(w)}
                    >
                      {widthLabel(w)}
                    </button>
                  ))}
                </div>
                <button type="button" className="btn apply-last" title="Apply the current style to the last drawn stroke or shape" onClick={applyColorToLast}>
                  <IcLast size={12} />
                  Last
                </button>
              </>
            )}
            {(tool === "pen" || tool === "highlighter" || tool === "smart") && (
              <>
                <div className="sep" />
                <span className="lbl" title="Held right-click and the pen's eraser end erase in this mode">
                  <IcEraser size={12} />
                </span>
                <EraserModeSeg mode={drawPrefs.eraserMode} pick={(m) => updateDrawPrefs({ eraserMode: m })} />
              </>
            )}
            <div className="draw-fold-slot">
              <div className="sep" />
              <button
                type="button"
                className="btn icon"
                title="Collapsible note — draw and type inside it"
                aria-label="Fold"
                onClick={insertFold}
              >
                <IcFold size={15} />
              </button>
            </div>
          </div>
        )}

        {openRibbons.has("View") && (
          <div className="action-section">
            <span className="lbl">Theme</span>
            <div className="seg">
              {(
                [
                  ["bright", <IcSun key="s" size={15} />, "Bright"],
                  ["mix", <IcMix key="m" size={15} />, "Mix"],
                  ["dark", <IcMoon key="d" size={15} />, "Dark"],
                ] as [string, React.ReactNode, string][]
              ).map(([value, icon, label]) => (
                <button
                  key={value}
                  className={`btn ${settings.theme === value ? "active" : ""}`}
                  title={value === "mix" ? "Dark interface, bright page" : `${label} theme`}
                  onClick={async () => {
                    const next = { ...settings, theme: value };
                    document.documentElement.dataset.theme = value;
                    await api.saveSettings(next);
                    onSettings(next);
                  }}
                >
                  {icon}
                  <span className="small">{label}</span>
                </button>
              ))}
            </div>
            <div className="sep" />
            <span className="lbl">Paper</span>
            <div className="seg" title="Background of this note (not printed)">
              {(["blank", "dots", "lines", "grid"] as PaperStyle[]).map((p) => (
                <button
                  key={p}
                  className={`btn ${paper === p ? "active" : ""}`}
                  disabled={!note}
                  title={!note ? messages.openNoteFirst : undefined}
                  onClick={() => setPaper(p)}
                >
                  <span className={`paper-swatch ps-${p}`} />
                  <span className="small">{p[0].toUpperCase() + p.slice(1)}</span>
                </button>
              ))}
            </div>
            <div className="sep" />
            <button className="btn" title={messages.fullscreen} onClick={toggleFullscreen}>
              <IcFullscreen size={15} /> Full screen
            </button>
          </div>
        )}
      </div>

      {/* ── body ── */}
      <div
        className="nb-body"
        style={{ position: "relative", ["--sidebar-w" as string]: `${ui.sidebar_width}px` }}
      >
        {mode === "notebook" && (
          <>
            <div
              className={`sidebar-slot${sideHidden ? " is-collapsed" : ""}${titleHidden ? " with-title-collapsed" : ""}`}
              onMouseEnter={onSideHoverEnter}
              onMouseLeave={onSideHoverLeave}
            >
              <div
                className="sidebar"
                data-tour="nb-sidebar"
                style={{ width: ui.sidebar_width }}
                inert={sideHidden || undefined}
                onContextMenu={(e) => {
                  const t = e.target as HTMLElement;
                  if (t.closest(".note-item, .sep-line, .sidebar-head, .sidebar-new, .sidebar-filter, button, input, select")) return;
                  e.preventDefault();
                  const last = visibleNotes[visibleNotes.length - 1];
                  setCtx({
                    x: e.clientX,
                    y: e.clientY,
                    items: [
                      { label: "Create new note", icon: <IcPlus size={14} />, onClick: () => createNote() },
                      { label: "Add separator", onClick: () => addSeparator(last?.title ?? "") },
                      { label: "Select notes for export", icon: <IcExportMulti size={14} />, onClick: beginExportSelect },
                    ],
                  });
                }}
              >
                <div className="sidebar-head">
                  <select
                    value={ui.sort}
                    onChange={(e) => persistUi({ ...ui, sort: e.target.value })}
                    title="Sort notes"
                  >
                    <option value="name">Name ↑</option>
                    <option value="name_desc">Name ↓</option>
                    <option value="created">Created ↑</option>
                    <option value="created_desc">Created ↓</option>
                  </select>
                  <AutoHideSelector
                    mode={sideMode}
                    onChange={(next) =>
                      patchSettings({
                        sidebar_autohide_mode: next,
                        sidebar_auto_hide: next !== "none",
                      })
                    }
                    barLabel="Note list"
                    align="left"
                  />
                  <button
                    className="btn icon"
                    title="Collapse"
                    aria-label="Collapse"
                    onClick={() => {
                      setSideHoldOpen(false);
                      persistUi({ ...ui, sidebar_collapsed: true });
                    }}
                  >
                    <IcCollapse size={15} />
                  </button>
                </div>
                <div className="sidebar-new">
                  <span className="split-btn" style={{ width: "100%" }}>
                    <button
                      className="btn primary"
                      style={{ flex: 1, justifyContent: "center" }}
                      onClick={() => createNote(false)}
                      disabled={expired}
                      title={expired ? messages.expiredBanner : keyLabel("New note (Ctrl+N)")}
                    >
                      <IcPlus size={15} /> New note
                    </button>
                    <button
                      className="btn outline"
                      aria-label="New note options"
                      title={expired ? messages.expiredBanner : "New note or paged note"}
                      disabled={expired}
                      style={{ padding: "0 7px" }}
                      onClick={(e) => {
                        if (expired) return;
                        const r = e.currentTarget.getBoundingClientRect();
                        setCtx({
                          x: r.left,
                          y: r.bottom + 4,
                          items: [
                            { label: "New note", icon: <IcPlus size={14} />, onClick: () => createNote(false) },
                            { label: "New paged note", icon: <IcDoc size={14} />, onClick: () => createNote(true) },
                          ],
                        });
                      }}
                    >
                      <IcChevron size={12} />
                    </button>
                  </span>
                </div>
                {sortedNotes.length > 1 && (
                  <div className="sidebar-filter">
                    <IcSearch size={13} />
                    <input
                      value={listFilter}
                      placeholder="Filter notes"
                      title="↑ ↓ open the previous / next note · Enter opens the first match · Esc clears"
                      onChange={(e) => setListFilter(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                          e.preventDefault();
                          stepNote(e.key === "ArrowDown" ? 1 : -1);
                        } else if (e.key === "Enter") {
                          e.preventDefault();
                          const first = visibleNotes[0];
                          if (first && first.path !== note?.path) openNote(first.path);
                          noteListRef.current?.focus({ preventScroll: true });
                        } else if (e.key === "Escape") {
                          if (listFilter) setListFilter("");
                          else (e.target as HTMLInputElement).blur();
                        }
                      }}
                    />
                    {listFilter && (
                      <button className="btn icon" title="Clear filter" onClick={() => setListFilter("")}>
                        <IcClose size={12} />
                      </button>
                    )}
                  </div>
                )}
                <ul
                  className="note-list"
                  ref={noteListRef}
                  tabIndex={-1}
                  onKeyDown={(e) => {
                    if ((e.target as HTMLElement).tagName === "INPUT") return;
                    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                      e.preventDefault();
                      stepNote(e.key === "ArrowDown" ? 1 : -1);
                    }
                  }}
                >
                  {(() => {
                    const sepFrom = sepDrag
                      ? listWithSeps.findIndex((row) => row.kind === "sep" && row.id === sepDrag.id)
                      : -1;
                    const sepDrop = sepDrag && sepDrag.to !== sepFrom ? sepDrag.to : -1;
                    return listWithSeps.map((item, idx) => {
                      const drop = sepDrop === idx ? <div key={`drop-${idx}`} className="sep-drop" /> : null;
                      if (item.kind === "sep") {
                        const untitled = !item.title && sepEdit?.id !== item.id;
                        return [
                          drop,
                          <div
                            key={item.id}
                            data-list-index={idx}
                            className={`sep-line${untitled ? " untitled" : ""}${sepDrag?.id === item.id ? " dragging" : ""}`}
                            title="Drag to move · right-click for a title"
                            onPointerDown={(e) => {
                              if (e.button !== 0) return;
                              if ((e.target as HTMLElement).closest("input")) return;
                              e.preventDefault();
                              (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
                              setSepDrag({ id: item.id, to: idx });
                            }}
                            onPointerMove={(e) => {
                              if (sepDragRef.current?.id !== item.id) return;
                              const row = (document.elementFromPoint(e.clientX, e.clientY) as Element | null)?.closest("[data-list-index]");
                              const to = row ? Number(row.getAttribute("data-list-index")) : idx;
                              if (Number.isFinite(to) && to !== sepDragRef.current.to) setSepDrag({ id: item.id, to });
                            }}
                            onPointerUp={() => {
                              if (sepDragRef.current?.id === item.id) finishSepDrag();
                            }}
                            onContextMenu={(e) => {
                              e.preventDefault();
                              e.stopPropagation();
                              const titled = !!item.title;
                              setCtx({
                                x: e.clientX,
                                y: e.clientY,
                                items: [
                                  {
                                    label: titled ? "Change title" : "Give title",
                                    onClick: () => setSepEdit({ id: item.id, title: item.title }),
                                  },
                                  {
                                    label: "Remove title",
                                    disabled: !titled,
                                    onClick: () => retitleSeparator(item.id, ""),
                                  },
                                  "sep",
                                  { label: "Remove separator", icon: <IcTrash size={14} />, onClick: () => removeSeparator(item.id) },
                                ],
                              });
                            }}
                          >
                            {sepEdit?.id === item.id ? (
                              <input
                                className="sep-title-input"
                                autoFocus
                                value={sepEdit.title}
                                aria-label="Separator title"
                                onChange={(e) => {
                                  const title = e.target.value.toUpperCase();
                                  setSepEdit({ id: item.id, title });
                                  retitleSeparator(item.id, title);
                                }}
                                onBlur={() => setSepEdit(null)}
                                onKeyDown={(e) => {
                                  if (e.key === "Enter" || e.key === "Escape") {
                                    e.preventDefault();
                                    (e.target as HTMLInputElement).blur();
                                  }
                                }}
                                onPointerDown={(e) => e.stopPropagation()}
                              />
                            ) : item.title ? (
                              <span className="sep-title">{item.title}</span>
                            ) : null}
                          </div>,
                        ];
                      }
                      return [
                        drop,
                        <li
                          key={item.n.path}
                        data-list-index={idx}
                        className={`note-item ${note?.path === item.n.path ? "active" : ""}`}
                        onClick={() => {
                          if (renaming === item.n.path) return;
                          noteListRef.current?.focus({ preventScroll: true });
                          openNote(item.n.path);
                        }}
                        onDoubleClick={() => {
                          setRenaming(item.n.path);
                          setRenameDraft(item.n.display_title);
                        }}
                        onContextMenu={(e) => {
                          e.preventDefault();
                          const n = item.n;
                          setCtx({
                            x: e.clientX,
                            y: e.clientY,
                            items: [
                              { label: "Open", icon: <IcDoc size={14} />, onClick: () => openNote(n.path) },
                              {
                                label: "Rename",
                                icon: <IcRename size={14} />,
                                hint: "F2",
                                onClick: () => {
                                  setRenaming(n.path);
                                  setRenameDraft(n.display_title);
                                },
                              },
                              { label: "Export…", icon: <IcExport size={14} />, onClick: () => setExportOpts({ multi: false, paths: [n.path] }) },
                              {
                                label: /\.notp$/i.test(n.path) ? "Convert to free note" : "Convert to paged note",
                                icon: <IcDoc size={14} />,
                                onClick: () => void convertNote(n.path, !/\.notp$/i.test(n.path)),
                              },
                              "sep",
                              { label: "Add separator below", onClick: () => addSeparator(n.title) },
                              "sep",
                              { label: "Delete", icon: <IcTrash size={14} />, danger: true, onClick: () => deleteNote(n) },
                            ],
                          });
                        }}
                      >
                        {exportSel && (
                          <input
                            type="checkbox"
                            checked={!!exportSel[item.n.path]}
                            onChange={() => {}}
                            onPointerDown={(e) => {
                              e.stopPropagation();
                              e.preventDefault();
                              dragCheck.current = { start: item.n.path, startVal: !!exportSel[item.n.path] };
                            }}
                            onPointerEnter={() => {
                              const dc = dragCheck.current;
                              if (!dc) return;
                              const paths = visibleNotes.map((x) => x.path);
                              const a = paths.indexOf(dc.start);
                              const b = paths.indexOf(item.n.path);
                              if (a < 0 || b < 0) return;
                              const [lo, hi] = a < b ? [a, b] : [b, a];
                              setExportSel((cur) => {
                                const next = { ...(cur ?? {}) };
                                for (let i = lo; i <= hi; i++) next[paths[i]] = !dc.startVal;
                                return next;
                              });
                            }}
                            onPointerUp={(e) => {
                              e.stopPropagation();
                              const dc = dragCheck.current;
                              if (dc && dc.start === item.n.path) {
                                setExportSel((cur) => ({ ...(cur ?? {}), [item.n.path]: !dc.startVal }));
                              }
                              dragCheck.current = null;
                            }}
                            onClick={(e) => e.stopPropagation()}
                          />
                        )}
                        {renaming === item.n.path ? (
                          <input
                            className="rename"
                            autoFocus
                            value={renameDraft}
                            onChange={(e) => setRenameDraft(e.target.value)}
                            onKeyDown={(e) => {
                              if (e.key === "Enter") finishSidebarRename(item.n, true);
                              if (e.key === "Escape") finishSidebarRename(item.n, false);
                            }}
                            onBlur={() => finishSidebarRename(item.n, true)}
                            onClick={(e) => e.stopPropagation()}
                          />
                        ) : (
                          <span className={`nm ${item.n.empty_named ? "untitled" : ""}`}>
                            {item.n.display_title || "Untitled"}
                          </span>
                        )}
                        <span
                          className="dt"
                          title={[relativeDay(item.n.created, today), `Created ${huDateTime(item.n.created)}`]
                            .filter(Boolean)
                            .join("\n")}
                        >
                          {huDate(item.n.created)}
                        </span>
                      </li>,
                      ];
                    });
                  })()}
                  {!sortedNotes.length && (
                    <div className="muted small" style={{ padding: 12 }}>
                      No notes yet.
                    </div>
                  )}
                  {!!sortedNotes.length && !visibleNotes.length && (
                    <div className="muted small" style={{ padding: 12 }}>
                      No notes match “{listFilter.trim()}”.
                    </div>
                  )}
                </ul>
                {exportSel && (
                  <div className="sidebar-export-bar">
                    <span className="small muted">
                      {Object.values(exportSel).filter(Boolean).length} / {sortedNotes.length} selected
                    </span>
                    <div className="sidebar-export-actions">
                      <button
                        className="btn outline"
                        onClick={() => {
                          const c: Record<string, boolean> = {};
                          sortedNotes.forEach((n) => (c[n.path] = true));
                          setExportSel(c);
                        }}
                      >
                        All
                      </button>
                      <button
                        className="btn outline"
                        onClick={() => {
                          const c: Record<string, boolean> = {};
                          sortedNotes.forEach((n) => (c[n.path] = false));
                          setExportSel(c);
                        }}
                      >
                        None
                      </button>
                      <button className="btn" onClick={() => setExportSel(null)}>
                        Cancel
                      </button>
                      <button
                        className="btn primary"
                        disabled={!Object.values(exportSel).some(Boolean)}
                        onClick={() => {
                          const paths = sortedNotes.filter((n) => exportSel[n.path]).map((n) => n.path);
                          setExportSel(null);
                          setExportOpts({ multi: true, paths });
                        }}
                      >
                        Export selected…
                      </button>
                    </div>
                  </div>
                )}
              </div>
              {sideMode === "none" && (
                <div
                  className={`sidebar-resizer ${sbDragging ? "drag" : ""}`}
                  onMouseDown={() => setSbDragging(true)}
                />
              )}
            </div>
            <div
              className={`sidebar-reveal-slot${sideHidden ? " is-open" : ""}`}
              onMouseEnter={onSideHoverEnter}
              onMouseLeave={onSideHoverLeave}
            >
              <button
                className="sidebar-reveal"
                title={messages.showNoteList}
                aria-label={messages.showNoteList}
                onClick={revealSidebar}
                onMouseEnter={revealSidebar}
              >
                <IcChevron size={12} />
              </button>
            </div>
          </>
        )}

        {/* editor */}
        <div
          className={`editor-pane${titleHidden ? " title-collapsed" : ""}${!sideHidden && mode === "notebook" ? " side-open" : ""}${sbDragging ? " side-resizing" : ""}`}
          data-tour="nb-canvas"
        >
          {note ? (
            <>
              <div
                className={`note-title-slot${titleHidden ? " is-collapsed" : ""}`}
                onMouseEnter={onTitleHoverEnter}
                onMouseLeave={onTitleHoverLeave}
              >
              <div className="note-title-row" inert={titleHidden || undefined}>
                {/* the hidden span sizes the input to its text so the date can sit right beside it */}
                <span className="title-sizer">
                  <span className="ghost">{titleDraft || "Untitled"}</span>
                  <input
                    ref={titleInputRef}
                    className="title"
                    value={titleDraft}
                    placeholder="Untitled"
                    readOnly={expired}
                    onChange={(e) => {
                      if (!expired) setTitleDraft(e.target.value);
                    }}
                    onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
                    onBlur={() => {
                      const t = titleDraft.trimEnd();
                      if (t !== note.display_title) commitRename(note.path, t);
                      else if (t !== titleDraft) setTitleDraft(t);
                    }}
                  />
                </span>
                {!expired && !note.read_only && (saveInFlight || dirty || savedFlash) && (
                  <span className="note-save-status" aria-live="polite">
                    {saveInFlight
                      ? messages.saveSaving
                      : dirty
                        ? messages.saveUnsaved
                        : messages.saveSaved}
                  </span>
                )}
                <span className="meta" title={`Created ${huDateTime(note.created)}`}>
                  {huDate(note.created)}
                  {relativeDay(note.created, today) && (
                    <span className="meta-rel">{relativeDay(note.created, today)}</span>
                  )}
                </span>
                {expired && (
                  <span className="note-readonly" title={messages.expiredBanner}>
                    Trial over · reading only
                  </span>
                )}
                {note.read_only && (
                  <span className="note-readonly" title="Opened read-only so this version never rewrites it">
                    Made by a newer Paperlike · read-only
                  </span>
                )}
                <div className="spacer" />
                {note.empty_named && !titleDraft && (
                  <span style={{ display: "inline-flex", gap: 0 }}>
                    <button
                      className="btn outline"
                      style={{ borderTopRightRadius: 0, borderBottomRightRadius: 0 }}
                      title="Puts today's date at the front of the title — only offered while the note is still unnamed"
                      onClick={() => void addToday(settings.today_format)}
                    >
                      <IcCalendar size={14} /> Add today
                    </button>
                    <button
                      className="btn outline"
                      style={{ borderTopLeftRadius: 0, borderBottomLeftRadius: 0, borderLeft: 0, padding: "0 6px" }}
                      title="Choose the date format"
                      onClick={(e) => {
                        const r = e.currentTarget.getBoundingClientRect();
                        const now = new Date();
                        setCtx({
                          x: r.left - 120,
                          y: r.bottom + 4,
                          items: TODAY_FORMATS.map((f) => ({
                            label: fmtToday(now, f),
                            hint: f === (settings.today_format || TODAY_FORMATS[0]) ? "default" : undefined,
                            onClick: () => {
                              const next = { ...settings, today_format: f };
                              api.saveSettings(next).then(() => onSettings(next)).catch(() => {});
                              void addToday(f);
                            },
                          })),
                        });
                      }}
                    >
                      <IcChevron size={12} />
                    </button>
                  </span>
                )}
                <div className="note-title-tools">
                  <AutoHideSelector
                    mode={titleMode}
                    onChange={(next) =>
                      patchSettings({
                        title_autohide_mode: next,
                        title_auto_hide: next !== "none",
                      })
                    }
                    barLabel="Title"
                    align="right"
                  />
                  <button
                    className="btn icon"
                    title={messages.hideTitle}
                    aria-label={messages.hideTitle}
                    onClick={() => {
                      setTitleHoldOpen(false);
                      patchSettings({ title_collapsed: true });
                    }}
                  >
                    <IcChevronUp size={15} />
                  </button>
                </div>
              </div>
              </div>
              <div
                className={`note-title-reveal-slot${titleHidden ? " is-open" : ""}`}
                onMouseEnter={onTitleHoverEnter}
                onMouseLeave={onTitleHoverLeave}
              >
                <button
                  className="note-title-reveal"
                  title={messages.showTitle}
                  aria-label={messages.showTitle}
                  onClick={revealTitle}
                  onMouseEnter={revealTitle}
                >
                  <IcChevron size={12} />
                </button>
              </div>
              {note.scratch && (
                <div className="scratch-banner">
                  <span>Quick note. Deleted when you close Paperlike.</span>
                  <div className="scratch-banner-actions">
                    <button type="button" className="btn outline" onClick={() => void keepScratch(null)}>
                      Keep in Notes
                    </button>
                    <button
                      type="button"
                      className="btn outline"
                      onClick={(e) => {
                        const r = e.currentTarget.getBoundingClientRect();
                        const notebooks = homeTiles
                          .flatMap((t) => (t.kind === "group" ? t.group_items ?? [] : [t]))
                          .filter((t) => t.kind === "notebook" && !t.missing);
                        const pickFolder = async () => {
                          const { open } = await import("@tauri-apps/plugin-dialog");
                          const picked = await open({ directory: true, multiple: false, title: "Keep in notebook" }).catch(() => null);
                          if (typeof picked === "string" && picked) void keepScratch(picked);
                        };
                        if (!notebooks.length) {
                          void pickFolder();
                          return;
                        }
                        setCtx({
                          x: r.left,
                          y: r.bottom + 4,
                          items: [
                            ...notebooks.map((nb) => ({
                              label: nb.name,
                              onClick: () => void keepScratch(nb.path),
                            })),
                            "sep",
                            { label: "Choose folder…", onClick: () => void pickFolder() },
                          ],
                        });
                      }}
                    >
                      Keep in notebook…
                    </button>
                  </div>
                </div>
              )}

              {findOpen && (
                <div className="find-bar">
                  <input
                    value={findQ}
                    placeholder="Find in note"
                    onChange={(e) => {
                      setFindQ(e.target.value);
                      setFindIdx(0);
                      findReveal.current = true;
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Escape") setFindOpen(false);
                      else if (e.key === "Enter" || e.key === "F3") {
                        e.preventDefault();
                        stepFind(e.shiftKey ? -1 : 1);
                      }
                    }}
                  />
                  <span className={`count ${findQ.trim() && !findTotal ? "none" : ""}`}>
                    {!findQ.trim() ? "" : findTotal ? `${Math.min(findIdx, findTotal - 1) + 1} / ${findTotal}` : "0 / 0"}
                  </span>
                  <button
                    className="btn icon"
                    title="Previous match (Shift+Enter)"
                    disabled={!findTotal}
                    onClick={() => stepFind(-1)}
                  >
                    <span style={{ display: "inline-flex", transform: "rotate(180deg)" }}>
                      <IcChevron size={14} />
                    </span>
                  </button>
                  <button
                    className="btn icon"
                    title="Next match (Enter)"
                    disabled={!findTotal}
                    onClick={() => stepFind(1)}
                  >
                    <IcChevron size={14} />
                  </button>
                  <button
                    className="btn icon"
                    title="Close (Esc)"
                    onClick={() => {
                      setFindOpen(false);
                      setFindQ("");
                    }}
                  >
                    <IcClose size={14} />
                  </button>
                </div>
              )}

              {pdf ? (
                <div className="canvas-wrap" ref={pdfPreviewRef} style={{ background: "var(--bg-2)" }}>
                  <div className="pdf-chip">
                    PDF Preview — pages locked
                    <label className="pdf-zoom">
                      <button
                        type="button"
                        className="btn pdf-zoom-step"
                        title="Smaller (next 10%)"
                        onClick={() => {
                          const sc = pdfScrollRef.current;
                          const rect = sc?.getBoundingClientRect();
                          stepPdfZoom(-1, rect ? rect.left + rect.width / 2 : 0, rect ? rect.top + rect.height / 2 : 0);
                        }}
                      >
                        −
                      </button>
                      <input
                        type="range"
                        min={Math.round(PDF_ZOOM_MIN * 100)}
                        max={Math.round(PDF_ZOOM_MAX * 100)}
                        step={1}
                        value={Math.round(pdfZoom * 100)}
                        aria-label="Preview zoom"
                        onChange={(e) => {
                          const sc = pdfScrollRef.current;
                          const rect = sc?.getBoundingClientRect();
                          zoomPreview(
                            Number(e.target.value) / 100,
                            rect ? rect.left + rect.width / 2 : 0,
                            rect ? rect.top + rect.height / 2 : 0,
                          );
                        }}
                      />
                      <button
                        type="button"
                        className="btn pdf-zoom-step"
                        title="Larger (next 10%)"
                        onClick={() => {
                          const sc = pdfScrollRef.current;
                          const rect = sc?.getBoundingClientRect();
                          stepPdfZoom(1, rect ? rect.left + rect.width / 2 : 0, rect ? rect.top + rect.height / 2 : 0);
                        }}
                      >
                        +
                      </button>
                      <button
                        type="button"
                        className="btn pdf-zoom-pct"
                        title={keyLabel("Reset zoom (Ctrl+0)")}
                        onClick={() => {
                          const sc = pdfScrollRef.current;
                          const rect = sc?.getBoundingClientRect();
                          zoomPreview(1, rect ? rect.left + rect.width / 2 : 0, rect ? rect.top + rect.height / 2 : 0);
                        }}
                      >
                        {Math.round(pdfZoom * 100)}%
                      </button>
                    </label>
                    {!pagedOf(note?.doc.canvas) && (
                    <button
                      type="button"
                      className={`btn ${sheet === A4_LANDSCAPE ? "active" : ""}`}
                      title={
                        sheet === A4_LANDSCAPE && !note?.doc.canvas.page_orientation
                          ? "Landscape (chosen for slides). Click for portrait."
                          : "Export this note on landscape pages. PDF pages and slides stay whole."
                      }
                      onClick={togglePageOrientation}
                    >
                      Landscape
                    </button>
                    )}
                    <button className="btn" onClick={() => computePdf()}>
                      Refresh
                    </button>
                    <button className="btn" onClick={exitPdf}>
                      Exit
                    </button>
                  </div>
                  <div className="pdf-scroll" ref={pdfScrollRef}>
                    {pdf.pages.map((pg, i) => {
                      const z = pg.scale * pdfZoom;
                      // A slide page frames just its slide, centred; other pages fill the content box.
                      const frame: React.CSSProperties = pg.clip
                        ? { position: "absolute", left: pg.ox * pdfZoom, top: pg.oy * pdfZoom, width: pg.w * z, height: pg.h * z, overflow: "hidden" }
                        : { position: "absolute", inset: 0 };
                      if (pg.sections) {
                        // Fold appendix sheet: the folds' contents, read-only, as they print.
                        return (
                          <div key={i} className="pdf-page" style={{ width: sheet.w * pdfZoom, height: sheet.h * pdfZoom, marginBottom: 26 * pdfZoom }}>
                            <div style={{ position: "absolute", left: 0, top: 0, transformOrigin: "0 0", transform: `scale(${pdfZoom})` }}>
                              <FoldSections note={note} sections={pg.sections} />
                            </div>
                            <div className="page-num" style={{ bottom: 14 * pdfZoom, fontSize: 11 * pdfZoom }}>
                              {i + 1} / {pdf.pages.length}
                            </div>
                          </div>
                        );
                      }
                      return (
                      <div key={i} className="pdf-page" style={{ width: sheet.w * pdfZoom, height: sheet.h * pdfZoom, marginBottom: 26 * pdfZoom }}>
                        <div
                          className="content-clip"
                          style={{
                            left: sheet.margin * pdfZoom,
                            top: sheet.margin * pdfZoom,
                            width: (sheet.w - 2 * sheet.margin) * pdfZoom,
                            height: (sheet.h - 2 * sheet.margin) * pdfZoom,
                          }}
                        >
                          {pg.title ? (
                            <div className="pdf-title" style={{ height: pg.titleBlock * pdfZoom, fontSize: `${15 * pdfZoom}pt` }}>
                              {pg.title}
                            </div>
                          ) : null}
                          <div className="pdf-content" style={{ top: pg.titleBlock * pdfZoom, height: (sheet.h - 2 * sheet.margin - pg.titleBlock) * pdfZoom }}>
                            <div style={frame}>
                            {pdf.page === i ? (
                              <CanvasEditor
                                lockedView={{ x: -pg.x * z, y: -pg.y * z, z }}
                                note={note}
                                onUpdate={updateNote}
                                canEdit={!expired}
                                snapshot={snapshot}
                                tool={openRibbons.has("Draw") ? tool : "select"}
                                drawColor={tool === "highlighter" ? drawPrefs.hlColor : drawColor}
                                drawWidth={tool === "highlighter" ? drawPrefs.hlWidth : drawWidth}
                                hlOpacity={drawPrefs.hlOpacity}
                                eraserMode={drawPrefs.eraserMode}
                                eraserRadius={ERASER_SIZES[drawPrefs.eraserSize]}
                                arrowMode={drawPrefs.arrowMode}
                                arrowHead={drawPrefs.arrowHead}
                                arrowBody={drawPrefs.arrowBody}
                                onToolChord={(x, y) => {
                                  setDrawPop(null);
                                  setWheel({ x, y, at: performance.now() });
                                }}
                                viewRef={viewRef}
                                paper="blank"
                                onRequestTool={setTool}
                                findQuery={findOpen ? findQ : ""}
                                heightsRef={heightsRef}
                                defaultFont={defaultFont}
                                defaultSize={defaultSize}
                                defaultColor={textPrefs.color ?? undefined}
                                highlightedTextId={highlightedTextId}
                                onTextEditStart={onTextEditStart}
                                onWindowSelect={onWindowSelect}
                                onSelectionChange={onCanvasSelection}
                                onLiveDraw={onLiveDraw}
                  onToast={onToast}
                  onPasteFiles={(files) => void pasteFiles(files)}
                              />
                            ) : (
                              <LazyPdfStatic
                                note={note}
                                scale={z}
                                originX={pg.x}
                                originY={pg.y}
                                only={pg.only}
                                foldLabels={pdf.foldLabels}
                                view={{
                                  x: pg.x,
                                  y: pg.y,
                                  w: pg.clip ? pg.w : (sheet.w - 2 * sheet.margin) / pg.scale,
                                  h: pg.clip ? pg.h : Math.max(1, (sheet.h - 2 * sheet.margin - pg.titleBlock) / pg.scale),
                                }}
                                onActivate={() => setPdf((p) => (p ? { ...p, page: i } : p))}
                              />
                            )}
                            </div>
                          </div>
                        </div>
                        <div className="page-num" style={{ bottom: 14 * pdfZoom, fontSize: 11 * pdfZoom }}>
                          {i + 1} / {pdf.pages.length}
                        </div>
                      </div>
                      );
                    })}
                  </div>
                </div>
              ) : (
                <CanvasEditor
                  key={note.path}
                  note={note}
                  onUpdate={updateNote}
                  canEdit={!expired}
                  snapshot={snapshot}
                  tool={openRibbons.has("Draw") ? tool : "select"}
                  drawColor={tool === "highlighter" ? drawPrefs.hlColor : drawColor}
                  drawWidth={tool === "highlighter" ? drawPrefs.hlWidth : drawWidth}
                  hlOpacity={drawPrefs.hlOpacity}
                  eraserMode={drawPrefs.eraserMode}
                  eraserRadius={ERASER_SIZES[drawPrefs.eraserSize]}
                  arrowMode={drawPrefs.arrowMode}
                  arrowHead={drawPrefs.arrowHead}
                  arrowBody={drawPrefs.arrowBody}
                  onToolChord={(x, y) => {
                    setDrawPop(null);
                    setWheel({ x, y, at: performance.now() });
                  }}
                  viewRef={viewRef}
                  liveCamRef={camRef}
                  onLiveCam={checkChromeAway}
                  initialCam={restoreCamRef.current}
                  paper={paper}
                  onRequestTool={setTool}
                  findQuery={findOpen ? findQ : ""}
                  heightsRef={heightsRef}
                  defaultFont={defaultFont}
                  defaultSize={defaultSize}
                  defaultColor={textPrefs.color ?? undefined}
                  highlightedTextId={highlightedTextId}
                  onTextEditStart={onTextEditStart}
                  onWindowSelect={onWindowSelect}
                  onSelectionChange={onCanvasSelection}
                  onLiveDraw={onLiveDraw}
                  onToast={onToast}
                  onPasteFiles={(files) => void pasteFiles(files)}
                  dragGhost={dragGhost}
                />
              )}
            </>
          ) : (
            <div className="empty-state">
              <div className="big">✎</div>
              <div>No note open</div>
              {mode === "notebook" && (
                <button className="btn primary" onClick={() => void createNote(false)}>
                  <IcPlus size={15} /> Create a note
                </button>
              )}
            </div>
          )}
        </div>
      </div>

      {wheel && (
        <ToolWheel
          x={wheel.x}
          y={wheel.y}
          tool={tool}
          onPick={(t) => {
            setTool(t);
            if (t !== "select") setOpenRibbons((prev) => (prev.has("Draw") ? prev : new Set<Ribbon>(["Draw"])));
            setWheel(null);
          }}
          onAction={(a) => {
            if (a === "delete") {
              // The same as pressing Delete: what is selected goes (locked objects stay).
              setWheel(null);
              window.dispatchEvent(new KeyboardEvent("keydown", { key: "Delete", bubbles: true, cancelable: true }));
            } else {
              // Size steps keep the wheel open so it can be pressed again.
              noteActionRef.current?.(a);
            }
          }}
          onCenter={() => {
            const fresh = performance.now() - wheel.at < 550;
            const at = { x: wheel.x, y: wheel.y - 8 };
            setWheel(null);
            if (fresh) setDrawPop(at);
          }}
          onDismiss={(x, y) => {
            setWheel(null);
            viewRef.current?.press(x, y);
          }}
        />
      )}
      {drawPop && (
        <DrawOptionsPop x={drawPop.x} y={drawPop.y} onClose={() => setDrawPop(null)}>
          {tool === "eraser" ? (
            <>
              <div className="draw-pop-row">
                <span className="lbl">Mode</span>
                <EraserModeSeg mode={drawPrefs.eraserMode} pick={(m) => updateDrawPrefs({ eraserMode: m })} />
              </div>
              <div className="draw-pop-row">
                <span className="lbl">Size</span>
                <div className="seg">
                  {(Object.keys(ERASER_SIZES) as EraserSize[]).map((s) => (
                    <button key={s} className={`btn ${drawPrefs.eraserSize === s ? "active" : ""}`} onClick={() => updateDrawPrefs({ eraserSize: s })}>{s}</button>
                  ))}
                </div>
              </div>
            </>
          ) : tool === "select" || tool === "lasso" ? (
            <p className="draw-pop-hint">Right-click, then click a tool. Click the middle again for these settings.</p>
          ) : (
            <>
              {tool === "arrow" && (
                <div className="draw-pop-row">
                  <ArrowOptions prefs={drawPrefs} pick={pickArrow} />
                </div>
              )}
              <div className="draw-pop-row">
                <span className="lbl">Colour</span>
                <div className="pen-swatches">
                  {(tool === "highlighter" ? HL_COLORS.map((c) => c) : PEN_QUICK_COLORS).map((c) => {
                    const hex = c ?? themeInk(settings.theme);
                    const on = tool === "highlighter"
                      ? drawPrefs.hlColor.toLowerCase() === c
                      : c === null ? drawPrefs.color === null : drawPrefs.color?.toLowerCase() === c;
                    return (
                      <button
                        key={c ?? "auto"}
                        className={`pen-sw ${on ? "on" : ""}`}
                        style={{ background: hex }}
                        onClick={() => (tool === "highlighter" && c ? pickHlColor(c) : pickDrawColor(c))}
                      />
                    );
                  })}
                </div>
              </div>
              <div className="draw-pop-row">
                <span className="lbl">Width</span>
                <div className="seg">
                  {(tool === "highlighter" ? HL_WIDTHS : DRAW_WIDTHS).map((w) => (
                    <button
                      key={w}
                      className={`btn ${(tool === "highlighter" ? drawPrefs.hlWidth : drawWidth) === w ? "active" : ""}`}
                      onClick={() => (tool === "highlighter" ? updateDrawPrefs({ hlWidth: w }) : pickDrawWidth(w))}
                    >
                      {widthLabel(w)}
                    </button>
                  ))}
                </div>
                <button type="button" className="btn apply-last" title="Apply the current style to the last drawn stroke or shape" onClick={applyColorToLast}>
                  <IcLast size={12} />
                  Last
                </button>
              </div>
              {(tool === "pen" || tool === "highlighter" || tool === "smart") && (
                <div className="draw-pop-row">
                  <span className="lbl">Eraser</span>
                  <EraserModeSeg mode={drawPrefs.eraserMode} pick={(m) => updateDrawPrefs({ eraserMode: m })} />
                </div>
              )}
            </>
          )}
        </DrawOptionsPop>
      )}
      {fileDrop && note && !expired && (
        <div className="file-drop-veil">
          <span>{messages.fileDropHint}</span>
        </div>
      )}
      {gifOpen && <GifPicker onClose={() => setGifOpen(false)} onPick={(hit) => void insertGif(hit)} />}

      {/* ── dialogs ── */}
      {exportOpts && (
        <ExportOptionsModal
          paths={exportOpts.paths}
          multi={exportOpts.multi}
          notes={sortedNotes}
          settings={settings}
          folder={exportFolder()}
          defaultName={
            exportOpts.paths.length === 1
              ? noteStem(exportOpts.paths[0]) || "note"
              : info?.name?.replace(/[<>:"/\\|?*]/g, "").trim() || "notes"
          }
          onClose={() => setExportOpts(null)}
          onExport={(format, opts) => {
            const paths = exportOpts.paths;
            setExportOpts(null);
            runExport(paths, format, opts);
          }}
        />
      )}

      {guard && (
        <Modal
          title={guard.scratch ? "Keep quick note?" : "Unsaved changes"}
          onClose={() => {
            (window as Window & { __plCloseForDirty?: boolean }).__plCloseForDirty = false;
            setGuard(null);
          }}
          actions={
            guard.scratch ? (
              <>
                <button
                  className="btn outline"
                  onClick={() => {
                    (window as Window & { __plCloseForDirty?: boolean }).__plCloseForDirty = false;
                    setGuard(null);
                  }}
                >
                  Cancel
                </button>
                <button
                  className="btn"
                  onClick={async () => {
                    const g = guard;
                    setGuard(null);
                    dirtyRef.current = false;
                    setDirty(false);
                    if (noteRef.current) await api.discardScratchNote(noteRef.current.path).catch(() => {});
                    g.then();
                  }}
                >
                  Delete
                </button>
                <button
                  className="btn primary"
                  onClick={async () => {
                    const g = guard;
                    setGuard(null);
                    if (await keepScratch(null)) g.then();
                  }}
                >
                  Keep
                </button>
              </>
            ) : (
              <>
                <button
                  className="btn outline"
                  onClick={() => {
                    (window as Window & { __plCloseForDirty?: boolean }).__plCloseForDirty = false;
                    setGuard(null);
                  }}
                >
                  Cancel
                </button>
                <button
                  className="btn"
                  onClick={() => {
                    const g = guard;
                    setGuard(null);
                    dirtyRef.current = false;
                    setDirty(false);
                    if (noteRef.current) api.clearRecovery(noteRef.current.path).catch(() => {});
                    g.then();
                  }}
                >
                  Discard
                </button>
                <button
                  className="btn primary"
                  onClick={async () => {
                    const g = guard;
                    setGuard(null);
                    if (await save()) g.then();
                  }}
                >
                  Save
                </button>
              </>
            )
          }
        >
          <p className="muted" style={{ marginTop: 0 }}>
            {guard.scratch ? "This quick note will be deleted when Paperlike closes." : "This note has unsaved changes."}
          </p>
        </Modal>
      )}

      {mathEdit && (
        <MathPopover
          key={mathEdit.id}
          target={mathEdit.target}
          initial={mathEdit.initial}
          onClose={finishMathEdit}
        />
      )}

      {ctx && <ContextMenu x={ctx.x} y={ctx.y} items={ctx.items} onClose={() => setCtx(null)} />}
      <ConfirmDialog state={confirm} onClose={() => setConfirm(null)} />
      <PromptDialog state={prompt} onClose={() => setPrompt(null)} />
    </div>
    {moodleOpen && !moodleHeld && (
      <MoodlePane
        notebookPath={path}
        notebookName={info?.name ?? title}
        preservePage={moodlePreserve}
        onInsertFile={(file) => insertFileRef.current(file)}
        onClose={() => setMoodleOpen(false)}
        onFloat={() => {
          setMoodleOpen(false);
          onFloatMoodle?.(info?.name || title, true);
        }}
      />
    )}
    </div>
  );
}

/* ─── math editor ──────────────────────────────────────────────────────── */

type MathItem = { tex: string; preview?: string };
type MathCatId = "structures" | "greek" | "operators" | "relations" | "symbols";

const MATH_CATS: { id: MathCatId; label: string; items: MathItem[] }[] = [
  {
    id: "structures",
    label: "Structures",
    items: [
      { tex: "\\frac{}{}", preview: "\\frac{a}{b}" },
      { tex: "\\sqrt{}", preview: "\\sqrt{x}" },
      { tex: "\\sqrt[]{}", preview: "\\sqrt[n]{x}" },
      { tex: "^{}", preview: "x^{2}" },
      { tex: "_{}", preview: "x_{i}" },
      { tex: "\\sum_{}^{}", preview: "\\sum_{i=1}^{n}" },
      { tex: "\\int_{}^{}", preview: "\\int_{a}^{b}" },
      { tex: "\\lim_{}", preview: "\\lim_{x \\to 0}" },
      {
        tex: "\\begin{pmatrix}{} & {}\\\\{} & {}\\end{pmatrix}",
        preview: "\\begin{pmatrix}a & b\\\\c & d\\end{pmatrix}",
      },
      { tex: "\\left({}\\right)", preview: "\\left(x\\right)" },
      { tex: "\\left|{}\\right|", preview: "\\left|x\\right|" },
      { tex: "'", preview: "f'" },
    ],
  },
  {
    id: "greek",
    label: "Greek",
    items: [
      { tex: "\\alpha" },
      { tex: "\\beta" },
      { tex: "\\gamma" },
      { tex: "\\delta" },
      { tex: "\\epsilon" },
      { tex: "\\zeta" },
      { tex: "\\eta" },
      { tex: "\\theta" },
      { tex: "\\iota" },
      { tex: "\\kappa" },
      { tex: "\\lambda" },
      { tex: "\\mu" },
      { tex: "\\nu" },
      { tex: "\\xi" },
      { tex: "\\pi" },
      { tex: "\\rho" },
      { tex: "\\sigma" },
      { tex: "\\tau" },
      { tex: "\\upsilon" },
      { tex: "\\phi" },
      { tex: "\\chi" },
      { tex: "\\psi" },
      { tex: "\\omega" },
      { tex: "\\Gamma" },
      { tex: "\\Delta" },
      { tex: "\\Theta" },
      { tex: "\\Lambda" },
      { tex: "\\Pi" },
      { tex: "\\Sigma" },
      { tex: "\\Phi" },
      { tex: "\\Psi" },
      { tex: "\\Omega" },
    ],
  },
  {
    id: "operators",
    label: "Operators",
    items: [
      { tex: "\\pm" },
      { tex: "\\mp" },
      { tex: "\\times" },
      { tex: "\\div" },
      { tex: "\\cdot" },
      { tex: "\\circ" },
      { tex: "\\oplus" },
      { tex: "\\otimes" },
      { tex: "/" },
      { tex: "\\partial" },
      { tex: "\\nabla" },
      { tex: "\\prod_{}^{}", preview: "\\prod_{i=1}^{n}" },
      { tex: "!" },
      { tex: "\\ast" },
    ],
  },
  {
    id: "relations",
    label: "Relations",
    items: [
      { tex: "=" },
      { tex: "\\neq" },
      { tex: "\\approx" },
      { tex: "\\equiv" },
      { tex: "\\leq" },
      { tex: "\\geq" },
      { tex: "\\ll" },
      { tex: "\\gg" },
      { tex: "\\in" },
      { tex: "\\notin" },
      { tex: "\\subset" },
      { tex: "\\subseteq" },
      { tex: "\\cup" },
      { tex: "\\cap" },
      { tex: "\\to" },
      { tex: "\\Rightarrow" },
      { tex: "\\leftrightarrow" },
      { tex: "\\infty" },
      { tex: "\\propto" },
      { tex: "\\sim" },
    ],
  },
  {
    id: "symbols",
    label: "Symbols",
    items: [
      { tex: "\\cdots" },
      { tex: "\\ldots" },
      { tex: "\\vdots" },
      { tex: "\\ddots" },
      { tex: "\\angle" },
      { tex: "\\degree" },
      { tex: "'" },
      { tex: "\\prime" },
      { tex: "\\parallel" },
      { tex: "\\perp" },
      { tex: "\\forall" },
      { tex: "\\exists" },
      { tex: "\\neg" },
      { tex: "\\emptyset" },
      { tex: "\\hbar" },
      { tex: "\\ell" },
    ],
  },
];

function MathGlyph({ tex }: { tex: string }) {
  const html = useMemo(() => {
    try {
      return katex.renderToString(tex, { throwOnError: false, output: "html" });
    } catch {
      return tex;
    }
  }, [tex]);
  return <span className="math-glyph-inner" dangerouslySetInnerHTML={{ __html: html }} />;
}

/** LaTeX the note can render. Placeholders and MathLive-only fences stay out of storage. */
function storedLatex(mf: MathfieldElement): string {
  return mf
    .getValue("latex-without-placeholders")
    .replace(/\\mleft/g, "\\left")
    .replace(/\\mright/g, "\\right")
    .replace(/\\placeholder\{([^{}]*)\}/g, "$1");
}

/**
 * Formula editor: the caret lives in the rendered math. Typing a LaTeX command
 * (a backslash, then the name) converts it in place. The symbol menus insert
 * the same way.
 */
function MathPopover({
  target,
  initial,
  onClose,
}: {
  target: HTMLElement;
  initial: string;
  onClose: (commit: boolean) => void;
}) {
  const [openCat, setOpenCat] = useState<MathCatId | null>("structures");
  const fieldRef = useRef<MathfieldElement | null>(null);
  const hostRef = useRef<HTMLDivElement>(null);
  const popRef = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const POP_W = 460;
  const [pos, setPos] = useState(() => {
    const r = target.getBoundingClientRect();
    const left = Math.max(8, Math.min(r.left, window.innerWidth - POP_W - 8));
    let top = r.bottom + 8;
    if (top > window.innerHeight - 220) top = Math.max(8, r.top - 210);
    return { left, top };
  });

  const place = useCallback(() => {
    const r = target.getBoundingClientRect();
    const left = Math.max(8, Math.min(r.left, window.innerWidth - POP_W - 8));
    let top = r.bottom + 8;
    if (top > window.innerHeight - 220) top = Math.max(8, r.top - 210);
    setPos({ left, top });
  }, [target]);

  useEffect(() => {
    place();
  }, [place]);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    MathfieldElement.soundsDirectory = null;
    const mf = new MathfieldElement();
    mf.mathVirtualKeyboardPolicy = "manual";
    mf.smartFence = false;
    mf.smartSuperscript = false;
    // A real space. The default leaves the current slot instead of inserting one.
    mf.mathModeSpace = "\\ ";
    mf.placeholder = "\\text{Type or pick a symbol}";
    mf.className = "math-field";
    const targetColor = target.style.color || target.closest<HTMLElement>("[style*='color']")?.style.color;
    if (targetColor) {
      mf.style.color = targetColor;
    }
    mf.style.setProperty("--caret-color", "var(--accent)");
    mf.style.setProperty("--contains-highlight-background-color", "transparent");
    mf.style.setProperty("--contains-highlight-color", "currentColor");
    mf.style.setProperty("--selection-background-color", "transparent");
    mf.style.setProperty("--selection-color", "currentColor");
    const sync = () => {
      const chip = target;
      if (chip.isConnected) renderMathInto(chip, storedLatex(mf));
    };
    const caretOnly = () => {
      const root = mf.shadowRoot;
      if (!root || root.getElementById("pl-math-caret")) return;
      const style = document.createElement("style");
      style.id = "pl-math-caret";
      style.textContent = `
        .ML__focused .ML__contains-highlight,
        .ML__focused .ML__selection,
        :host(:focus) .ML__selection { background: transparent !important; }
        .ML__focused .ML__selected { color: inherit !important; }
        .ML__content-placeholder,
        .ML__focused .ML__content-placeholder,
        .ML__focused .ML__content-placeholder .ML__text {
          background: transparent !important;
          color: var(--_placeholder-color) !important;
          opacity: 0.55;
        }
        .ML__focused .ML__placeholder.ML__selected {
          background: transparent !important;
          box-shadow: inset 2px 0 0 var(--_caret-color);
        }
      `;
      root.appendChild(style);
    };
    const dropFractionKeys = () => {
      try {
        mf.keybindings = mf.keybindings.filter((binding) => {
          const command = binding.command;
          return !(Array.isArray(command) && command[0] === "insert" && String(command[1] ?? "").includes("\\frac"));
        });
      } catch {
        /* field not mounted yet */
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing || e.ctrlKey || e.metaKey || e.altKey) return;
      // Fraction follows the "/" character. The built-in shortcut is tied to a
      // physical key (Shift+7 on a German layout), which is "=" on this keyboard.
      if (e.key === "/" && mf.mode !== "text" && mf.mode !== "latex") {
        e.preventDefault();
        e.stopPropagation();
        mf.executeCommand(["insert", "\\frac{#@}{#?}"]);
        return;
      }
      if (e.key === "Enter" && !e.shiftKey) {
        e.preventDefault();
        e.stopPropagation();
        sync();
        onCloseRef.current(true);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onCloseRef.current(false);
      }
    };
    const hideMenu = () => {
      try {
        mf.menuItems = [];
      } catch {
        /* field not mounted yet */
      }
    };
    mf.addEventListener("mount", hideMenu);
    mf.addEventListener("mount", caretOnly);
    mf.addEventListener("mount", dropFractionKeys);
    mf.addEventListener("input", sync);
    mf.addEventListener("keydown", onKey, true);
    host.replaceChildren(mf);
    mf.value = initial;
    fieldRef.current = mf;
    hideMenu();
    caretOnly();
    dropFractionKeys();
    const focusTimer = window.setTimeout(() => {
      mf.focus();
      if (!mf.getValue("latex-without-placeholders")) mf.executeCommand("moveToMathfieldStart");
    }, 30);
    return () => {
      window.clearTimeout(focusTimer);
      mf.removeEventListener("mount", hideMenu);
      mf.removeEventListener("mount", caretOnly);
      mf.removeEventListener("mount", dropFractionKeys);
      mf.removeEventListener("input", sync);
      mf.removeEventListener("keydown", onKey, true);
      mf.remove();
      fieldRef.current = null;
    };
    // The field is created once per open. `initial` is the formula at that moment.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const onScroll = (e: Event) => {
      const t = e.target;
      if (t instanceof Node && popRef.current?.contains(t)) return;
      place();
    };
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onScroll);
    return () => {
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onScroll);
    };
  }, [place]);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      const node = e.target as Node;
      if (popRef.current?.contains(node)) return;
      const el = node instanceof Element ? node : node.parentElement;
      if (el?.closest("#mathlive-suggestion-popover, #mathlive-environment-popover, .ML__popover")) return;
      onCloseRef.current(true);
    };
    document.addEventListener("mousedown", onDown, true);
    return () => document.removeEventListener("mousedown", onDown, true);
  }, []);

  const insertSnippet = (s: string) => {
    const mf = fieldRef.current;
    if (!mf) return;
    const slotted = s.replace(/\{\}/g, "{\\placeholder{}}");
    mf.insert(slotted, {
      selectionMode: slotted.includes("\\placeholder") ? "placeholder" : "after",
      focus: true,
      feedback: false,
    });
    if (target.isConnected) renderMathInto(target, storedLatex(mf));
  };

  if (!pos) return null;
  const active = MATH_CATS.find((c) => c.id === openCat);

  return (
    <div className="math-pop" ref={popRef} style={{ left: pos.left, top: pos.top }}>
      <div className="math-cats">
        {MATH_CATS.map((cat) => (
          <button
            key={cat.id}
            type="button"
            className={`math-cat-btn ${openCat === cat.id ? "open" : ""}`}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => setOpenCat((c) => (c === cat.id ? null : cat.id))}
          >
            {cat.label}
            <IcChevron size={10} />
          </button>
        ))}
      </div>
      {active && (
        <div className="math-cat-menu">
          {active.items.map((item) => (
            <button
              key={item.tex}
              type="button"
              className="math-glyph"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => insertSnippet(item.tex)}
            >
              <MathGlyph tex={item.preview ?? item.tex} />
            </button>
          ))}
        </div>
      )}
      <div className="math-pop-row">
        <div className="math-field-host" ref={hostRef} />
        <button className="btn icon" title="Done (Enter)" onClick={() => onClose(true)}>
          <IcCheck size={14} />
        </button>
        <button className="btn icon" title="Cancel (Esc)" onClick={() => onClose(false)}>
          <IcClose size={14} />
        </button>
      </div>
      <div className="math-hint">Type / to put one part over another. Tab moves between them. Enter finishes.</div>
    </div>
  );
}

/* ─── font picker (custom — native <select> steals focus and kills selection) ── */

function FontPicker({
  wrapRef,
  value,
  onPick,
  onKeepSelection,
  onEndRibbon,
}: {
  wrapRef: RefObject<HTMLDivElement | null>;
  value: string;
  onPick: (font: string) => void;
  onKeepSelection: () => void;
  onEndRibbon: () => void;
}) {
  const [open, setOpen] = useState(false);
  const list = FONTS.includes(value) ? FONTS : [value, ...FONTS];
  const valueRef = useRef(value);
  valueRef.current = value;
  const onPickRef = useRef(onPick);
  onPickRef.current = onPick;
  const onKeepRef = useRef(onKeepSelection);
  onKeepRef.current = onKeepSelection;

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!wrapRef.current?.contains(e.target as Node)) {
        setOpen(false);
        onEndRibbon();
      }
    };
    document.addEventListener("mousedown", onDown, true);
    return () => document.removeEventListener("mousedown", onDown, true);
  }, [open, wrapRef, onEndRibbon]);

  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      e.stopPropagation();
      onKeepRef.current();
      let i = FONTS.indexOf(valueRef.current);
      if (i < 0) i = 0;
      const dir = e.deltaY > 0 ? 1 : -1;
      onPickRef.current(FONTS[(i + dir + FONTS.length) % FONTS.length]);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [wrapRef]);

  return (
    <div
      ref={wrapRef}
      className={`font-picker-wrap ${open ? "open" : ""}`}
      title="Font — scroll to cycle"
    >
      <button
        type="button"
        className="font-picker"
        onMouseDown={(e) => {
          e.preventDefault();
          onKeepSelection();
        }}
        onClick={() => {
          onKeepSelection();
          setOpen((o) => !o);
        }}
      >
        <span className="font-picker-label" style={{ fontFamily: value }}>
          {value}
        </span>
      </button>
      {open && (
        <div className="font-pop">
          {list.map((f) => (
            <button
              key={f}
              type="button"
              className={`font-opt ${f === value ? "on" : ""}`}
              style={{ fontFamily: f }}
              onMouseDown={(e) => {
                e.preventDefault();
                onKeepSelection();
              }}
              onClick={() => {
                onPick(f);
                setOpen(false);
              }}
            >
              {f}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/* ─── Media insert menu ────────────────────────────────────────────────── */

function MediaMenu({
  onPdf,
  onImage,
  onGif,
  onFile,
}: {
  onPdf: () => void;
  onImage: () => void;
  onGif: () => void;
  onFile: () => void;
}) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onDown, true);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);
  const items: { label: string; title: string; icon: ReactNode; onClick: () => void }[] = [
    { label: "Pdf", title: "Insert a PDF as one joined set of pages", icon: <IcPdf size={15} />, onClick: onPdf },
    { label: "Image", title: "Insert an image", icon: <IcImage size={15} />, onClick: onImage },
    { label: "Gif", title: "Browse and add a GIF", icon: <IcGif size={15} />, onClick: onGif },
    { label: "File", title: messages.fileInsertHint, icon: <IcAttach size={15} />, onClick: onFile },
  ];
  return (
    <div className="media-menu-wrap" ref={rootRef}>
      <button
        type="button"
        className={`btn ${open ? "active" : ""}`}
        title="Pdf, image, GIF or file"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
      >
        <IcMedia size={15} /> Media
      </button>
      {open && (
        <div className="media-pop" role="menu">
          {items.map((item) => (
            <button
              key={item.label}
              type="button"
              role="menuitem"
              title={item.title}
              onClick={() => {
                setOpen(false);
                item.onClick();
              }}
            >
              {item.icon}
              {item.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/* ─── OneNote-style table grid picker ──────────────────────────────────── */

const TABLE_PICK_MAX = 8;

function TablePicker({
  onInsert,
  onKeepSelection,
  onEndRibbon,
}: {
  onInsert: (rows: number, cols: number) => void;
  onKeepSelection: () => void;
  onEndRibbon: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [hover, setHover] = useState({ rows: 0, cols: 0 });
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) {
        setOpen(false);
        onEndRibbon();
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setOpen(false);
        onEndRibbon();
      }
    };
    document.addEventListener("mousedown", onDown, true);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("keydown", onKey);
    };
  }, [open, onEndRibbon]);

  const guard = (e: React.MouseEvent) => {
    e.preventDefault();
    onKeepSelection();
  };

  const label =
    hover.rows > 0
      ? `Insert ${hover.rows} × ${hover.cols} table`
      : "Insert table";

  return (
    <div className="table-picker-wrap" ref={rootRef}>
      <button
        className={`btn ${open ? "active" : ""}`}
        title="Insert table"
        onMouseDown={guard}
        onClick={() => {
          onKeepSelection();
          setOpen((o) => !o);
          setHover({ rows: 0, cols: 0 });
        }}
      >
        <IcTable size={15} /> Table
      </button>
      {open && (
        <div
          className="table-pop"
          onMouseDown={guard}
          onMouseLeave={() => setHover({ rows: 0, cols: 0 })}
        >
          <div className="table-pop-title">{label}</div>
          <div
            className="table-grid"
            style={{ gridTemplateColumns: `repeat(${TABLE_PICK_MAX}, 16px)` }}
            role="grid"
            aria-label="Table size"
          >
            {Array.from({ length: TABLE_PICK_MAX * TABLE_PICK_MAX }, (_, i) => {
              const r = Math.floor(i / TABLE_PICK_MAX) + 1;
              const c = (i % TABLE_PICK_MAX) + 1;
              const on = hover.rows > 0 && r <= hover.rows && c <= hover.cols;
              return (
                <button
                  key={i}
                  type="button"
                  className={`table-grid-cell ${on ? "on" : ""}`}
                  aria-label={`${r} by ${c}`}
                  onMouseEnter={() => setHover({ rows: r, cols: c })}
                  onClick={() => {
                    onInsert(r, c);
                    setOpen(false);
                  }}
                />
              );
            })}
          </div>
          <div className="table-pop-foot">
            {hover.rows > 0 ? `${hover.rows} × ${hover.cols}` : "Hover to choose size"}
          </div>
        </div>
      )}
    </div>
  );
}

/* ─── colour picker ────────────────────────────────────────────────────── */

const PALETTE = [
  "#1d1d1f", "#5f5f66", "#9a9aa2", "#ffffff",
  "#d64545", "#e8853d", "#e3b341", "#ffe066",
  "#2f9e5a", "#2aa198", "#3f7fd6", "#5c6bc0",
  "#8e5cd9", "#d465a5", "#8d6748", "#f6c9c9",
];

/**
 * Split colour button: the main part re-applies the last colour, the chevron
 * opens a palette. Keeps text selection (mousedown preventDefault) like FontPicker.
 */
function ColorControl({
  glyph,
  title,
  value,
  current,
  allowNone,
  allowDefault,
  onPick,
  onKeepSelection,
  onEndRibbon,
}: {
  glyph: ReactNode;
  title: string;
  value: string;
  current?: string | null;
  allowNone?: boolean;
  allowDefault?: boolean;
  onPick: (color: string | null) => void;
  onKeepSelection: () => void;
  onEndRibbon: () => void;
}) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const onPickRef = useRef(onPick);
  onPickRef.current = onPick;
  const onKeepRef = useRef(onKeepSelection);
  onKeepRef.current = onKeepSelection;
  const valueRef = useRef(value);
  valueRef.current = value;
  const currentRef = useRef(current);
  currentRef.current = current;

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) {
        setOpen(false);
        onEndRibbon();
      }
    };
    document.addEventListener("mousedown", onDown, true);
    return () => document.removeEventListener("mousedown", onDown, true);
  }, [open, onEndRibbon]);

  useEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      e.stopPropagation();
      onKeepRef.current();
      const cur = (currentRef.current ?? valueRef.current).toLowerCase();
      let i = PALETTE.findIndex((c) => c.toLowerCase() === cur);
      if (i < 0) i = 0;
      const dir = e.deltaY > 0 ? 1 : -1;
      onPickRef.current(PALETTE[(i + dir + PALETTE.length) % PALETTE.length]);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, []);

  const shown = current ?? value;
  const active = current ?? value;
  const norm = (c: string | null | undefined) => (c ?? "").toLowerCase();

  const pick = (c: string | null, close = true) => {
    if (c) pushColorHistory(c);
    onPick(c);
    if (close) setOpen(false);
  };

  const guard = (e: React.MouseEvent) => {
    e.preventDefault();
    onKeepSelection();
  };

  return (
    <div className="color-ctl" ref={rootRef} title={`${title} — scroll to cycle`}>
      <button
        className="btn icon color-main"
        title={`${title} (${value})`}
        onMouseDown={guard}
        onClick={() => onPick(value)}
      >
        <span className="glyph">{glyph}</span>
        <span className="bar" style={{ background: shown || "transparent" }} />
      </button>
      <button
        className={`btn icon color-caret ${open ? "active" : ""}`}
        title={`${title}…`}
        onMouseDown={guard}
        onClick={() => {
          onKeepSelection();
          setOpen((o) => !o);
        }}
      >
        <IcChevron size={11} />
      </button>
      {open && (
        <div className="color-pop">
          <div className="swatches">
            {PALETTE.map((c) => (
              <button
                key={c}
                className={`sw ${norm(c) === norm(active) ? "on" : ""}`}
                style={{ background: c }}
                title={c}
                onMouseDown={guard}
                onClick={() => pick(c)}
              />
            ))}
          </div>
          <CustomColorPicker
            color={active}
            onKeepSelection={onKeepSelection}
            onChange={(hex) => onPick(hex)}
          />
          <div className="color-pop-foot">
            {allowDefault && (
              <button
                className="chip"
                onMouseDown={guard}
                onClick={() => pick(null)}
              >
                Default
              </button>
            )}
            {allowNone && (
              <button
                className="chip"
                onMouseDown={guard}
                onClick={() => pick(null)}
              >
                No colour
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

/* ─── export options dialog ────────────────────────────────────────────── */

type ExportChoices = {
  pageNumbers: boolean;
  headers: Record<string, string> | null;
  exportDate: boolean;
  geometry: boolean;
  separate?: boolean;
};

const EXPORT_LAST_KEY = "pl.export.last";

/** What the dialog was set to last time (format and the switches), so a second export is one click. */
function lastExportChoices(): Partial<{ format: string; pageNumbers: boolean; exportDate: boolean; geometry: boolean; separate: boolean }> {
  try {
    return JSON.parse(localStorage.getItem(EXPORT_LAST_KEY) || "{}") ?? {};
  } catch {
    return {};
  }
}

function parentDir(file: string): string {
  const i = Math.max(file.lastIndexOf("\\"), file.lastIndexOf("/"));
  return i > 0 ? file.slice(0, i) : "";
}

function joinPath(dir: string, name: string): string {
  if (!dir) return name;
  const sep = dir.includes("/") && !dir.includes("\\") ? "/" : "\\";
  return dir.endsWith("\\") || dir.endsWith("/") ? dir + name : dir + sep + name;
}

function ExportOptionsModal({
  paths,
  multi,
  notes,
  settings,
  folder,
  defaultName,
  onClose,
  onExport,
}: {
  paths: string[];
  multi: boolean;
  notes: NoteListItem[];
  settings: Settings;
  /** Where the last export went (this notebook, else anywhere); empty the first time. */
  folder: string;
  /** File name without extension: the note's, or the notebook's for several notes in one file. */
  defaultName: string;
  onClose: () => void;
  onExport: (format: string, opts: ExportChoices & { dest: string }) => void;
}) {
  const last = useMemo(lastExportChoices, []);
  const [format, setFormat] = useState(last.format === "md" ? "md" : "pdf");
  const [pageNumbers, setPageNumbers] = useState(last.pageNumbers ?? settings.export_defaults.page_numbers);
  const [exportDate, setExportDate] = useState(last.exportDate ?? settings.export_defaults.export_date);
  const [geometry, setGeometry] = useState(last.geometry ?? settings.export_defaults.geometry_block);
  const [useHeaders, setUseHeaders] = useState(multi ? settings.export_defaults.title_headers : false);
  const [separate, setSeparate] = useState(multi && !!last.separate);
  const [headersOpen, setHeadersOpen] = useState(paths.length <= 5);
  const [dir, setDir] = useState(folder);
  const [name, setName] = useState(defaultName);
  const [headers, setHeaders] = useState<Record<string, string>>(() => {
    const h: Record<string, string> = {};
    for (const p of paths) {
      const n = notes.find((x) => x.path === p);
      h[p] = n?.display_title || noteStem(p);
    }
    return h;
  });

  const ext = format === "pdf" ? "pdf" : "md";
  const toFolder = multi && separate;
  /** Where it will be written: a file, or a folder for one file per note. */
  const target = toFolder ? dir : dir ? joinPath(dir, `${name}.${ext}`) : "";

  /** The system dialogs stay: Change… opens them, and the choice comes back here. */
  const change = async (): Promise<string> => {
    if (toFolder) {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({ directory: true, ...(dir ? { defaultPath: dir } : {}) });
      if (!picked || Array.isArray(picked)) return "";
      setDir(picked);
      return picked;
    }
    const file = await saveDialog({
      defaultPath: dir ? joinPath(dir, `${name}.${ext}`) : `${name}.${ext}`,
      filters: [{ name: ext.toUpperCase(), extensions: [ext] }],
    });
    if (!file) return "";
    const base = file.replace(/^.*[\\/]/, "").replace(/\.(pdf|md)$/i, "");
    setDir(parentDir(file));
    setName(base || name);
    return joinPath(parentDir(file), `${base || name}.${ext}`);
  };

  const run = async () => {
    // Nothing chosen yet (first export): ask once, then it is remembered.
    const dest = target || (await change());
    if (!dest) return;
    localStorage.setItem(EXPORT_LAST_KEY, JSON.stringify({ format, pageNumbers, exportDate, geometry, separate }));
    onExport(format, { pageNumbers, headers: useHeaders ? headers : null, exportDate, geometry, separate, dest });
  };

  return (
    <Modal
      title={multi ? `Export ${paths.length} notes` : "Export note"}
      wide={multi && useHeaders}
      onClose={onClose}
      actions={
        <>
          <button className="btn outline" onClick={onClose}>
            Cancel
          </button>
          <button className="btn primary" onClick={() => void run()}>
            {target ? "Export" : "Choose where…"}
          </button>
        </>
      }
    >
      <div className="field">
        <span>Format</span>
        <div className="radio-row">
          {[
            ["pdf", "PDF"],
            ["md", "Markdown"],
          ].map(([v, label]) => (
            <div key={v} className={`radio-card ${format === v ? "on" : ""}`} onClick={() => setFormat(v)}>
              {label}
            </div>
          ))}
        </div>
      </div>
      <div className="field">
        <span>{toFolder ? "Save in" : "Save to"}</span>
        <div className="export-dest">
          <span className="export-dest-path" title={target}>
            {target || "No folder yet"}
          </span>
          <button type="button" className="btn outline" onClick={() => void change()}>
            Change…
          </button>
        </div>
      </div>
      {multi && (
        <label className="switch">
          <input type="checkbox" checked={separate} onChange={(e) => setSeparate(e.target.checked)} />
          Separate files, one per note
        </label>
      )}
      {format === "pdf" && (
        <>
          <label className="check-row">
            <input type="checkbox" checked={pageNumbers} onChange={(e) => setPageNumbers(e.target.checked)} />
            Page numbers
          </label>
          <label className="check-row">
            <input type="checkbox" checked={exportDate} onChange={(e) => setExportDate(e.target.checked)} />
            Export date
          </label>
        </>
      )}
      {format === "md" && (
        <label className="check-row">
          <input type="checkbox" checked={geometry} onChange={(e) => setGeometry(e.target.checked)} />
          Keep layout positions (for re-import into Paperlike)
        </label>
      )}
      <label className="check-row">
        <input type="checkbox" checked={useHeaders} onChange={(e) => setUseHeaders(e.target.checked)} />
        Title headers
      </label>
      {useHeaders && !headersOpen && (
        <button type="button" className="btn outline" onClick={() => setHeadersOpen(true)}>
          Edit headers…
        </button>
      )}
      {useHeaders && headersOpen && (
        <div style={{ marginTop: 8 }}>
          {paths.map((p) => (
            <div key={p} className="header-edit-row">
              <span className="src">{p.replace(/^.*[\\/]/, "")}</span>
              <input value={headers[p] ?? ""} onChange={(e) => setHeaders({ ...headers, [p]: e.target.value })} />
            </div>
          ))}
        </div>
      )}
      {multi && (
        <p className="muted small" style={{ marginBottom: 0 }}>
          {separate
            ? "Each selected note becomes its own file."
            : "Selected notes are combined into one file, in the same order as the note list (top to bottom)."}
        </p>
      )}
    </Modal>
  );
}
