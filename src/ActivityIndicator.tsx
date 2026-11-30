/* The header's activity indicator: invisible when idle, a ring while work runs.
   A finished AI task does not leave a badge. Failures stay until dismissed. */
import { useCoverNative } from "./nativeCover";
import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Activity, ActivityKind, activityExists, dismiss, fail, finish, markSeen, track, update, useActivities } from "./activity";
import { IcExport, IcReload, IcSpark } from "./icons";

/** Work shorter than this never shows, so quick saves and syncs don't flicker. */
const SHOW_AFTER_MS = 600;

const ICON: Record<ActivityKind, typeof IcSpark> = {
  ai: IcSpark,
  sync: IcReload,
  export: IcExport,
};

const CLOCK = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });

function stateText(a: Activity): string {
  if (a.detail) return a.detail;
  if (a.state === "running") return "Working…";
  if (a.state === "done") return `Done ${CLOCK.format(a.ended ?? Date.now())}`;
  if (a.state === "warn") return "Needs a look";
  return "Didn't finish";
}

/** The pinned PDF browser downloads once, in the background (render_export.rs). */
function useRenderDownload() {
  useEffect(() => {
    const id = "render-download";
    const off = listen<{ state: string; percent: number }>("render-download", ({ payload }) => {
      if (payload.state === "running") {
        if (!activityExists(id)) track(id, { kind: "export", title: "Getting the PDF engine (one time)" });
        update(id, { detail: `${payload.percent}%`, progress: payload.percent / 100 });
      } else if (payload.state === "done") finish(id, { detail: "Ready" });
      else fail(id, "Download failed. PDFs use this PC's browser meanwhile.");
    });
    return () => {
      void off.then((f) => f());
    };
  }, []);
}

/** Lecture PDFs are read into the search index in the background (search.rs). */
function usePdfIndex() {
  useEffect(() => {
    const id = "pdf-index";
    const off = listen<{ state: string; done: number; total: number }>("pdf-index", ({ payload }) => {
      if (payload.state === "running") {
        if (!activityExists(id)) track(id, { kind: "sync", title: "Reading lecture PDFs for search" });
        update(id, { detail: `${payload.done} / ${payload.total}`, progress: payload.total ? payload.done / payload.total : undefined });
      } else dismiss(id);
    });
    return () => {
      void off.then((f) => f());
    };
  }, []);
}

export function ActivityIndicator() {
  useRenderDownload();
  usePdfIndex();
  const all = useActivities();
  const [open, setOpen] = useState(false);
  useCoverNative(open, ".activity-pop");
  const [now, setNow] = useState(() => Date.now());
  const rootRef = useRef<HTMLDivElement>(null);

  const running = all.filter((a) => a.state === "running");
  const settled = running.filter((a) => now - a.started >= SHOW_AFTER_MS);
  const failed = all.some((a) => a.state === "error" && a.unseen);
  const warned = all.some((a) => a.state === "warn" && a.unseen);
  // A finished question leaves no mark. A podcast does: it says where the audio went, or offers Insert.
  const finished = all.some((a) => a.state === "done" && a.unseen && (a.kind !== "ai" || a.id === "podcast"));

  // Re-render once a just-started task passes the show delay.
  useEffect(() => {
    const t0 = Date.now();
    setNow(t0);
    const young = all.filter((a) => a.state === "running" && t0 - a.started < SHOW_AFTER_MS);
    if (!young.length) return;
    const wait = Math.min(...young.map((a) => a.started + SHOW_AFTER_MS - t0));
    const t = window.setTimeout(() => setNow(Date.now()), wait + 10);
    return () => window.clearTimeout(t);
  }, [all]);

  useEffect(() => {
    if (!open) return;
    markSeen();
    const away = (e: PointerEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("keydown", esc);
    };
  }, [open, all]);

  const visible = settled.length > 0 || failed || warned || finished || open;
  if (!visible) return null;

  const lead = settled[0] ?? all[0];
  const Icon = lead ? ICON[lead.kind] : IcSpark;
  const progress = settled.length === 1 ? settled[0].progress : undefined;
  const state = settled.length ? "running" : failed ? "error" : warned ? "warn" : "done";
  const label = settled.length
    ? `${settled.length} running: ${settled.map((a) => a.title).join(", ")}`
    : failed
      ? "Something didn't finish"
      : warned
        ? "Something needs a look"
        : "Finished";

  return (
    <div className="activity" ref={rootRef}>
      <button
        type="button"
        className="activity-btn"
        data-state={state}
        title={label}
        aria-label={label}
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
      >
        <svg className={`activity-ring ${progress == null ? "spin" : ""}`} viewBox="0 0 24 24" aria-hidden>
          <circle cx="12" cy="12" r="10.5" pathLength="100" strokeDasharray={progress == null ? "28 72" : `${Math.max(4, progress * 100)} 100`} />
        </svg>
        <Icon size={13} />
        {settled.length > 1 && <span className="activity-count">{settled.length}</span>}
      </button>
      {open && (
        <div className="activity-pop popover" role="list">
          {all.length === 0 && <p className="activity-empty">Nothing running.</p>}
          {all.map((a) => {
            const RowIcon = ICON[a.kind];
            return (
              <div key={a.id} className="activity-row" data-state={a.state} role="listitem">
                <button
                  type="button"
                  className="activity-row-main"
                  disabled={!a.open}
                  onClick={() => {
                    a.open?.();
                    setOpen(false);
                  }}
                >
                  <RowIcon size={14} />
                  <span className="activity-title">{a.title}</span>
                  <span className="activity-detail">{stateText(a)}</span>
                </button>
                {a.also && a.state === "done" && (
                  <button
                    type="button"
                    className="activity-also"
                    onClick={() => {
                      a.also?.run();
                      setOpen(false);
                    }}
                  >
                    {a.also.label}
                  </button>
                )}
                {a.state === "running" && a.cancel && (
                  <button type="button" className="activity-x" aria-label="Cancel" title="Cancel" onClick={() => a.cancel?.()}>
                    ■
                  </button>
                )}
                {a.state !== "running" && (
                  <button type="button" className="activity-x" aria-label="Remove" title="Remove" onClick={() => dismiss(a.id)}>
                    ×
                  </button>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
