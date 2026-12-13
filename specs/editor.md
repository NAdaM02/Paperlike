# Spec: Editor Mechanics

The main editing area of the Notebook view. Data structures referenced here are
defined in [`file-formats.md`](file-formats.md) §1.3.

Golden rules (from the project owner — never violate):

- **No auto-list creation** from typing patterns (`- `, `* `, Tab at line start…).
- **No auto-table creation** from typing patterns.
- **No numbered lists** — bullets only, multiple styles.
- Smart behavior (list continuation, table Tab-navigation) activates **only after
  the user manually created** the list/table via the ribbon.

---

## 1. Infinite canvas

- The canvas extends infinitely in all four directions; the viewport starts at
  (0,0) top-left for a new note.
- **Pan**: middle-mouse drag, or Space+left-drag, or scroll wheel (vertical) /
  Shift+wheel (horizontal). Touchpad two-finger scroll pans. Settings → Drawing →
  Reverse horizontal scroll flips only the sideways part (two-finger sideways and
  Shift+wheel). Up and down stay as they are.
- **Zoom**: Ctrl+wheel, 10%–3000%, steps of ~10% (multiplicative 1.1). Ctrl+0 resets
  to 100%. Zoom centers on the cursor position. The round button above the zoom %
  chip shows the whole note: it zooms out (never in past 100%) until every object
  fits with a 40 DIP margin, centered; hidden on an empty note.
- **Minimap** (bottom-left, not on an empty note): a box in the proportions of the
  note's extent plus the current view (at most 150×100 px), with the content's
  extent shaded and the view outlined. Click or drag in it to center the view
  there at the current zoom; its scale holds still while dragging.
- **Click on empty canvas** with Select active, and no modifier, drag, or menu
  just dismissed: if something was selected (or a text box was being edited),
  the click only clears that selection. If nothing was selected, it creates an
  empty text window there with a blinking caret. Clicking elsewhere without
  typing removes that empty window and does not add an undo step. A drag still
  marquees. Ctrl-click and Shift-click do not create a box.
- Scrollbars: thin overlay scrollbars sized to the *content bounding box + one
  viewport margin*, purely as an orientation aid.

### 1.1 Selection & manipulation (all object types)

- Left click selects an object (topmost by `z` under the cursor). Ctrl+click adds
  to selection. Click-drag on empty canvas draws a rubber-band selection.
  A marquee that covers one text window still selects the **window** (no caret).
  On a text window: the top bar and the top strip of the box select the **window**
  (object mode, no caret). A click **inside** the text enters text-edit mode.
- Selected objects show a bounding frame with 8 resize handles and a move cursor on
  the frame edge.
- Drag frame = move (multi-selection moves together). Arrow keys nudge 1 DIP,
  Shift+arrows 10 DIP.
- Delete/Backspace with object(s) selected (not in text-edit mode) deletes them.
  Window-select (top bar, move, or marquee — even a single text window) is not
  text-edit mode: Delete/Backspace removes the selected object(s).
  If **more than one** object is selected (marquee, Ctrl+click, Ctrl+A, …),
  text-edit mode does not start at all — clicking a text window moves/keeps
  the selection instead of placing a caret. Delete/Backspace then removes
  every selected object.
- Right-click on an object: context menu — Cut / Copy / Paste / (sep) / Bring to
  front / Send to back / (sep) / Delete. A right-click on a fold also has a
  background slider. The menu closes on the next click outside it, or Escape.
  A right-drag still pans; the menu opens
  only when the pointer barely moved. Right-click on empty canvas offers Paste
  when something was copied, and Unlock all when anything is locked.
- Ctrl+X/C/V work on object selections via an internal clipboard (serialized object
  JSON); paste offsets by +24,+24 DIP from the original. An image on the system
  clipboard still pastes as an image. Ctrl+C/X do nothing to objects while a
  text box is being edited.

---

## 2. Text windows

### 2.1 Geometry

- A text window has a user-controlled **width** (drag left/right frame handles);
  **height is automatic** — it grows/shrinks with content ("auto-grow down").
  Top/bottom handles are not resize handles; the frame's top bar is the move grip
  (OneNote-style).
- Minimum width 60 DIP. New windows created by canvas click default to width
  "grow-with-typing": the window widens as the user types until 480 DIP, then wraps.
  The first manual width-drag fixes the width permanently (stored in `width`).
- Overlap between objects is allowed; no snapping in v1.

### 2.2 Caret, selection, editing

- **Window selected** (top bar, top strip of the box, or move): purple wash, no
  caret. Ribbon formatting applies to the whole window and must **leave the
  window selected** — it does not enter text-edit mode.
- **Text-edit mode** starts only from a click **inside** the text (below the top
  chrome strip). Caret navigation with arrows/Home/End/Ctrl+arrows (word-wise),
  Shift extends selection, double-click selects word, triple-click selects
  paragraph, Ctrl+A selects all blocks *in the focused text window* (not the
  whole canvas).

Typing inserts at caret with the **current style** = style of the character before
the caret, or the sticky style set via ribbon toggles when the selection is empty.

### 2.3 Text styling (ribbon "Edit" + shortcuts)

| Action | Shortcut | Behavior on selection / on empty selection |
|---|---|---|
| Bold | Ctrl+B | toggle on runs / toggle sticky style |
| Italic | Ctrl+I | same |
| Underline | Ctrl+U | same |
| Strikethrough | Ctrl+- | same |
| Highlight | Ctrl+Shift+H | applies current highlight color; button has color dropdown |
| Font family | — | dropdown, applies to selection |
| Font size | — | numeric field + step-down/up buttons changing by exactly 1 pt |
| Font color | — | color button + dropdown palette (16 presets + custom picker) |
| Subscript | Ctrl+= | toggle; turning on turns superscript off |
| Superscript | Ctrl+Shift+= | toggle; turning on turns subscript off |
| Clear formatting | Ctrl+Space | reset all run styles in selection to defaults (keeps text) |

Toggle semantics on mixed selections: if any part of the selection lacks the style,
the first press applies it to all; a second press removes it from all.

Typing defaults: the last font, size, text colour and highlight colour picked in the
ribbon become the style new text boxes start with. They are app-wide and survive
restarts (`paperlike-text-prefs` in local storage). Text colour "Default" means theme
ink, so it follows light and dark mode; it is never stored as black or white.
Saving keeps that starting style on the text itself, so it is still there after
switching notes or reopening the app. Changing one property (say the size) carries
over only the styles that were actually set, never the plain default font or colour.

### 2.4 Lists (bullets only)

- Ribbon "bullets" button with style dropdown: `disc`, `circle`, `square`, `dash`,
  `arrow`. Clicking the main button applies the last-used style.
- Applying to a selection sets `bullet` on every selected paragraph; applying to a
  caret sets it on the current paragraph.
- **After** a paragraph is a bullet (i.e., list manually created):
  - **Enter** creates a new paragraph with the same bullet + indent (continuation).
  - **Enter on an empty bullet paragraph** removes the bullet (exits the list).
  - **Tab / Shift+Tab** at *any caret position in a bullet paragraph* indents /
    outdents (`indent` ±1, clamp 0–8). Indent levels cycle bullet glyphs
    disc → circle → square (custom styles keep their glyph at all levels).
  - **Backspace at the start** of a bullet paragraph removes the bullet first; a
    second Backspace merges with the previous paragraph.
- In a **non-bullet** paragraph: Tab inserts a tab character; typing `- `, `* `,
  `1. ` etc. does nothing special. There is no path into a list except the ribbon
  button (or paste of list content).

### 2.5 Tables

- Created only via ribbon "Table" button → grid-picker popup (hover to choose up to
  8×8, click to insert) at the caret position as a new block.
- Column widths start equal at 120 DIP; draggable borders resize columns (stored in
  `col_widths`). Row height is automatic from content.
- Cells contain paragraphs (full text styling and bullets allowed; no nested
  tables).
- **After** the table exists, typing-driven management is active *inside it*:
  - **Tab** → next cell; **Shift+Tab** → previous cell. Tab in the **last cell**
    appends a new row and moves into its first cell.
  - **Enter** inside a cell → new paragraph within the cell (not a new row).
  - **Ctrl+Enter** in a cell → insert new row below the current one.
  - Right-click in a table: Insert row above/below, Insert column left/right,
    Delete row, Delete column, Delete table, Toggle borders.
  - Selecting from one cell into another selects whole cells (grid selection);
    Delete clears their content.
- Deleting the last row/column deletes the table.

### 2.6 Images

- **PDF**: the original file is embedded and drawn live, as one joined object
  (top to bottom by default). Drag any page to move the group. The corner of
  any page resizes every page; each page is rendered again from the file.
  Click a page to select it, Ctrl+click to add pages. The page outline clears
  when the PDF is no longer selected. Right-click a page for the layout icons
  (top-to-bottom, one row, two columns with odd pages on the left, two columns
  with the first page on the right), **Drop selected page** (or **pages**, when
  more than one is selected), and **Separate all pages**. That menu closes on a
  click outside it, or Escape. Each page shows a small `n / total` in its
  bottom-right corner — its place among the pages still joined, such as `5 / 7`.
  Drop pulls the selected pages out and the pages left behind close the gap.
  Separate puts every page where it already sits, each movable on its own.
  Page text can be selected and copied. A decoded picture in the PDF can be
  clicked and copied with Ctrl+C. PDF Preview and PDF export paint those same
  pages from the file.
  Shift picks a picture inside a PDF, and it is also how a locked object moves.
  Right-click Lock pins an object so it stays put until Shift is held. Choosing
  Delete (or Cut) in the context menu still removes a locked object. When two
  or more pieces from the same PDF are selected, Join pages stacks them into one
  object (mixed files stay disabled). Shift-drag a page inside a joined PDF to
  reorder it; releasing outside the object drops that page out. The numbering entry
  reads **Original page numbering** or **Custom page numbering**, whichever is in
  use, and a separator sits between it and the drop options. Custom covers a
  detected printed number with a mask that stays put when the page is resized,
  and draws this note's own index (1 / n). A newly added PDF uses custom
  numbering until one is switched; after that, new PDFs use the last choice.
  A PDF saved without a numbering mode keeps its printed numbers.
- **Fold** (collapsible note): a frame at the viewport centre with a translucent
  paper fill. It blocks selecting what is underneath. Right-click the fold for
  the background pattern — blank, dots, lines or grid, icons only — and a
  background slider (default about 88% paper; older folds use that too). Dots,
  lines and grid use the page spacing, anchored at the collapse chevron so they
  move with the fold instead of lining up with the page. Like the page pattern, the
  dots and lines keep their screen size at any zoom and drop out where the page
  pattern does (re-drawn when a pan or zoom settles). Anything created inside it
  belongs to it. Dragging a member past the edge grows the frame instead of
  releasing the member. Drag the top grip to move the fold and its contents;
  drag the side edges, the bottom edge, or the bottom-right corner to set a
  minimum size. The chevron collapses it to a small note icon at the top-left.
  A drag-selection over that icon selects the fold. Click the icon to expand,
  drag it to move the collapsed fold. Deleting the fold deletes what is inside.
  In the PDF a collapsed fold prints as its icon labelled L1, L2, … and its contents
  follow the note's pages under that label (export.md §1.0); an open fold prints in place.
- Ribbon "Insert image": file dialog (filter: png/jpg/jpeg/gif/bmp/webp), multiple
  selection allowed. Images are inserted at the viewport center, at natural size
  capped to 60% of viewport. Several images stack like PDF pages: all take the
  first image's width (keeping their aspect) and sit one under the other, 14 DIP
  apart. Dropped or attached picture files stack the same way.
- **Ctrl+V** with image data on the clipboard inserts it the same way (single
  image, at cursor position if over canvas). Clipboard files (copied image files)
  also work.
- Insertion embeds the bytes into the note's `media/` (converted to PNG only when
  the source format is not in the allowed set; otherwise original bytes kept).
  GIF search does the same: a result that arrives as an animated WebP is stored
  as WebP, and it stays on its first frame in PDF Preview.
- Resize via frame handles keeps aspect ratio; Alt+drag resizes freely.

### 2.7 File chips (any other file)

- Ribbon "Insert" → **File** picks one or more files. Files dragged in from File
  Explorer land where they're dropped (a dashed frame shows while dragging), and
  pasted files land at the view center. Pictures and PDFs still become images and
  joined PDF pages; everything else becomes a file chip. Several chips stack
  downwards. Folders are refused with a toast.
- A chip shows a page icon with the extension, the file name (ellipsis when long)
  and the size. It moves, selects, locks, copies and deletes like an image; it
  can't be resized. An audio file (mp3, m4a, wav, ogg, aac, flac, opus) is a
  shorter chip with one layout at every size: the waveform mark and name on top,
  and below them a small play button, the current time, a progress bar and the
  total time; everything scales with the card (designed at 280×72, smallest
  100×28) and nothing is dropped when it is small. The corner changes width and
  height freely, never taller than half the width (Alt keeps the ratio). The played part of the bar is a faint purple. ⋮ and right-click open
  the object menu, with Play and Collapse at the top. Collapsed, the card is one
  56×28 control: two squares sharing an edge, expand and play, with the same
  purple fill for how far it has played. Playback keeps going. Pressing the
  player does not drag the chip.
  Chips saved at the old 96px height show at the smaller size until resized.
- **Double-click** or right-click → **Open** opens the file in its default app.
  The app gets a copy in `%TEMP%\Paperlike open files` (cleared at the next
  start); edits made there don't flow back into the note. Programs and scripts
  (exe, msi, bat, cmd, ps1, vbs, js, lnk, reg, jar, …) are never run: the copy is
  selected in File Explorer instead, with a toast saying so.
- Right-click → **Save as…** writes the original bytes anywhere.
- Markdown export writes "Attached file: NAME (SIZE)."; PDF export draws the chip.

The Edit ribbon's insert controls are **Table**, **Math**, **Fold**, then **Media**
(Pdf, Image, Gif, File).

---

## 3. Draw tools (ribbon "Draw")

Mouse-first vector drawing. Tools (left to right in the action bar, single-key
shortcut in brackets): **Select** [V], **Lasso** [S], **Pen** [P], **Marker** [H],
**Eraser** [E], then **Line** [L], **Arrow** [A], **Rectangle** [R],
**Ellipse** [O] (letters only switch tools when nothing is selected, no caret is
active and no type-to-create point is pending; otherwise they are text), plus stroke width presets 1/2/4/8 (`[` / `]` step through them)
and pen colour: quick swatches (theme ink, red, blue, green, orange) + the full
palette/custom picker. Stroke width also steps with Alt+F (thinner) and Alt+G
(thicker), the same steps as `[` and `]`. Theme ink resolves to dark ink on light/Mix paper and light
ink on dark paper at the moment of drawing.
Colour and width changes restyle drawings that are selected. Changing the width
does not restyle the last stroke unless it is selected. The Last button applies
the current colour and width to the last stroke.

**Tool wheel** (right-click, then left-click): eight places 45° apart, clockwise from the top:
Select, Draw (pen), Delete (the same as pressing Delete: the selection goes, locked objects
stay), Increase size, Arrow, Decrease size, Line, Lasso. The size steps move the current pen
or marker one width preset and leave the wheel open for another press. The empty middle
opens the tool's settings. The other tools (marker, eraser, rectangle, ellipse, …) stay on the Draw ribbon.
Tool keys only fire while no text field/window has focus; choosing a draw tool by
key opens the Draw ribbon. Choosing any Draw tool switches the canvas out of text
mode; Esc or choosing Select returns. Pen and marker colour/width and eraser
settings persist app-wide. An icon-only Fold button at the far right of Draw
inserts a fold.

- **Pen**: freehand. Sub-pixel jitter (< 1.2 screen px) is dropped while drawing,
  a light 1-2-1 smoothing pass is applied on release, and rendering uses
  quadratic curves through segment midpoints. A click without movement leaves a
  round dot. One mouse-down→up = one `drawing` object. **Shift** while dragging
  draws a straight segment from the start point (snaps exactly to 0/45/90° when
  within 8°).
  A selected stroke or shape shows its real bounds and a grip above them; drag the
  ink or the grip to move it. A marquee shows that same frame on every hit, and
  dragging one selected drawing moves the whole selection. Zoomed in, the frame and
  the resize notch keep their screen size (the move grip does not: it zooms with the
  drawing); a frame is at least 12 px, centred on a dot, and on a selection under about
  28 screen px the notch sits just off the corner instead of on it. Drawings are placed to a fraction of a note pixel (the
  fraction is applied inside the SVG, since `left`/`top` round to whole note pixels
  before the zoom), so a small object moves smoothly at any zoom.
  **Hold the right mouse button** in Pen, Marker, or a shape tool (rectangle,
  ellipse, line, arrow) to erase temporarily
  (current eraser mode/size); releasing returns to the tool. The stylus side
  button lassos with any tool (same selection as the Lasso tool). The eraser end
  erases with any tool. (Right-drag still pans with the other tools.)
  **Pen input** (Settings → Drawing & pen, on by default) follows a Windows Ink
  stylus (`pointerType` `"pen"`). The pen is not pointer-captured: capture freezes
  the coordinates after the first mark. Samples come from `pointermove` and
  `pointerrawupdate`. A pen `pointerup` does not finish the stroke: Windows often
  continues it as mouse input, and the stroke commits only after that stream lifts
  (or after a short wait if nothing continues). Coalesced
  samples are smoothed lightly and points closer than about 0.5 canvas px are dropped.
  Pressure (0..1, one value per point) is stored only for the pen, and that stroke
  is painted as a filled outline (thinning about 0.5, round caps, a short taper).
  Mouse, touch, and marker strokes keep the centreline. Turning pen input off
  treats the pen as a mouse. "Pen draws while Select is on" lets a pen press draw
  with the last pen or marker without changing the tool. "Ignore touch while using
  the pen" drops touch pointer-downs while the pen is down, hovering, or was used
  in the last 500 ms, so a palm does not draw, select, or pan. Wheel and
  precision-touchpad scrolling stay.
  While the stroke is in progress it is painted at most once per frame on its own
  canvas above the page, one canvas pixel per device pixel, sized to the stroke
  plus a margin. The page underneath is not re-rendered or re-layered per sample,
  so drawing costs the same in an empty note and in one with thousands of strokes.
  Each frame repaints only the box around the part of the stroke that changed (its tail).
  On release the stroke becomes a normal drawing object and the canvas hides.
  Handwriting: when the next pen stroke starts before the last one has committed, the
  last one waits on a second overlay canvas instead of being saved inside that pen-down
  (`src/inkQueue.ts`). The run of strokes is saved in one update when the pen pauses,
  still one undo entry per stroke. Any other input (a key, a click outside the canvas,
  the eraser end, the wheel, leaving the window) saves the waiting strokes first, and a
  key or an outside click also commits a stroke whose pen just lifted, so Ctrl+Z right
  after writing takes back the newest stroke. Marker and Smart strokes are not held.
- **Marker** (highlighter): like the pen (smoothing, Shift = straight), but wide
  (S/M/L = 8/14/22 DIP, `[` `]` step) with flat ends and its own pastel colours
  (yellow, green, blue, pink, orange). Stored as a stroke with `highlighter: true`
  and painted with multiply blending on light/Mix paper, in PDF Preview and in the
  PDF. The stroke also uses the ink strength as its opacity, so writing and objects
  stay visible when blending does not apply. Dark theme skips multiply and keeps
  that opacity. A click without movement draws nothing. Erasable like any stroke.
- **Lasso**: drag a freeform loop; on release, drawings with ≥ 70 % of their
  outline inside the loop and text windows/images whose centre is inside are
  selected. Lasso stays the tool: the move bar above the selection can be dragged,
  and Delete, restyle, and Ctrl+C work on the catch.
  An empty catch keeps the Lasso tool.
- **Eraser**: shows a ring of the eraser size (S/M/L = 6/12/24 screen px radius,
  independent of zoom). Two modes, toggled in the action bar or with Shift+E. The
  action bar shows them as icons, with the Eraser and also with Pen, Marker and
  Smart (whose held right-click and stylus eraser end erase in that mode):
  - **Area** (default): removes only what lies under the ring; strokes are split
    into pieces. Unfilled shapes and plain lines are converted to strokes when
    cut; arrows with heads and filled shapes are removed whole.
  - **Shape**: removes every whole stroke/shape/arrow the ring touches, hit-tested
    against the actual line (not its bounding box).
  One eraser gesture (down→up) is one undo entry.
- **Shapes**: drag from corner to corner; Shift constrains to square/circle, and
  lines/arrows to 45° steps.
- **Arrow**: drag from tail to head, creating a straight arrow whose two bezier
  control points `c1`,`c2` are initialized on the straight line at 1/3 and 2/3.
  While the arrow is selected, the control points render as small circles and are
  **draggable to curve the arrow** — this is the "nice and easy curve points"
  feature. Tail/head endpoints are also draggable. Head/tail style toggles live in
  the tool's action bar.
- Draw objects participate in normal selection/move/z-order once the Select tool is
  active.

---

## 4. Undo / Redo

- **Ctrl+Z** undo, **Ctrl+Y** (and Ctrl+Shift+Z) redo. The mouse thumb buttons do the
  same while a note is open: the lower button undoes, the upper button redoes.
  Per-note history, unlimited
  depth within the session, cleared when the note is closed.
- The history stores **inverse operations** (command pattern), not full snapshots.
- Undo granularity (one entry each): a burst of typing in one paragraph broken by
  a 2 s pause, caret move, or any non-typing command; one object move/resize
  (mouse-down→up); one style application; one insert/delete of object, image,
  block, table row/column; one pen stroke; one arrow control-point drag.
- Undo of a canvas operation scrolls the viewport to show the affected object if it
  is off-screen.
- Saving does NOT clear or split history.

---

## 5. Note header (above the canvas)

- Title (rendered as editable single-line field, dim "Untitled" placeholder when
  empty) + creation date underneath (read-only, from `meta.created`, local format).
- After the date, a quiet relative label ("Today", "Yesterday", weekday, "Last week",
  "N weeks ago", "Last month", month name, "Last year", "N years ago"), from
  `relativeDay` in `src/relativeDate.ts`. Local calendar days, Monday-first weeks;
  it refreshes at midnight. Hidden for future dates.
- **"Add today"** button — appears only while the title is empty; inserts
  `yyyy-mm-dd` per [`file-formats.md`](file-formats.md) §3.
- Renaming here = renaming the file (same rules and separator-reference updates as
  quick-rename in the sidebar).

---

## 6. Keyboard shortcut summary (editor scope)

Ctrl+S save · Ctrl+Z/Y undo/redo · Ctrl+B/I/U styles · Ctrl+X/C/V clipboard ·
Ctrl+A select all in window · Ctrl+F search in note (see
[`search.md`](search.md)) · Ctrl+J chat pane beside the note,
Ctrl+K quick question (see [`brief.md`](brief.md)) · Ctrl+wheel zoom · Ctrl+0 reset zoom (or click the
zoom % chip in the canvas corner) · V/S/P/H/E/R/O/L/A draw tools · `[` `]` or
Alt+F / Alt+G stroke width · Shift+E eraser mode · Ctrl+Shift+A Analyze · Shift while drawing = straight · hold right mouse in
Pen/Marker = erase · mouse thumb buttons: lower = undo, upper = redo ·
Esc: exit draw tool → clear selection → (nothing).
Finishing a rectangle, ellipse, line, or arrow leaves its handles up so it can be
adjusted; the next press that is not on a handle or the move grip clears them and
starts the next shape.

The canvas background (blank / dots / lines / grid, chosen per note in View →
Paper) moves and scales with pan and zoom like real paper; it is hidden when its
spacing drops below 6 screen px.

Inserted images, and tables inserted with no text window focused, are placed at
the viewport centre.

**Joined images.** Right-click two or more selected pictures → **Join images**: they line up
like joined PDF pages, top to bottom under the top one, all at its width, 14 DIP apart, and
share a `join` id. Clicking one selects the set; they move, copy and delete together, and the
corner of any of them resizes them all. **Separate images** lets them go again, each where it
sits. Pasted joined pictures get a join id of their own.

## Measured

**A heavy note, Rust side** (release build, 2026-11-27; `note::tests::large_note_times`, run with
`cargo test --lib --release large_note_times -- --ignored --nocapture`): a 200-page PDF, 2,000 strokes,
300 text windows and 50 images (2,351 objects, 10 MB file). First save 71 ms, saving again 71 ms,
reading `note.json` 32 ms, indexing the media 1.3 ms. Opening and saving are not where a heavy note
is slow.

**A paged note, editor side** (2026-12-12; debug app `src-tauri\target\debug\paperlike-app.exe`, Vite
dev React, desktop with a 240 Hz display, window 1280×800 at 150% scaling; `note::tests::paged_perf_note`
— 8 pages, 1,600 strokes, 120 text windows; `dev-tools/perf/large-note.mjs draw 60` and `wheel 120`).
Writing 60 strokes, every build alike (v1.3.30, v1.4.2, and the live-ink tail repaint after it): frames
4.2 ms at p50 and 4.3 ms at p95, no long tasks, 0.1 ms per pointer move, about 7 ms to commit a stroke
(handler) and 8–9 ms until the next frame. Scrolling and Ctrl+wheel zoom (240 wheel steps, warm):
v1.3.30 dropped 21 frames over 16.7 ms (p99 20.8 ms); the current build drops 2 (p99 12.5 ms). v1.3.30
also opened paged notes at 142% instead of 100%. A stroke commit in a production build takes about
1.7 ms on this machine, mostly walking the whole note again (sort, mounted strokes, minimap extent,
the element list); the first three now take in only the appended stroke. With pen input on, a stroke
started within the lift wait no longer saves the previous one inside its pen-down: pen-down to idle
went from 3.6–4.0 ms to 2.4–2.9 ms at p50 (`draw 40 pen`, including up to one 4.2 ms frame), and
the saving grows with the note and on slower machines.

**Not measured yet:** the editor's frame rate while panning and zooming that note, and the renderer's
memory. `dev-tools/perf/large-note.mjs` records both (`ipc` times what the editor asks Rust for;
`frames` samples frame times while you pan); the generated note is left in
`%TEMP%\paperlike-perf\large.note`. Put the numbers here when they are in.
