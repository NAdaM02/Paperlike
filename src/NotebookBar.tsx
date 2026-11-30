import { listen } from "@tauri-apps/api/event";
import { moodleDownloads, type MoodleFile } from "./moodleLog";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api, newId, TextObject } from "./api";
import { markdownBlocks } from "./mdBlocks";
import { askInBackground, defaultHost } from "./chat";
import { selectedNoteArea } from "./canvasAnchor";
import { watchGemini } from "./gnbWatch";
import { track, update, finish, fail, activityExists } from "./activity";
import { renderNoteArea } from "./noteRender";
import { currentNoteSelection } from "./QuickAsk";
import { openQuizNote, recordQuiz } from "./quizHistory";
import { audioTitles, followPodcast, forgetPodcast, rememberPodcast } from "./podcast";
import { currentLanguage, languages, setCurrentLanguage, studyPrompt, StudyIntent } from "./prompts";
import { courseCardsPrompt, parseCards, parseReview, QuizCard, QuizReport } from "./quiz";
import { QuizDesk } from "./QuizDesk";
import { Modal } from "./ui";
import { IcChevron, IcExplain, IcFolder, IcHeadphones, IcLink, IcPin, IcPlus, IcSolve } from "./icons";

/** What Study asks about: the selected text, or the selected handwriting read out by the AI. */
async function lookingAt(): Promise<string> {
  const text = currentNoteSelection();
  if (text) return text;
  const area = selectedNoteArea();
  if (!area) return "";
  const shot = await renderNoteArea(area);
  if (!shot?.filePaths.length) return "";
  const r = await askInBackground({
    host: defaultHost(),
    fresh: true,
    text: "Transcribe what is written or drawn in the picture as Markdown, with formulas as LaTeX. Reply with the transcription only.",
    filePaths: shot.filePaths,
    onText: () => {},
  });
  return r.text;
}

/** The folder a note is in is the course. */
function courseOf(path: string | undefined): string | undefined {
  const parts = (path ?? "").split(/[\\/]/).filter(Boolean);
  return parts.length > 1 ? parts[parts.length - 2] : undefined;
}

type AudioItem = { label: string; checked: boolean; k: number };
type AudioGroup = { kind: string; index: number; label: string; items?: AudioItem[]; value?: string };

const OPTS = "pl.gnb.audio";

function savedAudio(): Record<string, string> {
  try {
    const v = JSON.parse(localStorage.getItem(OPTS) || "{}") as Record<string, string>;
    return v && typeof v === "object" ? v : {};
  } catch {
    return {};
  }
}

function rememberAudio(label: string, value: string) {
  const all = savedAudio();
  all[label] = value;
  localStorage.setItem(OPTS, JSON.stringify(all));
}

const ID = "study-notebook";

/** "3 sent, 1 replaced", "Nothing new", "Stopped after 2". */
function sentLine(r: { uploaded: number; replaced: number; cancelled?: boolean }): string {
  const n = `${r.uploaded} sent${r.replaced ? `, ${r.replaced} replaced` : ""}`;
  if (r.cancelled) return r.uploaded ? `Stopped. ${n}` : "Stopped";
  return r.uploaded ? n : "Nothing new";
}
const ASK = "pl:study-ask";

/** Set by a right-click before the pane has mounted, then consumed on open. */
let pendingIntent: StudyIntent | null = null;
/** The selection as it was when the menu item was clicked. Opening the pane clears it. */
let pendingLook: string | null = null;

/** Open the course notebook and ask about the current selection. */
export function requestStudy(intent: StudyIntent, looking?: string) {
  pendingIntent = intent;
  pendingLook = looking ?? currentNoteSelection();
  window.dispatchEvent(new Event("pl:notebook-open"));
  window.dispatchEvent(new Event(ASK));
}

/** A short line for the Audio Overview box, not the whole study prompt. */
function podcastFocus(course: string | undefined, looking: string, words: string, language: string | null): string {
  return [language ? `In ${language}.` : "", words, looking ? `About: ${looking.slice(0, 280)}` : "", course ? `Course: ${course}` : ""]
    .filter(Boolean)
    .join(" ");
}

/** One thin row above Google's page: send the notes, ask the course, put an answer on the page. */
export function NotebookBar({ onNote }: { onNote: (text: string) => void }) {
  const [mode, setMode] = useState<StudyIntent | null>(null);
  const [words, setWords] = useState("");
  const [busy, setBusy] = useState(false);
  const [sheet, setSheet] = useState<AudioGroup[] | "page" | null>(null);
  const [existing, setExisting] = useState<string[]>([]);
  const [menu, setMenu] = useState<{ index: number; items: { k: number; label: string }[] } | null>(null);
  const [lang, setLang] = useState(currentLanguage());
  const [more, setMore] = useState(false);
  const moreBtn = useRef<HTMLButtonElement>(null);
  const [deck, setDeck] = useState<QuizCard[] | null>(null);
  const [report, setReport] = useState<QuizReport | null>(null);
  const [grading, setGrading] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => void (alive.current = false);
  }, []);
  useEffect(() => {
    if (mode) input.current?.focus();
  }, [mode]);

  const note = openQuizNote();
  const failWith = (e: unknown) => {
    const msg = e instanceof Error ? e.message : String(e);
    // The log keeps the reason and where the pane was; Details opens it.
    const logged = api.gnbLog(msg).catch(() => "");
    fail(ID, msg, () => void logged.then((p) => p && api.revealPath(p)));
    onNote(msg);
  };

  const addNotes = async () => {
    if (!note) return onNote("Open a saved note first.");
    setBusy(true);
    track(ID, { kind: "ai", title: "Gemini Notebook · adding notes", cancel: () => void api.gnbCancel() });
    try {
      const r = await api.gnbAddNotes([note.path]);
      finish(ID, { detail: sentLine(r) });
      onNote(r.notice ?? sentLine(r));
    } catch (e) {
      failWith(e);
    }
    setBusy(false);
  };

  const ask = async (intent: StudyIntent) => {
    setBusy(true);
    setMode(null);
    track(ID, { kind: "ai", title: "Gemini Notebook · working" });
    try {
      const before = (await api.gnbReply()).count;
      const snapped = pendingLook;
      pendingLook = null;
      const looking = intent === "practice" ? "" : snapped?.trim() ? snapped : await lookingAt();
      await api.gnbAsk(studyPrompt(intent, { course: courseOf(note?.path), looking, words: words.trim(), language: lang }));
      setWords("");
      update(ID, { title: "Gemini Notebook · answering" });
      await waitAnswer(before);
      finish(ID, { detail: "Answered" });
      onNote("Answered. To note puts it on the page.");
    } catch (e) {
      failWith(e);
    }
    if (alive.current) setBusy(false);
  };

  const toNote = async () => {
    try {
      const md = await api.gnbLastAnswer();
      window.dispatchEvent(new CustomEvent("pl:insert-markdown", { detail: md }));
      onNote("Put on the page.");
    } catch (e) {
      failWith(e);
    }
  };

  const askRef = useRef(ask);
  askRef.current = ask;

  useEffect(() => {
    const go = () => {
      const intent = pendingIntent;
      if (!intent || intent === "podcast") return;
      pendingIntent = null;
      void (async () => {
        // The pane may still be opening, and a saved notebook may still be loading.
        for (let i = 0; i < 20; i++) {
          const s = await api.gnbState().catch(() => null);
          if (s?.open && (s.id || i > 12)) break;
          await new Promise((r) => setTimeout(r, 300));
        }
        await askRef.current(intent);
      })();
    };
    window.addEventListener(ASK, go);
    go();
    return () => window.removeEventListener(ASK, go);
  }, []);

  // A long send says where it is, so it never looks stuck.
  useEffect(() => {
    const off = listen<{ done: number; total: number; name: string }>("gnb-progress", ({ payload }) => {
      if (!activityExists(ID) || !payload.total) return;
      const at = Math.min(payload.done + 1, payload.total);
      update(ID, {
        detail: payload.total > 1 ? `${at} / ${payload.total}${payload.name ? ` · ${payload.name}` : ""}` : payload.name,
        progress: payload.done / payload.total,
      });
    });
    return () => {
      void off.then((f) => f());
    };
  }, []);

  // Keep the saved Gemini notebook and position for this course in step with the pane, and go back to it.
  useEffect(() => watchGemini(() => openQuizNote()?.path, (t) => alive.current && onNote(t)), []);

  /** The other notebook of this course (Lectures and Exercises), offered when Link is pressed. */
  const [sibling, setSibling] = useState<{ name: string; path: string; linked: boolean } | null>(null);
  const [alsoSibling, setAlsoSibling] = useState(true);
  /** Whether this course notebook has its Gemini notebook saved. */
  const [linked, setLinked] = useState(false);
  const [linkTick, setLinkTick] = useState(0);
  useEffect(() => {
    let off = false;
    if (!note?.path) return;
    void api.gnbSibling(note.path).then((s) => !off && setSibling(s)).catch(() => {});
    void api.gnbLinked(note.path).then((l) => !off && setLinked(!!l.url)).catch(() => {});
    return () => {
      off = true;
    };
  }, [note?.path, linkTick]);

  const remember = async () => {
    if (!note) return onNote("Open a saved note first.");
    try {
      const r = await api.gnbRemember(note.path, !!sibling && alsoSibling);
      if (sibling && alsoSibling) setSibling({ ...sibling, linked: true });
      setLinkTick((n) => n + 1);
      onNote(r.title ? `Linked “${r.title}”${sibling && alsoSibling ? ` and ${sibling.name}` : ""}.` : "Linked.");
    } catch (e) {
      failWith(e);
    }
  };

  const notebookDir = (notePath: string) => notePath.replace(/[\\/][^\\/]+$/, "");

  const openListen = async () => {
    if (!note) return onNote("Open a saved note first.");
    setBusy(true);
    setMode(null);
    setMenu(null);
    setExisting([]);
    const ready = await api.gnbAudioReady().catch(() => [] as string[]);
    if (alive.current) setExisting(ready);
    try {
      const r = await api.gnbAudioOptions();
      const groups = r.groups ?? [];
      const saved = savedAudio();
      for (const g of groups) {
        const want = saved[g.label];
        const item = g.items?.find((it) => it.label === want);
        if (item && !item.checked && (g.kind === "radio" || g.kind === "toggle")) {
          await api.gnbAudioSet(g.kind, g.index, item.k).catch(() => {});
          for (const it of g.items ?? []) it.checked = it.k === item.k;
        }
      }
      setSheet(groups);
    } catch {
      setSheet("page");
    }
    if (alive.current) setBusy(false);
  };

  const makePodcast = async () => {
    setBusy(true);
    track(ID, { kind: "ai", title: "Gemini Notebook · podcast" });
    try {
      const looking = await lookingAt();
      const focus = podcastFocus(courseOf(note?.path), looking, words.trim(), lang);
      setWords("");
      if (!note?.path) throw new Error("Open a saved note first.");
      const known = await audioTitles();
      const where = await api.gnbState().catch(() => null);
      const id = /\/notebook\/([\w-]+)/.exec(where?.url ?? "")?.[1];
      const url = id ? `https://notebook.google.com/notebook/${id}` : undefined;
      const job = rememberPodcast({ notePath: note.path, course: courseOf(note.path) ?? "", known, url });
      try {
        if (sheet === "page") await api.gnbListen(focus);
        else await api.gnbAudioGenerate(focus);
      } catch (e) {
        forgetPodcast(job.id);
        throw e;
      }
      followPodcast(job);
      setSheet(null);
      setMenu(null);
      finish(ID, { detail: "Generating" });
      onNote("Audio Overview is generating. It is added to the note when it is done.");
    } catch (e) {
      failWith(e);
    }
    if (alive.current) setBusy(false);
  };

  const linkOverview = async (title: string) => {
    if (!note?.path) return onNote("Open a saved note first.");
    const where = await api.gnbState().catch(() => null);
    const id = /\/notebook\/([\w-]+)/.exec(where?.url ?? "")?.[1];
    const url = id ? `https://notebook.google.com/notebook/${id}` : undefined;
    const job = rememberPodcast({ notePath: note.path, course: courseOf(note.path) ?? "", known: [], url, title });
    followPodcast(job);
    setSheet(null);
    setMenu(null);
    setExisting([]);
    onNote(`Adding “${title}” to the note.`);
  };

  const pickOption = async (g: AudioGroup, item: AudioItem) => {
    try {
      await api.gnbAudioSet(g.kind, g.index, item.k);
      rememberAudio(g.label, item.label);
      setSheet((cur) =>
        cur === "page" || !cur
          ? cur
          : cur.map((row) =>
              row.kind === g.kind && row.index === g.index
                ? { ...row, items: row.items?.map((it) => ({ ...it, checked: it.k === item.k })) }
                : row,
            ),
      );
    } catch (e) {
      failWith(e);
    }
  };

  const openMenu = async (g: AudioGroup) => {
    try {
      const items = await api.gnbAudioMenu(g.index);
      setMenu({ index: g.index, items });
    } catch (e) {
      failWith(e);
    }
  };

  const pickMenu = async (g: AudioGroup, item: { k: number; label: string }) => {
    try {
      await api.gnbAudioPick(item.k);
      rememberAudio(g.label, item.label);
      setMenu(null);
      setSheet((cur) =>
        cur === "page" || !cur
          ? cur
          : cur.map((row) => (row.kind === g.kind && row.index === g.index ? { ...row, value: item.label } : row)),
      );
    } catch (e) {
      failWith(e);
    }
  };

  const saveMethod = async () => {
    if (!note) return onNote("Open a saved note first.");
    setBusy(true);
    try {
      const md = await api.gnbLastAnswer();
      const title = words.trim() || "Method";
      const nb = await api.openNotebook(notebookDir(note.path));
      const existing = nb.notes.find((n) => (n.display_title || n.title).trim().toLowerCase() === "methods");
      let path = existing?.path;
      if (!path) {
        const made = await api.createNote(nb.path);
        path = await api.renameNote(made.path, "Methods");
      }
      const loaded = await api.loadNote(path);
      const objects = loaded.doc.canvas.objects;
      const y = objects.reduce((m, o) => Math.max(m, o.y + 220), 40);
      const z = objects.reduce((m, o) => Math.max(m, o.z), 0) + 1;
      const box: TextObject = {
        type: "text",
        id: newId("t"),
        x: 72,
        y,
        z,
        width: 640,
        blocks: markdownBlocks(`# ${title}\n\n${md}`),
      };
      loaded.doc.canvas.objects = [...objects, box];
      await api.saveNote(loaded);
      onNote("Saved in Methods.");
    } catch (e) {
      failWith(e);
    }
    if (alive.current) setBusy(false);
  };

  /** Moodle downloads offered as sources, with which are in the notebook already. */
  const [sources, setSources] = useState<{ files: MoodleFile[]; added: Set<string> } | null>(null);
  const openSources = async () => {
    setMore(false);
    const files = moodleDownloads();
    const added = new Set(await api.gnbAdded(files.map((f) => f.key)).catch(() => [] as string[]));
    setSources({ files, added });
  };
  const addSources = async (items: MoodleFile[]) => {
    if (!items.length) return;
    setBusy(true);
    track(ID, { kind: "ai", title: "Gemini Notebook · adding sources", cancel: () => void api.gnbCancel() });
    try {
      const r = await api.gnbAddMedia(items.map((f) => ({ key: f.key, name: f.name })));
      finish(ID, { detail: sentLine(r) });
      onNote(r.notice ?? sentLine(r));
      const added = new Set(await api.gnbAdded(moodleDownloads().map((f) => f.key)).catch(() => [] as string[]));
      setSources({ files: moodleDownloads(), added });
    } catch (e) {
      failWith(e);
    }
    if (alive.current) setBusy(false);
  };

  const addCourse = async () => {
    if (!note) return onNote("Open a saved note first.");
    setBusy(true);
    track(ID, { kind: "ai", title: "Gemini Notebook · adding the course", cancel: () => void api.gnbCancel() });
    try {
      const nb = await api.openNotebook(notebookDir(note.path));
      const mine = [...nb.notes];
      // Lectures and Exercises of one course go in together: when they are linked to this Gemini
      // notebook, or when "also <the other notebook>" is ticked (which links them now).
      if (sibling && (sibling.linked || alsoSibling)) {
        if (!sibling.linked) {
          await api.gnbRemember(note.path, true);
          setSibling({ ...sibling, linked: true });
          setLinkTick((n) => n + 1);
        }
        mine.push(...(await api.openNotebook(sibling.path)).notes);
      }
      const notes = mine.sort((a, b) => (a.created < b.created ? 1 : -1));
      const cap = 50;
      const take = notes.slice(0, cap);
      const r = await api.gnbAddNotes(take.map((n) => n.path));
      const tail = notes.length > cap ? ` Newest ${cap} of ${notes.length}.` : "";
      finish(ID, { detail: sentLine(r) });
      onNote(`${r.notice ?? sentLine(r)}${tail}`);
    } catch (e) {
      failWith(e);
    }
    if (alive.current) setBusy(false);
  };

  const waitAnswer = async (before: number) => {
    const end = Date.now() + 240_000;
    for (;;) {
      await new Promise((r) => setTimeout(r, 1500));
      const s = await api.gnbReply();
      if (s.count > before && s.done && !s.busy) return;
      if (Date.now() > end) throw new Error("Gemini Notebook is taking too long.");
    }
  };

  const showSource = async () => {
    setBusy(true);
    try {
      const title = await api.gnbShowSource();
      const found = await new Promise<boolean>((resolve) => {
        const giveUp = window.setTimeout(() => resolve(false), 400);
        window.dispatchEvent(new CustomEvent("pl:show-cited", { detail: { title, done: (ok: boolean) => { window.clearTimeout(giveUp); resolve(ok); } } }));
      });
      onNote(found ? "Showing that PDF." : "That PDF isn't in this note.");
    } catch (e) {
      onNote(e instanceof Error ? e.message : String(e));
    }
    if (alive.current) setBusy(false);
  };

  const makeCards = async () => {
    setBusy(true);
    setDeck(null);
    setReport(null);
    track(ID, { kind: "ai", title: "Gemini Notebook · cards" });
    try {
      const before = (await api.gnbReply()).count;
      await api.gnbAsk(courseCardsPrompt(8, lang));
      await waitAnswer(before);
      const parsed = parseCards(await api.gnbLastAnswer());
      if (!parsed.length) throw new Error("The answer didn't include cards the app could read.");
      setDeck(parsed);
      finish(ID, { detail: "Cards ready" });
    } catch (e) {
      failWith(e);
    }
    if (alive.current) setBusy(false);
  };

  const gradeCards = async (answers: Record<string, string>) => {
    if (!deck) return;
    setGrading(true);
    try {
      const lines = deck.map((c) => `${c.id}. Q: ${c.question}\nStudent: ${answers[c.id]?.trim() || "(blank)"}\nKey: ${c.answer}`).join("\n\n");
      const before = (await api.gnbReply()).count;
      await api.gnbAsk(
        [
          "Mark each answer against its key. Reply with nothing except this block:",
          "<<<PAPERLIKE_REVIEW>>>",
          '{"reviews":[{"id":"1","mark":"correct","note":"one sentence"}],"recap":"one sentence","focus":["topic"]}',
          "<<<END>>>",
          "mark is correct, partial, or incorrect. One review per card.",
          "",
          lines,
        ].join("\n"),
      );
      await waitAnswer(before);
      const parsed = parseReview(await api.gnbLastAnswer(), deck);
      if (!parsed) throw new Error("The reply didn't include a review the app could read.");
      setReport(parsed);
      const path = openQuizNote()?.path;
      if (path) {
        await recordQuiz([path], {
          id: newId("quiz"),
          at: new Date().toISOString(),
          host: "gemini",
          kind: "mixed",
          count: deck.length,
          scope: "note",
          cards: deck,
          answers,
          report: parsed,
        });
      }
    } catch (e) {
      onNote(e instanceof Error ? e.message : String(e));
    }
    setGrading(false);
  };

  const langs = languages();
  const cycle = () => {
    const next = langs[(langs.indexOf(lang ?? "") + 1) % langs.length];
    setCurrentLanguage(next);
    setLang(next);
  };

  // The course notebooks this Gemini notebook belongs to: this one, and its Lectures/Exercises twin.
  const course = courseOf(note?.path);
  const courses = [course, sibling?.linked ? sibling.name : null].filter(Boolean).join(" + ");

  // The chip sits in the pane's header, beside "Gemini Notebook".
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  useEffect(() => setSlot(document.getElementById("nb-link-slot")), []);
  const chip =
    note && course ? (
        <button
          className={`nb-link${linked ? " is-linked" : ""}`}
          type="button"
          onPointerDown={(e) => e.stopPropagation()}
          disabled={busy}
          title={
            linked
              ? `Linked: ${courses}. Click to go back to its Gemini notebook.`
              : "Not linked yet. Open the right Gemini notebook, then click to link it to this course."
          }
          onClick={() => (linked ? void api.gnbOpenLinked(note.path).catch(failWith) : void remember())}
        >
          <IcLink size={14} />
          <span className="nb-link-name">{linked ? courses : `Link to ${course}`}</span>
        </button>
    ) : null;

  return (
    <div className="nb-bar">
      {chip && slot && createPortal(chip, slot)}
      <button className="btn" type="button" disabled={busy || !note} title="Send this note as a PDF to your Google notebook (the lecture pages on it are in it)" onClick={() => void addNotes()}>
        <IcPlus size={14} /> Add notes
      </button>
      <button className="btn" type="button" disabled={busy} title="Send a PDF you downloaded from Moodle" onClick={() => void openSources()}>
        <IcFolder size={14} /> Add source
      </button>
      <span className="nb-bar-sep" aria-hidden />
      <button className={`btn ${mode === "explain" ? "active" : ""}`} type="button" aria-pressed={mode === "explain"} disabled={busy} title="Explain the selection from the course" onClick={() => setMode(mode === "explain" ? null : "explain")}>
        <IcExplain size={14} /> Explain
      </button>
      <button className={`btn ${mode === "method" ? "active" : ""}`} type="button" aria-pressed={mode === "method"} disabled={busy} title="Learn the method behind the selection" onClick={() => setMode(mode === "method" ? null : "method")}>
        <IcSolve size={14} /> Method
      </button>
      <button className={`btn ${sheet ? "active" : ""}`} type="button" disabled={busy} title="Start an Audio Overview" onClick={() => void openListen()}>
        <IcHeadphones size={14} /> Listen
      </button>
      <button className="btn" type="button" title="Put the last answer on the page" onClick={() => void toNote()}>
        <IcPin size={14} /> To note
      </button>
      <span className="nb-more-wrap">
        <button ref={moreBtn} className={`btn ${more ? "active" : ""}`} type="button" aria-haspopup="menu" aria-expanded={more} title="More" onClick={() => setMore(!more)}>
          More <IcChevron size={12} />
        </button>
      </span>
        {more && (
          <div
            className="nb-more"
            role="menu"
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                setMore(false);
                moreBtn.current?.focus();
              }
            }}
          >
            <button role="menuitem" type="button" disabled={busy || !note} title="Send every note in this notebook, newest first, up to 50" onClick={() => { setMore(false); void addCourse(); }}>
              Add course
            </button>
            <button role="menuitem" type="button" disabled={busy} title="A similar problem to solve by hand" onClick={() => { setMore(false); void ask("practice"); }}>
              Practice
            </button>
            <button role="menuitem" type="button" disabled={busy} title="Open the PDF the last citation points at, in this note" onClick={() => { setMore(false); void showSource(); }}>
              Show source
            </button>
            <button role="menuitem" type="button" disabled={busy} title="Eight cards from the notebook's sources" onClick={() => { setMore(false); void makeCards(); }}>
              Cards
            </button>
            <button role="menuitem" type="button" disabled={busy || !note} title="Append the last answer to a Methods note in this notebook" onClick={() => { setMore(false); void saveMethod(); }}>
              Save method
            </button>
            <button role="menuitem" type="button" disabled={busy || !note} title="Remember the Gemini notebook that is open, for this course" onClick={() => { setMore(false); void remember(); }}>
              Link
            </button>
            {sibling && !sibling.linked && (
              <label className="nb-also" title="Also link the other notebook of this course to the same Gemini notebook">
                <input type="checkbox" checked={alsoSibling} onChange={(e) => setAlsoSibling(e.target.checked)} /> also {sibling.name}
              </label>
            )}
            {langs.length > 1 && (
              <button role="menuitem" type="button" title="Answer language" onClick={cycle}>
                Language: {lang}
              </button>
            )}
          </div>
        )}
      {mode && (
        <input
          ref={input}
          className="nb-words"
          value={words}
          aria-label={mode === "explain" ? "What's unclear?" : "Which method?"}
          placeholder={mode === "explain" ? "What's unclear? (optional)" : "Which method? (optional)"}
          onChange={(e) => setWords(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && mode !== "podcast") void ask(mode);
            if (e.key === "Escape") setMode(null);
          }}
        />
      )}
      {sources && (
        <div className="nb-sheet" role="group" aria-label="Moodle downloads">
          {sources.files.length === 0 ? (
            <p>Nothing downloaded from Moodle in the last 14 days. Download a PDF in the Moodle pane and it shows up here.</p>
          ) : (
            <>
              {sources.files.map((f) => (
                <div key={f.key} className="nb-src">
                  <span className="nb-src-name" title={f.name}>{f.name}</span>
                  <span className="muted">{f.size >= 1048576 ? `${(f.size / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(f.size / 1024))} KB`}</span>
                  {sources.added.has(f.key) ? (
                    <span className="nb-src-done" aria-label="Already in the notebook">Added ✓</span>
                  ) : (
                    <button type="button" className="btn" disabled={busy} onClick={() => void addSources([f])}>
                      Add
                    </button>
                  )}
                </div>
              ))}
              {sources.files.some((f) => !sources.added.has(f.key)) && (
                <button type="button" className="btn primary" disabled={busy} onClick={() => void addSources(sources.files.filter((f) => !sources.added.has(f.key)))}>
                  Add all new
                </button>
              )}
            </>
          )}
          <button type="button" className="btn" onClick={() => setSources(null)}>
            Close
          </button>
        </div>
      )}
      {sheet && (
        <div className="nb-sheet" role="group" aria-label="Audio Overview options">
          {sheet === "page" ? (
            <p>The page didn't list its options, so Make uses the settings already on the page.</p>
          ) : (
            sheet.map((g) => (
              <div key={`${g.kind}-${g.index}`} className="nb-opt" role="group" aria-label={g.label}>
                <span aria-hidden>{g.label}</span>
                {g.items?.map((it) => (
                  <button key={it.k} type="button" className={`btn ${it.checked ? "active" : ""}`} aria-pressed={!!it.checked} onClick={() => void pickOption(g, it)}>
                    {it.label}
                  </button>
                ))}
                {g.kind === "dropdown" && (
                  <>
                    <button type="button" className="btn" onClick={() => void openMenu(g)}>
                      {g.value || "Choose"}
                    </button>
                    {menu?.index === g.index &&
                      menu.items.map((it) => (
                        <button key={it.k} type="button" className="btn" onClick={() => void pickMenu(g, it)}>
                          {it.label}
                        </button>
                      ))}
                  </>
                )}
              </div>
            ))
          )}
          <input
            className="nb-words"
            value={words}
            aria-label="What should it focus on?"
            placeholder="What should it focus on? (optional)"
            onChange={(e) => setWords(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void makePodcast();
            }}
          />
          <button className="btn primary" type="button" disabled={busy} onClick={() => void makePodcast()}>
            Make
          </button>
          {existing.length > 0 && (
            <div className="nb-opt">
              <span>Already made</span>
              {existing.map((title) => (
                <button key={title} type="button" className="btn" disabled={busy} title="Download this overview into the open note" onClick={() => void linkOverview(title)}>
                  {title}
                </button>
              ))}
            </div>
          )}
          <button className="btn" type="button" onClick={() => { setSheet(null); setMenu(null); setExisting([]); }}>
            Cancel
          </button>
        </div>
      )}
      {deck && (
        <Modal title="Cards" wide onClose={() => { setDeck(null); setReport(null); }}>
          <QuizDesk cards={deck} busy={grading} report={report} onSubmit={(answers) => void gradeCards(answers)} />
        </Modal>
      )}
    </div>
  );
}
