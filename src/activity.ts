/* Background work in one place: AI answers, sync, exports — shown by ActivityIndicator. */
import { useSyncExternalStore } from "react";

export type ActivityKind = "ai" | "sync" | "export";

export type Activity = {
  id: string;
  kind: ActivityKind;
  title: string;
  state: "running" | "done" | "error" | "warn";
  /** One short line: "7 / 12", "Synced", the reason it failed. */
  detail?: string;
  /** 0–1 when known. */
  progress?: number;
  started: number;
  ended?: number;
  /** Clicking the row: show the card, open settings, … */
  open?: () => void;
  /** Stop the running work. Shown only while state is "running". */
  cancel?: () => void;
  /** One more action once it is done, next to the row's main one ("Open" beside "Show in folder"). */
  also?: { label: string; run: () => void };
  /** Finished after the list was last opened, and long enough to be worth a dot. */
  unseen?: boolean;
};

/** Shorter work finishes without leaving a dot. */
const DOT_AFTER_MS = 4000;
/** Finished rows leave the list after this; failed ones stay until dismissed. */
const KEEP_DONE_MS = 10 * 60_000;

let items: Activity[] = [];
const subs = new Set<() => void>();

function set(next: Activity[]) {
  items = next;
  subs.forEach((f) => f());
}

function patch(id: string, fn: (a: Activity) => Activity) {
  if (items.some((a) => a.id === id)) set(items.map((a) => (a.id === id ? fn(a) : a)));
}

/** Starts (or restarts) a piece of work. */
export function track(id: string, a: Pick<Activity, "kind" | "title"> & Partial<Pick<Activity, "detail" | "progress" | "open" | "cancel">>) {
  const row: Activity = { ...a, id, state: "running", started: Date.now() };
  set([row, ...items.filter((x) => x.id !== id)]);
}

export function update(id: string, p: Partial<Pick<Activity, "title" | "detail" | "progress" | "open" | "cancel">>) {
  patch(id, (a) => ({ ...a, ...p }));
}

export function finish(id: string, p: Partial<Pick<Activity, "detail" | "open" | "also">> = {}) {
  const now = Date.now();
  patch(id, (a) => (a.state === "running" ? { ...a, ...p, state: "done", progress: undefined, ended: now, unseen: now - a.started >= DOT_AFTER_MS } : a));
  window.setTimeout(() => {
    const a = items.find((x) => x.id === id);
    if (a?.state === "done" && a.ended === now) dismiss(id);
  }, KEEP_DONE_MS);
}

export function fail(id: string, detail: string, open?: () => void) {
  patch(id, (a) => ({ ...a, state: "error", detail, progress: undefined, ended: Date.now(), unseen: true, ...(open ? { open } : null) }));
}

/** The work finished, but the user should see the detail. Stays until dismissed. */
export function warn(id: string, detail: string, open?: () => void) {
  patch(id, (a) => ({ ...a, state: "warn", detail, progress: undefined, ended: Date.now(), unseen: true, ...(open ? { open } : null) }));
}

export function activityExists(id: string): boolean {
  return items.some((a) => a.id === id);
}

export function dismiss(id: string) {
  if (items.some((a) => a.id === id)) set(items.filter((a) => a.id !== id));
}

export function markSeen() {
  if (items.some((a) => a.unseen)) set(items.map((a) => (a.unseen ? { ...a, unseen: false } : a)));
}

export function useActivities(): Activity[] {
  return useSyncExternalStore(
    (f) => {
      subs.add(f);
      return () => subs.delete(f);
    },
    () => items,
  );
}
