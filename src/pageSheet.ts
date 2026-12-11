import { CanvasObject, NotePayload } from "./api";
import { pageSize, pagedOf } from "./paged";

export const A4 = { w: 794, h: 1123, margin: 40 };
export const A4_LANDSCAPE = { w: 1123, h: 794, margin: 40 };

/** True when wide PDF slides make up at least 60% of total PDF page area. */
export function autoLandscape(objects: CanvasObject[]): boolean {
  let wide = 0;
  let all = 0;
  for (const obj of objects) {
    if (obj.type !== "pdf") continue;
    const w = Math.max(1, obj.pageWidth);
    for (let i = 0; i < obj.pages.length; i++) {
      const raw = obj.aspects[i];
      const a = typeof raw === "number" && Number.isFinite(raw) && raw > 0 ? raw : 1.294;
      const area = w * w * a;
      all += area;
      if (a < 0.9) wide += area;
    }
  }
  return all > 0 && wide / all >= 0.6;
}

/** Export sheet of a note: paged note sheet, explicit orientation, or auto-landscape for slide decks. */
export function sheetOf(n: NotePayload | null | undefined) {
  const paged = pagedOf(n?.doc.canvas);
  if (paged) {
    const s = pageSize(paged);
    return { w: s.w, h: s.h, margin: 0 };
  }
  const o = n?.doc.canvas.page_orientation;
  if (o === "landscape") return A4_LANDSCAPE;
  if (o === "portrait") return A4;
  return n && autoLandscape(n.doc.canvas.objects) ? A4_LANDSCAPE : A4;
}
