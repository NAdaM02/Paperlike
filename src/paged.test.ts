import { describe, expect, it } from "vitest";
import { NoteDocument, TextObject } from "./api";
import { PAGE_GAP, PAGE_H, defaultPaged, deletePage, duplicatePage, insertPage, pageAt, pageRect } from "./paged";

function textAt(id: string, y: number): TextObject {
  return {
    type: "text",
    id,
    x: 40,
    y,
    z: 1,
    width: 200,
    blocks: [{ kind: "p", indent: 0, bullet: null, align: "left", runs: [{ text: id }] }],
  };
}

function docWith(count: number, objs: TextObject[]): NoteDocument {
  return {
    format: "paperlike.note",
    version: 1,
    meta: { created: "", modified: "", app_version: "1.0.0" },
    canvas: { objects: objs, paged: defaultPaged(count) },
  };
}

describe("paged helpers", () => {
  it("maps coordinates to pages and rejects the desk/gaps", () => {
    const p = defaultPaged(2);
    expect(pageAt(p, 100, 100)).toBe(0);
    expect(pageAt(p, -1, 100)).toBe(-1);
    expect(pageAt(p, 800, 100)).toBe(-1);
    expect(pageAt(p, 100, PAGE_H + 10)).toBe(-1);
    expect(pageAt(p, 100, PAGE_H + PAGE_GAP + 10)).toBe(1);
    expect(pageRect(p, 1)).toEqual({ x: 0, y: PAGE_H + PAGE_GAP, w: 794, h: PAGE_H });
  });

  it("shifts objects on insertPage and deletePage", () => {
    const step = PAGE_H + PAGE_GAP;
    const doc = docWith(2, [textAt("p0", 100), textAt("p1", step + 100)]);
    const inserted = insertPage(doc, 1);
    expect(inserted.canvas.paged?.count).toBe(3);
    expect(inserted.canvas.objects.find((o) => o.id === "p0")?.y).toBe(100);
    expect(inserted.canvas.objects.find((o) => o.id === "p1")?.y).toBe(step * 2 + 100);

    const deleted = deletePage(inserted, 1);
    expect(deleted.canvas.paged?.count).toBe(2);
    expect(deleted.canvas.objects.find((o) => o.id === "p1")?.y).toBe(step + 100);
  });

  it("duplicates a page with new object ids", () => {
    const step = PAGE_H + PAGE_GAP;
    const doc = docWith(2, [textAt("p0", 100), textAt("p1", step + 100)]);
    const dup = duplicatePage(doc, 0);
    expect(dup.canvas.paged?.count).toBe(3);
    expect(dup.canvas.objects).toHaveLength(3);
    const copy = dup.canvas.objects.find((o) => o.id !== "p0" && o.id !== "p1")!;
    expect(copy.y).toBe(step + 100);
    expect(dup.canvas.objects.find((o) => o.id === "p1")?.y).toBe(step * 2 + 100);
  });

  it("duplicatePage does not share cross-page group children with original objects", () => {
    const step = PAGE_H + PAGE_GAP;
    const doc: NoteDocument = {
      format: "paperlike.note",
      version: 1,
      meta: { created: "", modified: "", app_version: "1.0.0" },
      canvas: {
        paged: defaultPaged(2),
        objects: [
          textAt("c0", 120),
          textAt("c1", step + 120),
          { type: "group", id: "g0", x: 20, y: 80, z: 0, width: 300, children: ["c0", "c1"] },
        ],
      },
    };
    const dup = duplicatePage(doc, 0);
    const clonedGroup = dup.canvas.objects.find((o) => o.type === "group" && o.id !== "g0");
    expect(clonedGroup && clonedGroup.type === "group").toBe(true);
    if (clonedGroup && clonedGroup.type === "group") {
      expect(clonedGroup.children).toHaveLength(1);
      expect(clonedGroup.children).not.toContain("c0");
      expect(clonedGroup.children).not.toContain("c1");
    }
  });
});
