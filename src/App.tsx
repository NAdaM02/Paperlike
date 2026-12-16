import { startMoodleLog } from "./moodleLog";
import { useCallback, useEffect, useRef, useState } from "react";
import { actionsFor, isCapturing, keyChord, mouseChord } from "./controls";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { PhysicalPosition, PhysicalSize } from "@tauri-apps/api/dpi";
import { api, HomeTile, RecoveryItem, SearchHit, Settings } from "./api";
import { ASK_DEFAULT_W, AskHost, AskNote, AskPane, clampAskWidth } from "./AskPane";
import { CalendarPane, calendarStartsFloating, setCalendarAvailable } from "./CalendarPane";
import { AnalyzeMark, AnalyzeOverlay, AnalyzeRect, AnalyzeResult } from "./Analyze";
import { NoteArea, noteAreaAt, selectedNoteArea } from "./canvasAnchor";
import { Calculator } from "./Calculator";
import { focusQuickField, QuickAskCard, QuickSeed, seedFromSavedQuickCard, useNoteSelection } from "./QuickAsk";
import type { SavedQuickCard } from "./api";
import { defaultHost, setDefaultHost } from "./chat";
import { BriefView, QuizStart } from "./BriefView";
import { openStudyMenu, QuizSetupDialog, setStudyActions, StudyMenu } from "./StudyMenu";
import { QuizResultsDialog } from "./QuizResults";
import { openQuizNote } from "./quizHistory";
import { resumePodcasts } from "./podcast";
import { chatQuizPrompt, QuizPrefs } from "./quiz";
import { renderNoteArea } from "./noteRender";
import { GlobalSearchModal, HomeView } from "./HomeView";
import { MoodleFloat } from "./MoodlePane";
import { holdMoodleWebview } from "./moodleBridge";
import { huDateTime, NotebookView } from "./NotebookView";
import { ShortcutsSheet } from "./ShortcutsSheet";
import { Modal } from "./ui";
import { CUSTOMER, FeedbackDock, LicenseStatus, SettingsDialog, TrialCorner, WelcomeTour } from "./customer";
import { messages } from "./copy/messages";
import { IcClose } from "./icons";
import { quitCancel, quitStep } from "./quitSteps";
import { StudySetup } from "./StudySetup";
import { GitSyncDock, syncBeforeExit } from "./GitSync";
import "./styles.css";

type Route =
  | { view: "home" }
  | { view: "notebook"; path: string; notePath?: string; find?: string; exportAll?: boolean }
  | { view: "standalone"; path: string; find?: string };

type Toast = { id: number; msg: string };

function routesEqual(a: Route, b: Route): boolean {
  if (a.view !== b.view) return false;
  if (a.view === "home") return true;
  if (a.view === "standalone" && b.view === "standalone") {
    return a.path === b.path && (a.find ?? "") === (b.find ?? "");
  }
  if (a.view === "notebook" && b.view === "notebook") {
    return (
      a.path === b.path &&
      (a.notePath ?? "") === (b.notePath ?? "") &&
      (a.find ?? "") === (b.find ?? "")
    );
  }
  return false;
}

function lastHost(): AskHost {
  return defaultHost();
}

function rememberHost(host: AskHost) {
  setDefaultHost(host);
}

function cleanArg(raw: string): string {
  return raw.trim().replace(/^"(.*)"$/, "$1");
}

function baseName(path: string): string {
  const trimmed = path.replace(/[/\\]+$/, "");
  const parts = trimmed.split(/[\\/]/);
  return parts[parts.length - 1] ?? "";
}

function parentDir(path: string): string | null {
  const trimmed = path.replace(/[/\\]+$/, "");
  const idx = Math.max(trimmed.lastIndexOf("\\"), trimmed.lastIndexOf("/"));
  if (idx < 0) return null;
  const parent = trimmed.slice(0, idx);
  if (/^[A-Za-z]:$/.test(parent)) return `${parent}\\`;
  return parent || null;
}

function isNoteOrNotebookData(path: string): boolean {
  return baseName(path).toLowerCase() === ".notebook_data" || /\.(note|notp)$/i.test(path);
}

/** First argv entry that is a note or `.notebook_data`. Skips the exe and flags. */
function firstLaunchArg(argv: string[]): string | null {
  const args = argv
    .slice(1)
    .map(cleanArg)
    .filter((arg) => arg && !arg.startsWith("-"));
  return args.find(isNoteOrNotebookData) ?? null;
}

/** Open a note, a `.notebook_data` file, or a notebook folder. Returns whether it navigated. */
async function routeLaunchPath(path: string, navigate: (next: Route) => void): Promise<boolean> {
  const cleaned = cleanArg(path);
  if (!cleaned || cleaned.startsWith("-")) return false;
  if (baseName(cleaned).toLowerCase() === ".notebook_data") {
    const parent = parentDir(cleaned);
    if (!parent) return false;
    navigate({ view: "notebook", path: parent });
    return true;
  }
  if (/\.(note|notp)$/i.test(cleaned)) {
    const parent = parentDir(cleaned);
    if (parent) {
      try {
        const info = await api.classifyPaths([parent]);
        if (info[0]?.kind === "notebook") {
          navigate({ view: "notebook", path: parent, notePath: cleaned });
          return true;
        }
      } catch {
        /* open the note on its own */
      }
    }
    navigate({ view: "standalone", path: cleaned });
    return true;
  }
  try {
    const info = await api.classifyPaths([cleaned]);
    const kind = info[0]?.kind;
    if (kind === "notebook") {
      navigate({ view: "notebook", path: cleaned });
      return true;
    }
    if (kind === "note") {
      const parent = parentDir(cleaned);
      if (parent) {
        const parentInfo = await api.classifyPaths([parent]);
        if (parentInfo[0]?.kind === "notebook") {
          navigate({ view: "notebook", path: parent, notePath: cleaned });
          return true;
        }
      }
      navigate({ view: "standalone", path: cleaned });
      return true;
    }
  } catch {
    return false;
  }
  return false;
}

async function routeLaunchArgv(argv: string[], navigate: (next: Route) => void) {
  const preferred = firstLaunchArg(argv);
  if (preferred) {
    await routeLaunchPath(preferred, navigate);
    return;
  }
  const args = argv
    .slice(1)
    .map(cleanArg)
    .filter((arg) => arg && !arg.startsWith("-"));
  for (const arg of args) {
    if (await routeLaunchPath(arg, navigate)) return;
  }
}

/** Note title as the sidebar shows it, from the file name. */
function titleFromPath(path: string): string {
  const stem = (path.split(/[\\/]/).pop() ?? "").replace(/\.(note|notp)$/i, "");
  return /^Untitled( \d+)?$/.test(stem) || !stem ? "Untitled note" : stem;
}

export default function App() {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<"general" | "study" | "drawing" | "controls" | "files" | "about" | "license">("general");
  const [trialNotice, setTrialNotice] = useState(false);
  const [license, setLicense] = useState<LicenseStatus | null>(null);
  const [tourForce, setTourForce] = useState(false);
  const [studyGate, setStudyGate] = useState<"wait" | "ask" | "off">("wait");
  const [route, setRoute] = useState<Route>({ view: "home" });
  const [moodleFloat, setMoodleFloat] = useState<{ path: string; name: string; preserve: boolean } | null>(null);
  const [moodleDock, setMoodleDock] = useState<{ path: string; n: number } | null>(null);
  const [tiles, setTiles] = useState<HomeTile[]>([]);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [searchOpen, setSearchOpen] = useState(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const [brief, setBrief] = useState<{
    notebookPath?: string;
    notebookName?: string;
    notePaths: string[];
    /** Opened from Study → Quiz me. */
    quiz?: QuizStart;
  } | null>(null);
  /** Study → Quiz me is open; `area` is the selection on the page when it opened. */
  const [quizSetup, setQuizSetup] = useState<{ area: NoteArea | null } | null>(null);
  const [quizResultsOpen, setQuizResultsOpen] = useState(false);
  const [ask, setAsk] = useState<{
    id: number;
    host: AskHost;
    /** Set when Brief picked the notes; otherwise the open note is attached. */
    briefPaths: string[] | null;
    question: string;
    send: boolean;
    /** A conversation to open, e.g. one started as a quick question. */
    url?: string | null;
  } | null>(null);
  const [calOpen, setCalOpen] = useState(false);
  const [calFloating, setCalFloating] = useState(() => calendarStartsFloating());
  const [nbOpen, setNbOpen] = useState(false);
  const [nbFloating, setNbFloating] = useState(() => calendarStartsFloating("notebook"));
  /* Calendar and Ask share the right side; opening one closes the other. */
  useEffect(() => {
    resumePodcasts();
  }, []);
  useEffect(() => {
    const onToggle = () =>
      setCalOpen((open) => {
        if (!open) {
          setAsk(null);
          setNbOpen(false);
        }
        return !open;
      });
    const onNb = () =>
      setNbOpen((open) => {
        if (!open) {
          setAsk(null);
          setCalOpen(false);
        }
        return !open;
      });
    const onNbOpen = () =>
      setNbOpen((open) => {
        if (!open) {
          setAsk(null);
          setCalOpen(false);
        }
        return true;
      });
    window.addEventListener("pl:calendar", onToggle);
    window.addEventListener("pl:notebook", onNb);
    window.addEventListener("pl:notebook-open", onNbOpen);
    return () => {
      window.removeEventListener("pl:calendar", onToggle);
      window.removeEventListener("pl:notebook", onNb);
      window.removeEventListener("pl:notebook-open", onNbOpen);
    };
  }, []);
  useEffect(() => {
    if (ask) {
      setCalOpen(false);
      setNbOpen(false);
    }
  }, [ask]);
  const calendarOn = settings?.calendar_enabled !== false;
  useEffect(() => {
    setCalendarAvailable(calendarOn);
    if (!calendarOn) setCalOpen(false);
  }, [calendarOn]);
  /* Each side pane remembers its own width; a new one starts at the Ask pane's. */
  const [paneW, setPaneW] = useState(() => {
    const read = (key: string, fallback: number) => clampAskWidth(Number(localStorage.getItem(key)) || fallback);
    const ask = read("pl.ask.width", ASK_DEFAULT_W);
    return { ask, calendar: read("pl.calendar.width", ask), notebook: read("pl.notebook.width", ask) };
  });
  const activePane: "ask" | "calendar" | "notebook" = ask ? "ask" : nbOpen ? "notebook" : "calendar";
  const askWidth = paneW[activePane];
  const setPaneWidth = (pane: "ask" | "calendar" | "notebook", w: number, done: boolean) => {
    setPaneW((cur) => ({ ...cur, [pane]: w }));
    if (done) localStorage.setItem(`pl.${pane}.width`, String(w));
  };
  const saveOpenNote = useRef<(() => Promise<void>) | null>(null);
  /** Open answer cards; each stays on its note until closed. */
  const [quicks, setQuicks] = useState<QuickSeed[]>([]);
  const [calcOpen, setCalcOpen] = useState(false);
  const [analyzeOpen, setAnalyzeOpen] = useState(false);
  const [changingAreaCardId, setChangingAreaCardId] = useState<number | null>(null);
  /** Key and mouse handlers stay mounted; they call whatever this was last render. */
  const toggleAnalyzeRef = useRef<() => void>(() => {});
  /** Outline of the area an Analyze answer is about; `askId` once that chat moved to the Ask pane. */
  const [analyzeMark, setAnalyzeMark] = useState<{ rect: AnalyzeRect; area: NoteArea | null; askId?: number } | null>(null);
  const [recovery, setRecovery] = useState<RecoveryItem[]>([]);
  useNoteSelection();
  const toastId = useRef(0);
  useEffect(() => {
    invoke("moodle_warm").catch(() => {});
  }, []);

  useEffect(() => {
    if (!CUSTOMER || license?.kind !== "trial" || license.days_left !== 5) return;
    if (localStorage.getItem("pl.trial5") === "1") return;
    setTrialNotice(true);
  }, [license]);

  const licenseRef = useRef(license);
  licenseRef.current = license;
  const premiumOff = () => {
    const lic = licenseRef.current;
    return CUSTOMER && (!!lic?.read_only || lic?.kind === "ended");
  };
  const openLicense = () => {
    setSettingsTab("license");
    setSettingsOpen(true);
  };

  useEffect(() => {
    if (!CUSTOMER) return;
    const onLicense = () => {
      api.licenseStatus().then(setLicense).catch(() => {});
    };
    window.addEventListener("paperlike-license", onLicense);
    return () => window.removeEventListener("paperlike-license", onLicense);
  }, []);
  const backStack = useRef<Route[]>([]);
  const forwardStack = useRef<Route[]>([]);
  const routeRef = useRef(route);
  const fullscreenRef = useRef(false);
  routeRef.current = route;

  const toast = useCallback((msg: string) => {
    const id = ++toastId.current;
    setToasts((t) => [...t, { id, msg }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), 3200);
  }, []);

  // Moodle downloads of the last 14 days, kept so Study can offer them as sources.
  useEffect(() => startMoodleLog(), []);

  // A note that has grown past what GitHub likes (50 MB), told once while sync is on.
  useEffect(() => {
    const off = listen<{ name: string; mb: number }>("git-big-note", ({ payload }) =>
      toast(`${payload.name} is ${payload.mb} MB. GitHub warns above 50 MB; consider splitting the note.`),
    );
    return () => {
      void off.then((f) => f());
    };
  }, [toast]);

  const openQuick = (seed: QuickSeed) => {
    if (premiumOff()) {
      toast(messages.premiumOff);
      openLicense();
      return;
    }
    setQuicks((cur) => (cur.some((q) => q.id === seed.id) ? cur : [...cur, seed].slice(-8)));
  };

  const openCalc = () => setCalcOpen((open) => !open);

  const openAnalyze = () => {
    if (premiumOff()) {
      toast(messages.premiumOff);
      openLicense();
      return;
    }
    setAnalyzeMark(null);
    setAnalyzeOpen(true);
  };
  toggleAnalyzeRef.current = () => {
    if (analyzeOpen || changingAreaCardId != null) {
      setAnalyzeOpen(false);
      setChangingAreaCardId(null);
      return;
    }
    openAnalyze();
  };

  const onAnalyzeCapture = (result: AnalyzeResult) => {
    setAnalyzeOpen(false);
    openQuick({
      id: Date.now(),
      question: result.action === "custom" ? "" : result.action,
      selection: "",
      imagePath: result.filePath,
      imagePaths: result.filePaths,
      areaMap: result.map,
      imagePreview: result.previewUrl,
      analyze: result.action === "custom" ? undefined : result.action,
      custom: result.action === "custom",
      anchor: result.rect,
      area: result.area ?? noteAreaAt(result.rect),
    });
  };

  // Cards draw their own outline. This one is for an answer continued in the Ask pane, while it is open.
  useEffect(() => {
    if (!analyzeMark) return;
    const inPane = analyzeMark.askId !== undefined && ask?.id === analyzeMark.askId;
    if (!inPane) setAnalyzeMark(null);
  }, [analyzeMark, ask]);

  type UpdateAnnouncement = { version: string; notes: string; date: string };
  const promptingRef = useRef(false);
  const trayRef = useRef(false);
  trayRef.current = !!settings?.tray;
  const updateOnExitRef = useRef(true);
  updateOnExitRef.current = settings?.update_on_exit !== false;
  type FetchedUpdate = {
    version: string;
    body?: string;
    date?: string;
    install: (options?: { restartAfterInstall?: boolean }) => Promise<void>;
  };
  const pendingUpdate = useRef<FetchedUpdate | null>(null);
  const prefetchRef = useRef<Promise<FetchedUpdate | null> | null>(null);
  const beginUpdateFetch = useCallback(() => {
    if (!updateOnExitRef.current) return Promise.resolve(null as FetchedUpdate | null);
    if (pendingUpdate.current) return Promise.resolve(pendingUpdate.current);
    if (prefetchRef.current) return prefetchRef.current;
    const job = (async (): Promise<FetchedUpdate | null> => {
      try {
        const { check } = await import("@tauri-apps/plugin-updater");
        const update = await check({ timeout: 30000 });
        if (!update) return null;
        // Window X must not hide to the tray once an update exists.
        await invoke("set_update_ready", { ready: true }).catch(() => {});
        await update.download();
        pendingUpdate.current = update;
        return update;
      } catch {
        prefetchRef.current = null;
        await invoke("set_update_ready", { ready: false }).catch(() => {});
        return null;
      }
    })();
    prefetchRef.current = job;
    return job;
  }, []);
  const [announcement, setAnnouncement] = useState<UpdateAnnouncement | null>(null);

  const navigate = useCallback((next: Route) => {
    setRoute((cur) => {
      if (routesEqual(cur, next)) return cur;
      backStack.current.push(cur);
      forwardStack.current = [];
      return next;
    });
  }, []);

  useEffect(() => {
    let alive = true;
    let unlisten: (() => void) | undefined;
    const drainPending = () => {
      void invoke<string | null>("take_pending_open")
        .then((path) => {
          if (alive && path) void routeLaunchPath(path, navigate);
        })
        .catch(() => {});
    };
    void listen<string[]>("open-file", (event) => {
      if (!alive || !Array.isArray(event.payload)) return;
      void routeLaunchArgv(event.payload, navigate);
    })
      .then((off) => {
        if (!alive) {
          off();
          return;
        }
        unlisten = off;
        drainPending();
      })
      .catch(() => {
        if (alive) drainPending();
      });
    return () => {
      alive = false;
      unlisten?.();
    };
  }, [navigate]);

  /** Update notePath on the current notebook entry without pushing history (first open / sync). */
  const replaceNotePath = useCallback((notePath: string) => {
    setRoute((cur) => {
      if (cur.view !== "notebook") return cur;
      if ((cur.notePath ?? "") === notePath) return cur;
      return { ...cur, notePath };
    });
  }, []);

  /** User opened another note in the same notebook → push history. */
  const pushNotePath = useCallback((notePath: string) => {
    setRoute((cur) => {
      if (cur.view !== "notebook") return cur;
      if ((cur.notePath ?? "") === notePath) return cur;
      backStack.current.push(cur);
      forwardStack.current = [];
      return { ...cur, notePath };
    });
  }, []);

  const goBack = useCallback(() => {
    const prev = backStack.current.pop();
    if (!prev) return;
    forwardStack.current.push(routeRef.current);
    setRoute(prev);
  }, []);

  const goForward = useCallback(() => {
    const next = forwardStack.current.pop();
    if (!next) return;
    backStack.current.push(routeRef.current);
    setRoute(next);
  }, []);

  useEffect(() => {
    api
      .getSettings()
      .then((s) => {
        setSettings(s);
        // Resolve the study gate immediately so the welcome tour is not stuck
        // behind studyGate === "wait" for a frame (or forever on a failed effect).
        setStudyGate(CUSTOMER && !s.study_prompted ? "ask" : "off");
        document.documentElement.dataset.theme = ["dark", "mix"].includes(s.theme)
          ? s.theme
          : "bright";
      })
      .catch((e) => {
        setStudyGate("off");
        toast(String(e));
      });
    api.getHomeTiles().then(setTiles).catch(console.error);
    api.listRecovery().then(setRecovery).catch(console.error);
    if (CUSTOMER) {
      // Local status first so create/edit is not blocked while the network refresh runs.
      api.licenseStatus().then(setLicense).catch(() => {});
      api.licenseRefresh(null).then(setLicense).catch(() => {});
    }
    const win = getCurrentWindow();
    let stop = false;
    api.getWindowState().then(async (s) => {
      if (stop || s.w < 200 || s.h < 200) return;
      if (s.maximized) await win.maximize();
      else {
        await win.setPosition(new PhysicalPosition(s.x, s.y));
        await win.setSize(new PhysicalSize(s.w, s.h));
      }
    }).catch(() => {});
    let timer = 0;
    const save = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(async () => {
        try {
          const pos = await win.outerPosition();
          const size = await win.outerSize();
          const maximized = await win.isMaximized();
          api.saveWindowState({ x: pos.x, y: pos.y, w: size.width, h: size.height, maximized });
        } catch { /* window may already be closing */ }
      }, 400);
    };
    const unMove = win.onMoved(save);
    const unResize = win.onResized(save);
    return () => {
      stop = true;
      window.clearTimeout(timer);
      unMove.then((f) => f());
      unResize.then((f) => f());
    };
  }, [toast]);

  const registerSave = useCallback((fn: (() => Promise<void>) | null) => {
    saveOpenNote.current = fn;
  }, []);

  const persistQuickCard = useRef<((card: SavedQuickCard | null, id: number) => void) | null>(null);
  const registerQuickPersist = useCallback((fn: ((card: SavedQuickCard | null, id: number) => void) | null) => {
    persistQuickCard.current = fn;
  }, []);
  const beforeQuickAsk = useCallback(() => saveOpenNote.current?.() ?? Promise.resolve(), []);
  const onQuickPinnedPersist = useCallback((card: SavedQuickCard | null, id: number) => {
    persistQuickCard.current?.(card, id);
  }, []);
  const onQuickCardsLoaded = useCallback((_notePath: string, cards: SavedQuickCard[]) => {
    if (!cards.length) return;
    void (async () => {
      for (const card of cards) {
        try {
          const seed = await seedFromSavedQuickCard(card);
          setQuicks((cur) => (cur.some((q) => q.id === seed.id) ? cur : [...cur, seed].slice(-8)));
        } catch {
          // A bad saved card must not block the note from opening.
        }
      }
    })();
  }, []);

  /** Open the chat beside the current note with the last-used host, or close it. */
  const toggleAsk = useCallback(() => {
    if (premiumOff()) {
      toast(messages.premiumOff);
      openLicense();
      return;
    }
    setAsk((cur) =>
      cur ? null : { id: Date.now(), host: lastHost(), briefPaths: null, question: "", send: false },
    );
  }, []);

  /** Ctrl+J (the "Study menu" control): show the Study menu, or close it. */
  const toggleStudy = useCallback(() => {
    if (premiumOff()) {
      toast(messages.premiumOff);
      openLicense();
      return;
    }
    openStudyMenu();
  }, []);

  useEffect(() => {
    let cancel = false;
    void invoke<UpdateAnnouncement | null>("take_update_announcement")
      .then((note) => {
        if (!cancel && note) setAnnouncement(note);
      })
      .catch(() => {});
    return () => {
      cancel = true;
    };
  }, []);

  useEffect(() => {
    if (settings?.update_on_exit === false) {
      prefetchRef.current = null;
      pendingUpdate.current = null;
      void invoke("set_update_ready", { ready: false }).catch(() => {});
      return;
    }
    if (settings) void beginUpdateFetch();
  }, [beginUpdateFetch, settings, settings?.update_on_exit]);

  useEffect(() => {
    const win = getCurrentWindow();
    const un = win.onCloseRequested(async (event) => {
      // This listener destroys the window when the handler returns, unless
      // preventDefault ran. Do that before any await. The note view has its
      // own close listener; if that one destroys first, install() never spawns
      // the installer and the process is simply gone.
      event.preventDefault();
      const quitting = await invoke<boolean>("is_force_quit").catch(() => false);
      quitStep(quitting ? "page: quitting" : "page: closing the window");
      if (promptingRef.current) return;
      await new Promise<void>((r) => window.setTimeout(r, 0));
      if ((window as Window & { __plCloseForDirty?: boolean }).__plCloseForDirty) {
        quitStep("page: the note saves first");
        return;
      }
      // Hide at once; show the tray while sync / update finish, then quit — or stay
      // in the tray when that setting is on and there is no update.
      await win.hide().catch(() => {});
      await invoke("show_exit_tray").catch(() => {});
      const stayInTray = trayRef.current && !quitting;
      let update: FetchedUpdate | null = null;
      if (updateOnExitRef.current) {
        quitStep("page: checking for an update");
        update = pendingUpdate.current;
        if (!update && prefetchRef.current) update = await prefetchRef.current;
        if (!update) {
          prefetchRef.current = null;
          update = await beginUpdateFetch();
        }
      }
      quitStep(update ? `page: update ${update.version} found; syncing` : "page: no update; syncing");
      await syncBeforeExit(async () => {});
      if (!update) {
        if (stayInTray) {
          quitCancel("Keep running in the tray is on");
          return;
        }
        quitStep("page: done");
        await invoke("exit_app").catch(() => {});
        await win.destroy().catch(() => {});
        return;
      }
      // An update must install and exit. Staying in the tray would leave the old
      // process running, so the next launch is that same instance.
      promptingRef.current = true;
      try {
        await invoke("record_update_note", {
          version: update.version,
          notes: update.body ?? "",
          date: update.date ?? new Date().toISOString(),
        }).catch(() => {});
        pendingUpdate.current = null;
        quitStep("page: installing the update");
        await update.install({ restartAfterInstall: false });
      } catch {
        /* still leave; a failed install must not sit in the tray */
      }
      await invoke("exit_app").catch(() => {});
      await win.destroy().catch(() => {});
    });
    return () => {
      void un.then((f) => f());
    };
  }, [beginUpdateFetch]);

  useEffect(() => {
    const onResize = () => setPaneW((cur) => ({ ask: clampAskWidth(cur.ask), calendar: clampAskWidth(cur.calendar), notebook: clampAskWidth(cur.notebook) }));
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  useEffect(() => {
    const onShortcuts = () => setShortcutsOpen(true);
    window.addEventListener("paperlike-open-shortcuts", onShortcuts);
    return () => window.removeEventListener("paperlike-open-shortcuts", onShortcuts);
  }, []);

  useEffect(() => {
    const win = getCurrentWindow();
    let dead = false;
    const sync = () => {
      void win.isFullscreen().then((v) => {
        if (!dead) fullscreenRef.current = v;
      }).catch(() => {});
    };
    sync();
    const un = win.onResized(sync);
    return () => {
      dead = true;
      void un.then((f) => f());
    };
  }, []);

  useEffect(() => {
    const typing = () => {
      const ae = document.activeElement as HTMLElement | null;
      return !!(
        ae &&
        (ae.tagName === "INPUT" ||
          ae.tagName === "TEXTAREA" ||
          ae.tagName === "SELECT" ||
          ae.isContentEditable)
      );
    };
    const applyFullscreen = (next: boolean) => {
      const win = getCurrentWindow();
      fullscreenRef.current = next;
      void win
        .setFullscreen(next)
        .then(() => win.isFullscreen())
        .then((v) => {
          fullscreenRef.current = v;
        })
        .catch(() => {
          fullscreenRef.current = !next;
        });
    };
    const onToggleFullscreen = () => applyFullscreen(!fullscreenRef.current);
    const onKey = (e: KeyboardEvent) => {
      // On a Mac ⌃⌘F belongs to View → Enter Full Screen; F11 works on both.
      if (e.key === "F11" && !e.repeat && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
        if (typing()) return;
        e.preventDefault();
        onToggleFullscreen();
        return;
      }
      if (
        e.key === "Escape" &&
        !e.repeat &&
        !e.ctrlKey &&
        !e.metaKey &&
        !e.altKey &&
        !e.shiftKey &&
        fullscreenRef.current &&
        !typing() &&
        !document.querySelector(".modal-backdrop, .menu, .popover, .math-pop")
      ) {
        e.preventDefault();
        e.stopImmediatePropagation();
        applyFullscreen(false);
        return;
      }
      if (
        e.key === "?" &&
        !e.ctrlKey &&
        !e.metaKey &&
        !e.altKey &&
        !e.shiftKey
      ) {
        const ae = document.activeElement as HTMLElement | null;
        if (
          ae &&
          (ae.tagName === "INPUT" ||
            ae.tagName === "TEXTAREA" ||
            ae.tagName === "SELECT" ||
            ae.isContentEditable)
        ) {
          return;
        }
        if (document.querySelector(".modal-backdrop")) return;
        e.preventDefault();
        setShortcutsOpen(true);
        return;
      }
      // Rebindable app actions (Settings, Controls). In a note, a note action on the same chord wins.
      if (isCapturing()) return;
      const chord = keyChord(e);
      if (document.querySelector(".notebook") && actionsFor(chord, ["note", "canvas"]).length) return;
      const act = actionsFor(chord, ["app"])[0];
      if (act === "searchAll") {
        e.preventDefault();
        setSearchOpen(true);
      } else if (act === "ask") {
        e.preventDefault();
        toggleStudy();
      } else if (act === "quickAsk") {
        e.preventDefault();
        if (premiumOff()) {
          toast(messages.premiumOff);
          openLicense();
          return;
        }
        focusQuickField();
      } else if (act === "analyze") {
        e.preventDefault();
        if (!e.repeat) toggleAnalyzeRef.current();
      } else if (act === "back") {
        e.preventDefault();
        goBack();
      } else if (act === "forward") {
        e.preventDefault();
        goForward();
      }
    };
    // The green button, View → Enter Full Screen and ⌃⌘F change it natively on a Mac.
    const syncFullscreen = () => {
      void getCurrentWindow()
        .isFullscreen()
        .then((v) => {
          fullscreenRef.current = v;
        })
        .catch(() => {});
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("paperlike-toggle-fullscreen", onToggleFullscreen);
    window.addEventListener("resize", syncFullscreen);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("paperlike-toggle-fullscreen", onToggleFullscreen);
      window.removeEventListener("resize", syncFullscreen);
    };
  }, [goBack, goForward, toggleStudy]);

  /* Extra mouse buttons (3 = back, 4 = forward, …): whatever app action they are bound to. */
  useEffect(() => {
    const block = (e: MouseEvent) => {
      if (e.button >= 3) e.preventDefault();
    };
    const onUp = (e: MouseEvent) => {
      const chord = mouseChord(e);
      if (!chord) return;
      e.preventDefault();
      if (isCapturing()) return;
      // In a note, a note action on the same button wins (undo / redo by default).
      if (document.querySelector(".notebook") && actionsFor(chord, ["note", "canvas"]).length) return;
      const act = actionsFor(chord, ["app"])[0];
      if (act === "back") goBack();
      else if (act === "forward") goForward();
      else if (act === "searchAll") setSearchOpen(true);
      else if (act === "ask") toggleStudy();
      else if (act === "quickAsk" && !premiumOff()) focusQuickField();
      else if (act === "analyze") toggleAnalyzeRef.current();
    };
    window.addEventListener("mousedown", block, true);
    window.addEventListener("mouseup", onUp, true);
    window.addEventListener("auxclick", block, true);
    return () => {
      window.removeEventListener("mousedown", block, true);
      window.removeEventListener("mouseup", onUp, true);
      window.removeEventListener("auxclick", block, true);
    };
  }, [goBack, goForward, toggleStudy]);

  const [homeReload, setHomeReload] = useState(0);
  const refreshTiles = () => {
    setHomeReload((n) => n + 1);
    return api.getHomeTiles().then(setTiles).catch(console.error);
  };

  useEffect(() => () => setStudyActions(null), []);

  // The docked pane's width on the page root too, so toasts and other floating things (which sit
  // outside .app-frame) can keep clear of its native page.
  const docked = !!ask || (calOpen && !calFloating) || (nbOpen && !nbFloating);
  useEffect(() => {
    document.documentElement.style.setProperty("--ask-w", docked ? `${askWidth}px` : "0px");
  }, [docked, askWidth]);

  if (!settings) {
    return <div className="empty-state">Loading Paperlike…</div>;
  }

  const openHit = (hit: SearchHit, query: string) => {
    setSearchOpen(false);
    if (hit.notebook_path) {
      navigate({ view: "notebook", path: hit.notebook_path, notePath: hit.note_path, find: query });
    } else {
      navigate({ view: "standalone", path: hit.note_path, find: query });
    }
    // A hit on a lecture PDF page: once the note has opened, bring that PDF into view.
    const key = hit.pdf_key;
    if (key) {
      let tries = 0;
      const show = () => {
        let done = false;
        window.dispatchEvent(new CustomEvent("pl:show-pdf", { detail: { key, done: (ok: boolean) => (done = ok) } }));
        if (!done && ++tries < 16) window.setTimeout(show, 250);
      };
      window.setTimeout(show, 250);
    }
  };

  const switchTo = (p: string, kind: "notebook" | "note") => {
    if (kind === "note") navigate({ view: "standalone", path: p });
    else navigate({ view: "notebook", path: p });
  };

  const openNotePath = route.view === "standalone" ? route.path : route.view === "notebook" ? route.notePath : undefined;
  const askNotes: AskNote[] = (ask?.briefPaths ?? (openNotePath ? [openNotePath] : [])).map((path) => ({
    path,
    title: titleFromPath(path),
  }));

  const openBriefAsk = (host: AskHost, notePaths: string[], question: string) => {
    if (premiumOff()) {
      toast(messages.premiumOff);
      openLicense();
      return;
    }
    setBrief(null);
    rememberHost(host);
    setAsk({ id: Date.now(), host, briefPaths: notePaths, question, send: true });
  };

  /** The note on screen, if any. */
  const currentNotePath = route.view === "standalone" ? route.path : route.view === "notebook" ? route.notePath : undefined;

  /** Brief (study sheet, formulas, explain), or a quiz, over the open notebook or note. */
  const openBrief = (quiz?: QuizStart, notePaths?: string[]) => {
    if (premiumOff()) {
      toast(messages.premiumOff);
      openLicense();
      return;
    }
    setBrief({
      notebookPath: route.view === "notebook" ? route.path : undefined,
      notebookName: route.view === "notebook" ? tiles.find((t) => t.path === route.path)?.name : undefined,
      notePaths: notePaths ?? (currentNotePath ? [currentNotePath] : []),
      quiz,
    });
  };

  const startQuiz = async (prefs: QuizPrefs, area: NoteArea | null) => {
    setQuizSetup(null);
    if (premiumOff()) {
      toast(messages.premiumOff);
      openLicense();
      return;
    }
    const base = { count: prefs.count, kind: prefs.kind };
    if (prefs.scope === "notes") {
      openBrief({ ...base, scope: "notes" });
      return;
    }
    if (prefs.scope === "note") {
      if (!currentNotePath) return;
      if (prefs.chat) {
        setBrief(null);
        setAsk({ id: Date.now(), host: lastHost(), briefPaths: [currentNotePath], question: chatQuizPrompt(base), send: true });
      } else {
        // Only this note: no notebook list, so nothing else is checked by accident.
        setBrief({ notePaths: [currentNotePath], quiz: { ...base, scope: "note", autoStart: true } });
      }
      return;
    }
    if (!area) return;
    toast("Drawing the selection…");
    let shot: Awaited<ReturnType<typeof renderNoteArea>> = null;
    try {
      shot = await renderNoteArea(area);
    } catch {
      shot = null;
    }
    if (!shot?.filePaths.length) {
      toast("The selection couldn't be drawn. Try This note instead.");
      return;
    }
    if (prefs.chat) {
      openQuick({
        id: Date.now(),
        question: chatQuizPrompt({ ...base, area: true }),
        selection: "",
        imagePath: shot.filePaths[0],
        imagePaths: shot.filePaths,
        areaMap: shot.map,
        imagePreview: shot.previewB64 ? `data:image/png;base64,${shot.previewB64}` : undefined,
        area,
      });
      return;
    }
    setBrief({
      notePaths: [],
      quiz: {
        ...base,
        scope: "area",
        images: shot.filePaths,
        areaNote: currentNotePath,
        areaTitle: openQuizNote()?.title,
        autoStart: true,
      },
    });
  };

  const openQuizSetup = () => {
    if (premiumOff()) {
      toast(messages.premiumOff);
      openLicense();
      return;
    }
    setQuizSetup({ area: currentNotePath ? selectedNoteArea() : null });
  };

  // What the Study menu's entries do (toolbar button, Ctrl+J, canvas right-click). A plain
  // assignment, not a hook: this runs below the early return for missing settings.
  {
    setStudyActions({
      askOpen: !!ask,
      onAskPane: toggleAsk,
      onQuiz: openQuizSetup,
      onBrief: () => openBrief(),
      onReview: () => setQuizResultsOpen(true),
    });
  }

  // Floating calendar is an overlay; only the docked pane reserves the right side.
  const sidePane = !!ask || (calOpen && !calFloating) || (nbOpen && !nbFloating);

  return (
    <>
      <div
        className={`app-frame ${sidePane ? "with-ask" : ""}`}
        style={{ ["--ask-w" as string]: sidePane ? `${askWidth}px` : "0px" }}
      >
      {route.view === "home" && announcement && announcement.notes.trim() && Number(String(announcement.version).split(".")[0]) >= 1 && (
        <aside className="update-card" role="status">
          <button
            type="button"
            className="btn icon update-card-close"
            title="Close"
            aria-label="Close"
            onClick={() => setAnnouncement(null)}
          >
            <IcClose size={15} />
          </button>
          <h3>{messages.updateInstalledTitle}</h3>
          <p className="update-card-version">{messages.updateInstalledVersion(announcement.version)}</p>
          {announcement.notes.trim() ? <p className="update-card-notes">{announcement.notes.trim()}</p> : null}
        </aside>
      )}
      {route.view === "home" && (
        <HomeView
          reloadKey={homeReload}
          studyOpen={nbOpen && !ask}
          onToast={toast}
          onOpenSearch={() => setSearchOpen(true)}
          onBlankNote={(paged) => {
            if (CUSTOMER && (license?.read_only || license?.kind === "ended")) {
              toast(messages.expiredBanner);
              openLicense();
              return;
            }
            api
              .createBlankNote(paged)
              .then((path) => {
                refreshTiles();
                navigate({ view: "standalone", path });
              })
              .catch((e) => {
                toast(String(e));
                if (String(e).toLowerCase().includes("trial")) {
                  api.licenseStatus().then(setLicense).catch(() => {});
                  openLicense();
                }
              });
          }}
          onQuickNote={() => {
            if (CUSTOMER && (license?.read_only || license?.kind === "ended")) {
              toast(messages.expiredBanner);
              openLicense();
              return;
            }
            api
              .createScratchNote()
              .then((path) => navigate({ view: "standalone", path }))
              .catch((e) => {
                toast(String(e));
                if (String(e).toLowerCase().includes("trial")) {
                  api.licenseStatus().then(setLicense).catch(() => {});
                  openLicense();
                }
              });
          }}
          onQuickAsk={openQuick}
          onCalc={openCalc}
          onAnalyze={openAnalyze}
          onOpenNotebook={(path) => {
            refreshTiles();
            navigate({ view: "notebook", path });
          }}
          onOpenNote={(path, notePath) => {
            refreshTiles();
            navigate({ view: "notebook", path, notePath });
          }}
          onExportNotebook={(path) => navigate({ view: "notebook", path, exportAll: true })}
          onOpenStandalone={(path) => {
            refreshTiles();
            navigate({ view: "standalone", path });
          }}
          onOpenSettings={() => {
            setSettingsTab("general");
            setSettingsOpen(true);
          }}
          expired={CUSTOMER && (!!license?.read_only || license?.kind === "ended")}
          trialDays={CUSTOMER && license?.kind === "trial" ? license.days_left : null}
          onOpenLicense={() => {
            setSettingsTab("license");
            setSettingsOpen(true);
          }}
          moodleOnHome={settings?.moodle_enabled !== false}
          onOpenMoodle={() => {
            if (premiumOff()) {
              toast(messages.premiumOff);
              openLicense();
              return;
            }
            setMoodleFloat({ path: "", name: "Moodle", preserve: false });
          }}
          onOpenCourseMoodle={(path, name) => {
            if (premiumOff()) {
              toast(messages.premiumOff);
              openLicense();
              return;
            }
            setMoodleFloat({ path, name: name.trim() || "Moodle", preserve: false });
          }}
        />
      )}
      {route.view !== "home" && (
        <NotebookView
          expired={CUSTOMER && (!!license?.read_only || license?.kind === "ended")}
          key={route.path}
          mode={route.view === "notebook" ? "notebook" : "standalone"}
          path={route.path}
          settings={settings}
          onSettings={setSettings}
          onHome={() => {
            refreshTiles();
            navigate({ view: "home" });
          }}
          onScratchKept={(newPath, notebookDir) => {
            refreshTiles();
            if (notebookDir) navigate({ view: "notebook", path: notebookDir, notePath: newPath });
            else setRoute((cur) => (cur.view === "standalone" ? { ...cur, path: newPath } : cur));
          }}
          onNoteConverted={(newPath) => {
            refreshTiles();
            setRoute((cur) => {
              if (cur.view === "standalone") return { ...cur, path: newPath };
              if (cur.view === "notebook") return { ...cur, notePath: newPath };
              return cur;
            });
          }}
          homeTiles={tiles}
          onSwitch={switchTo}
          onToast={toast}
          activeNotePath={route.view === "notebook" ? route.notePath : undefined}
          onNoteOpened={replaceNotePath}
          onNoteUserOpen={pushNotePath}
          initialFind={route.find}
          initialExport={route.view === "notebook" && !!route.exportAll}
          onQuickAsk={openQuick}
          onCalc={openCalc}
          onAnalyze={openAnalyze}
          onRegisterSave={registerSave}
          onQuickCardsLoaded={onQuickCardsLoaded}
          onRegisterQuickPersist={registerQuickPersist}
          onOpenSettings={() => {
            setSettingsTab("general");
            setSettingsOpen(true);
          }}
          moodleHeld={moodleFloat != null}
          moodleDock={moodleDock}
          onFloatMoodle={(name, preserve) => {
            if (premiumOff()) {
              toast(messages.premiumOff);
              openLicense();
              return;
            }
            if (route.view !== "notebook") return;
            setMoodleFloat({ path: route.path, name: name.trim() || "Moodle", preserve });
          }}
        />
      )}
      <StudyMenu />
      {quizSetup && (
        <QuizSetupDialog
          hasNote={!!currentNotePath}
          hasArea={!!quizSetup.area}
          onClose={() => setQuizSetup(null)}
          onStart={(prefs) => void startQuiz(prefs, quizSetup.area)}
        />
      )}
      {quizResultsOpen && <QuizResultsDialog onClose={() => setQuizResultsOpen(false)} />}
      {brief && (
        <BriefView
          key={brief.quiz ? `quiz-${brief.quiz.scope}-${brief.notePaths.join("|")}-${brief.quiz.images?.join("|") ?? ""}` : "brief"}
          notebookPath={brief.notebookPath}
          notebookName={brief.notebookName}
          initialPaths={brief.notePaths}
          quiz={brief.quiz}
          onClose={() => setBrief(null)}
          onToast={toast}
          onOpenNote={(path, nb) => {
            refreshTiles();
            setBrief(null);
            if (nb) navigate({ view: "notebook", path: nb, notePath: path });
            else navigate({ view: "standalone", path });
          }}
          onAskHere={openBriefAsk}
        />
      )}
      {quicks.map((quick) => (
        <QuickAskCard
          key={quick.id}
          seed={quick}
          stack={quick.anchor ? 0 : quicks.filter((q) => !q.anchor).indexOf(quick)}
          initialHost={lastHost()}
          notePath={openNotePath}
          noteTitle={openNotePath ? titleFromPath(openNotePath) : undefined}
          beforeAsk={beforeQuickAsk}
          onHost={rememberHost}
          onPinnedPersist={onQuickPinnedPersist}
          onChangeArea={() => setChangingAreaCardId(quick.id)}
          onOpenPanel={(host, question, url) => {
            const id = Date.now();
            setQuicks((cur) => cur.filter((q) => q.id !== quick.id));
            rememberHost(host);
            setAsk({ id, host, briefPaths: null, question: url ? "" : question, send: false, url });
            setAnalyzeMark(quick.anchor ? { rect: quick.anchor, area: quick.area ?? null, askId: id } : null);
          }}
          onClose={() => {
            persistQuickCard.current?.(null, quick.id);
            setQuicks((cur) => cur.filter((q) => q.id !== quick.id));
          }}
        />
      ))}
      {calcOpen && <Calculator onClose={() => setCalcOpen(false)} />}
      {analyzeMark && (
        <AnalyzeMark rect={analyzeMark.rect} area={analyzeMark.area} />
      )}
      {analyzeOpen && (
        <AnalyzeOverlay onCancel={() => setAnalyzeOpen(false)} onCapture={onAnalyzeCapture} />
      )}
      {changingAreaCardId !== null && (
        <AnalyzeOverlay
          mode="selectArea"
          onCancel={() => setChangingAreaCardId(null)}
          onSelectArea={(rect, area) => {
            const nextArea = area ?? noteAreaAt(rect);
            setQuicks((cur) =>
              cur.map((q) => (q.id === changingAreaCardId ? { ...q, anchor: rect, area: nextArea } : q))
            );
            setChangingAreaCardId(null);
          }}
        />
      )}
      </div>
      {ask && (
        <AskPane
          key={ask.id}
          host={ask.host}
          notes={askNotes}
          fromBrief={!!ask.briefPaths}
          initialQuestion={ask.question}
          sendOnOpen={ask.send}
          startUrl={ask.url ?? undefined}
          width={askWidth}
          beforeSend={() => saveOpenNote.current?.() ?? Promise.resolve()}
          onWidth={(w, done) => setPaneWidth("ask", w, done)}
          onHost={(host) => {
            rememberHost(host);
            setAsk({ ...ask, host });
          }}
          onClose={() => setAsk(null)}
        />
      )}
      {calOpen && !ask && (
        <CalendarPane
          width={askWidth}
          floating={calFloating}
          onFloating={setCalFloating}
          onWidth={(w, done) => setPaneWidth("calendar", w, done)}
          onClose={() => setCalOpen(false)}
        />
      )}
      {nbOpen && !ask && (
        <CalendarPane
          host="notebook"
          width={askWidth}
          floating={nbFloating}
          onFloating={setNbFloating}
          onWidth={(w, done) => setPaneWidth("notebook", w, done)}
          onClose={() => setNbOpen(false)}
        />
      )}
      {recovery.length > 0 && (
        <RecoveryDialog
          items={recovery}
          onDone={(key) => setRecovery((r) => r.filter((x) => x.key !== key))}
          onOpen={(path, notebook) => {
            refreshTiles();
            if (notebook) navigate({ view: "notebook", path: notebook, notePath: path });
            else navigate({ view: "standalone", path });
          }}
          onToast={toast}
          onLater={() => setRecovery([])}
        />
      )}
      {searchOpen && <GlobalSearchModal onClose={() => setSearchOpen(false)} onOpen={openHit} />}
      {shortcutsOpen && <ShortcutsSheet onClose={() => setShortcutsOpen(false)} />}
      {settingsOpen && settings && (
        <SettingsDialog
          settings={settings}
          initialTab={settingsTab}
          onChange={setSettings}
          onClose={() => setSettingsOpen(false)}
          license={license}
          onToast={toast}
          onReplayTour={CUSTOMER ? () => { setSettingsOpen(false); navigate({ view: "home" }); setTourForce(true); } : undefined}
          onStudyHome={() => {
            setSettingsOpen(false);
            refreshTiles();
            navigate({ view: "home" });
          }}
        />
      )}
      {studyGate === "ask" && settings && (
        <StudySetup
          settings={settings}
          onChange={setSettings}
          onClose={() => setStudyGate("off")}
          onOpenHome={() => {
            setStudyGate("off");
            refreshTiles();
            navigate({ view: "home" });
          }}
        />
      )}
      <FeedbackDock showButton={route.view === "home"} />
      <GitSyncDock
        onOpenSettings={() => {
          setSettingsTab("files");
          setSettingsOpen(true);
        }}
        onOpenNote={(p) => void routeLaunchPath(p, navigate)}
      />
      {CUSTOMER && trialNotice && (
        <div className="trial-notice" role="status">
          <button
            type="button"
            className="trial-notice-body"
            onClick={() => {
              localStorage.setItem("pl.trial5", "1");
              setTrialNotice(false);
              openLicense();
            }}
          >
            {messages.trialNotice}
          </button>
          <button
            type="button"
            className="btn icon"
            aria-label="Dismiss"
            onClick={() => {
              localStorage.setItem("pl.trial5", "1");
              setTrialNotice(false);
            }}
          >
            <IcClose size={14} />
          </button>
        </div>
      )}
      {CUSTOMER && route.view === "home" && license && (
        <>
          <TrialCorner status={license} onOpen={openLicense} />
        </>
      )}
      {CUSTOMER && settings && studyGate === "off" && (tourForce || !settings.welcome_dismissed) && (
        <WelcomeTour
          settings={settings}
          onChange={setSettings}
          force={tourForce}
          view={route.view}
          onDone={() => setTourForce(false)}
        />
      )}
      {moodleFloat && (
        <MoodleFloat
          key={moodleFloat.path}
          notebookPath={moodleFloat.path}
          notebookName={moodleFloat.name}
          preservePage={moodleFloat.preserve}
          onClose={() => setMoodleFloat(null)}
          onDock={() => {
            if (!moodleFloat) return;
            holdMoodleWebview();
            const { path } = moodleFloat;
            setMoodleFloat(null);
            setMoodleDock({ path, n: Date.now() });
            navigate({ view: "notebook", path });
          }}
          onToast={toast}
        />
      )}
      <div className="toast-stack">
        {toasts.map((t) => (
          <div key={t.id} className="toast">
            {t.msg}
          </div>
        ))}
      </div>
    </>
  );
}

/** Startup offer for notes whose edits never reached the file. */
function RecoveryDialog({
  items,
  onDone,
  onOpen,
  onToast,
  onLater,
}: {
  items: RecoveryItem[];
  onDone: (key: string) => void;
  onOpen: (path: string, notebook: string | null) => void;
  onToast: (msg: string) => void;
  onLater: () => void;
}) {
  const [busy, setBusy] = useState<string | null>(null);
  const recover = async (it: RecoveryItem) => {
    setBusy(it.key);
    try {
      const r = await api.recoverNote(it.key);
      onDone(it.key);
      onToast(r.path === it.path ? `Recovered ${it.title}` : `Recovered ${it.title} to ${r.path}`);
      if (items.length === 1) onOpen(r.path, r.notebook);
    } catch (e) {
      onToast(`Could not recover ${it.title}: ${e}`);
    } finally {
      setBusy(null);
    }
  };
  const discard = async (it: RecoveryItem) => {
    await api.discardRecovery(it.key).catch(() => {});
    onDone(it.key);
  };
  return (
    <Modal
      title={items.length === 1 ? "Recover an unsaved note?" : `Recover ${items.length} unsaved notes?`}
      onClose={onLater}
      actions={
        <button className="btn outline" onClick={onLater}>
          Decide later
        </button>
      }
    >
      <p className="muted" style={{ marginTop: 0 }}>
        Paperlike closed before these edits were saved. Recover writes them into the note; the version on disk
        stays in the backups folder.
      </p>
      <div className="recovery-list">
        {items.map((it) => (
          <div key={it.key} className="recovery-row">
            <div className="recovery-text">
              <div className="recovery-title">{it.title || "Untitled note"}</div>
              <div className="recovery-meta" title={it.path}>
                {huDateTime(it.written)} ·{" "}
                {it.exists
                  ? it.path
                  : it.folder
                    ? `${it.path} (deleted since; Recover brings it back)`
                    : "its folder is gone; Recover puts it in your Paperlike Recovered folder"}
              </div>
            </div>
            <button className="btn outline" disabled={busy === it.key} onClick={() => discard(it)}>
              Discard
            </button>
            <button className="btn primary" disabled={busy === it.key} onClick={() => recover(it)}>
              Recover
            </button>
          </div>
        ))}
      </div>
    </Modal>
  );
}
