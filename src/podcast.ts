import { listen } from "@tauri-apps/api/event";
import { api, CanvasObject } from "./api";
import { track, update, finish, fail } from "./activity";
import { openQuizNote } from "./quizHistory";
import { makeFileObject } from "./fileChip";
import type { Imported } from "./media";
import { isPaneBusy } from "./gnbWatch";

/** What the podcast row says while another step has the pane (it simply tries again later). */
const BUSY_LINE = "Waiting for Gemini Notebook to finish another step.";

const ID = "podcast";
const KEY = "pl.gnb.podcasts";
const POLL_MS = 20_000;
const WAIT_MS = 5_000;
/** Google keeps generating after the app exits. Give up a day after Listen, not 30 minutes of one sitting. */
const KEEP_MS = 24 * 60 * 60_000;

type Done = Imported & { error?: string };

export type PodcastJob = {
  id: string;
  notePath: string;
  course: string;
  /** Overview titles already in the notebook before this one was started. */
  known: string[];
  /** Notebook page, without authuser. */
  url?: string;
  started: number;
  title?: string;
  /** Set once the file is in the media store, before it is written into the note. */
  file?: { key: string; name: string; mime: string; size: number };
};

function hasMedia(objects: CanvasObject[], key: string): boolean {
  return objects.some((o) => "media" in o && o.media === key);
}

/** A name the player accepts: the overview's title, plus the downloaded extension. */
export function podcastChipName(title: string, downloaded: string): string {
  const ext = (/\.([a-z0-9]{1,10})$/i.exec(downloaded)?.[1] ?? "m4a").toLowerCase();
  const base = title.replace(/\.[a-z0-9]{1,10}$/i, "").trim() || "Audio overview";
  return `${base}.${ext}`;
}

function loadJobs(): PodcastJob[] {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? "[]") as unknown;
    if (!Array.isArray(raw)) return [];
    return raw.filter((j): j is PodcastJob => !!j && typeof j.id === "string" && typeof j.notePath === "string" && typeof j.started === "number" && Array.isArray(j.known));
  } catch {
    return [];
  }
}

function writeJobs(jobs: PodcastJob[]) {
  localStorage.setItem(KEY, JSON.stringify(jobs));
}

function putJob(job: PodcastJob) {
  writeJobs([...loadJobs().filter((j) => j.id !== job.id), job]);
}

function dropJob(id: string) {
  writeJobs(loadJobs().filter((j) => j.id !== id));
}

/**
 * Remember a Listen before Google is asked, so quitting the app does not lose it.
 * Call `followPodcast` after Generate succeeds; call `forgetPodcast` if Generate throws.
 */
export function rememberPodcast(job: Omit<PodcastJob, "id" | "started"> & { started?: number }): PodcastJob {
  const full: PodcastJob = { ...job, id: `p${Date.now().toString(36)}`, started: job.started ?? Date.now() };
  putJob(full);
  return full;
}

export function forgetPodcast(id: string) {
  dropJob(id);
}

/** Put a downloaded audio file on the open note as a player chip. */
export function insertAudio(file: Imported) {
  window.dispatchEvent(new CustomEvent("pl:insert-media", { detail: file }));
}

export const audioTitles = () => api.gnbAudioTitles();

type Place = "saved" | "missing" | "later";

/** Write the chip into the note Listen was started from, even when that note is not open. */
async function place(job: PodcastJob): Promise<Place> {
  const file = job.file;
  if (!file) return "later";
  const imported: Imported = { key: file.key, name: file.name, mime: file.mime, size: file.size };
  const throughEditor = await new Promise<"saved" | "other" | "booting" | "none">((resolve) => {
    const giveUp = window.setTimeout(() => resolve("none"), 2000);
    window.dispatchEvent(
      new CustomEvent("pl:place-file", {
        detail: {
          file: imported,
          notePath: job.notePath,
          done: (answer: "saved" | "other" | "booting") => {
            window.clearTimeout(giveUp);
            resolve(answer);
          },
        },
      }),
    );
  });
  if (throughEditor === "saved") return "saved";
  // Open in the editor, whatever it answered: its autosave owns the file, so wait for it to close.
  if (openQuizNote()?.path === job.notePath && throughEditor !== "none") return "later";
  // The note is opening, or the editor has unsaved work on it. Writing the file now would overwrite that.
  if (throughEditor === "booting") return "later";
  try {
    const note = await api.loadNote(job.notePath);
    if (note.read_only) return "later";
    if (hasMedia(note.doc.canvas.objects, file.key)) return "saved";
    let y = 80;
    let z = 1;
    for (const o of note.doc.canvas.objects) {
      z = Math.max(z, o.z + 1);
      const h = "height" in o && typeof o.height === "number" ? o.height : 220;
      y = Math.max(y, o.y + h + 24);
    }
    const obj = makeFileObject(file.key, file.name, file.size, 200, y, z);
    note.media[file.key] = { mime: file.mime, size: file.size };
    note.doc.canvas.objects = [...note.doc.canvas.objects, obj];
    await api.saveNote(note);
    return "saved";
  } catch {
    return "missing";
  }
}

function notebookId(url: string | null | undefined): string | null {
  const m = /\/notebook\/([\w-]+)/.exec(url ?? "");
  return m ? m[1] : null;
}

async function download(title: string): Promise<Done> {
  const got = new Promise<Done>((resolve) => {
    void listen<Done>("gnb-download", ({ payload }) => resolve(payload)).then((off) => {
      window.setTimeout(() => {
        off();
        resolve({ key: "", name: title, mime: "", size: 0, error: "The download did not start." });
      }, 120_000);
    });
  });
  try {
    await api.gnbPodcastDownload(title);
  } catch (e) {
    if (isPaneBusy(e)) return { key: "", name: title, mime: "", size: 0, error: BUSY_LINE };
    throw e;
  }
  return got;
}

let chain: Promise<void> = Promise.resolve();

function enqueue(job: PodcastJob, openPane: boolean) {
  chain = chain.then(() => run(job, openPane)).catch(() => {});
}

/**
 * Waits for the Audio Overview, downloads it, and writes it into the note that was open
 * when Listen was pressed. The job is on disk, so closing the app continues it next launch.
 */
export function followPodcast(job: PodcastJob) {
  enqueue(job, false);
}

let resumed = false;

/** Continue Listens that were still going when the app last exited. One call per launch. */
export function resumePodcasts() {
  if (resumed) return;
  resumed = true;
  for (const job of loadJobs()) enqueue(job, true);
}

async function run(job: PodcastJob, openPane: boolean) {
  const cancel = { stop: false };
  const title = `Podcast${job.course ? ` · ${job.course}` : ""}`;
  track(ID, {
    kind: "ai",
    title,
    detail: "Generating, about 3 minutes",
    cancel: () => {
      cancel.stop = true;
      dropJob(job.id);
      fail(ID, "Stopped. The overview still finishes in the pane.");
    },
  });
  let asked = false;
  try {
    for (;;) {
      if (cancel.stop) return;
      if (!loadJobs().some((j) => j.id === job.id)) return;
      if (Date.now() > job.started + KEEP_MS) {
        dropJob(job.id);
        throw new Error("The overview never finished. It stays in the Gemini notebook.");
      }
      if (job.file) {
        const placed = await place(job);
        if (cancel.stop) return;
        if (placed === "saved") {
          dropJob(job.id);
          finish(ID, { detail: "Added to the note" });
          return;
        }
        if (placed === "missing") {
          update(ID, {
            detail: "That note is gone. Click to add the audio to the open note.",
            open: () => {
              const path = openQuizNote()?.path;
              if (!path) return;
              job.notePath = path;
              putJob(job);
            },
          });
        } else {
          update(ID, { detail: "Saving into the note" });
        }
        await new Promise((r) => setTimeout(r, WAIT_MS));
        continue;
      }
      const st = await api.gnbState().catch(() => ({ open: false as const }));
      const signedOut = "signedOut" in st && !!st.signedOut;
      if (!st.open || signedOut) {
        update(ID, {
          detail: signedOut ? "Sign in to Google in the pane. The audio is added after that." : "Open Gemini Notebook to finish adding it.",
          open: () => window.dispatchEvent(new Event("pl:notebook-open")),
        });
        if (openPane && !asked && !signedOut) {
          asked = true;
          window.dispatchEvent(new Event("pl:notebook-open"));
        }
        await new Promise((r) => setTimeout(r, WAIT_MS));
        continue;
      }
      const want = notebookId(job.url);
      if (want && st.id !== want && job.url) {
        update(ID, { detail: "Opening the notebook" });
        await api.gnbGo(job.url).catch(() => {});
        await new Promise((r) => setTimeout(r, WAIT_MS));
        continue;
      }
      if (!st.id) {
        update(ID, { detail: "Open the notebook in the pane." });
        await new Promise((r) => setTimeout(r, WAIT_MS));
        continue;
      }
      if (job.title) {
        update(ID, { detail: "Downloading" });
        const got = await download(job.title);
        if (cancel.stop) return;
        if (got.error || !got.key) {
          update(ID, { detail: got.error || "The download failed. Trying again." });
          await new Promise((r) => setTimeout(r, POLL_MS));
          continue;
        }
        job.file = { key: got.key, name: podcastChipName(job.title, got.name), mime: got.mime, size: got.size };
        putJob(job);
        continue;
      }
      let ready: string | null = null;
      try {
        ready = await api.gnbPodcastReady(job.known);
      } catch (e) {
        update(ID, { detail: isPaneBusy(e) ? BUSY_LINE : e instanceof Error ? e.message : String(e) });
        await new Promise((r) => setTimeout(r, POLL_MS));
        continue;
      }
      if (!ready) {
        update(ID, { detail: "Generating, about 3 minutes" });
        await new Promise((r) => setTimeout(r, POLL_MS));
        continue;
      }
      job.title = ready;
      putJob(job);
      update(ID, { detail: "Downloading" });
      const got = await download(ready);
      if (cancel.stop) return;
      if (got.error || !got.key) {
        update(ID, { detail: got.error || "The download failed. Trying again." });
        await new Promise((r) => setTimeout(r, POLL_MS));
        continue;
      }
      job.file = { key: got.key, name: podcastChipName(ready, got.name), mime: got.mime, size: got.size };
      putJob(job);
    }
  } catch (e) {
    if (!cancel.stop) fail(ID, e instanceof Error ? e.message : String(e));
  }
}
