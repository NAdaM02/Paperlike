import { invoke } from "@tauri-apps/api/core";
import type { MediaInfo } from "./media";

export type HomeTile = {
  kind: string;
  path: string;
  name: string;
  description?: string | null;
  cover_png_base64?: string | null;
  missing: boolean;
  group_name?: string | null;
  group_items?: HomeTile[] | null;
  /** Clusters only: stable id, zone ("left" | "center" | "right"), folded, partner id. */
  group_id?: string | null;
  zone?: string | null;
  collapsed?: boolean;
  pair?: string | null;
  /** Paired groups: indices of empty places. */
  gaps?: number[] | null;
  /** Notebooks: the Gemini notebook linked to it. */
  gemini_url?: string | null;
  gemini_title?: string | null;
};

/** A note changed recently, by file time (ms since 1970). */
export type RecentNote = { path: string; title: string; modified: number };

export type GitSyncConflict = {
  path: string;
  /** Path inside the repository, with forward slashes. */
  name: string;
  mine: string | null;
  theirs: string | null;
  is_note: boolean;
};
export type GitSyncStatus = {
  state: "off" | "idle" | "syncing" | "ok" | "error" | "conflict";
  /** Error kind, see messages.gitSyncErrors. */
  code: string;
  detail: string;
  at: string | null;
  conflicts: GitSyncConflict[];
};
export type GitSyncCheck = { code: string; detail: string; remote: string };

export type AutoHideMode = "none" | "dynamic" | "hover";

export function resolveAutoHideMode(
  modeSetting?: AutoHideMode | null,
  legacyBoolean?: boolean,
  defaultMode: AutoHideMode = "none",
): AutoHideMode {
  if (modeSetting === "none" || modeSetting === "dynamic" || modeSetting === "hover") {
    return modeSetting;
  }
  if (typeof legacyBoolean === "boolean") {
    return legacyBoolean ? "dynamic" : "none";
  }
  return defaultMode;
}

export type Settings = {
  version: number;
  theme: string;
  autosave: boolean;
  export_defaults: {
    page_numbers: boolean;
    title_headers: boolean;
    export_date: boolean;
    geometry_block: boolean;
  };
  last_export_dir?: string | null;
  update_on_exit?: boolean;
  autostart?: boolean;
  tray?: boolean;
  welcome_dismissed?: boolean;
  today_format?: string;
  study_prompted?: boolean;
  study_preset?: string | null;
  study_root?: string | null;
  moodle_enabled?: boolean;
  /** Calendar button in the top-right tools. Missing means on. */
  calendar_enabled?: boolean;
  /** Sync github. Off by default. */
  git_sync?: boolean;
  git_sync_dir?: string | null;
  /** Keep a PDF of each changed note in the synced folder. */
  pdf_copies?: boolean;
  /** Those PDFs include the lecture slides (off: only the note's own writing and drawing). */
  pdf_copies_slides?: boolean;
  /** Absolute path of the checklist .md file. Missing → AppData checklist.md. */
  checklist_path?: string | null;
  /** Windows Ink. Off treats the pen like a mouse. Missing means on. */
  pen_enabled?: boolean;
  /** Pen draws with the last pen or marker even when another tool is selected. */
  pen_always_draws?: boolean;
  /** Stroke width follows pen pressure. */
  pen_pressure?: boolean;
  /** Ignore touch while a pen is down, hovering, or was just used. */
  palm_rejection?: boolean;
  /** Sideways scroll and Shift+scroll move the note the other way. Missing means off. */
  invert_horizontal_scroll?: boolean;
  /** Hide the note title after the canvas scrolls below the top. Missing means on. */
  title_auto_hide?: boolean;
  /** 3-mode auto-collapse: "none" | "dynamic" | "hover" */
  title_autohide_mode?: AutoHideMode;
  /** Note title row manually collapsed. */
  title_collapsed?: boolean;
  sidebar_auto_hide?: boolean;
  /** 3-mode auto-collapse: "none" | "dynamic" | "hover" */
  sidebar_autohide_mode?: AutoHideMode;
  /** Hide the ribbon tool row under the tabs. */
  ribbon_actions_collapsed?: boolean;
  /** Home grid tile min width in px. Missing means 168. */
  home_tile_size?: number;
};

export type StudyPresetInfo = {
  name: string;
  notebooks: string[];
  folders: string[];
  thumbnail_data_url: string | null;
  default_root: string;
};

export type StudyCreateSummary = {
  root: string;
  created_notebooks: string[];
  created_folders: string[];
  skipped: string[];
};

export type NoteListItem = {
  path: string;
  title: string;
  display_title: string;
  created: string;
  modified: string;
  empty_named: boolean;
};

export type SeparatorEntry = { after: string; id?: string; title?: string };

export type Separators = {
  name: SeparatorEntry[];
  name_desc: SeparatorEntry[];
  created: SeparatorEntry[];
  created_desc: SeparatorEntry[];
};

export type NotebookInfo = {
  path: string;
  name: string;
  description?: string | null;
  cover_png_base64?: string | null;
  notes: NoteListItem[];
  separators: Separators;
  gemini_notebook_url?: string | null;
};

export type Run = {
  text: string;
  b?: boolean;
  i?: boolean;
  u?: boolean;
  s?: boolean;
  sub?: boolean;
  sup?: boolean;
  font?: string;
  size?: number;
  color?: string;
  hl?: string;
  /** When set, `text` holds LaTeX source rendered as inline math. */
  math?: boolean;
};

export type Paragraph = {
  kind?: "p";
  indent?: number;
  bullet?: string | null;
  align?: string;
  runs: Run[];
};

export type TableBlock = {
  kind: "table";
  col_widths: number[];
  rows: { cells: { blocks: Paragraph[] }[] }[];
  borders?: boolean;
};

export type Block = Paragraph | TableBlock;

export type TextObject = {
  type: "text";
  id: string;
  x: number;
  y: number;
  z: number;
  /** Position lock: inert to move and marquee unless Shift is held. The context menu can still delete it. */
  locked?: boolean;
  width: number;
  /** Optional floor for box height; content can still grow taller. */
  min_height?: number | null;
  /**
   * New boxes widen as you type, up to a comfortable line, then wrap.
   * A manual width drag clears this. Omitted on older notes, which keep their width.
   */
  fit_width?: boolean;
  blocks: Block[];
};

export type ImageObject = {
  type: "image";
  id: string;
  x: number;
  y: number;
  z: number;
  /** Position lock: inert to move and marquee unless Shift is held. The context menu can still delete it. */
  locked?: boolean;
  media: string;
  width: number;
  height: number;
  /** Pictures joined like PDF pages share this id: they select, move and resize together. */
  join?: string;
};

export type DrawingItem =
  | {
      kind: "stroke";
      points: [number, number][];
      /**
       * More runs of the same marker, in the same coordinates as `points`.
       * They paint as one shape, so a crossing stays one ink level after an erase.
       */
      parts?: [number, number][][];
      width: number;
      color: string;
      highlighter?: boolean;
      pressure?: number[];
      opacity?: number;
    }
  | {
      kind: "shape";
      shape: string;
      w: number;
      h: number;
      width: number;
      color: string;
      fill?: string | null;
    }
  | {
      kind: "arrow";
      tail: [number, number];
      head: [number, number];
      c1: [number, number];
      c2: [number, number];
      width: number;
      color: string;
      head_style?: string;
      tail_style?: string;
      /** "double" is a pair of lines. Omitted is a single shaft. */
      body?: string;
      /** Freehand shaft in drawing-local coordinates. Omitted arrows are the bezier. */
      shaft?: [number, number][];
    };

export type GifHit = { id: string; preview: string; url: string; w: number; h: number };

export type DrawingObject = {
  type: "drawing";
  id: string;
  x: number;
  y: number;
  z: number;
  /** Position lock: inert to move and marquee unless Shift is held. The context menu can still delete it. */
  locked?: boolean;
  item: DrawingItem;
};

/** A collapsible note living on the canvas. Children keep absolute coordinates. */
export type GroupObject = {
  type: "group";
  id: string;
  x: number;
  y: number;
  z: number;
  /** Position lock: inert to move and marquee unless Shift is held. The context menu can still delete it. */
  locked?: boolean;
  width: number;
  /** Floor for the frame height. Content can grow the frame past this. */
  min_height?: number | null;
  collapsed?: boolean;
  /** Collapsed marker top-left. The marker is centered on the fold's chevron. */
  marker_x?: number;
  marker_y?: number;
  /** Paper fill strength, 0–1. Omitted means the default, about 88%. */
  fill?: number;
  /** Pattern on the fold. Omitted is a plain wash. Anchored at the collapse chevron, not the page. */
  paper?: PaperStyle;
  /** Ids of objects that belong to this fold. They cannot leave it. */
  children: string[];
};

/** How the pages of one joined PDF sit next to each other. */
export type PdfLayout = "stack" | "row" | "pair-odd" | "pair-even";

/**
 * A PDF kept as the original file and drawn live. `pages` is the joined set
 * (1-based). Every page shares `pageWidth`; height follows `aspects`.
 */
export type PdfObject = {
  type: "pdf";
  id: string;
  x: number;
  y: number;
  z: number;
  /** Position lock: inert to move and marquee unless Shift is held. The context menu can still delete it. */
  locked?: boolean;
  media: string;
  pages: number[];
  /** height / width for each entry in `pages`. */
  aspects: number[];
  layout: PdfLayout;
  pageWidth: number;
  gap: number;
  /** Cover-up rects (printed page numbers); x/y/w/h are fractions 0-1 of the page. */
  masks?: PdfMask[];
  /** Older notes: hid our page index and printed numbers both. Read via `pdfCustomNumbers`. */
  hideNumbers?: boolean;
  /** "default": the PDF's own printed page numbers. "custom": printed numbers covered by
   *  `masks`, and our own "i / n" index on each page instead. */
  numbering?: "default" | "custom";
  /** Blank stand-in while a Moodle PDF is still downloading. Not written to the note. */
  pending?: boolean;
};

export type PdfMask = { page: number; x: number; y: number; w: number; h: number; color: string };

/** Any other file kept in the note's media folder, shown as a chip. specs/editor.md §2.7 */
export type FileObject = {
  type: "file";
  id: string;
  x: number;
  y: number;
  z: number;
  locked?: boolean;
  media: string;
  /** Original file name, used when opening or saving it. */
  name: string;
  size: number;
  width: number;
  height: number;
  /** Audio only. The card is a short bar until expanded. Omitted when open. */
  collapsed?: boolean;
};

export type CanvasObject = TextObject | ImageObject | DrawingObject | GroupObject | PdfObject | FileObject;

/** A pinned Analyze/Quick answer card saved with the note (not drawn into PDF export). */
export type SavedQuickCard = {
  id: number;
  question: string;
  selection: string;
  host: string;
  turns: { role: "user" | "model"; text: string; thinking?: string; images?: string[] }[];
  url?: string | null;
  analyze?: string;
  custom?: boolean;
  collapsed?: boolean;
  /** data:image/png;base64,… for the capture thumb and restore. */
  imagePreview?: string;
  /** Raw PNG base64 so the capture can be re-staged after a restart. */
  imagePngB64?: string;
  anchor?: { x: number; y: number; w: number; h: number };
  area?: { key: string; x: number; y: number; w: number; h: number } | null;
  /** Pixel <-> note mapping of the rendered capture (noteRender.ts AreaMap). */
  areaMap?: import("./noteRender").AreaMap;
  place: {
    pinned: true;
    rel: { side: "right" | "left"; gap: number; oy: number; w: number; h: number | null };
    zBase: number;
  };
};

export type NoteDocument = {
  format: string;
  version: number;
  meta: { created: string; modified: string; app_version: string };
  canvas: {
    objects: CanvasObject[];
    paper?: PaperStyle;
    quickCards?: SavedQuickCard[];
    /** Finished quizzes on this note, oldest first. */
    quizHistory?: import("./quiz").QuizRecord[];
    /** PDF export and preview pages. Unset = auto (landscape for slides, else portrait A4). */
    page_orientation?: "landscape" | "portrait";
    /** Present on `.notp` paged notes. */
    paged?: import("./paged").Paged;
  };
};

export type PaperStyle = "blank" | "dots" | "lines" | "grid";

/** Unsaved edits left behind by a crash or a failed save. */
export type RecoveryItem = {
  key: string;
  path: string;
  title: string;
  written: string;
  exists: boolean;
  folder: boolean;
};

export type NotePayload = {
  path: string;
  title: string;
  display_title: string;
  empty_named: boolean;
  created: string;
  modified: string;
  doc: NoteDocument;
  /** Media the note uses, by content key; bytes load by URL (media.ts). */
  media: Record<string, MediaInfo>;
  /** Written by a newer Paperlike: shown, never edited or saved. */
  read_only?: boolean;
  /** Objects this version cannot show; passed back untouched on save. */
  unknown_objects?: unknown[];
  /** True when this note lives in the throwaway scratch folder. */
  scratch?: boolean;
};

export type DetectedItem = {
  kind: string;
  path: string;
  name: string;
  ignored: boolean;
};

export type SearchHit = {
  note_path: string;
  note_title: string;
  notebook_name: string;
  notebook_path?: string | null;
  snippet: string;
  score: number;
  /** The hit is on a lecture PDF page of the note: that PDF's media key and the page. */
  pdf_key?: string | null;
  pdf_page?: number | null;
};

export type NotebookUiState = {
  sort: string;
  sidebar_width: number;
  sidebar_collapsed: boolean;
  last_note?: string | null;
  /** Where each note was last looked at: name without .note -> [pan x, pan y, zoom]. */
  cams?: Record<string, [number, number, number]>;
  last_export_dir?: string | null;
};

export const api = {
  setNotebookView: (path: string, note: string, cam: [number, number, number]) => invoke<void>("set_notebook_view", { path, note, cam }),
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke("save_settings", { settings }),
  gitSyncStatus: () => invoke<GitSyncStatus>("git_sync_status"),
  gitSyncNoteOpened: (path: string) => invoke("git_sync_note_opened", { path }),
  gitSyncNoteClosed: (path: string) => invoke("git_sync_note_closed", { path }),
  gitSyncOnExit: () => invoke<GitSyncStatus>("git_sync_on_exit"),
  gitSyncRun: () => invoke<GitSyncStatus>("git_sync_run"),
  gitSyncUndoBig: () => invoke<GitSyncStatus>("git_sync_undo_big"),
  /** Wire format is still JSON; Rust reads/writes the Markdown file. */
  checklistLoad: () => invoke<string>("checklist_load"),
  checklistSave: (json: string) => invoke<void>("checklist_save", { json }),
  gitSyncCheck: (folder: string) => invoke<GitSyncCheck>("git_sync_check", { folder }),
  gitSyncResolve: (path: string, keep: "mine" | "theirs") =>
    invoke<GitSyncStatus>("git_sync_resolve", { path, keep }),
  licensePrice: () => invoke<string>("license_price"),
  licenseStatus: () =>
    invoke<{ kind: string; days_left: number | null; secs_left: number | null; read_only: boolean; transfers_left: number | null }>("license_status"),
  licenseRefresh: (key: string | null) =>
    invoke<{ kind: string; days_left: number | null; secs_left: number | null; read_only: boolean; transfers_left: number | null }>("license_refresh", { key }),
  licenseTransfer: (key: string) => invoke("license_transfer", { key }),
  feedbackSend: (body: string) => invoke("feedback_send", { body }),
  feedbackDetails: () => invoke<string>("feedback_details"),
  feedbackReply: (threadId: string, body: string) => invoke("feedback_reply", { threadId, body }),
  feedbackList: () => invoke<{ threads: { id: string; body: string; created: number; unseen?: boolean; replies: { body: string; at: number; author?: string }[] }[] }>("feedback_list"),
  feedbackSeen: (threadId: string) => invoke("feedback_seen", { threadId }),
  uninstallApp: (wipe: boolean) => invoke<string>("uninstall_app", { wipe }),
  importMarkdown: (src: string, destDir: string) =>
    invoke<{ path: string; warnings: string[] }>("import_markdown", { src, destDir }),
  getHomeTiles: () => invoke<HomeTile[]>("get_home_tiles"),
  getHome: () => invoke<{ version: number; items: unknown[] }>("get_home"),
  saveHome: (home: { version: number; items: unknown[] }) => invoke("save_home", { home }),
  addToHome: (paths: string[], makeNotebook = true) =>
    invoke("add_to_home", { paths, makeNotebook }),
  removeFromHome: (path: string) => invoke("remove_from_home", { path }),
  homeRecent: (paths: string[]) => invoke<Record<string, RecentNote[]>>("home_recent", { paths }),
  detectNotes: () => invoke<DetectedItem[]>("detect_notes"),
  applyDetect: (add: DetectedItem[], ignore: string[]) =>
    invoke("apply_detect", { add, ignore }),
  openNotebook: (path: string) => invoke<NotebookInfo>("open_notebook", { path }),
  createNote: (notebookPath: string, paged?: boolean) =>
    invoke<NoteListItem>("create_note", { notebookPath, paged }),
  renameNote: (path: string, newTitle: string) =>
    invoke<string>("rename_note", { path, newTitle }),
  deleteNote: (path: string) => invoke("delete_note", { path }),
  convertNoteKind: (path: string, paged: boolean) =>
    invoke<string>("convert_note_kind", { path, paged }),
  loadNote: (path: string) => invoke<NotePayload>("load_note", { path }),
  /** Saves the note (media is copied from where the store has it) and returns the file facts. */
  saveNote: (payload: NotePayload) =>
    invoke<Pick<NotePayload, "path" | "title" | "empty_named" | "created" | "modified">>("save_note_info", { payload }),
  addTodayTitle: (path: string, format?: string) =>
    invoke<string>("add_today_title", { path, format: format ?? null }),
  setNotebookMeta: (path: string, name?: string, description?: string) =>
    invoke("set_notebook_meta", { path, name: name ?? null, description: description ?? null }),
  setNotebookCover: (path: string, imageB64: string) =>
    invoke("set_notebook_cover", { path, imageB64 }),
  saveSeparators: (path: string, separators: Separators) =>
    invoke("save_separators", { path, separators }),
  exportNote: (args: {
    notePath: string;
    dest: string;
    format: string;
    pageNumbers: boolean;
    titleHeader?: string | null;
    exportDate: boolean;
    geometryBlock: boolean;
  }) => invoke("export_note", { args }),
  exportNotesMerged: (args: {
    notePaths: string[];
    dest: string;
    format: string;
    pageNumbers: boolean;
    titleHeaders?: Record<string, string> | null;
    exportDate: boolean;
    geometryBlock: boolean;
  }) => invoke("export_notes_merged", { args }),
  cancelExport: () => invoke<void>("cancel_export"),
  pathsExist: (paths: string[]) => invoke<string[]>("paths_exist", { paths }),
  searchGlobal: (query: string) => invoke<SearchHit[]>("search_global", { query }),
  createNotebook: (parent: string, name: string) =>
    invoke<string>("create_notebook", { parent, name }),
  getNotebookUi: (path: string) => invoke<NotebookUiState>("get_notebook_ui", { path }),
  setNotebookUi: (path: string, nbUi: NotebookUiState) =>
    invoke("set_notebook_ui", { path, nbUi }),
  getWindowState: () =>
    invoke<{ x: number; y: number; w: number; h: number; maximized: boolean }>("get_window_state"),
  saveWindowState: (window: { x: number; y: number; w: number; h: number; maximized: boolean }) =>
    invoke("save_window_state", { window }),
  writeRecovery: (notePath: string, payload: NotePayload) =>
    invoke("write_recovery", { notePath, payload }),
  clearRecovery: (notePath: string) => invoke("clear_recovery", { notePath }),
  listRecovery: () => invoke<RecoveryItem[]>("list_recovery"),
  recoverNote: (key: string) => invoke<{ path: string; notebook: string | null }>("recover_note", { key }),
  discardRecovery: (key: string) => invoke("discard_recovery", { key }),
  classifyPaths: (paths: string[]) =>
    invoke<{ path: string; kind: string }[]>("classify_paths", { paths }),
  createBlankNote: (paged?: boolean) => invoke<string>("create_blank_note", { paged }),
  createScratchNote: () => invoke<string>("create_scratch_note"),
  keepScratchNote: (path: string, destDir?: string | null) =>
    invoke<string>("keep_scratch_note", { path, destDir: destDir ?? null }),
  discardScratchNote: (path: string) => invoke<void>("discard_scratch_note", { path }),
  revealPath: (path: string) => invoke("reveal_path", { path }),
  /** Opens an exported PDF or Markdown file in its app. */
  openExported: (path: string) => invoke<void>("open_exported", { path }),
  writeSummaryPdf: (title: string, body: string, dest: string) =>
    invoke("write_summary_pdf", { title, body, dest }),
  /** True when the pane was just created and is still loading. */
  assistantShow: (host: string, x: number, y: number, w: number, h: number) =>
    invoke<boolean>("assistant_show", { host, x, y, w, h }),
  googleStatus: () =>
    invoke<{ linked: boolean; pending: boolean; email: string }>("google_status"),
  googleShow: (x: number, y: number, w: number, h: number) =>
    invoke("google_show", { x, y, w, h }),
  googleHide: () => invoke("google_hide"),
  googleCapture: () => invoke<string>("google_capture"),
  googleForget: () => invoke<string>("google_forget"),
  assistantBounds: (host: string, x: number, y: number, w: number, h: number) =>
    invoke("assistant_bounds", { host, x, y, w, h }),
  assistantHide: () => invoke("assistant_hide"),
  assistantFocus: (host: string) => invoke("assistant_focus", { host }),
  assistantNav: (host: string, action: "back" | "forward" | "reload" | "new") =>
    invoke("assistant_nav", { host, action }),
  /** Attaches the notes, types the text and, with `send`, sends it (only when every file attached). */
  assistantAttach: (host: string, notePaths: string[], text: string, send = false) =>
    invoke<AttachResult>("assistant_attach", { host, notePaths, text, send }),
  gifSearch: (query: string) => invoke<GifHit[]>("gif_search", { query }),
  /** Downloads a GIF into the media store. */
  gifFetch: (url: string) => invoke<import("./media").Imported>("gif_fetch", { url }),
  assistantOpen: (host: string, url: string) => invoke("assistant_open", { host, url }),
  assistantSelection: (host: string) => invoke<string>("assistant_selection", { host }),
  gnbState: () =>
    invoke<{ open: boolean; id?: string | null; title?: string | null; url?: string | null; signedOut?: boolean; tab?: string | null; source?: string | null; broken?: boolean; account?: string | null }>("gnb_state"),
  gnbAddNotes: (notePaths: string[]) =>
    invoke<{ uploaded: number; replaced: number; skipped: number; notice?: string | null; cancelled?: boolean }>("gnb_add_notes", { notePaths }),
  gnbAddMedia: (items: { key: string; name: string }[]) =>
    invoke<{ uploaded: number; replaced: number; skipped: number; notice?: string | null; cancelled?: boolean }>("gnb_add_media", { items }),
  gnbAdded: (keys: string[]) => invoke<string[]>("gnb_added", { keys }),
  gnbCancel: () => invoke<void>("gnb_cancel"),
  gnbAsk: (text: string) => invoke<void>("gnb_ask", { text }),
  gnbReply: () => invoke<{ count: number; busy: boolean; done: boolean }>("gnb_reply"),
  gnbLastAnswer: () => invoke<string>("gnb_last_answer"),
  /** Saves the open Gemini Notebook onto the Paperlike notebook that holds this note. */
  gnbRemember: (notePath: string, also?: boolean) => invoke<{ url: string; title?: string | null; twin: boolean }>("gnb_remember", { notePath, also }),
  /** Forgets the Gemini notebook of a notebook folder (and of its twin with `also`). Google is not touched. */
  gnbUnlink: (notebook: string, also?: boolean) => invoke<{ unlinked: string[]; url?: string | null }>("gnb_unlink", { notebook, also }),
  /** What Tidy would remove: sources of notes that are gone, and extra copies of duplicated titles. */
  gnbTidyScan: (notePath: string) =>
    invoke<{ orphans: string[]; duplicates: { name: string; extra: number }[]; total?: number | null }>("gnb_tidy_scan", { notePath }),
  /** Removes those sources, then (with `dedupe`) the older copies of duplicated titles. */
  gnbTidy: (names: string[], dedupe: boolean) => invoke<{ removed: number; cancelled: boolean }>("gnb_tidy", { names, dedupe }),
  /** Removes every source from the open Gemini notebook. */
  gnbClearSources: () => invoke<{ removed: number; cancelled: boolean }>("gnb_clear_sources"),
  gnbLinked: (notePath: string) => invoke<{ url?: string | null; title?: string | null; notebook?: string }>("gnb_linked", { notePath }),
  gnbOpenLinked: (notePath: string, account?: string | null) => invoke<void>("gnb_open_linked", { notePath, account }),
  gnbGotoList: (account: string) => invoke<void>("gnb_goto_list", { account }),
  gnbSetAccount: (account: string) => invoke<void>("gnb_set_account", { account }),
  gnbAccount: () => invoke<string | null>("gnb_account"),
  gnbSync: (notePath: string) => invoke<boolean>("gnb_sync", { notePath }),
  gnbLog: (line: string) => invoke<string>("gnb_log", { line }),
  /** `notePath` may also be a notebook folder. */
  gnbSibling: (notePath: string) => invoke<{ name: string; path: string; linked: boolean } | null>("gnb_sibling", { notePath }),
  /** Starts an Audio Overview. `focus` is the short line in the customize box, not a script. */
  gnbListen: (focus: string) => invoke<void>("gnb_listen", { focus }),
  gnbAudioTitles: () => invoke<string[]>("gnb_audio_titles"),
  /** Finished Audio Overviews already in the open Gemini notebook. */
  gnbAudioReady: () => invoke<string[]>("gnb_audio_ready"),
  gnbPodcastReady: (known: string[]) => invoke<string | null>("gnb_podcast_ready", { known }),
  gnbPodcastDownload: (title: string) => invoke<void>("gnb_podcast_download", { title }),
  gnbAudioOptions: () =>
    invoke<{
      ok: boolean;
      groups: { kind: string; index: number; label: string; items?: { label: string; checked: boolean; k: number }[]; value?: string }[];
    }>("gnb_audio_options"),
  gnbAudioSet: (kind: string, index: number, k: number) => invoke<void>("gnb_audio_set", { kind, index, k }),
  gnbAudioMenu: (index: number) => invoke<{ k: number; label: string }[]>("gnb_audio_menu", { index }),
  gnbAudioPick: (k: number) => invoke<void>("gnb_audio_pick", { k }),
  gnbAudioGenerate: (focus: string) => invoke<void>("gnb_audio_generate", { focus }),
  /** Clicks the last citation and returns the file name the viewer shows. */
  gnbShowSource: () => invoke<string>("gnb_show_source"),
  /** Open this Gemini notebook in the pane (the pane must already be open). */
  gnbGo: (url: string) => invoke<void>("gnb_go", { url }),
  quickAsk: (
    id: number,
    host: string,
    text: string,
    fresh: boolean,
    isPrivate: boolean,
    notePaths?: string[],
    filePaths?: string[],
    resume?: string | null,
    /** JSON of what the user chose on the site (see `SitePrefs`); applied to a new chat. */
    prefs?: string | null,
  ) =>
    invoke("quick_ask", {
      id,
      host,
      text,
      fresh,
      private: isPrivate,
      notePaths: notePaths ?? [],
      filePaths: filePaths ?? [],
      resume: resume ?? null,
      prefs: prefs ?? null,
    }),
  /** How a chat site answers: "read" what is chosen now, "list" everything choosable, or "set" one choice. */
  chatModel: (host: string, action: "read" | "list" | "set", group?: string, label?: string) =>
    invoke<{
      ok: boolean;
      current?: string;
      why?: string;
      groups?: { title: string; toggle: boolean; options: { label: string; desc: string; selected: boolean }[] }[];
    }>("chat_model", { host, action, group: group ?? null, label: label ?? null }),
  quickStop: () => invoke("quick_stop"),
  quickRelease: () => invoke("quick_release"),
  /** "in" | "out" | "unknown": whether the chat site shows its message box or a login wall. */
  chatStatus: (host: string) => invoke<"in" | "out" | "unknown">("chat_status", { host }),
  stageAnalyzePng: (pngB64: string) => invoke<string>("stage_analyze_png", { pngB64 }),
  renderNoteArea: (args: {
    objects: unknown[];
    x: number;
    y: number;
    w: number;
    h: number;
    dpi?: number;
    noteKey?: string;
    /** Fail when the page renderer is missing instead of using the built-in one. */
    engineOnly?: boolean;
  }) =>
    invoke<{
      shots: { path: string; png_b64: string; x: number; y: number; w: number; h: number; px_w: number; px_h: number; overview: boolean }[];
      map_path: string | null;
    }>("render_note_area", { args }),
  captureScreenRegion: (x: number, y: number, width: number, height: number) =>
    invoke<string>("capture_screen_region", { x, y, width, height }),
  /** Paint a CSS-pixel rectangle of the window at `scale`, as PNG base64. */
  captureViewRegion: (x: number, y: number, width: number, height: number, scale: number) =>
    invoke<string>("capture_view_region", { x, y, width, height, scale }),
  studyPresetInfo: (presetId: string) => invoke<StudyPresetInfo>("study_preset_info", { presetId }),
  createStudyPreset: (presetId: string, root: string, createFolders: boolean) =>
    invoke<StudyCreateSummary>("create_study_preset", { presetId, root, createFolders }),
};

/** Reply of a background chat question, streamed; `error` ends it (`signin`, `nobox`, `noreply`, …). */
export type QuickEvent = { id: number; text: string; done: boolean; error: string | null; url: string | null; thinking?: string | null };

export type AttachResult = { files: string[]; found_box: boolean; attached: boolean; sent: boolean; notice?: string | null };

/** Sent by the pane's browser: page loads, and what the attach script managed. */
export type AssistantEvent = { host: string; kind: "loading" | "loaded"; detail: string };

export function newId(prefix: string) {
  const uuid =
    typeof crypto !== "undefined" && "randomUUID" in crypto
      ? crypto.randomUUID()
      : `${Date.now().toString(16)}-${Math.random().toString(16).slice(2)}`;
  return `${prefix}_${uuid.replace(/-/g, "").slice(0, 16)}`;
}

/** Custom page numbering on a PDF (see `PdfObject.numbering`). Older notes that hid the
 *  numbers and found printed ones to cover count as custom. Same rule as Rust `custom_numbers`. */
export const pdfCustomNumbers = (o: { numbering?: "default" | "custom"; hideNumbers?: boolean; masks?: unknown[] }) =>
  o.numbering ? o.numbering === "custom" : !!(o.hideNumbers && o.masks?.length);

const PDF_NUMBERING_KEY = "paperlike.pdf.numbering";

/** Numbering for a PDF that was just added. Custom until one is changed; then the last choice. */
export function pdfNumberingDefault(): "default" | "custom" {
  try {
    return localStorage.getItem(PDF_NUMBERING_KEY) === "default" ? "default" : "custom";
  } catch {
    return "custom";
  }
}

/** Remember the numbering last chosen on any PDF, for the next one added. */
export function rememberPdfNumbering(mode: "default" | "custom") {
  try {
    localStorage.setItem(PDF_NUMBERING_KEY, mode);
  } catch {
    /* private mode */
  }
}
