import { api } from "./api";
import { LINK_CHANGED } from "./GnbUnlink";

export type PaneState = Awaited<ReturnType<typeof api.gnbState>>;

/** The pane is driven by another step right now (gnotebook.rs `BUSY`): try again later, not a failure. */
export function isPaneBusy(e: unknown): boolean {
  return (e instanceof Error ? e.message : String(e)).startsWith("Gemini Notebook is busy");
}

const POLL_MS = 3000;
/** After a minute of nothing changing, or with the window hidden, the pane is looked at less often. */
const IDLE_MS = 10_000;
const HIDDEN_MS = 15_000;
const IDLE_AFTER = 20;
/** The same page this many polls in a row counts as "stayed", and is saved. */
const STABLE = 3;

const dirOf = (p: string) => p.replace(/[\\/][^\\/]+$/, "");

/* The Google account used in the pane is kept encrypted on this PC by the app (never in a notebook, which
   is synced), and the pane opens on it: gnotebook.rs `settle_account`. */

/**
 * Keeps the Gemini notebook the pane shows, and where you are in it, saved on the Paperlike
 * notebook of the open note, and takes the pane back there after a restart or a sign-in.
 * Runs while the pane is open. One restore per notebook and per sign-in, never a loop.
 */
export function watchGemini(
  notePath: () => string | undefined,
  say: (text: string) => void,
  onState?: (s: PaneState | null) => void,
): () => void {
  let stopped = false;
  let timer = 0;
  let dir = "";
  let restored = false;
  let sig = "";
  let stable = 0;
  let saved = "";
  let broken = 0;
  let warned = false;
  let idle = 0;
  let lastLook = "";

  const restore = async (path: string) => {
    restored = true;
    await api.gnbOpenLinked(path).catch((e) => {
      const msg = e instanceof Error ? e.message : String(e);
      // Another step (an upload, a podcast check) has the pane: go back there on a later poll.
      if (isPaneBusy(msg)) restored = false;
      else say(msg);
    });
  };

  const tick = async () => {
    // Looking at the pane also keeps its Google account settled and remembered (gnotebook.rs), so it
    // happens with no note open too.
    const s = await api.gnbState().catch(() => null);
    onState?.(s);
    const path = notePath();
    const look = `${path ?? ""}|${s?.url ?? ""}|${s?.tab ?? ""}|${s?.source ?? ""}|${s?.signedOut ?? ""}|${s?.broken ?? ""}`;
    idle = look === lastLook ? idle + 1 : 0;
    lastLook = look;
    if (!path || !s?.open) return;
    if (s.signedOut) {
      // After the sign-in Google lands on its list: that is where the restore happens.
      restored = false;
      return;
    }
    const here = dirOf(path);
    if (here !== dir) {
      dir = here;
      restored = false;
      sig = "";
      stable = 0;
      saved = "";
      warned = false;
    }
    if (!s.id) {
      if (!restored) {
        const l = await api.gnbLinked(path).catch(() => null);
        if (l?.url) await restore(path);
        else restored = true;
      }
      return;
    }
    if (!restored) {
      // First look at a notebook for this course: go to the saved one if it is another notebook.
      restored = true;
      const l = await api.gnbLinked(path).catch(() => null);
      if (l?.url && !l.url.includes(s.id)) {
        await restore(path);
        return;
      }
    }
    if (s.broken) {
      if (++broken >= STABLE && !warned) {
        warned = true;
        say("Can't open this Gemini notebook: it was deleted, or it is on another Google account. Switch account in the page, or right-click the course chip to unlink it.");
      }
      return;
    }
    broken = 0;
    const now = `${s.id}|${s.tab ?? ""}|${s.source ?? ""}`;
    if (now === sig) stable++;
    else {
      sig = now;
      stable = 1;
    }
    if (stable >= STABLE && now !== saved) {
      saved = now;
      await api.gnbSync(path).catch(() => {});
    }
  };

  let running = false;
  const loop = async () => {
    // One chain of polls only: a wake-up during a look leaves it to that look to schedule the next.
    if (stopped || running) return;
    running = true;
    window.clearTimeout(timer);
    if (!document.hidden) {
      try {
        await tick();
      } catch {
        /* the next poll tries again */
      }
    }
    running = false;
    if (stopped) return;
    const wait = document.hidden ? HIDDEN_MS : idle >= IDLE_AFTER ? IDLE_MS : POLL_MS;
    timer = window.setTimeout(() => void loop(), wait);
  };
  /** Back to the quick pace, and look now when the poll had slowed down. */
  const wake = () => {
    const slow = idle >= IDLE_AFTER;
    idle = 0;
    if (slow && !document.hidden) void loop();
  };
  // After a Link or Unlink the saved link is the user's latest word: do not restore over it.
  const onLink = () => {
    restored = true;
    saved = "";
    stable = 0;
    warned = false;
    wake();
  };
  const onVisible = () => {
    if (!document.hidden) {
      idle = IDLE_AFTER; // force one look now
      wake();
    }
  };
  window.addEventListener(LINK_CHANGED, onLink);
  window.addEventListener("focus", wake);
  window.addEventListener("pointerdown", wake, true);
  document.addEventListener("visibilitychange", onVisible);
  void loop();
  return () => {
    stopped = true;
    window.clearTimeout(timer);
    window.removeEventListener(LINK_CHANGED, onLink);
    window.removeEventListener("focus", wake);
    window.removeEventListener("pointerdown", wake, true);
    document.removeEventListener("visibilitychange", onVisible);
  };
}
