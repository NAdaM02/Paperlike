/**
 * Helpers for lists that usually only grow at the end (a stroke added to a note), so derived
 * data can be extended with the new items instead of rebuilt from the whole note.
 */

/** The items `next` adds after `prev`, when every earlier item is the very same object; else null. */
export function appendedTail<T>(prev: readonly T[], next: readonly T[]): T[] | null {
  if (next.length <= prev.length) return null;
  for (let i = 0; i < prev.length; i++) if (prev[i] !== next[i]) return null;
  return next.slice(prev.length);
}

/**
 * `sorted` with `tail` added, as a full stable sort by `cmp` of the old items followed by `tail`
 * would order them; null when the tail would land anywhere but at the end.
 */
export function sortedAppend<T>(sorted: readonly T[], tail: readonly T[], cmp: (a: T, b: T) => number): T[] | null {
  let last = sorted.length ? sorted[sorted.length - 1] : undefined;
  for (const t of tail) {
    if (last !== undefined && cmp(last, t) > 0) return null;
    last = t;
  }
  return [...sorted, ...tail];
}
