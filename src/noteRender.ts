/**
 * Analyze images of a note area. The page is captured as it is painted (folds included),
 * at about 300 dpi so it stays readable. When that note isn't open, the same area is drawn
 * offscreen by the PDF export instead. Each image keeps an exact pixel <-> note mapping
 * (`AreaMap`), so answers can point back at places in the note later.
 */
import { api } from "./api";
import { areaContent, type NoteArea } from "./canvasAnchor";
import { capturePaintedArea } from "./pageCapture";

export type AreaShot = {
  path: string;
  /** Part of the area this image shows, in note units. */
  x: number;
  y: number;
  w: number;
  h: number;
  px_w: number;
  px_h: number;
  /** A downscaled view of the whole area, sent before its tiles. */
  overview: boolean;
};

export type AreaMap = {
  note: string;
  area: { x: number; y: number; w: number; h: number };
  shots: AreaShot[];
  /** JSON copy of this map beside the PNGs. */
  mapPath?: string | null;
};

export type RenderedArea = { previewB64: string; filePaths: string[]; map: AreaMap };

/** Note point under pixel (px, py) of shot `i`. */
export function pixelToNote(map: AreaMap, i: number, px: number, py: number): { x: number; y: number } {
  const s = map.shots[i];
  return { x: s.x + (px * s.w) / s.px_w, y: s.y + (py * s.h) / s.px_h };
}

/** Pixel of shot `i` over note point (x, y). */
export function noteToPixel(map: AreaMap, i: number, x: number, y: number): { px: number; py: number } {
  const s = map.shots[i];
  return { px: ((x - s.x) * s.px_w) / s.w, py: ((y - s.y) * s.px_h) / s.h };
}

/** Render `area` from its note; null when that note isn't open and the page can't be captured. */
export async function renderNoteArea(
  area: NoteArea,
  dpi = 300,
  hide: HTMLElement[] = [],
): Promise<RenderedArea | null> {
  // The page renderer draws the area from the note's objects, the way the PDF export does: no
  // panning, no overlays, any area of an open note, the same picture however it sits on screen.
  // Without it the painted screen is captured (it shows folds too), and a note that is not open
  // falls back to the built-in redraw.
  const content = areaContent(area);
  if (content) {
    try {
      const out = await api.renderNoteArea({ objects: content.objects, x: area.x, y: area.y, w: area.w, h: area.h, dpi, noteKey: area.key, engineOnly: true });
      if (out.shots.length) return asRendered(area, out);
    } catch (e) {
      console.warn("The page renderer failed; capturing the screen.", e);
    }
  }
  try {
    const painted = await capturePaintedArea(area, dpi, hide);
    if (painted) return painted;
  } catch (e) {
    console.warn("Capturing the page failed.", e);
  }
  if (!content) return null;
  const out = await api.renderNoteArea({ objects: content.objects, x: area.x, y: area.y, w: area.w, h: area.h, dpi, noteKey: area.key });
  if (!out.shots.length) return null;
  return asRendered(area, out);
}

function asRendered(area: NoteArea, out: Awaited<ReturnType<typeof api.renderNoteArea>>): RenderedArea {
  return {
    previewB64: out.shots[0].png_b64,
    filePaths: out.shots.map((s) => s.path),
    map: {
      note: area.key,
      area: { x: area.x, y: area.y, w: area.w, h: area.h },
      shots: out.shots.map(({ path, x, y, w, h, px_w, px_h, overview }) => ({ path, x, y, w, h, px_w, px_h, overview })),
      mapPath: out.map_path,
    },
  };
}
