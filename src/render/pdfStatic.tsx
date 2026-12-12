/**
 * The still page PDF Preview draws for every sheet you are not editing.
 * Export prints these same components (src/render/print.tsx), so the PDF
 * matches the preview.
 */
import { useEffect, useRef, useState } from "react";
import { NotePayload } from "../api";
import { ArrowInk } from "../ArrowInk";
import { arrowHeadPolygon, FoldMark, HlBounds, polyPoints, StrokeInk } from "../CanvasEditor";
import { FileChip } from "../fileChip";
import { collapsedIds } from "../group";
import { isMotion, mediaUrl } from "../media";
import { PdfView, type PdfCanvasView } from "../PdfView";
import { blocksToHtml } from "../richtext";
import { StillImage } from "../stillImage";

/** What one export page draws when PDF pages and notes are paged apart (Rust `PageFilter`). */
export type PageOnly = { ids: Set<string>; pdfSlots: [number, number, number, number][] };

/**
 * One collapsed fold (or a part of a tall one) on a fold appendix sheet (Rust `FoldSection`).
 * Collapsed folds print as a labelled marker (L1, L2, ...) and their contents follow the note's
 * pages under that label, so nothing in a fold is lost on paper.
 */
export type FoldSection = {
  fold: string;
  label: string;
  continued: boolean;
  /** Page (1-based) the fold's marker is on. */
  fromPage?: number | null;
  /** Canvas area shown, and its scale on the sheet. */
  x: number;
  y: number;
  w: number;
  h: number;
  scale: number;
  /** Heading's top-left on the sheet (DIP); the area starts FOLD_HEAD_DIP below. */
  left: number;
  top: number;
  ids: string[];
  pdfSlots: [number, number, number, number][];
};

/** Heading line above a fold on an appendix sheet. Same as Rust `FOLD_HEAD_DIP`. */
export const FOLD_HEAD_DIP = 26;

/** The folds of one appendix sheet, placed in sheet coordinates (DIP). */
export function FoldSections({ note, sections }: { note: NotePayload; sections: FoldSection[] }) {
  return (
    <>
      {sections.map((s, i) => {
        const fold = note.doc.canvas.objects.find((o) => o.id === s.fold);
        const reveal = new Set(fold?.type === "group" ? fold.children : s.ids);
        return (
          <div key={`${s.fold}-${i}`}>
            <div className="fold-section-head" style={{ left: s.left, top: s.top, height: FOLD_HEAD_DIP }}>
              <span className="fold-section-label">{s.label}</span>
              {s.continued ? (
                <span className="fold-section-from">(continued)</span>
              ) : s.fromPage ? (
                <span className="fold-section-from">· from page {s.fromPage}</span>
              ) : null}
            </div>
            <div
              className="pdf-static"
              style={{
                position: "absolute",
                left: s.left,
                top: s.top + FOLD_HEAD_DIP,
                width: s.w * s.scale,
                height: s.h * s.scale,
                overflow: "hidden",
              }}
            >
              <div style={{ position: "absolute", transformOrigin: "0 0", transform: `scale(${s.scale}) translate(${-s.x}px, ${-s.y}px)` }}>
                <PdfStatic
                  note={note}
                  view={{ x: s.x, y: s.y, w: s.w, h: s.h }}
                  only={{ ids: new Set(s.ids), pdfSlots: s.pdfSlots }}
                  reveal={reveal}
                />
              </div>
            </div>
          </div>
        );
      })}
    </>
  );
}

export function LazyPdfStatic({
  note,
  view,
  scale,
  originX,
  originY,
  only,
  foldLabels,
  onActivate,
}: {
  note: NotePayload;
  view: PdfCanvasView;
  scale: number;
  originX: number;
  originY: number;
  only: PageOnly | null;
  foldLabels?: Record<string, string>;
  onActivate: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [near, setNear] = useState(false);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const root = el.closest(".pdf-scroll");
    const io = new IntersectionObserver(
      ([entry]) => setNear(entry.isIntersecting),
      { root: root instanceof Element ? root : null, rootMargin: "800px 0px" },
    );
    io.observe(el);
    return () => io.disconnect();
  }, []);
  return (
    <div className="pdf-static" ref={ref} onPointerDown={onActivate}>
      {near && (
        <div
          style={{
            position: "absolute",
            transformOrigin: "0 0",
            transform: `scale(${scale}) translate(${-originX}px, ${-originY}px)`,
          }}
        >
          <PdfStatic note={note} view={view} only={only} foldLabels={foldLabels} />
        </div>
      )}
    </div>
  );
}

export function PdfStatic({
  note,
  view,
  only,
  stamp,
  foldLabels,
  reveal,
}: {
  note: NotePayload;
  view: PdfCanvasView;
  only: PageOnly | null;
  /** Export: these PDF objects (by id) are left empty here and placed as vector graphics afterwards. */
  stamp?: Set<string>;
  /** Collapsed folds' labels (L1, ...), shown beside their markers. */
  foldLabels?: Record<string, string>;
  /** Members of a collapsed fold to draw anyway (its section on an appendix sheet). */
  reveal?: Set<string>;
}) {
  const hidden = collapsedIds(note.doc.canvas.objects);
  const slotClip = only?.pdfSlots.length
    ? `path('${only.pdfSlots.map(([x, y, w, h]) => `M${x} ${y}H${x + w}V${y + h}H${x}Z`).join("")}')`
    : null;
  return (
    <>
      {[...note.doc.canvas.objects]
        .sort((a, b) => (a.type === "pdf" ? 0 : 1) - (b.type === "pdf" ? 0 : 1) || a.z - b.z)
        .map((o) => {
          if (hidden.has(o.id) && !reveal?.has(o.id)) return null;
          if (only && o.type !== "pdf" && !only.ids.has(o.id)) return null;
          if (only && o.type === "pdf" && !slotClip) return null;
          if (o.type === "text") {
            return (
              <div
                key={o.id}
                className="content"
                style={{
                  position: "absolute",
                  left: o.x,
                  top: o.y,
                  width: o.width,
                  zIndex: 2 + o.z,
                  fontSize: "11pt",
                  lineHeight: 1.5,
                }}
                dangerouslySetInnerHTML={{ __html: blocksToHtml(o.blocks) }}
              />
            );
          }
          if (o.type === "image") {
            const info = note.media[o.media];
            return info ? (
              <StillImage
                key={o.id}
                src={mediaUrl(o.media)}
                still={isMotion(info)}
                style={{ position: "absolute", left: o.x, top: o.y, width: o.width, height: o.height, zIndex: 2 + o.z }}
              />
            ) : null;
          }
          if (o.type === "file") return <FileChip key={o.id} obj={o} selected={false} onPointerDown={() => {}} />;
          if (o.type === "group") {
            if (!o.collapsed) return null;
            return (
              <div key={o.id} className="fold-mark" style={{ position: "absolute", left: o.marker_x ?? o.x, top: o.marker_y ?? o.y, width: 28, height: 28, zIndex: 2 + o.z }}>
                <FoldMark />
                {foldLabels?.[o.id] && <span className="fold-mark-label">{foldLabels[o.id]}</span>}
              </div>
            );
          }
          if (o.type === "pdf") {
            const view_ = (
              <PdfView
                key={o.id}
                obj={o}
                size={note.media[o.media]?.size ?? 0}
                stamp={!!stamp?.has(o.id) && !o.masks?.length}
                view={view}
                active={false}
                chosen={[]}
                zoom={1}
                onChoose={() => {}}
                onLayout={() => {}}
                onDrop={() => {}}
                onSeparate={() => {}}
                onMove={() => {}}
                onResize={() => {}}
                shiftHeld={false}
                onToggleLock={() => {}}
              />
            );
            return slotClip ? (
              <div key={o.id} style={{ position: "absolute", left: 0, top: 0, width: 0, height: 0, clipPath: slotClip }}>
                {view_}
              </div>
            ) : (
              view_
            );
          }
          const it = o.item;
          return (
            <svg
              key={o.id}
              className={it.kind === "stroke" && it.highlighter ? "hl" : undefined}
              style={{
                position: "absolute",
                left: o.x,
                top: o.y,
                overflow: "visible",
                width: 1,
                height: 1,
                zIndex: 2 + o.z,
              }}
            >
              {it.kind === "stroke" && (
                <StrokeInk
                  pts={it.points}
                  parts={it.parts}
                  width={it.width}
                  color={it.color}
                  hl={!!it.highlighter}
                  pressure={it.pressure}
                />
              )}
              {it.kind === "stroke" && it.highlighter && (
                <HlBounds pts={[...it.points, ...(it.parts ?? []).flat()]} width={it.width} />
              )}
              {it.kind === "shape" && it.shape === "rect" && (
                <rect width={it.w} height={it.h} fill={it.fill ?? "none"} stroke={it.color} strokeWidth={it.width} />
              )}
              {it.kind === "shape" && it.shape === "ellipse" && (
                <ellipse cx={it.w / 2} cy={it.h / 2} rx={it.w / 2} ry={it.h / 2} fill={it.fill ?? "none"} stroke={it.color} strokeWidth={it.width} />
              )}
              {it.kind === "arrow" && (
                <>
                  <ArrowInk item={it} />
                  {it.tail_style && it.tail_style !== "none" && (
                    <polygon points={polyPoints(arrowHeadPolygon(it.c1, it.tail, it.width))} fill={it.color} />
                  )}
                </>
              )}
              {it.kind === "shape" && (it.shape === "triangle" || it.shape === "diamond") && (
                <polygon
                  points={
                    it.shape === "triangle"
                      ? `${it.w / 2},0 ${it.w},${it.h} 0,${it.h}`
                      : `${it.w / 2},0 ${it.w},${it.h / 2} ${it.w / 2},${it.h} 0,${it.h / 2}`
                  }
                  fill={it.fill ?? "none"}
                  stroke={it.color}
                  strokeWidth={it.width}
                />
              )}
            </svg>
          );
        })}
    </>
  );
}
