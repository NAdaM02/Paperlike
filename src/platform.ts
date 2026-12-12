/**
 * Platform differences the UI needs: on a Mac the Command key plays Ctrl's part in
 * shortcuts, and shortcut labels use the Mac symbols (⌘ ⌥ ⇧ ⌃).
 *
 * Chord strings stay "Ctrl+S" everywhere (bindings, defaults, the controls overview),
 * so one table serves both systems; only how a key press maps to a chord and how a chord
 * is shown change on a Mac.
 */

export const IS_MAC =
  typeof navigator !== "undefined" &&
  (/^Mac/i.test(navigator.platform ?? "") || /Macintosh|Mac OS X/.test(navigator.userAgent ?? ""));

type Mods = { ctrlKey: boolean; metaKey: boolean };

/** The shortcut modifier is held: Command on a Mac, Ctrl elsewhere (Ctrl also counts on a Mac). */
export const isMod = (e: Mods) => e.ctrlKey || (IS_MAC && e.metaKey);

const MAC_SYMBOL: Record<string, string> = { Ctrl: "⌘", Alt: "⌥", Shift: "⇧", Control: "⌃" };
/** Mac menus list modifiers in this order. */
const MAC_ORDER = ["Control", "Alt", "Shift", "Ctrl"];

/** One chord, such as "Ctrl+Shift+Z", in the Mac style ("⇧⌘Z"). Unchanged elsewhere. */
export function macChord(mods: string[], key: string): string {
  const sorted = [...mods].sort((a, b) => MAC_ORDER.indexOf(a) - MAC_ORDER.indexOf(b));
  return sorted.map((m) => MAC_SYMBOL[m] ?? `${m}+`).join("") + key;
}

/**
 * Shortcut text inside a label or tooltip, such as "Save (Ctrl+S)" or "Ctrl+scroll".
 * On a Mac "Ctrl+S" reads "⌘S" and "Ctrl+Shift+=" reads "⇧⌘="; elsewhere the text is returned as is.
 */
export function keyLabel(text: string): string {
  if (!IS_MAC) return text;
  return text.replace(/\b((?:(?:Ctrl|Alt|Shift|Control)\+)+)(scroll|click|drag|\S)/g, (_m, mods: string, key: string) => {
    const list = mods.split("+").filter(Boolean);
    // "⌘+scroll" keeps the plus: a symbol glued to a word reads badly.
    if (key === "scroll" || key === "click" || key === "drag") return `${macChord(list, "")}+${key}`;
    return macChord(list, key);
  });
}
