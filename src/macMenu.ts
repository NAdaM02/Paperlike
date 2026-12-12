/**
 * macOS menu bar ↔ page. A menu key equivalent is taken before the page sees the key, so
 * Edit → Undo / Redo / Select All and Window → Minimize (⌘Z ⇧⌘Z ⌘A ⌘M) arrive here as a
 * "mac-menu" event instead (src-tauri/src/lib.rs, install_mac_menu).
 *
 * The page gets the key first, as a keydown on the focused element, exactly as the same
 * shortcut reaches it on Windows. A handler that acts calls preventDefault. Otherwise the
 * native action runs (text undo in a field, select the text, minimize the window). When
 * another pane such as the chat has focus, the native action goes straight to it.
 */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { IS_MAC } from "./platform";

const KEYS: Record<string, { key: string; code: string; shift: boolean }> = {
  undo: { key: "z", code: "KeyZ", shift: false },
  redo: { key: "z", code: "KeyZ", shift: true },
  selectAll: { key: "a", code: "KeyA", shift: false },
  minimize: { key: "m", code: "KeyM", shift: false },
};

/** Offers the menu item's key to the page. True when a handler used it. */
export function offerToPage(action: string): boolean {
  const spec = KEYS[action];
  if (!spec || !document.hasFocus()) return false;
  const target = (document.activeElement as HTMLElement | null) ?? document.body;
  const ev = new KeyboardEvent("keydown", {
    key: spec.shift ? spec.key.toUpperCase() : spec.key,
    code: spec.code,
    metaKey: true,
    shiftKey: spec.shift,
    bubbles: true,
    cancelable: true,
    composed: true,
  });
  return !target.dispatchEvent(ev);
}

export function installMacMenuBridge() {
  if (!IS_MAC) return;
  void listen<string>("mac-menu", ({ payload }) => {
    if (offerToPage(payload)) return;
    void invoke("mac_menu_fallback", { action: payload }).catch(() => {});
  });
}
