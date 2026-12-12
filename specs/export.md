# Spec: Export & PDF Preview

Covers exporting notes/notebooks to `.pdf` and `.md`, the automatic
page-fitting algorithm, the PDF Preview view mode, and the multi-note export flow.
The `.md` *syntax* itself is specified in [`md.md`](md.md).

Decision already made by the project owner: pages are determined **at export time**
from where content sits on the canvas (OneNote-like), and switching to PDF Preview
**locks** the computed borders and size.

## 0. How a PDF is made

The app and `paperlike export` make PDFs the same way (`src-tauri/src/render_export.rs`):

1. Rust computes the pages ([§1](#1-page-fitting-algorithm-pdf)) and serves a print page
   (`print.html`, built from `src/render/`) that draws every sheet with the same
   `PdfStatic` component PDF Preview uses.
2. A headless browser prints that page (`Page.printToPDF`), so the PDF has the same
   layout, fonts, KaTeX math, ink and highlighter blending as the screen, with text
   that can be selected.
3. **Lecture PDFs** are left as empty slots on the printed page and each source page is
   then placed under it as a vector Form XObject (`pdfstamp.rs`, `lopdf`). A PDF with
   cover-up masks, or one that lies over a lower-z PDF printed as pictures, stays a
   picture (pages sit under everything the browser prints, so z-order must hold).
   If placing a page fails, the whole file is printed again with pictures.
4. Pages keep their note's paper: a portrait and a landscape note merged into one file
   give pages of both sizes.

**Browser.** A pinned `chrome-headless-shell` (version and SHA-256 are constants in
`render_export.rs`), downloaded once into `%LOCALAPPDATA%\Paperlike\cache\render` in the
background (progress shows in the activity indicator). Until it is there, Chrome or Edge
on the PC prints. One browser stays warm for a minute after an export; exports in a
process run one at a time. All browsers share one profile folder (`cache\render\profile`).
A browser left behind by a crash is stopped and the launch tried again.

**Fonts.** Notes are set in Segoe UI. A PC that has it uses it; any other machine gets
the bundled Selawik (Latin only, same metrics) and falls back to its own sans font for
Greek and Cyrillic.

**Areas as pictures.** The same print page can draw a rectangle of a note as a PNG
(`render_export::try_render_area`, `Page.captureScreenshot` at the requested dpi; the editor's current
objects are sent, so unsaved edits are in it). `noteRender.renderNoteArea` uses it first: nothing from the
screen, any part of an open note, the same picture however the note is scrolled. It serves the quick
question's area, the quiz area and the Study pane's handwriting transcription. Without a browser the
painted screen is captured instead (it shows folds), and a note that is not open uses the built-in
redraw. Lecture PDFs are drawn as pictures in an area. **The Analyze overlay itself still captures the
painted screen** (`Analyze.captureArea`), the version known to include folds and every overlay-free
detail; moving it to the renderer waits until the renderer's pictures have been compared with it by eye.

**Fallback.** If the print bundle or a browser is missing or the print fails, the
built-in `printpdf` exporter writes the file (no math rendering, built-in fonts), as
does `PAPERLIKE_RENDER=0`. Brief and Ask attachments still use `printpdf`. **Cancel**
stops the browser; the built-in exporter cannot be stopped midway, so its file is
removed when Cancel came in.

The installed app ships the print page in `print\` beside the exe.

---

## 1. Page-fitting algorithm (PDF)

Input: the note's canvas objects. Output: an ordered list of pages, each a rectangle
in canvas coordinates, plus the paper size.

Constants (v1; a later settings UI may expose them):

- Paper: **A4 portrait** (210 × 297 mm = 794 × 1123 DIP at 96 DPI).
- Page margins: 40 DIP on all sides → content area 714 × 1043 DIP per page.
- Rendering scale: **1 canvas DIP = 1/96 inch on paper** (no auto-shrink), except
  the width rule below.

Algorithm:

1. **Content bounding box** `B` = union of all object bounding boxes (text windows
   use their rendered height). Empty note → single empty page.
2. **Horizontal fit**: if `B.width` ≤ content-area width, there is one page column,
   x-anchored at `B.left`. If wider, apply a single uniform **scale-down factor**
   `s = contentWidth / B.width` to the whole export (never scale up, never split
   horizontally — matches "figures out page size from where boxes are placed" with
   the least surprise).
3. **Vertical pagination**: starting at `B.top`, cut page-height slices downward
   until `B.bottom` is covered. For each tentative cut line `y`:
   - If the line crosses a **text line** (any line of any text window), move the cut
     up to just above that text line (text lines are never split).
   - If the line crosses an **image or drawing** whose height ≤ content-area height,
     move the cut up to just above that object (push it whole onto the next page).
     Objects taller than a page are split at the raw cut line.
   - A cut may move up at most 40% of the page height for these avoidance rules;
     beyond that, cut at the raw line (prevents pathological loops).
4. Each page renders its slice of the canvas at scale `s` into the content area,
   top-aligned, x-anchored as computed in step 2. A joined PDF object is part of
   that slice: each of its pages is painted from the original file, in the same
   arrangement as on the canvas, both in PDF Preview and in the exported PDF.

### 1.0 Folds

An **open** fold prints in place: its members are part of the page like any other object
(the fold's frame and wash are not printed). A **collapsed** fold prints as its marker, and
its contents are not lost:

- Every collapsed fold with visible content gets a label **L1, L2, …**, per note, in reading
  order of the markers (top to bottom, then left to right). The label prints beside the marker.
  A collapsed fold with nothing to show keeps a plain marker. Labels exist only in the PDF;
  the canvas marker has none.
- After the note's last page come **fold sheets**: each fold under a heading `L3 · from page 2`
  (the page its marker is on), its members drawn as on the canvas, at the note's scale (shrunk
  only if wider than the content width). Folds stack on a sheet, 18 DIP apart, while they fit;
  one that does not fit starts the next sheet. One taller than a sheet runs on over the next
  sheets with the cut rules of step 3, the later parts headed `L3 (continued)`; it begins on
  the current sheet when at least a third of it is free.
- A multi-note export puts each note's fold sheets after that note's pages; labels restart per
  note. Paged notes (.notp) get them after their fixed pages. Page numbers count them.
- Layout: `export::fold_appendix` (shared by the browser path, the built-in exporter and PDF
  Preview); rendering: `src/render/pdfStatic.tsx` `FoldSections`.

### 1.1 Optional page decorations (toggleable at export)

These are the "automatic toggleable markings" from the original goal notes. All are
checkboxes in the export dialog (defaults shown):

- **Page numbers** (on): `n / total`, bottom-center, 9 pt, gray.
- **Note title header** (on for multi-note exports, off for single): title line at
  the top of each note's first page — text is editable in the dialog per note,
  pre-filled from the note name (see §3 flow).
- **Export date** (off): bottom-left, 9 pt gray, `yyyy-mm-dd`.

---

## 2. PDF Preview (ribbon "View" → "PDF Preview")

- Toggling it on runs the page-fitting algorithm **once** and freezes the result:
  page rectangles and paper size are **locked** for the whole preview session.
- Rendering: the canvas is displayed as paper pages (white/dark sheets with
  shadow, gap between pages, decorations rendered) instead of the infinite canvas.
  Joined PDF pages are drawn from the original file, not left blank.
- **Editing stays enabled** on the page you are on: that sheet holds the real
  canvas across the **full A4 content box** (including blank paper under the
  content), so text, drawing and objects can move anywhere on the page. The
  other sheets show the same note; click one to edit it. Dragging an object
  past the bottom of the last page adds another full page immediately. Page
  borders otherwise stay locked and do not reflow until **Refresh**.
- The scroll wheel moves between pages. Ctrl+wheel still zooms the sheet.
- A chip shows "PDF Preview — pages locked", with **Refresh** and **Exit**.
- "Export note" while in preview uses the locked layout as-is.
- Fold sheets (§1.0) follow the note's pages, read-only: they show the folds' contents and
  cannot be edited; pages added for grown content go before them.

---

## 3. Export flows (UI)

### 3.1 Single note — ribbon File → "Export note"

Grayed out when no note is open. Otherwise a dialog:

1. **Format**: `.pdf` / `.md` (radio).
2. Format-specific toggles (§1.1 for PDF; `.md` has "note title as H1 heading"
   on/off, default off for single note, plus **"Include geometry block
   (round-trip)"** default OFF per [`md.md`](md.md)).
3. **Save to**: the path is shown in the dialog (last export folder, then the note's
   title + extension; `.md` exports as `<title>.md`). **Change…** opens the system
   save dialog. Export writes there at once; if the file exists, Keep both (adds a
   number) or Replace. The first export, with no folder yet, opens the dialog.
4. Format and the switches are remembered for the next export.
5. When it finishes, the activity row offers **Show in folder** and **Open**.

### 3.2 Multiple notes — ribbon File → "Export multiple"

Step 1 — selection (in the note-list sidebar):

- Checkmarks appear next to every note name; **all checked** by default.
- A floating panel appears with buttons **All** / **None** (set every checkmark),
  **Next**, **Cancel**.
- **Drag-to-toggle** (exact rule from the owner): press and hold LMB on a checkmark,
  drag, release on another note's checkmark → every checkmark in the covered range
  (inclusive) is set to the **opposite of the start checkmark's state before the
  drag**. A simple click (press+release on the same checkmark) just toggles it.
- Sidebar sorting stays active; range = visual range in current order.

Step 2 — options dialog ("Next"):

- **Format**: `.pdf` / `.md`.
- **Output**: "Multiple files (one per note)" or "Single merged file".
- **Title headers**: on/off; when on, an editable two-column list (note → header
  text) pre-filled from note names ("import from note names"), each cell manually
  overridable.
- **Page numbers** (PDF only): on/off; in merged output, numbering is continuous
  across notes.
- **Include geometry block** (`.md` only): on/off; default OFF.
- Merged `.md` output separates notes with `\n\n---\n\n` (plus optional `# header`).
  Merged order = current sidebar order.
- Destination: shown in the dialog like §3.1 (a folder for multiple files, a file for
  one). Multiple-file names = note titles, deduplicated with ` (2)` as needed; files
  that already exist ask Keep both / Replace. More than five title headers stay folded
  under "Edit headers…".
- From Home, right-click a notebook → **Export…** opens it with this dialog up for all
  its notes.

Progress: a row in the activity indicator with per-note steps and **Cancel**; errors
are collected and shown at the end ("3 exported, 1 failed: <name> — <reason>"),
successful files kept.

---

## 4. `.md` rendering

Syntax, annotations, geometry block, and import rules: [`md.md`](md.md).

Shared with PDF: **object order** is reading order — sort by top-left corner,
primary `y`, secondary `x` (row bands: objects whose vertical ranges overlap
≥50% count as the same row and sort by `x`).

**Lecture PDFs.** After each embedded PDF's `PDF, pages …` line the file carries the text of
the pages the object shows, each under `#### PDF page N` (whitespace collapsed, at most 4,000
characters a page, pages with no text layer left out), so the `.md` reads without the PDF
beside it. The text is read in Rust (`pdftext.rs`, `lopdf`) and cached per media key in
`%LOCALAPPDATA%\Paperlike\cache\pdftext\<key>.json`; the key is the content hash, so the
cache is never stale. A damaged or scanned PDF costs only its own text.

Merged `.md` output separates notes with `\n\n---\n\n` (plus optional `# header`).

---

## 5. Shared export engine note (for implementers)

PDF and `.md` consume the same page layout (`export::layout_pages`). The PDF is the
print page of §0; the `printpdf` writer remains only as the fallback and for the
attachments Brief and Ask send.
