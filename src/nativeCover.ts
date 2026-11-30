import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";

/* The panes beside the note (Ask, Calendar, Study, Moodle) are native pages, and a native page draws
   over anything the app draws beneath it: menus, popups and dialogs would be hidden behind it. While
   one is open the pages it would lie over move out of the way and come back afterwards
   (commands.rs `native_views_cover`). */

type Rect = { x: number; y: number; w: number; h: number };

// One call after another, so "on" and "off" never swap places.
let chain: Promise<unknown> = Promise.resolve();
const cover = (on: boolean, rect?: Rect) => {
  chain = chain.then(() => invoke("native_views_cover", { on, rect: rect ?? null })).catch(() => {});
};

/**
 * Call with true while a popup, menu or dialog is showing. `selector` names the popup's element:
 * only the pages that overlap it move. Without one (a dialog over the whole window) every page does.
 */
export function useCoverNative(open: boolean, selector?: string) {
  useEffect(() => {
    if (!open) return;
    let done = false;
    let started = false;
    // The popup is in the page a moment after `open` turns true.
    const frame = requestAnimationFrame(() => {
      if (done) return;
      const el = selector ? document.querySelector(selector) : null;
      const r = el?.getBoundingClientRect();
      started = true;
      cover(true, r && r.width > 0 ? { x: r.x, y: r.y, w: r.width, h: r.height } : undefined);
    });
    return () => {
      done = true;
      cancelAnimationFrame(frame);
      if (started) cover(false);
    };
  }, [open, selector]);
}
