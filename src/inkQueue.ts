/**
 * Pen strokes written in quick succession are saved together, in one update, once the pen pauses.
 * Saving each stroke as the next one began re-rendered the whole note inside that pen-down, so
 * the new stroke's first ink waited for it. Each stroke still gets its own undo step.
 */
import type { DrawingObject, NoteDocument } from "./api";
import { pruneGroups, withChild } from "./group";

/** A finished stroke that is not in the note yet. */
export type PendingStroke = {
  obj: DrawingObject;
  /** Fold the stroke was drawn into. */
  groupId: string | null;
  /** Lowest point of the stroke, for auto-added pages; 0 when that is off. */
  yBot: number;
};

/**
 * `doc` with `strokes` added in order. A stroke already in `doc` (same id) is left alone, so the
 * same list can be applied to a document that has some of them already.
 * `grow` adds a page when a stroke ends near the bottom of the last one.
 */
export function addStrokes(
  doc: NoteDocument,
  strokes: readonly PendingStroke[],
  grow: (doc: NoteDocument, yBot: number) => NoteDocument = (d) => d,
): NoteDocument {
  if (!strokes.length) return doc;
  const have = new Set(doc.canvas.objects.map((o) => o.id));
  let objs = doc.canvas.objects;
  const adds: DrawingObject[] = [];
  for (const s of strokes) {
    if (have.has(s.obj.id)) continue;
    have.add(s.obj.id);
    if (s.groupId) objs = withChild(objs, s.obj.id, s.groupId);
    adds.push(s.obj);
  }
  if (!adds.length) return doc;
  let next: NoteDocument = { ...doc, canvas: { ...doc.canvas, objects: pruneGroups([...objs, ...adds]) } };
  for (const s of strokes) if (s.yBot > 0) next = grow(next, s.yBot);
  return next;
}

/**
 * The undo step before each stroke of a batch: the document as it was, plus everything saved
 * before that stroke. `before` are strokes already sent to the note but maybe not in it yet.
 */
export function undoBases(
  before: readonly PendingStroke[],
  batch: readonly PendingStroke[],
  grow?: (doc: NoteDocument, yBot: number) => NoteDocument,
): ((doc: NoteDocument) => NoteDocument)[] {
  return batch.map((_, i) => {
    const prior = [...before, ...batch.slice(0, i)];
    return (doc: NoteDocument) => addStrokes(doc, prior, grow);
  });
}
