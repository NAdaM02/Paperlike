import { useEffect, useState } from "react";
import { api } from "./api";
import { Modal } from "./ui";

/** Sent after every Link and Unlink, so the Study bar and the pane watcher re-read the link. */
export const LINK_CHANGED = "pl:gnb-link-changed";

export function linkChanged() {
  window.dispatchEvent(new Event(LINK_CHANGED));
}

/**
 * Confirms and performs Unlink for one notebook folder. When its Lectures/Exercises twin uses the
 * same Gemini notebook, a box (ticked by default, since they were linked together) unlinks it too.
 * Nothing in Google changes.
 */
export function UnlinkDialog({
  notebook,
  name,
  title,
  onDone,
  onClose,
}: {
  /** The notebook folder. */
  notebook: string;
  name: string;
  /** The Gemini notebook's title, when it was saved with the link. */
  title?: string | null;
  onDone: (message: string) => void;
  onClose: () => void;
}) {
  const [twin, setTwin] = useState<{ name: string; linked: boolean } | null>(null);
  const [also, setAlso] = useState(true);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let off = false;
    void api.gnbSibling(notebook).then((s) => !off && setTwin(s)).catch(() => {});
    return () => {
      off = true;
    };
  }, [notebook]);
  const shared = !!twin?.linked;

  const run = async () => {
    setBusy(true);
    try {
      const r = await api.gnbUnlink(notebook, shared && also);
      linkChanged();
      onDone(r.unlinked.length ? `Unlinked ${r.unlinked.join(" and ")}.` : "It was not linked.");
    } catch (e) {
      onDone(e instanceof Error ? e.message : String(e));
    }
    onClose();
  };

  return (
    <Modal
      title={`Unlink ${name}?`}
      onClose={onClose}
      actions={
        <>
          <button className="btn outline" type="button" onClick={onClose}>
            Cancel
          </button>
          <button className="btn primary" type="button" disabled={busy} onClick={() => void run()}>
            Unlink
          </button>
        </>
      }
    >
      <p className="muted" style={{ marginTop: 0 }}>
        {title ? `“${title}”` : "The Gemini notebook"} stays in Google with its sources. You can link it again from the Study pane.
      </p>
      {shared && twin && (
        <label className="nb-also">
          <input type="checkbox" checked={also} onChange={(e) => setAlso(e.target.checked)} /> Also unlink {twin.name}
        </label>
      )}
    </Modal>
  );
}
