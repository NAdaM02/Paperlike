import { api } from "./api";
import { activityExists, fail, finish, track, update } from "./activity";

const ID = "gnb-source";

type Waiting = { key: string; name: string; settled: () => void };

/** Files waiting to go up. Presses while an upload runs join this list and go up as the next batch. */
let waiting: Waiting[] = [];
let running = false;
let stopped = false;
let total = 0;
let done = 0;
let uploaded = 0;
let replaced = 0;
let skipped = 0;
let errors: string[] = [];

/** Lines for the activity row, written as the queue runs. */
function progressLine(name: string): string {
  return total > 1 ? `${Math.min(done + 1, total)} / ${total} · ${name}` : name;
}

/** Send these media files to the open Gemini notebook, queued behind any upload in progress. The
 * promise resolves when all of these files are done (or stopped). */
export function sendSources(items: { key: string; name: string }[]): Promise<void> {
  return new Promise((resolve) => {
    let left = items.length;
    if (!left) return resolve();
    for (const it of items) {
      waiting.push({
        key: it.key,
        name: it.name,
        settled: () => {
          if (--left === 0) resolve();
        },
      });
    }
    if (running) {
      update(ID, { detail: progressLine(items[0].name), progress: done / Math.max(total, 1) });
    } else {
      void run();
    }
  });
}

/** Stops after the file being sent now; everything waiting is dropped. */
function stop() {
  stopped = true;
  for (const w of waiting.splice(0)) w.settled();
  void api.gnbCancel().catch(() => {});
}

/** The pane opens on the course's linked notebook; give it time to load and sign in. */
async function notebookReady(): Promise<boolean> {
  window.dispatchEvent(new Event("pl:notebook-open"));
  const end = Date.now() + 30_000;
  for (;;) {
    const s = await api.gnbState().catch(() => null);
    if (s?.open && s.id) return true;
    if (Date.now() > end) return false;
    await new Promise((r) => setTimeout(r, 700));
  }
}

async function run() {
  running = true;
  stopped = false;
  total = 0;
  done = 0;
  uploaded = 0;
  replaced = 0;
  skipped = 0;
  errors = [];
  track(ID, { kind: "ai", title: "Gemini Notebook · adding sources", detail: "Opening the notebook", cancel: stop });
  let reported = false;
  try {
    if (!(await notebookReady())) {
      reported = true;
      fail(ID, "Open one of your Gemini notebooks in the Study pane, then press Add as source again.");
      return;
    }
    while (waiting.length && !stopped) {
      const batch = waiting.splice(0);
      total += batch.length;
      update(ID, { detail: progressLine(batch[0].name), progress: done / total });
      try {
        const r = await api.gnbAddMedia(batch.map((b) => ({ key: b.key, name: b.name })));
        uploaded += r.uploaded;
        replaced += r.replaced;
        skipped += r.skipped;
        if (r.cancelled) stopped = true;
      } catch (e) {
        errors.push(e instanceof Error ? e.message : String(e));
      }
      done += batch.length;
      for (const b of batch) b.settled();
    }
  } finally {
    for (const w of waiting.splice(0)) w.settled();
    running = false;
    if (!reported && activityExists(ID)) {
      if (errors.length) {
        fail(ID, errors[errors.length - 1]);
      } else {
        const parts = [`${uploaded} sent`];
        if (replaced) parts.push(`${replaced} replaced`);
        if (skipped) parts.push(`${skipped} already there`);
        const line = parts.join(", ");
        finish(ID, { detail: stopped ? `Stopped. ${line}` : line });
      }
    }
  }
}

/** "Add as source" for one file in the media store (a Moodle download). Queued like the others. */
export function addAsSource(file: { key: string; name: string }) {
  void sendSources([file]);
}
