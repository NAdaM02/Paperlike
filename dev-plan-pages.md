# Plan: auto-landscape preview, paged notes (.notp), quick notes on Home

Three independent features. Build them in this order: A (small), C (small), B (large).
Run after each one: `npx tsc --noEmit`, `npx vite build`, `cargo test --lib`, `cargo clippy --lib`.

---

## A. Slides switch PDF Preview to landscape on their own

### How it works now
- `canvas.page_orientation` is either absent (portrait) or `"landscape"`.
  - The preview's Landscape button (`togglePageOrientation`, NotebookView.tsx ~3197) adds or removes the key.
- Rust reads it in `export.rs` `Sheet::of` (~1343). The frontend mirrors it in `sheetOf` (NotebookView.tsx:239).
- Each PDF object already stores `aspects` (height/width per page), so no file needs scanning.

### Design: decide while computing the sheet, never by scanning
The key gets three states:
- `"landscape"` and `"portrait"`: chosen by the user, always honoured.
- Absent: **auto**. Landscape when the note's PDF pages are mostly wide.

The rule, as one pure function in both languages:
```
auto_landscape(objects) =
  let wide = Σ area of PDF pages with aspect < 0.9      (area = pageWidth² · aspect)
  let all  = Σ area of all PDF pages
  all > 0 && wide / all >= 0.6
```
- This costs one pass over the objects and runs only when the sheet is needed: preview cut, export, render.
- It needs no events, writes and file reads. It picks up new slides automatically, at the moment it matters: entering the preview, exporting, or Refresh.
- Adding a PDF needs no hook. The next preview or export simply sees it.

### Changes
1. **`src-tauri/src/export.rs` `Sheet::of`.**
   - Match `Some("landscape")` → LANDSCAPE and `Some("portrait")` → PORTRAIT.
   - Otherwise use `auto_landscape(&note.doc.canvas.objects)`. Add this as a new fn beside `Sheet`, iterating `CanvasObject::Pdf { aspects, page_width, .. }`.
2. **`src/NotebookView.tsx` `sheetOf`.**
   - Same three-way logic. Put `autoLandscape(objects)` in a small `src/pageSheet.ts` so the preview and the tests share it.
3. **`togglePageOrientation`.**
   - Write the opposite of the *effective* sheet, explicitly (`"portrait"` or `"landscape"`), instead of deleting the key. Otherwise a slide deck could never be switched back to portrait.
   - The button stays `active` when the effective sheet is landscape.
   - Tooltip when auto chose it: "Landscape (chosen for slides). Click for portrait."
4. **Re-cut on change.** The effect at ~3209 watches `orientation`. Watch the effective sheet instead (`sheetOf(note) === A4_LANDSCAPE`), so adding a slide deck while the preview is open re-cuts it once.
5. **Older notes:** they have the key absent, so slide-only notes become landscape on their next export. This is intended. Mention it in the release notes.

### Tests
- Rust (`export.rs` tests already have `pdf_note(landscape, aspect)`):
  - absent key with slides (aspect 0.5625) gives landscape;
  - absent key with A4 pages (1.414) gives portrait;
  - explicit `"portrait"` with slides gives portrait;
  - a mix with 60% or more wide area gives landscape.
- TS: none needed beyond tsc. Optionally unit-test `autoLandscape` if a test runner exists.

---

## C. Home: New note and Quick note (throwaway)

### How it works now
- Home already has **New note** (HomeView.tsx ~522, `onBlankNote`, App.tsx ~1042).
  - It calls `create_blank_note` (commands.rs:1238): an Untitled note in `notes_folder()`, pinned to Home.
- So the missing part is the throwaway note. Put the two side by side as a split button so both are one click away.

### UI
- Primary button **New note**, plus a joined secondary button **Quick note** (icon: lightning or a dashed page).
  - Tooltip: "A scratch note. Deleted when Paperlike closes unless you keep it."
- Add the same two entries to the Home right-click menu (HomeView.tsx ~622).
- An open quick note shows a slim banner under the title: "Quick note. Deleted when you close Paperlike." with:
  - **Keep in Notes**: moves it to `notes_folder()`, pins it to Home and drops the banner.
  - **Keep in notebook…**: picks a notebook and moves it there.
  - The title field works as normal; renaming does not keep it.

### Backend (`commands.rs`, `state.rs`)
- `scratch_dir() = state::cache_dir("scratch")`.
- `create_scratch_note() -> String`:
  - `naming::next_untitled_path(&scratch_dir())`, then `NoteFile::new_empty()` and `note::save_note`.
  - **Not** added to Home, recent notes, search or git sync.
- `keep_scratch_note(path, dest_dir: Option<String>) -> String`:
  - Moves the file with `std::fs::rename`, using a unique name via `naming` if it clashes. If `dest_dir` is None, pin to Home like `create_blank_note`.
  - Returns the new path. The frontend then retargets the open note the same way `commitRename` does (hold saves → rename → set `noteRef` path → release).
- `is_scratch(path)`: path starts with `scratch_dir()`. Use it to skip scratch files in:
  - `recent_notes` (commands.rs ~356);
  - search indexing (`search.rs` ~144);
  - `gitsync::note_saved`, `note_renamed` and `note_deleted` (early return);
  - Home tiles.
- Cleanup:
  - In `lib.rs` `RunEvent::Exit` (line ~333), remove everything in `scratch_dir()`.
  - At startup, next to `clean_chat_cache()` (lib.rs:151), also wipe `scratch_dir()`, which covers crashes and force-quits.
  - Startup wipe should only remove `*.note`/`*.notp` older than the process start, so a second window can't kill a live scratch note. Single-instance makes this mostly moot.
- Register both commands in `lib.rs`. Add `api.createScratchNote` and `api.keepScratchNote` in `api.ts`.

### Frontend
- `App.tsx`: an `onQuickNote` handler mirroring `onBlankNote`; it opens the returned path standalone.
- `NotebookView.tsx`: `const scratch = note?.path` lies under the scratch dir. Get the dir once via a tiny `scratch_dir` command, or have Rust add `scratch: bool` to `NotePayload`. The second is cleaner: add `#[serde(default)] pub scratch: bool` in `load_note_payload`. Show the banner when `note.scratch`.
- On window close with an open, non-empty scratch note, the leave guard asks: **Keep / Delete / Cancel**. This reuses the existing `guarded` confirm. An empty one is deleted silently.

### Tests
- Rust:
  - `create_scratch_note` makes a file under `scratch_dir` and does not touch Home;
  - `keep_scratch_note` moves it and pins it;
  - `recent_notes` skips scratch paths.

---

## B. Paged notes: `.notp`

### Goal
- A note made of A4 portrait pages stacked vertically. The camera still moves freely around them, with a working area about 3 page-widths wide.
- Only the inside of a page takes ink, text and objects.
- Export maps each page to exactly one PDF page, with no cutting.
- It feels like paper notebooks (GoodNotes / Notability paged mode) while keeping Paperlike's canvas tools.

### File format: same container, a marker, a new extension
- Same ZIP and `note.json` schema as `.note`, so loading, saving, media, merge, recovery and gitsync work unchanged.
- **The extension decides the type.** `.notp` files carry:
  ```json
  "canvas": { "paged": { "size": "A4", "orientation": "portrait", "count": 3, "gap": 48 }, ... }
  ```
  `paged` lives in `Canvas.extra`, so no Rust struct change is needed and old builds keep it round-tripping.
- Page `i` (0-based) is the rect `x ∈ [0, W]`, `y ∈ [i·(H+gap), i·(H+gap)+H]`, with W=794 and H=1123. These are the existing DIP constants (`export.rs` `PAGE_W_DIP`/`PAGE_H_DIP`; TS `A4`).
- `orientation: "landscape"` swaps W and H. Support it in the data now, and add the UI toggle later.

### Step 1: accept the extension everywhere
Add `pub fn is_note_path(p: &Path) -> bool` in `note.rs`, matching `note` or `notp`, case-insensitive. Replace the hard-coded `== Some("note")` checks:
- `commands.rs` lines ~178, 356, 416, 1756;
- `notebook.rs` ~174, 620;
- `search.rs` ~144, 187;
- `shell_open.rs` ~110 (`ext_is(path, "note")`);
- `gitsync.rs` ~252 (`ends_with(".note")`), plus `.gitattributes`: add `*.notp merge=paperlike` next to `*.note` in `ATTR_LINES`;
- `naming::next_untitled_path`: give it an `ext` parameter;
- recovery naming (commands.rs ~1202, `Recovered.note` / `({i}).note`): keep the original extension.

Also:
- `tauri.conf.json` `fileAssociations`: add `{ "ext": ["notp"], "name": "Paperlike Paged Note", "description": "Paperlike note with pages" }`.
- grep `\.note\b` in `src/` for TS-side filters: drop zones, file pickers, `fileExt` checks, Home detect. Accept `notp` there too.

### Step 2: create one
- Rust: `notebook::create_note_in_notebook(path, paged: bool)` and `create_blank_note(paged: bool)`.
  - When paged, use the `.notp` extension and seed `canvas.extra["paged"] = {size:"A4", orientation:"portrait", count:1, gap:48}`.
  - Keep the old commands' signatures defaulting to `paged=false`, so BriefView, NotebookBar and others are untouched.
- UI:
  - Notebook sidebar "+" menu: **New note** / **New paged note**.
  - Home: a third item in the New note split menu: **Paged note**.
- TS helper in `src/paged.ts`:
  ```ts
  export type Paged = { size: "A4"; orientation: "portrait" | "landscape"; count: number; gap: number };
  export function pagedOf(canvas): Paged | null;
  export function pageRect(p: Paged, i: number): { x: number; y: number; w: number; h: number };
  export function pageAt(p: Paged, x: number, y: number): number | -1;   // -1 outside every page
  export function pagesBounds(p: Paged): { x: number; y: number; w: number; h: number };
  ```

### Step 3: draw the pages (`CanvasEditor.tsx`)
- When `pagedOf(note.doc.canvas)` is set:
  - Render a **page layer** under all objects: one white rect per page with the existing card shadow and a small "i / n" label under each.
  - The background outside pages becomes the neutral desk colour (`--bg-desk`, a slightly darker surface; add it in styles.css for light, dark and mix).
- Clip objects to pages: wrap the object layer in an SVG `<clipPath>` that is the union of the page rects. HTML layers (text windows, file chips) get CSS `clip-path` with the same union, built as a `path()` string. Objects then never visibly spill onto the desk.
- Reuse the paper-background setting if notes have one (lined/grid); otherwise leave it for later.

### Step 4: camera bounds
- The free camera is kept. Clamp the pan so the view centre stays within `x ∈ [−W, 2W]` (that's the "+200%") and `y ∈ [−H/2, bottom + H/2]`.
- Hook this where the camera is set (search `setCam`/`camRef` in CanvasEditor). It's one clamp function applied after wheel, drag-pan and zoom.
- **Fit width** (existing zoom reset, or Ctrl+0) fits one page width with a 10% margin.

### Step 5: edit only inside pages
- Pointer-down with a creating tool (pen, highlighter, shapes, line, arrow, text, paste or drop position):
  - If `pageAt(x,y) === -1`, ignore it and show `cursor: not-allowed` while hovering the desk.
  - Selection, lasso, eraser and pan still work everywhere.
- A stroke started on a page is clipped to that page by the clip from Step 3. No geometry splitting is needed.
- Moving or resizing objects: after a drag, if an object's centre lies outside every page, snap it back to the nearest page. Clamp its centre into that page rect; there's no need to fit the whole bbox.
- **Paste and drop** with no page under the point land on the page nearest the view centre (`placePastedImage` / `pasteAtRef` and drop handlers).
- **Text windows** keep their width ≤ page width minus 2×40 margin when created on a page.

### Step 6: add, remove and insert pages
- An **"+ Page"** pill button centred under the last page (canvas-space element, scales with zoom). It increments `count` and is one `snapshot("pages")` for undo.
- **Auto-grow:** when an ink stroke or text ends inside the last page's bottom 10%, append a page. Off by default; it becomes a toggle in the page menu if wanted.
- Right-click on a page gives a page menu:
  - **Insert page above / below**: shifts every object whose centre is on later pages by `H+gap` in y.
  - **Delete page**: confirm if it has objects. Removes the objects whose centre is on it and shifts later ones up.
  - **Duplicate page**: deep-copies its objects with new ids and inserts below.
- Write the page operations as pure functions in `src/paged.ts` (`insertPage(doc, at)`, `deletePage(doc, i)`, `duplicatePage(doc, i)`) so they're unit-testable and work through `updateNote`.

### Step 7: PDFs in a paged note
- Dropping a PDF onto a `.notp` offers **As pages** (default) or **As object**.
  - **As pages** appends one notp page per PDF page.
  - Each page gets a `PdfObject` with `pages:[k]`, `pageWidth: W`, at the page origin, `locked: true`. That's the existing lock: inert unless Shift is held.
  - Write on top as usual.
- Pages whose aspect differs from A4 are letterboxed: centred, fit inside the page.

### Step 8: export and preview
- **Rust `export.rs` `compute_pages`:** if `canvas.extra["paged"]` is set, return exactly `count` `PageRect`s, the page rects, at scale 1 with no title block, margin 0 (the page *is* the paper). Skip the cutting logic.
  - `Sheet::of` returns PORTRAIT or LANDSCAPE from `paged.orientation`. The auto-landscape rule from part A does not apply to paged notes.
- `render_export.rs` and the print page (`src/render/print.tsx`) consume `compute_pages`, so they follow. Verify that the title block is skipped. A paged note has no auto title on page 1; the user writes their own.
- **PDF Preview in NotebookView:** for paged notes it is still useful (it shows exactly what exports). Hide the Landscape button there.
- Markdown export (`md_export`, if any): treat it like a normal note, in page order. Objects are sorted by (page, y, x).

### Step 9: conversion (small, optional)
Note menu → **Convert to paged note** / **Convert to free note**. This is "save as" with the other extension:
- **Free → paged:** objects keep their positions, and enough pages are added to cover the content's bbox height. Objects wider than the page stay put but get clipped, with a warning toast.
- **Paged → free:** drop `paged` and change the extension.
- Both go through `rename_note`-style file moves, so Home pins and gitsync follow.

### Out of scope (later)
- Page sizes other than A4; per-page backgrounds; page thumbnails sidebar; reordering by drag; two-up page layout.

### Tests
- `src/paged.ts`: `pageAt`, `insertPage` and `deletePage` shift objects correctly (add a vitest file if vitest exists; otherwise document manual checks).
- Rust:
  - `is_note_path` accepts `.notp` and `.NOTP`;
  - `compute_pages` on a 3-page notp returns 3 rects with no cuts;
  - `create_note_in_notebook(paged=true)` writes `.notp` with `paged.count == 1`;
  - recovery keeps the `.notp` extension;
  - gitsync treats `.notp` as a note.
- Manual, in `npm run tauri dev`:
  - make a paged note; ink on page 1; try to ink on the desk (blocked);
  - add 2 pages; move a box onto the desk (snaps back);
  - drop a slide PDF as pages;
  - export (pages 1:1, no title block);
  - rename, delete and reopen it;
  - it shows in the notebook list, search and Home.

---

## Notes for the implementer
- Keep comments to one short line and only where the reason is non-obvious; that is the codebase style.
- Never write the `.notp` marker into `.note` files or the other way round. The extension is the source of truth, and `paged` must agree with it on load: if a `.notp` lacks `paged`, seed `count = max(1, pages needed for content)`.
- Page operations go through `snapshot(...)` + `updateNote`, so undo works and autosave picks them up.
- Do not add Claude/AI attribution to commits.
