/* The chat conversations the Ask pane had about a note, kept on this PC (the addresses belong to the signed-in account). */

const KEY = "pl.ask.convos";
const MAX_PER_NOTE = 8;

export type Convo = { host: string; url: string; at: number };

/** An address that opens one saved conversation (a private chat has none). */
export function isConversationUrl(host: string, url: string): boolean {
  try {
    const u = new URL(url);
    if (u.protocol !== "https:") return false;
    const id = (prefix: string) => u.pathname.startsWith(prefix) && u.pathname.length > prefix.length;
    if (host === "claude") return u.hostname === "claude.ai" && id("/chat/");
    if (host === "chatgpt") return (u.hostname === "chatgpt.com" || u.hostname === "chat.openai.com") && id("/c/");
    if (host === "gemini") return u.hostname === "gemini.google.com" && id("/app/");
  } catch {
    /* not an address */
  }
  return false;
}

function read(): Record<string, Convo[]> {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) || "{}") as Record<string, Convo[]>;
    return v && typeof v === "object" ? v : {};
  } catch {
    return {};
  }
}

/** Newest first. */
export function conversationsFor(notePath: string, host: string): Convo[] {
  return (read()[notePath] ?? []).filter((c) => c.host === host);
}

export function rememberConversation(notePath: string, host: string, url: string, at = Date.now()) {
  if (!isConversationUrl(host, url)) return;
  const all = read();
  const list = (all[notePath] ?? []).filter((c) => c.url !== url);
  all[notePath] = [{ host, url, at }, ...list].slice(0, MAX_PER_NOTE);
  localStorage.setItem(KEY, JSON.stringify(all));
}

export function convoLabel(c: Convo): string {
  return new Date(c.at).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
}
