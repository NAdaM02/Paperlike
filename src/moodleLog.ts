import { listen } from "@tauri-apps/api/event";

/* Every PDF the Moodle pane downloaded in the last 14 days, so Study can offer them as sources.
   (The "Recent" list in the Moodle pane forgets a file once it is on a note; this one does not.) */

const KEY = "pl.moodle.log";
const DAYS = 14;
const MAX = 60;

export type MoodleFile = { key: string; name: string; size: number; at: number };

export function moodleDownloads(): MoodleFile[] {
  try {
    const list = JSON.parse(localStorage.getItem(KEY) || "[]") as MoodleFile[];
    const since = Date.now() - DAYS * 86_400_000;
    return Array.isArray(list) ? list.filter((f) => f && f.key && f.at > since) : [];
  } catch {
    return [];
  }
}

/** Keeps the log while the app runs. Call once. */
export function startMoodleLog(): () => void {
  const off = listen<{ key: string; mime: string; size: number; name: string; state: string }>("moodle-download", ({ payload }) => {
    if (payload.state !== "completed" || !payload.key) return;
    if (!/pdf/i.test(payload.mime) && !/\.pdf$/i.test(payload.name)) return;
    const next = [{ key: payload.key, name: payload.name, size: payload.size, at: Date.now() }, ...moodleDownloads().filter((f) => f.key !== payload.key)].slice(0, MAX);
    localStorage.setItem(KEY, JSON.stringify(next));
  });
  return () => {
    void off.then((f) => f());
  };
}
