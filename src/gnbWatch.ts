import { api } from "./api";

const POLL_MS = 3000;
/** The same page this many polls in a row counts as "stayed", and is saved. */
const STABLE = 3;

const dirOf = (p: string) => p.replace(/[\\/][^\\/]+$/, "");

/* The Google account used in the pane is kept encrypted on this PC by the app (never in a notebook, which
   is synced), and the pane opens on it. `known` is the last value this watcher saw or saved. */
let known: string | null | undefined;

/**
 * Keeps the Gemini notebook the pane shows, and where you are in it, saved on the Paperlike
 * notebook of the open note, and takes the pane back there after a restart or a sign-in.
 * Runs while the pane is open. One restore per notebook and per sign-in, never a loop.
 */
export function watchGemini(notePath: () => string | undefined, say: (text: string) => void): () => void {
  let stopped = false;
  let timer = 0;
  let dir = "";
  let restored = false;
  let sig = "";
  let stable = 0;
  let saved = "";
  let broken = 0;
  let warned = false;
  let accountChecked = false;

  const restore = async (path: string) => {
    restored = true;
    await api.gnbOpenLinked(path).catch((e) => say(e instanceof Error ? e.message : String(e)));
  };

  const tick = async () => {
    const path = notePath();
    if (!path) return;
    const s = await api.gnbState().catch(() => null);
    if (!s?.open) return;
    if (s.account) {
      if (known === undefined) known = await api.gnbAccount().catch(() => null);
      const want = known;
      if (!accountChecked) {
        accountChecked = true;
        if (want && want !== s.account && !s.signedOut) {
          // The pane opened on Google's default account: go to the one that was used last.
          const l = await api.gnbLinked(path).catch(() => null);
          if (l?.url) await restore(path);
          else await api.gnbGotoList(want).catch(() => {});
          return;
        }
      }
      if (s.account !== want) {
        known = s.account;
        void api.gnbSetAccount(s.account).catch(() => {});
      }
    }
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
        say("This notebook belongs to another Google account. Use the account button, or Link again.");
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

  const loop = async () => {
    if (stopped) return;
    try {
      await tick();
    } catch {
      /* the next poll tries again */
    }
    if (!stopped) timer = window.setTimeout(() => void loop(), POLL_MS);
  };
  void loop();
  return () => {
    stopped = true;
    window.clearTimeout(timer);
  };
}
