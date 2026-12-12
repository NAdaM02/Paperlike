/**
 * Print page for paperlike-render. Rust serves this bundle plus /job.json and
 * /media, then asks headless Chrome to print it. The sheets are the same
 * PdfStatic component PDF Preview uses.
 */
import React, { useEffect, useMemo, useState } from "react";
import ReactDOM from "react-dom/client";
import "katex/dist/katex.min.css";
import { NotePayload } from "../api";
import { setMediaBase } from "../media";
import "../styles.css";
import { FoldSections, PdfStatic, type FoldSection, type PageOnly } from "./pdfStatic";
import "./print.css";

type PrintPage = {
  x: number;
  y: number;
  w: number;
  h: number;
  scale: number;
  ox: number;
  oy: number;
  clip: boolean;
  ids?: string[];
  pdfSlots?: [number, number, number, number][];
  title?: string;
  titleBlock: number;
  number: number;
  total: number;
  /** A fold appendix sheet: these folds instead of a canvas area. */
  sections?: FoldSection[];
};

type JobNote = {
  payload: NotePayload;
  sheet: { w: number; h: number; margin: number };
  pages: PrintPage[];
  /** Collapsed folds' labels (L1, ...), beside their markers. */
  foldLabels?: Record<string, string>;
};

type Job = {
  /** PDF objects (by id) printed as empty slots; Rust places their pages as vector graphics. */
  stampIds?: string[];
  pageNumbers: boolean;
  exportDate: boolean;
  date: string;
  notes: JobNote[];
};

function onlyOf(page: PrintPage): PageOnly | null {
  if (!page.ids) return null;
  return { ids: new Set(page.ids), pdfSlots: page.pdfSlots ?? [] };
}

function Sheet({
  note,
  page,
  sheet,
  pageNumbers,
  date,
  stamp,
}: {
  note: JobNote;
  page: PrintPage;
  sheet: JobNote["sheet"];
  pageNumbers: boolean;
  date: string | null;
  stamp: Set<string>;
}) {
  const z = page.scale;
  const landscape = sheet.w > sheet.h;
  const frame: React.CSSProperties = page.clip
    ? { position: "absolute", left: page.ox, top: page.oy, width: page.w * z, height: page.h * z, overflow: "hidden" }
    : { position: "absolute", inset: 0 };
  const view = {
    x: page.x,
    y: page.y,
    w: page.clip ? page.w : (sheet.w - 2 * sheet.margin) / page.scale,
    h: page.clip ? page.h : Math.max(1, (sheet.h - 2 * sheet.margin - page.titleBlock) / page.scale),
  };
  if (page.sections) {
    return (
      <div className={`pdf-page print-sheet ${landscape ? "landscape" : "portrait"}`}>
        <FoldSections note={note.payload} sections={page.sections} />
        {pageNumbers && (
          <div className="print-mark" style={{ bottom: 14, left: 0, right: 0, textAlign: "center", fontSize: 11 }}>
            {page.number} / {page.total}
          </div>
        )}
        {date && (
          <div className="print-mark" style={{ bottom: 14, left: sheet.margin, fontSize: "9pt" }}>
            {date}
          </div>
        )}
      </div>
    );
  }
  return (
    <div className={`pdf-page print-sheet ${landscape ? "landscape" : "portrait"}`}>
      <div
        className="content-clip"
        style={{
          left: sheet.margin,
          top: sheet.margin,
          width: sheet.w - 2 * sheet.margin,
          height: sheet.h - 2 * sheet.margin,
        }}
      >
        {page.title ? (
          <div className="pdf-title" style={{ height: page.titleBlock, fontSize: "15pt" }}>
            {page.title}
          </div>
        ) : null}
        <div className="pdf-content" style={{ top: page.titleBlock, height: sheet.h - 2 * sheet.margin - page.titleBlock }}>
          <div style={frame}>
            <div
              className="pdf-static"
              style={{ position: "absolute", inset: 0 }}
            >
              <div
                style={{
                  position: "absolute",
                  transformOrigin: "0 0",
                  transform: `scale(${z}) translate(${-page.x}px, ${-page.y}px)`,
                }}
              >
                <PdfStatic note={note.payload} view={view} only={onlyOf(page)} stamp={stamp} foldLabels={note.foldLabels} />
              </div>
            </div>
          </div>
        </div>
      </div>
      {pageNumbers && (
        <div className="print-mark" style={{ bottom: 14, left: 0, right: 0, textAlign: "center", fontSize: 11 }}>
          {page.number} / {page.total}
        </div>
      )}
      {date && (
        <div className="print-mark" style={{ bottom: 14, left: sheet.margin, fontSize: "9pt" }}>
          {date}
        </div>
      )}
    </div>
  );
}

type Stamp = { sheet: number; key: string; page: number; x: number; y: number; w: number; h: number; clip: number[] };

/**
 * Where each lecture page goes, in px from its sheet's top left, for the Rust side to place
 * (src-tauri/src/pdfstamp.rs). A page belongs to a sheet when it is on that sheet's content
 * area and, where the sheet lists its PDF slots, is one of them.
 */
function collectStamps(pages: PrintPage[]): Stamp[] {
  const out: Stamp[] = [];
  document.querySelectorAll<HTMLElement>(".print-sheet").forEach((sheet, i) => {
    const sr = sheet.getBoundingClientRect();
    const area = sheet.querySelector<HTMLElement>(".content-clip")?.getBoundingClientRect();
    if (!area) return;
    const listed = pages[i]?.pdfSlots;
    sheet.querySelectorAll<HTMLElement>("[data-stamp]").forEach((el) => {
      const r = el.getBoundingClientRect();
      if (r.right <= area.left + 1 || r.left >= area.right - 1 || r.bottom <= area.top + 1 || r.top >= area.bottom - 1) return;
      const [key, page] = (el.dataset.stamp ?? "").split("|");
      if (listed?.length) {
        const [x, y, w, h] = (el.dataset.slot ?? "").split(",").map(Number);
        const hit = listed.some(([ax, ay, aw, ah]) => Math.abs(ax - x) < 1 && Math.abs(ay - y) < 1 && Math.abs(aw - w) < 1 && Math.abs(ah - h) < 1);
        if (!hit) return;
      }
      out.push({
        sheet: i,
        key,
        page: Number(page),
        x: r.left - sr.left,
        y: r.top - sr.top,
        w: r.width,
        h: r.height,
        clip: [area.left - sr.left, area.top - sr.top, area.width, area.height],
      });
    });
  });
  return out;
}

/** Fonts, images and PDF canvases, then a flag Chrome's printer waits for. */
async function markReady(job: Job | null) {
  const start = performance.now();
  while (performance.now() - start < 20000) {
    await document.fonts.ready;
    const imgs = [...document.images];
    const imgsOk = imgs.every((img) => img.complete);
    const canvases = [...document.querySelectorAll("canvas")];
    const canvasOk = canvases.every((c) => c.classList.contains("ready"));
    if (document.querySelector(".print-sheet") && imgsOk && canvasOk) {
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      (window as unknown as { __plStamps: Stamp[] }).__plStamps = job ? collectStamps(job.notes.flatMap((n) => n.pages)) : [];
      document.documentElement.dataset.ready = "1";
      return;
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  document.documentElement.dataset.ready = "1";
}

function PrintApp() {
  const [job, setJob] = useState<Job | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    setMediaBase(`${location.origin}/media`);
    fetch("/job.json")
      .then((r) => {
        if (!r.ok) throw new Error(`job ${r.status}`);
        return r.json() as Promise<Job>;
      })
      .then(setJob)
      .catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)));
  }, []);
  useEffect(() => {
    if (job || error) void markReady(job);
  }, [job, error]);
  const stamp = useMemo(() => new Set(job?.stampIds ?? []), [job]);
  if (error) return <pre>{error}</pre>;
  if (!job) return null;
  const date = job.exportDate ? job.date : null;
  return (
    <div className="pdf-scroll print-root">
      {job.notes.map((note, ni) =>
        note.pages.map((page, pi) => (
          <Sheet key={`${ni}-${pi}`} note={note} page={page} sheet={note.sheet} pageNumbers={job.pageNumbers} date={date} stamp={stamp} />
        )),
      )}
    </div>
  );
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <PrintApp />
  </React.StrictMode>,
);
