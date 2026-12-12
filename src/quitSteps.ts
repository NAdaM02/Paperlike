import { invoke } from "@tauri-apps/api/core";

// Quitting hides the window first and finishes in the page (App.tsx, NotebookView.tsx).
// Each step goes to quit-log.txt in the app data folder and keeps the app's watchdog
// (src-tauri/src/quit_watch.rs) from exiting while that step runs.

/** One step of quitting done; the next one gets its time. */
export function quitStep(step: string) {
  void invoke("quit_step", { step }).catch(() => {});
}

/** Paperlike stays open on purpose (the tray, or a question for the user): no exit. */
export function quitCancel(reason: string) {
  void invoke("quit_cancel", { reason }).catch(() => {});
}
