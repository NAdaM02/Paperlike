import { api } from "./api";
import { fail, finish, track, update } from "./activity";

const ID = "gnb-source";

/**
 * "Add as source" for a file in the media store (a Moodle download): opens the Study pane if it is
 * closed, waits for it to show one of your notebooks, and sends the file there. A file that is in
 * the notebook already is not sent again.
 */
export async function addAsSource(file: { key: string; name: string }) {
  track(ID, { kind: "ai", title: `Gemini Notebook · ${file.name}`, detail: "Opening the notebook", cancel: () => void api.gnbCancel() });
  try {
    window.dispatchEvent(new Event("pl:notebook-open"));
    // The pane opens on the course's linked notebook; give it time to load and sign in.
    const end = Date.now() + 30_000;
    for (;;) {
      const s = await api.gnbState().catch(() => null);
      if (s?.open && s.id) break;
      if (Date.now() > end) {
        fail(ID, "Open one of your Gemini notebooks in the Study pane, then press Add as source again.");
        return;
      }
      await new Promise((r) => setTimeout(r, 700));
    }
    update(ID, { detail: "Sending" });
    const r = await api.gnbAddMedia([file]);
    finish(ID, { detail: r.cancelled ? "Stopped" : r.uploaded ? "Added as a source" : "Already in the notebook" });
  } catch (e) {
    fail(ID, e instanceof Error ? e.message : String(e));
  }
}
