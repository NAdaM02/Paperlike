import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api } from "./api";
import { CHAT_NAME, ChatHost, setSitePref } from "./chat";
import { IcCheck, IcChevron } from "./icons";
import { useCoverNative } from "./nativeCover";

const labelKey = (host: ChatHost) => `pl.model.label.${host}`;

type Group = { title: string; toggle: boolean; options: { label: string; desc: string; selected: boolean }[] };

/**
 * How a chat site answers, in a card's header: the model's name and a small arrow. Its menu lists
 * what the site itself offers this account (models, a thinking level, a Think switch), read from
 * the site's own controls in the hidden chat view, and a pick is made there too. The model and
 * switches are remembered per site so new chats start the same way. Never sends a question.
 */
export function ModelPicker({
  host,
  busy,
  canOpen,
  refresh,
}: {
  host: ChatHost;
  /** This card is waiting for an answer: the chat page is in use. */
  busy: boolean;
  /** False while any card is asking (the shared chat view is in use). */
  canOpen: () => boolean;
  /** Changes when an answer arrives: the chat view is up, so what it shows is read again. */
  refresh: number;
}) {
  const [label, setLabel] = useState(() => localStorage.getItem(labelKey(host)) ?? "");
  const [open, setOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const [groups, setGroups] = useState<Group[]>([]);
  const [note, setNote] = useState("");
  const [at, setAt] = useState<{ left: number; top: number } | null>(null);
  const btnRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const hostRef = useRef(host);
  hostRef.current = host;

  const remember = (h: ChatHost, text: string) => {
    if (!text) return;
    localStorage.setItem(labelKey(h), text);
    if (hostRef.current === h) setLabel(text);
  };

  // Another site: its own name (the last one seen), and no menu left open.
  useEffect(() => {
    setLabel(localStorage.getItem(labelKey(host)) ?? "");
    setOpen(false);
    setGroups([]);
    setNote("");
  }, [host]);

  // After an answer the chat view is up: read what it shows now (clicks nothing).
  useEffect(() => {
    if (!refresh) return;
    const h = host;
    void api
      .chatModel(h, "read")
      .then((r) => r.ok && remember(h, r.current ?? ""))
      .catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [refresh]);

  useCoverNative(open, ".qa-modelmenu");

  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => {
      const t = e.target as Node;
      if (btnRef.current?.contains(t) || menuRef.current?.contains(t)) return;
      setOpen(false);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      setOpen(false);
    };
    document.addEventListener("mousedown", away);
    document.addEventListener("keydown", key, true);
    return () => {
      document.removeEventListener("mousedown", away);
      document.removeEventListener("keydown", key, true);
    };
  }, [open]);

  // Under the button, inside the window and left of the Ask pane.
  useLayoutEffect(() => {
    if (!open) return;
    const r = btnRef.current?.getBoundingClientRect();
    if (!r) return;
    const askW = parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--ask-w")) || 0;
    const w = menuRef.current?.offsetWidth ?? 240;
    setAt({ left: Math.max(4, Math.min(r.left, window.innerWidth - askW - w - 4)), top: r.bottom + 6 });
  }, [open, groups, loading]);

  const toggle = () => {
    if (open) {
      setOpen(false);
      return;
    }
    if (!canOpen()) return;
    const h = host;
    setOpen(true);
    setLoading(true);
    setNote("");
    void api
      .chatModel(h, "list")
      .then((r) => {
        if (hostRef.current !== h) return;
        setGroups(r.groups ?? []);
        if (r.current) remember(h, r.current);
        if (!r.ok) setNote(r.why || "Couldn't read the choices.");
      })
      .catch((e) => hostRef.current === h && setNote(e instanceof Error ? e.message : String(e)))
      .finally(() => hostRef.current === h && setLoading(false));
  };

  const pick = (gi: number, oi: number) => {
    const h = host;
    const g = groups[gi];
    const o = g.options[oi];
    if (!g.toggle && o.selected) return;
    setLoading(true);
    setNote("");
    void api
      .chatModel(h, "set", g.title, o.label)
      .then((r) => {
        if (hostRef.current !== h) return;
        if (!r.ok) {
          setNote(r.why || "Couldn't change that.");
          return;
        }
        if (r.current) remember(h, r.current);
        // The first group of choices is the model; later ones (a thinking level) stay on the site.
        if (g.toggle) setSitePref(h, { toggle: o.label, on: !o.selected });
        else if (groups.findIndex((x) => !x.toggle) === gi) setSitePref(h, { model: o.label, shown: r.current });
        setGroups((cur) =>
          cur.map((x, i) =>
            i !== gi ? x : { ...x, options: x.options.map((y, j) => (x.toggle ? (j === oi ? { ...y, selected: !y.selected } : y) : { ...y, selected: j === oi })) },
          ),
        );
        // A switch leaves the menu open; picking a model closes it.
        if (!g.toggle) setOpen(false);
      })
      .catch((e) => hostRef.current === h && setNote(e instanceof Error ? e.message : String(e)))
      .finally(() => hostRef.current === h && setLoading(false));
  };

  const name = label || "Model";
  return (
    <>
      <button
        ref={btnRef}
        type="button"
        className={`qa-modelpick${open ? " on" : ""}`}
        disabled={busy}
        title={busy ? "Wait for the answer to change this" : `${CHAT_NAME[host]}: ${name}. Click to change.`}
        aria-label={`${CHAT_NAME[host]}: ${name}`}
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={toggle}
      >
        <span>{name}</span>
        <IcChevron size={9} />
      </button>
      {open &&
        createPortal(
          <div
            ref={menuRef}
            className="qa-modelmenu"
            role="listbox"
            aria-label={`${CHAT_NAME[host]} choices`}
            style={at ? { left: at.left, top: at.top } : { visibility: "hidden" }}
          >
            {loading && !groups.length && <div className="qa-modelmenu-note">Reading the choices from {CHAT_NAME[host]}…</div>}
            {groups.map((g, gi) => (
              <div key={gi} className="qa-modelmenu-group">
                {groups.length > 1 && <div className="qa-modelmenu-title">{g.title}</div>}
                {g.options.map((o, oi) => (
                  <button
                    key={o.label}
                    type="button"
                    role={g.toggle ? "switch" : "option"}
                    aria-selected={g.toggle ? undefined : o.selected}
                    aria-checked={g.toggle ? o.selected : undefined}
                    disabled={loading}
                    className={`qa-modelmenu-item${o.selected ? " on" : ""}`}
                    onClick={() => pick(gi, oi)}
                  >
                    <span className="qa-modelmenu-name">
                      {o.label}
                      {o.desc && <small>{o.desc}</small>}
                    </span>
                    {g.toggle ? <span className={`qa-modelmenu-switch${o.selected ? " on" : ""}`} aria-hidden /> : o.selected && <IcCheck size={12} />}
                  </button>
                ))}
              </div>
            ))}
            {loading && !!groups.length && <div className="qa-modelmenu-note">Working…</div>}
            {note && <div className="qa-modelmenu-note err">{note}</div>}
          </div>,
          document.body,
        )}
    </>
  );
}
