# Paperlike: Implementation Plan for `dev.md`

Date: 2026-11-27. Based on v1.3.18 (`b39023a`).
Scope: (A) Material folders and where imported PDFs are stored, (B) export flows, (C) syncing, (D) NotebookLM / Gemini Notebook.
Each part can ship on its own. The one hard dependency is that **A1 must land before A2**, as explained below.

Sizes: **S** ≈ ≤1 day · **M** ≈ 2–4 days · **L** ≈ 1–2 weeks.

## Status (2026-11-27, uncommitted working tree)

| Item | State |
|---|---|
| C1 sync hygiene (`.gitignore` block for `*.tmp`, untrack committed `.tmp`) | done, tested |
| A5 app caches → `%LOCALAPPDATA%\Paperlike\cache` (chat, media), pruning | done, tested |
| G1 clean Analyze captures (`body.capturing`) | done (verify by eye) |
| G3 thinking: Claude `TurnStatus` extraction, opened in background view, step line + Markdown | done (verify with a real question) |
| G4 prompt visible | already existed (click the action chip) |
| H activity indicator (AI cards, Brief, exports, sync; sync chip removed) | done |
| F1/F2/F5 Ask pane: one-press send, note attached once per chat, short status | done |
| A1 media pipeline (keys, `plmedia` protocol, PDF byte ranges, streaming save, key-only recovery, backup throttle) | done, 79 Rust tests + end-to-end run in the dev app |
| A2 Moodle → straight into the note, Recent downloads; A3 preset/heuristics without Material | done |
| A6 limits in one file | skipped (named constants already sit beside their code) |
| B1 `paperlike-render` (in the app) | done except the Linux crate and Docker. App and CLI PDF export print the shared `PdfStatic` page with a headless browser: pinned `chrome-headless-shell` 158 (downloaded once in the background, SHA-256 checked, shown in the activity indicator; Chrome or Edge print until it is there), one warm browser for a minute, exports one at a time, socket timeouts, stale-browser recovery. Print bundle ships in `print\` beside the exe. Lecture PDFs without masks go in as vector Form XObjects (`pdfstamp.rs`); the z-order rule keeps overlapping masked PDFs as pictures; any failure reprints with pictures. Selawik bundled for non-Windows (Latin only). Portrait and landscape notes merge with their own page sizes (test). Cancel also works when the built-in exporter took over (its file is removed). Real-note check: 23-page lecture note, Hungarian, Greek, KaTeX, ink, highlighter all match Preview. Fixed on the way: only 1 page printed, blank pages after the last sheet, beige page fill, orphaned Edge processes, Edge never worked (port is now read from `DevToolsActivePort`) |
| B1 step 6: crate without Tauri, Docker | **not started**. Needs: `pdf_render` (Windows API) behind `cfg(windows)` in `export.rs`; a Tauri-free progress hook in `render_export`; a `crates/render` binary that includes the Tauri-free modules; the linux64 pinned shell URL and hash; a Docker image with a Noto font package (Greek, Cyrillic) and the print bundle; and a Linux build to test it on, which this machine does not have |
| B2 export dialog | done: Save to path in the dialog with Change… (system dialog kept), Keep both / Replace for existing files, remembered format and switches, Open next to Show in folder, Export… on Home notebooks (opens the notebook with the dialog up), Cancel in the activity row |
| C2 large-file guard | files at or above 95 MB are left unstaged; 50 MB and up is a warning on the activity indicator (the sync itself still counts as finished) |
| N1 Gemini Notebook pane | built, not run end to end against the live page. Pane, page driver, Add notes, Add course, Explain / Method / Practice, To note, Save method, Cards, prompts and languages, link (`gemini_notebook_url`), right-click Explain / Learn this method, Listen with the page's option sheet, podcast download into the note, audio player on the chip, Show source (citation file name → that PDF in the open note). A Listen that is still generating when the app quits is finished on the next launch, into the same note. Still open: linking the Lectures and Exercises notebooks together, and a live run of all of this |
| Save safety (found 2026-11-27: two simultaneous saves of one note shared one temp file and damaged it) | fixed: temp file per save, one save at a time per note, every entry read through before it replaces the note, a save that would drop media the file holds is refused, forced backup when media is removed; tests incl. 8 threads and a damaged entry |
| B3 Markdown that stands alone | done: lecture PDF text per page under `#### PDF page N` (`pdftext.rs`, cached per media key); test |
| Search inside lecture PDFs | done: background pass, activity row, hit opens that PDF; test |
| B4b PDF copies in the synced repo | done: `_PDF/…`, two switches under Sync github, hash skip, delete/rename; not run against a real GitHub remote |
| C3 merge of two devices' notes | done: `note_merge.rs`, `paperlike merge-note`, managed `.gitattributes` and driver config; not run through a real two-device merge |
| C2 follow-ups | done: toast for notes over 50 MB, GH001 "too-big" status, Undo the unpushed commit (temp-repo test) |
| G2 areas from a render | done for quick-question, quiz and Study areas (`renderNoteArea`); the Analyze overlay still captures the painted screen on purpose (folds) until the two are compared by eye; not compared for speed |
| F3/F4/F6/F7 Ask pane | done in part: conversations per note + History, Pin selection, Alt+1/2/3, Esc, About me and language on fixed prompts; not done: Ctrl+J change |
| N1 Gemini Notebook, later work | done in code: replace changed notes instead of adding, remember notebook + tab + source across restarts and sign-in, Lectures + Exercises share one notebook, failure log + Details, More menu, per-pane widths, podcast download. **Not yet run end to end with the owner** (source-row selectors for delete are guesses) |
| X1/X2 tests and CI | vitest (34 tests), `.github/workflows/ci.yml` (Windows; clippy baseline 23); CI not run on GitHub yet |
| X3 large-note profile | Rust side measured (`specs/editor.md` Measured); the frame-rate script is written, needs the owner |
| X5 file splits | page scripts out of `commands.rs`, answer view out of `QuickAsk.tsx`; the rest not split |
| X6 installer smoke test | checklist in `index.md` §9; not run |
| X7/X8 | accessibility attributes on the new UI; feedback "Include technical details" with preview |

## Decisions (owner, 2026-11-27)

| # | Decision | Effect on this plan |
|---|---|---|
| D1 | a: "Recent downloads" list in the Moodle pane, staging cleaned after 14 days | A2 as written |
| D2 | b: leave existing Material folders; no migration UI | A4 dropped. The owner's `~\TUM` was cleaned by hand on 2026-11-27: 52 duplicates (83 MiB) moved to the Recycle Bin, 33 files that are in no note were kept |
| D3 | a: each note keeps its own copy | A1/A2 as written |
| D4 | a (or whatever works best) | B1 rewritten: one headless renderer (see B1) |
| D5 | In-app and CLI export must give the **same result**; it must run **headless on a server without the app**; **`paperlike-render` stays in this repo** and the structure must be easy to follow | B1 rewritten: `paperlike-render`, with "B1 in plain words" |
| D6 | a, low priority | C2 moved to phase 6 |
| D7 | a: keep "never on a timer" | C4 dropped |
| D8 | b: PDF copies inside the synced repo | B4b only; B4a (phone link) dropped |
| D9 | a: pane first; convenience is key | D rewritten around in-app flows |
| D10 | a: note PDF + each lecture PDF once | N1 as written |
| D11 | a: audio embedded in the note | N3 as written |
| D12 | a: link stored in `.notebook_data` | N1 as written |

---

## 0. What the code does today (findings)

These are verified in the source. File references are given so each claim can be checked.

### Storage and performance
| # | Finding | Where |
|---|---|---|
| F1 | Moodle PDFs are written to `<notebook>\Material\` (both WebView2 downloads and the "Save PDF" fetch-in-chunks path). **Insert into note** then reads the file back and embeds a second copy in the note. Every inserted lecture PDF exists twice, and the folder copy gets synced too. | `moodle.rs` `set_target`, `finish_pdf`, `store_downloaded_file`; `MoodlePane.tsx` `materialDir`; `NotebookView.tsx` `insertPdfsFromPaths` |
| F2 | The preset creates `Lectures/<course>/Material`. Moodle button visibility partly depends on whether a `Material` folder exists. | `preset.json`, `moodle.rs` `suggest`, `ui-flows.md` §5–6 |
| F3 | **Opening a note** goes through a *sync* Tauri command, which runs on the main thread. It reads every media entry into RAM, base64-encodes all of it (×1.33) and sends it over JSON IPC. The renderer keeps those base64 strings in `media_b64`, and pdf.js decodes yet another copy. A note holding three 30 MB lecture PDFs therefore means about 300 MB of transient memory and a visible UI stall. | `commands.rs` `load_note`; `api.ts` `NotePayload.media_b64`; `pdfDoc.ts` `openPdf` |
| F4 | **Saving** rebuilds the entire ZIP in memory, re-reads the "kept" media from the old file, writes the whole file, and also `fs::copy`s the previous version into `%APPDATA%\Paperlike\backups` **on every autosave**. One save of a 100 MB note costs about 300 MB of I/O. Media keys are random until the first save, then renamed to hashes, and that is why the `media_aliases` workaround exists. | `note.rs` `save_note`, `fill_kept_media`, `normalize_media`; `atomic.rs` |
| F5 | **Crash recovery** with autosave off writes the *entire payload including all media as base64 JSON* after every idle pause, and also on blur and visibility change. This is also a sync command. | `commands.rs` `write_recovery`; `NotebookView.tsx` ~1350–1372 |
| F6 | Other app-written files that land outside AppData: `Documents\Paperlike\briefs\attachments` grows forever, because files are never deleted and earlier sends' copies are kept. If that folder sits inside the git-sync folder, the files get committed. | `commands.rs` `stage_attachments_work`, `notes_folder()` |
| F7 | Spec drift: `app-state.md` §3 says `.bak` sits beside the note via `ReplaceFileW`. The code actually copies to AppData `backups\`. `file-formats.md` says media is content-addressed at insert time, but it is only renamed at save. | specs vs `atomic.rs`, `note.rs` |

### Export
| # | Finding | Where |
|---|---|---|
| E1 | PDF export (printpdf) and PDF Preview (DOM) are **two different renderers**. Export uses the builtin Helvetica/Times fonts with WinAnsi encoding: **`ő→ö`, `ű→ü`** (wrong Hungarian letters), Greek becomes `?`, and text widths are estimated (`char_em`), so line breaks differ from the screen. | `export.rs` `winansi_char`, `pdf_text`, `char_em` |
| E2 | **Math runs are exported as raw LaTeX in brackets**, e.g. `[\frac{a}{b}]`. | `export.rs` ~1516 |
| E3 | Embedded PDF pages are **rasterised** with Windows.Data.Pdf. The output is large, goes blurry when zoomed, and its text can't be selected. The code itself notes that rasterising big decks can crash the process (`MAX_RASTER_PDF`). | `export.rs` ~2189; `pdf_render.rs`; `commands.rs` ~1335 |
| E4 | Flow: a save dialog every time, and `last_export_dir` exists but is unused. The format is not remembered. There is no progress, no cancel, and no "Open / Show in folder". Exporting to separate files **aborts on the first error**, although the spec says errors are collected. There is no way to export a notebook from Home. | `NotebookView.tsx` `runExport`, `ExportOptionsModal` |
| E5 | Markdown export drops images (`![x](media ref: id)`) and PDFs (`PDF, pages 1, 2.`), so the `.md` file can't stand alone for other tools, NotebookLM included. | `export.rs` `note_to_md` |

### Sync
| # | Finding | Where |
|---|---|---|
| S1 | `git add -A` with no managed ignore rules. It commits `Material\` PDFs (duplicates, F1), `desktop.ini` (which carries a machine-specific AppData icon path), stray `*.tmp`, and `briefs\` when that folder is inside the repo. | `gitsync.rs` `sync_once` |
| S2 | **GitHub rejects files over 100 MB.** Once embedded PDFs push a note past that size, every push fails ("push rejected"). Deleting the file doesn't help, because the blob is already in a local commit. Nothing guards against this today. Moving PDFs into notes (Part A) makes it more likely. | `gitsync.rs` |
| S3 | Conflicts are per whole file. Ink added on the laptop plus a PDF added on the desktop becomes a "pick a version" conflict, even though the two edits touch different objects. | `gitsync.rs` `resolve_in` |

---

## A. Material folders → everything inside the note

**Goal:** an imported file lives **only** in the note's `media/`. The app keeps short-lived working copies in `%LOCALAPPDATA%\Paperlike\cache\`. That folder is not synced, is cleaned automatically, and is never inside a notebook.

### A1. Media pipeline rewrite (prerequisite, **L**)

Putting every lecture PDF inside notes multiplies F3–F5. Do this first, or Part A makes the app noticeably slower.

**Design**

1. **`MediaStore` (Rust, per open note).** Maps `key → Source`, where `Source = Zip { path, data_start, len }` (media entries are *Stored*, so their bytes sit raw at a file offset; `ZipFile::data_start()`) or `Staged { cache_path }` for files added since the last save. Indexing a note reads only the ZIP central directory.
2. **Content-addressed keys at ingress.** Hash with SHA-256 the moment a file enters, so `media/<16hex>.<ext>` from then on. This removes `normalize_media` renames and the `media_aliases` table, and gives dedupe for free.
3. **Custom protocol `plmedia`** (`register_asynchronous_uri_scheme_protocol`; on Windows it is served as `http://plmedia.localhost/<note-token>/<key>`):
   - It supports `Range`, `Content-Length` and the correct `Content-Type`.
   - It sends `Cache-Control: immutable`, which is safe because keys are content hashes.
   - It sends `Access-Control-Allow-Origin` so that Analyze/pageCapture can draw images into a canvas without tainting it (set `crossOrigin="anonymous"` on `<img>`).
   - The CSP needs this origin added.
4. **Renderer:**
   - `media_b64: Record<string,string>` becomes `media: Record<key, { mime, size }>`.
   - Images use `<img src={mediaUrl(key)}>`, so the browser decodes them natively with no data URLs.
   - pdf.js uses `getDocument({ url, rangeChunkSize: 262144, disableAutoFetch: true, disableStream: false })`. A 300-page deck then loads only the pages on screen.
5. **Ingress without base64:**
   - Picked, dropped and Moodle files go in by path: `media_import_path(path) → { key, mime, size, aspects? }`. Rust reads, hashes and stages the file.
   - Clipboard and in-memory bytes go through raw binary IPC (`tauri::ipc::Request` with an `ArrayBuffer` body).
   - JS never holds file bytes as strings.
6. **Save** becomes `save_note({ doc, unknown_objects, keys })` in `spawn_blocking`:
   - It streams a new ZIP into `<file>.tmp`: `note.json` first, then each key, using `raw_copy_file` from the old ZIP (no decompress, no hashing) or a stream from staging. It then does an atomic rename.
   - Peak memory is about `note.json`, not the note size.
7. **Backups throttled.** Copy the previous version to `backups\` on the first save of a session and then at most every 10 minutes per note, not on every autosave. The atomic rename already protects against torn writes.
8. **Recovery copy** = `doc` + media **keys** only, which is kilobytes. Staged blobs that a recovery copy references are kept until it is recovered or discarded.
9. **Commands go async:** `load_note`, `save_note*`, `write_recovery`, `read_local_file`, `moodle_read_pdf` → `async` + `spawn_blocking`.

**Touch points (front end):** `CanvasEditor.tsx` (≈1031, 1143 clipboard, 3597, 3719, 3917, 4163, 4260), `NotebookView.tsx` (every `insert*`/`commit*`/`place*` function and the `save` payload builder ≈1180), `pdfDoc.ts`, `PdfView.tsx`, `pageCapture.ts`/`noteRender.ts`, `textClipboard.ts`, and Brief/Analyze callers.

**Phasing (each phase ships on its own):**
- P1 (M): `MediaStore` + protocol. Reads go through URLs and writes keep using `media_b64`.
- P2 (M): ingress by path / raw bytes, plus hashing at ingress.
- P3 (M): streaming save; `media_b64` removed.
- P4 (S): key-only recovery and throttled backups.

**Risks**
- Replacing a `.note` while the protocol has a read handle open. Rust opens files with `FILE_SHARE_DELETE`, but verify on Windows 10 that the rename succeeds. Otherwise close pooled handles before the rename and re-index after.
- pdf.js range loading needs correct `206` responses. Test against linearised and non-linearised PDFs.

**Acceptance (fixture: note with 3×30 MB PDFs + 200 ink strokes):**
- Open → first page painted < 400 ms. Renderer memory < 2× visible content.
- Autosave never blocks input. A save completes in < 1 s on SSD.
- A recovery write is < 50 KB.

### A2. Moodle download → straight into the note (M, after A1)

- `moodle_set_target` is removed. Both download paths (DownloadStarting, and the chunked fetch for inline `pluginfile.php`) write into `cache\staging\<sha>.pdf` and emit `{ key, name, pages, aspect }`.
- The **pane button becomes "Add to note"**, the primary action. Drag-to-canvas keeps working and only swaps a path for a key.
- **Already in this note?** Same hash → "Already in this note: Show it" instead of a second copy.
- **Already elsewhere in the notebook?** Because media names are content hashes, a central-directory scan (cached in the search index) can say "These slides are already in *Week 3*".
- **Recent downloads** (see Decision D1): the pane lists this session's downloads from staging, so a missed click isn't lost. Staging is cleaned after 14 days, unless a recovery copy still references a file.
- `moodle_read_pdf` is limited to the staging folder (same security model as today, different root).
- Optional (S): download natively in Rust with the WebView2 `CookieManager` session cookies instead of base64 chunks over `postMessage`. That removes the 40 MB cap and the encoding cost.

### A3. Presets and heuristics (S)

- Remove the `…/Material` entries from `preset.json`, and update the copy in `messages.ts` (≈241–247) and `ui-flows.md` §5–6.
- Moodle button visibility = `moodle_enabled`, *or* a linked course id on the notebook, *or* a `Lectures` path. Drop the Material-folder signals from `suggest()`.

### A4. Migrating existing Material folders (dropped: D2 = b; kept for reference)

When a notebook with a `Material\` folder opens, a one-time card appears: **"Tidy up Material (N PDFs)"**.

1. Hash each PDF there and compare it against the media names of every note in the notebook (central directory only, so it's fast).
2. Show two groups: **already inside a note** (safe duplicates) and **not in any note**.
3. Actions:
   - "Move duplicates to the Recycle Bin".
   - For the rest, depending on D2: "Collect into a *Material* note", "Keep", or "Recycle".
   - The folder is removed only if it ends up empty.
   - Nothing is deleted without a click, in line with the `app-state.md` §5 rule.
4. Afterwards, write `material_migrated: true` to `.notebook_data` so the card doesn't come back on other machines.

### A5. Move app caches out of user folders (S)

- `briefs\attachments` moves to `%LOCALAPPDATA%\Paperlike\cache\briefs`, along with Analyze shots and the "open file" temp copies.
- Cleanup at startup deletes files older than 7 days. The pane may still hold recent ones, and deleting those crashes WebView2.
- `Recovered\` stays where it is, because it holds user data.

### A6. Size limits in one place (S)

Limits are currently scattered: `MAX_PDF` 40 MB (Moodle), `MAX_FILE` 100 MB, a 120 MB entry and 400 MB note cap at load, and 20 MB/8 MB for Brief. Move them into one `limits.rs`, following `index.md` §8.7. Add a soft warning in the note header when a note goes over 50 MB while git sync is on (see S2).

### A7. Spec updates (S)

`file-formats.md` §1.1 (hash at ingress, streaming save), `app-state.md` §1 (`cache\`) and §3 (backup throttle; fix the `.bak` text), `ui-flows.md` §5–6.

---

## B. Export

### B1. One headless renderer, `paperlike-render` (L) (D4 + D5)

#### B1 in plain words

**One program makes every PDF.** It's called `paperlike-render` and lives in this repo next to the app. The app calls it when you press Export, `paperlike export` calls it from a terminal, and a server can run it on its own. Because it's always the same program with the same fonts, the PDF is always the same.

```
Paperlike/                      (this repo)
├─ src/                         the app's screens (React)
│  └─ render/                   ← drawing code shared by the editor, PDF Preview and the export
├─ src-tauri/                   the desktop app (Tauri). Ships paperlike-render inside it.
├─ crates/
│  ├─ core/                     paperlike-core: reads .note files, splits pages, writes .md, merges PDFs.
│  │                              No window, no Windows-only code.
│  └─ render/                   paperlike-render: the export program (command line + optional server)
├─ render-web/                  the "print page": a tiny web page that draws notes with src/render/
├─ docker/render.Dockerfile     paperlike-render + headless Chrome + fonts, for servers
└─ Cargo.toml                   one Rust workspace for app, core and render
```

```
 Export button ─┐
 paperlike CLI ─┼─▶ paperlike-render ─▶ reads .note (core) ─▶ headless Chrome draws the print page
 server/Docker ─┘                                              │
                                                               ▼
                                           PDF ◀─ lecture slides merged in as vector pages (core)
```

Everyday commands:
| You want to… | Run |
|---|---|
| Build everything (app + renderer) | `.\build.ps1` (unchanged; it now also builds the renderer) |
| Export from a terminal | `paperlike export "Week 6"` (same as today, now uses the renderer) |
| Use the renderer directly | `paperlike-render export "C:\TUM\…\Week 6.note" -o week6.pdf` |
| Check export still matches Preview | `npm run render:test` (renders the test notes and compares them with Preview screenshots) |
| Server image | `docker build -f docker/render.Dockerfile -t paperlike-render .` |

The rest of this section is the technical detail.

**Principle:** there is exactly one export engine, a standalone headless binary. The app, the `paperlike` CLI, Brief/NotebookLM staging and any server all call it, so their output is identical by construction. It draws with **the same React components as PDF Preview**, so export also matches Preview.

**Packaging**
- Split the Rust code. A new crate, **`paperlike-core`**, holds the `.note` reader, pagination (`compute_pages`), Markdown export, `lopdf` merging and limits. It has no Tauri or WebView2 dependency and builds for Windows, Linux and macOS.
- **`paperlike-render`** = `paperlike-core` + an embedded **print bundle** + a **pinned headless Chromium** (Chrome for Testing `chrome-headless-shell`) driven over CDP (`Page.printToPDF`). The print bundle is a second Vite entry with the shared render components, KaTeX and fonts.
- Commands: `paperlike-render export <note|folder>… [-o out] [--format pdf|md] [--merged] [--options json]`, plus `--batch` (one browser session for many notes) and an optional `serve` mode (HTTP, for a server).
- **Server:** a Docker image (Debian slim + headless shell + bundled fonts). There is no app and no WebView2: `docker run paperlike/render export /notes -o /out`.
- **App:** ships the same binary as a Tauri sidecar and keeps one warm process, so there is no Chromium start-up per export. The `paperlike export` CLI becomes a thin wrapper around it.
- **Chromium (~100 MB, size to verify):** download it once on the first export, with progress, into `%LOCALAPPDATA%\Paperlike\render\<version>` (option: bundle it in the installer instead). It is pinned per Paperlike release, so app and server render with the same engine.

**Determinism**
- Only bundled fonts are used, never system fonts.
- "Segoe UI" (the default note font) can't be redistributed. It maps to **Selawik**, Microsoft's open-source font with Segoe UI metrics, so line breaks stay the same.
- Fixed device scale, fixed flags, and PDF dates set to the note's `modified` time. The output is then reproducible.

**Render pipeline**
1. **Print page.** `paperlike-core` reads the note and serves media to Chromium through CDP `Fetch` interception (no temp files). The page renders sheets (`@page { size: A4 | letter; margin: 0 }`, one `.sheet` per page, `break-after: page`) with decorations (page numbers, date, title) drawn in the DOM.
2. **Readiness gate.** Wait for `document.fonts.ready`, KaTeX layout, and all images loaded. Then call `Page.printToPDF` (background graphics on, no headers or footers, scale 1). The result has embedded subset fonts, full Unicode (ő/ű/Greek correct), vector KaTeX math, and vector SVG ink.
3. **Vector PDF pages.**
   - The print DOM leaves PDF slots transparent and reports their rectangles.
   - Rust post-processes with `lopdf`: it imports each source page once as a Form XObject and prepends `q cm /Xn Do Q` to that sheet's content stream, so the page sits *under* ink, masks and text.
   - The output is vector, text-selectable and small. The rasteriser is removed, along with its crash risk.
   - Objects whose z-order is below a PDF page and fully covered by it are left out of the print DOM, which matches what the screen shows.
4. **Pagination.** There should be one source of truth: the Rust `compute_pages` (already a command) feeds both Preview and export. If Preview is locked, its rectangles are passed as-is, as `export.md` §2 requires.
5. **Merged / large exports.** Print in chunks of about 40 sheets and concatenate with `lopdf`. Numbering stays continuous.
6. **Brief and NotebookLM staging** use the same engine, so math reaches Claude and Gemini readable.
7. **Retirement.** Keep the printpdf path behind a setting for one release as a fallback. Then delete it, which removes about 2.5k lines from `export.rs`.

**Rejected alternative:** a pure-Rust renderer (krilla/Typst-style). It is light (~15 MB) and fast, but it is a *second* layout engine: text wrapping won't match the editor exactly, and there is no KaTeX in Rust, so math would look different. That mismatch is exactly what causes today's bugs (E1–E2).

**Preview vs export:** Preview keeps running live in WebView2 with the same components. The only remaining difference is the Chromium version (WebView2 vs the pinned shell), which in practice does not change PDF output.

**Verification:** a visual regression test.
- For each fixture note (Hungarian text, Greek, math, highlighter, folds, rotated PDF, masks), rasterise the exported PDF with pdf.js and compare it to a Preview screenshot at the same DPI.
- Threshold: < 0.5 % differing pixels.
- Then check text extraction from the export (ő/ű must survive).

**Open check:** whether highlighter `mix-blend-mode: multiply` survives Chromium printing. If not, the print stylesheet falls back to opacity.

### B2. Export dialog and flow (M)

One dialog for a note, a multi-selection, or a whole notebook:
- **Destination inline:** a path field with **Change…**, defaulting to the last folder used *for this notebook* (`ui-state.json`; finally uses `last_export_dir`). **Export** runs straight away, with no second dialog.
- Remembers the format and options (per notebook, falling back to the global `export_defaults`).
- **Progress card** with per-note steps and **Cancel**. Errors are collected and the run carries on ("11 exported, 1 failed: *Week 4*: reason"), as `export.md` §3.2 says.
- **Finish toast:** **Open** · **Show in folder** · **Copy path**.
- Name collisions: one prompt per batch, *Replace all / Keep both*.
- With more than 5 notes, title headers collapse to "Edit headers…".
- Entry points: File tab, note-list context menu (exists), **Home tile → Export notebook…** (new), `Ctrl+Shift+E`.
- Fix the merged-order comment/behaviour mismatch: the comment in `runExport` says "bottom→top", the dialog says "top to bottom". Pick one and test it.

### B3. Markdown that stands alone (M)

- New option **"Include attachments"**: writes `<title>/<title>.md` plus `<title>/media/…`. Images become real links (`![Lab setup](media/ab12….png)`) and PDFs become links plus their extracted text (optional).
- **PDF text extraction service** (shared with Search and Part D): pdf.js `getTextContent` in the print host, cached per media hash in `%LOCALAPPDATA%\Paperlike\index\pdftext\<hash>.json`. This also lets global search find words inside lecture slides.

### B4. Notes on other devices with no setup (M, D8)

Chosen (D8 = b): **PDF copies inside the synced repo.** No OneDrive, no account; it uses the GitHub sync you already have.

- **B4b. PDF copies inside the synced repo.**
  - When git sync is on: "Keep PDFs of my notes in the repo", which writes `_PDF/<notebook>/<note>.pdf` when a changed note closes.
  - It travels with the existing GitHub sync, and GitHub's app and web viewer open the PDFs.
  - Toggle "Leave out lecture slides" (on by default): only text and ink, so a few hundred KB per note instead of slide-sized files, which keeps the repo from bloating.
  - Setup is one switch in Settings → Files, under Sync github. The folder name (`_PDF`) is fixed by default and can be changed.
  - Uses doc-hash skipping (unchanged notes aren't re-exported) and the same renderer.
  - Deleting or renaming a note deletes or renames its PDF copy in the same sync.

---

## C. Syncing (git)

### C1. Repository hygiene (S, do first: cheap and urgent)

- On enable and on each sync, Paperlike maintains a **marked block** in the repo's `.gitignore` (idempotent, user lines untouched):
  ```
  # >>> Paperlike (managed)
  *.tmp
  desktop.ini
  /briefs/
  # <<< Paperlike
  # (Material/ stays tracked: D2 = b keeps existing folders.)
  ```
- A **`.gitattributes`** block: `*.note binary`. This is explicit, so git never tries a text merge on a ZIP.
- Deterministic ZIPs are already in place: entries are sorted, media is Stored, and timestamps are fixed. Keep it that way, because it is what makes git's delta compression work on `.note` blobs.

### C2. Large-file guard (S)

- Before `git add`, check the size of changed files.
  - **≥ 50 MB:** a warning chip ("*Lecture 3* is 62 MB. GitHub warns above 50 MB").
  - **≥ 95 MB:** the file is left unstaged (`git add -A -- . ':!<path>'`) and a card explains how to fix it: split the note, or remove a PDF.
  - Everything else keeps syncing.
- If a too-large blob is already in an unpushed commit (sync status "rejected" with GitHub's `GH001` message), offer **"Undo the unpushed commit that holds it"** (`reset --soft` to `@{u}`, then re-stage without the big file).
- Option (D6): Git LFS for `*.note` instead.

### C3. Object-level merge for `.note` (L, later)

- Register a custom merge driver (`.gitattributes: *.note merge=paperlike`; `git config merge.paperlike.driver "paperlike merge-note %O %A %B %P"`). It runs a 3-way merge on objects keyed by `id`:
  - Objects added on one side are kept.
  - Objects deleted on one side are deleted.
  - The same object changed on both sides is a real conflict, and only then does the card appear.
  - Media is the union of both sides.
- The same logic can resolve OneDrive/Dropbox "conflicted copy" files.
- This removes most "Pick a version" cards when using two devices.

### C4. Sync timing (dropped: D7 = a; kept for reference)

`app-state.md` §6 currently says "never on a timer". If you use two devices at once, add an *idle* sync: every 15 minutes, only when no note is dirty and the user has been idle for 60 s or more.

---

## D. NotebookLM (now called "Gemini Notebook")

### What exists today (verified 2026-11-27)

- NotebookLM was renamed **Gemini Notebook** in July 2026.
- **Consumer API:** "Early Access Public Preview", **personal Google accounts only** (Workspace accounts get `403`), **OAuth only** (scope `https://www.googleapis.com/auth/notebook`, no API keys), free during the preview. Base URL `https://notebook.googleapis.com/v1`.
  - Methods: create/list/get/rename notebooks; add a source by URL or text; **upload a file** (`/upload/v1/notebooks/*/sources:upload`, ≤ 200 MiB, ≤ 500k words; PDF, DOCX, MD, TXT, images, audio…); list/get sources (state `PROCESSING`/`ACTIVE`/`FAILED`).
  - **Not available:** deleting sources, Audio/Video Overviews, chat/query, downloads. Google Drive links are rejected.
  - Limits: 20 uploads/min/user. **Sources per notebook: 50 free / 100 Plus / 300 Pro**; notebooks per user: 100 / 200 / 500.
- **Enterprise API** (Google Cloud, `discoveryengine…/v1alpha`): includes `audioOverviews.create`, but needs a GCP project plus a Gemini Notebook for business license on the user, and it has no audio download. It doesn't suit students.
- **Unofficial libraries** (e.g. `notebooklm-py`) drive undocumented endpoints, which carries a terms-of-service and breakage risk. Not recommended.

### Architecture: pane first, API second

Paperlike already drives claude.ai and gemini.google.com in WebView2 with the user's own login and attaches generated note PDFs through file-input automation (`attach_by_input`, `stage_attachments`). Gemini Notebook fits the same pattern, so v1 needs **no Google Cloud project**.

**N0. Spike (S).** Confirm the current URL (`notebooklm.google.com` vs `notebook.google.com`), the DOM hooks for *Add source → Upload*, Audio Overview *Generate* and *Download*, and check the API roadmap page for delete and audio.

**N1. "Study in Gemini Notebook" pane (M).**
- A docked pane like Ask, sharing the Gemini profile, so signing in once covers both.
- **"Send these notes"** (from Brief's source picker, a notebook, or a selection):
  - Stage the sources: the rendered note PDF from B1 (handwriting and math legible), the Markdown from B3 for good text grounding, and **each embedded lecture PDF once**, deduplicated by media hash.
  - Then open *Add source → Upload* in the pane and attach the files.
- Remember the link between the Paperlike notebook and the Gemini notebook URL (D12).
- **"Copy to note":** a selected answer in the pane is placed on the canvas as a text window with a small source footer.

**N2. Topic-oriented learning (M).**
- A **Topic** = a saved query + a selection: the existing global search and the Brief topic field across Home, plus manual picks.
- "Make a study notebook for *Fourier series*": collects the matching notes and their lecture PDFs from every notebook, creates a Gemini notebook named `Paperlike · Fourier series`, and uploads them.
- Re-running the topic uploads only notes that are new or changed since the last run. A manifest at `%LOCALAPPDATA%\Paperlike\gnb\<topic>.json` maps note path to doc hash and upload time.
- **Source budget** (50 on the free plan) is handled by bundling (D10): one merged PDF per week or per topic instead of one per note.

**N3. Podcast / Audio Overview into the note (M).**
- In the pane, **"Make a podcast"** opens Studio → Audio Overview → Customize, pre-filled with a focus prompt from the topic. The prompt is editable; Deep dive / Brief / Debate.
- The pane's `DownloadStarting` hook (same technique as Moodle) catches the audio file and **embeds it in the note** as a new `audio` object (inline player, bytes in `media/`, so it is consistent with Part A).
- Typical size is 10–40 MB, so the A1 pipeline and the C2 size guard matter here.
- The same capture works for Video Overview, mind map image, flashcards and quiz text (as Markdown → text window).

**N4. Official API sync (L, optional, D9).**
- Replaces UI automation for **sources only** (create notebook, upload, poll `ACTIVE`).
- Desktop OAuth loopback + PKCE, with the refresh token in Windows Credential Manager (`secret_store.rs`).
- Prerequisites, all yours:
  - A Paperlike Google Cloud project with `notebook.googleapis.com` enabled.
  - An OAuth consent screen. Until Google verifies the app, users see an "unverified app" warning and the app is capped at 100 test users.
  - Personal accounts only.
- **Blocking limitation:** there is no delete, so updating a note adds a duplicate source. Use bundling and re-upload rarely, or delete through the pane.
- Audio still goes through N3. Only the Enterprise API can generate audio, and even it can't download.

**Fallback without Google** (if you prefer not to depend on it): a "Listen" feature that has Claude or Gemini (existing background chat) write a two-voice script from the notes, then reads it offline with Windows `SpeechSynthesizer`. The voices are robotic but it is fully local. Not recommended as the main path.

### In-app study flows (owner goals: explain topics, learn solution methods, podcasts)

**Division of labour:**
- **Paperlike knows the context:** which course, which week, the spot on the page you're stuck on, your handwriting.
- **Gemini Notebook supplies explanations grounded in the course material** (with citations to your lecturer's slides), plus generated media.
- **Ask/Analyze (Claude, Gemini chat) stays the tool for "this exact problem, right now".**

Every flow starts from where you are, and Paperlike's own buttons drive Google's page. You should rarely need to navigate Google's UI yourself.

**0. Course mirror (automatic).**
- Each course gets one Gemini notebook, created on first use: `Lectures/<course>` + `Exercises/<course>` together, matched with the existing course-name canon in `moodleMatch.ts`. Lecture and exercise material belong together for learning methods.
- Opening the Study pane syncs sources: new or changed note PDFs, each lecture/exercise PDF once, and solutions.
- Stale versions are removed in the pane, so the source count stays within the free plan's 50.

**1. "I don't get this" → Explain from course.**
- The Analyze toolbar gets a new action next to Explain/Solve/Verify: **"Explain from course"**. It also works on selected text.
- Paperlike sends the captured area plus the context to the course notebook using the general study prompt (Part I). The model decides the shape of the answer.
- The answer shows in the pane with citations. **"Show slide"** jumps to that page of the lecture PDF *inside your note* (source file name → note + media hash, page found through the pdftext cache from B3).
- **"Pin here"** puts the explanation in a fold right next to the confusing spot, so explanations collect where you needed them.

**2. Learn a method (the strongest use).**
1. **Start:** right-click a solved exercise (a solution PDF page or your own worked solution) → **"Learn this method"**, or type a method name in the pane ("method of sections", "partial fractions").
2. **Understand:** a **method card**, using the notebook's guided learning chat if available: when to use it, the steps as a numbered checklist, typical traps, and where it appears in lecture and exercises (citations). It is saved into a *Methods* note in the course notebook.
3. **Worked example:** an exercise from your own sources that uses the method, revealed one step at a time ("Next step"). Before each step it asks what you think comes next.
4. **Practice:** a new, similar problem (changed numbers) is placed on the canvas as a text window with empty space under it. You solve it by hand.
5. **Check:** **"Check my work"** captures your attempt and names the first wrong step *by checklist number*. It uses Analyze→Verify, or the course notebook when the course's convention matters.
6. **Keep it:** flashcards/quiz for the method are imported into Paperlike's **existing quiz desk** (`quiz.ts`, `QuizDesk.tsx`, `quizHistory.ts`), so marking and history work offline.
- Each course gets a method list with status *new → practising → confident*, so weak spots are visible before the exam.

**3. Podcast.**
- **"Make a podcast"** from a course, week, topic or selection opens a small Paperlike dialog:
  - **Scope:** this week / topic / selected notes / everything up to the exam.
  - **Style:** deep dive / brief / debate.
  - **Language:** from *your* language set (Part I; e.g. EN/HU, or RU/EN/GR for someone else).
  - Every other option Gemini Notebook offers at that moment (format, length, …) is read from its page and shown with your remembered defaults (Part I).
  - **Focus:** optional free text. When it's empty, the general podcast prompt (Part I) lets the model choose the angle from the scope and what you've been struggling with (open methods, recent questions).
- Paperlike makes sure the sources are uploaded, ticks only the scoped sources, fills *Customize*, and starts generation.
- It then works in the background (a chip shows progress). When the audio is ready, it is downloaded and embedded in a *Podcasts* note (D11), with a player (speed, resume position). It reaches the phone through B4.
- Honest limits: free plans cap overviews per day; audio is good for intuition and review, poor for derivations.

**4. Exam prep (later).** For a course: a study guide + mind map + a quiz set covering all sources, with not-yet-confident methods put first.

**Worked example: Engineering Mechanics 1, internal forces in beams.**
*Situation:* you have the exercises and the solution sheet, but the method is described in scattered places, and you get lost before or after the first few steps.

1. **Sources are already there.** The course mirror for EM1 holds the lecture PDFs (e.g. *lecture 6 & 7*, *lecture 8*, *lecture 9 & 10* embedded in "11.17 Beam stresses"), your lecture notes, and the exercise sheets with solutions from `Exercises/Engineering Mechanics 1 - Exercise`.
2. **Start where you're stuck.** In "Week 6", select the exercise and the first lines of the solution, then right-click → **Learn this method**. Optionally type one line: "I lose track after the support reactions."
3. **Method guide, grounded in *your* course.** Gemini Notebook pulls the approach together from the slides and exercises you were given, including your lecturer's sign convention and notation, which often differ between textbooks. That is the main advantage over a general chatbot here. You get:
   - the method as a short numbered checklist, for example: free-body diagram → support reactions → split the beam where the loading changes → cut at *x* → choose a side → apply the sign convention → equilibrium gives N, Q, M → check with the load–shear–moment relations;
   - **a mapping onto the solution sheet**: "the solution's lines 3–5 are steps 3–4, done for the second segment". This turns an opaque solution into a readable one;
   - citations to the exact slide for each step (**Show slide** opens it inside your note).
4. **Kept where you need it.** The guide is saved to a *Methods* note in the EM1 exercise notebook, and a short version is pinned beside the solution as a fold.
5. **Walk through another exercise** (e.g. Week 7) one step at a time; before each step it asks what you'd do next.
6. **Practice:** a fresh variant is placed on the canvas. You solve it by hand and press **Check my work**, which names the first wrong step by checklist number (e.g. "step 6: cut-face sign").
7. **Listen:** "Make a podcast" on *internal forces in beams*, in HU or EN, focused on intuition, for the commute.
8. **Before the exam:** the EM1 method list shows *Internal forces: practising*, and an exam-prep quiz puts it first.

**Pane design:** one **Study** pane (in the existing Study menu). Paperlike's thin toolbar sits on top (*Explain · Methods · Listen · Chat*) and Google's page underneath. If a page selector stops working after a Google update, the pane never dead-ends: it shows the plain page with a one-line hint of what to click, and logs the failure (like `quick-log.txt`).

**Before building (owner, ~20 min):** try Gemini Notebook by hand with one course (e.g. EM1: 3 lecture PDFs + one week's exercise and solution). Try (1) "explain the method of joints the way my lecturer does", (2) the guided learning chat, (3) an Audio Overview with a custom focus, (4) flashcards/quiz. What you find useful decides how far N1–N3 go. The N0 spike verifies the current feature names, since the product was renamed.

**Policy:** `index.md` §4 says notes never go to the cloud. State explicitly there, and in `brief.md`, that sending to Gemini Notebook is *user-initiated*, like Brief.

---

## F. Ask pane: one clear purpose, fewer steps (M–L)

### Findings (`AskPane.tsx`, `brief.md` "Asking beside the note")
- **Two message boxes.** You type in Paperlike's box, press **Prepare in Claude**, and the text lands in the site's own box, where you must press Enter again. The status line says so in a long sentence. That's two steps and two places for every question.
- **The note is re-attached on every send:** PDF + MD + every PDF on the page, staged again each time. Follow-up questions pile up duplicate files in the conversation and are slow.
- **No continuity.** The pane opens on whatever chat the site shows. There is no "my conversation about this note" to come back to the next day.
- **Answers don't come back into the note.** You have to copy and paste by hand, and math gets lost.
- **Overlapping surfaces with no clear roles:** Quick question card (Ctrl+K), Analyze cards, Ask pane, Brief "write it here", Study menu, Quiz. It's unclear which one to use when.

### Roles after the revision (written into `brief.md` and the Study menu)
| Surface | For | Answer shown |
|---|---|---|
| **Quick card** (Ctrl+K) | one quick question, now | Paperlike card, floating |
| **Analyze** (Ctrl+Shift+A) | "this area of my page" | Paperlike card, pinned to the area |
| **Ask pane** (Ctrl+J) | a **conversation that lasts**: per note/notebook, multi-turn, uploads, long answers | the chat site itself |
| **Study pane** (Part D) | learning from the **whole course** (Gemini Notebook) | Gemini Notebook + Paperlike toolbar |
| **Brief** | a summary or quiz from **several notes** | desk; result goes to a note |

Any card can **Continue in Ask pane** (exists), and the pane can **Pin answer to note**.

### Changes
1. **One box, one press.**
   - Paperlike's composer sends directly: it attaches, types into the site's box and presses the site's send button, as the background chat already does.
   - Setting "Let me check before sending" (off by default) restores today's behaviour.
   - The site's own box stays usable; the Paperlike composer becomes a slim bar under the chat with context chips.
2. **Context chips, attached once.**
   - Chips: **[Note ✓]** **[Selection]** **[Area]** (pick an area on the canvas without leaving the pane) **[Slides p. 4]**.
   - The note is attached on the **first** message of a conversation only.
   - Later, if the note changed since it was attached (doc hash), a chip offers **"Note changed: attach the new version"**.
   - Embedded PDFs are attached only when asked for, or when the question is about them. This makes sends fast and keeps conversations clean.
3. **Conversations belong to notes.**
   - The pane remembers the conversation URL per note, plus a short list per notebook. Opening the pane on a note resumes *its* conversation.
   - A small **History** menu lists them: "EM1 · Week 6 · yesterday".
   - Stored locally (`ui-state.json`), since URLs are account-specific.
4. **Answers back into the note.**
   - Select text in the pane, or use a hover button on an answer, → **Pin to note**. The answer is read via CDP, converted to Markdown + LaTeX, and placed as a text window with math runs, next to where you were working.
5. **Calm status.** A three-dot step indicator (*Preparing → Attaching → Sent ✓*) replaces the sentences. Problems show as one short line with a single fix button ("Sign in", "Paste files").
6. **Prompt presets instead of fixed chips.** Explain / Summarize / Check my work become **editable presets** (Settings → Study → Prompts). Each is a short intent; Part I's general prompt adds the context. You can add your own, e.g. "Explain like my lecturer would".
7. **Keyboard:**
   - **Ctrl+J** opens the pane with the composer focused; **Esc** returns to the canvas.
   - **Ctrl+Enter** sends with the current area/selection.
   - **Alt+1/2/3** switches host. The host is shared app-wide, as today.

## G. Analyze: capture, prompts, thinking, flow (M–L)

### Findings
- **Chrome in captures.** `capturePaintedArea` screenshots the live webview region (`captureViewRegion`) and hides only the elements passed in (the overlay). The **minimap** (`.canvas-minimap`, bottom left, z-index 30), the zoom chip, other answer cards, area outlines, selection handles and hover UI all end up in the image whenever they overlap the area. When an area has to be panned into view tile by tile (`revealNoteArea`), the minimap moves with the view and can land in several tiles.
- **Thinking mostly empty.**
  - `plThinking()` reads the site's thinking block from the DOM with generic selectors. Claude and Gemini keep thinking **collapsed**, so the text isn't in the DOM. Only a header like "Thought for 12s" is there, and that gets filtered out.
  - The content is also cut to the last 1,500 characters, and in the log probe to 120.
  - It's rendered as one plain `<p>` (no Markdown or KaTeX), folded by default, so nothing visible happens while the model thinks.
- **The prompt sent is hidden.** The card shows a user turn as its action label (`promptAction` maps the text back to "Explain"), so you can't see or change what was actually asked.
- **Prompts are fixed strings** (`Analyze.tsx` `PROMPT`) and don't know the course, the note, or what you're doing.

### Changes
1. **Clean capture.**
   - During any capture, `body.capturing` hides every non-note element through one CSS rule: minimap, zoom chip, cards, area marks, selection and handles, tooltips, the sidebar rail, toasts, the sync/activity indicator.
   - The capture waits two frames, and the class comes off in `finally`.
   - Hidden elements are listed in one array next to the rule, so a new overlay can't sneak in.
   - Add a test that captures over the minimap and asserts its pixels are absent.
2. **Later (after B1): render instead of screenshot.**
   - `paperlike-render` gets an `area` command that renders any note rectangle to PNG at a chosen dpi, from the *current* document (sent with the request) and media (A1 store).
   - No chrome, no panning into view, the same output for on- and off-screen areas, and any resolution.
   - The screenshot path stays as a fallback.
3. **Thinking you can actually see.**
   - **Extraction:** in the background chat views (off-screen, so nothing visible changes), auto-expand the thinking disclosure as soon as it appears, then read it fully with no 1,500 cap.
   - Preferred, more robust path: read the response stream through CDP (`Network.streamResourceContent` + `dataReceived`) for Claude, ChatGPT and Gemini, with the DOM as fallback. Both paths are logged in `quick-log.txt`.
   - **Rendering:** while the model thinks, the card shows one live line with the current step ("Setting up equilibrium at the cut…") and a soft pulse. Click it to open the full thinking as a step list, rendered as Markdown + KaTeX.
   - When the answer starts, the thinking folds into a chip, "Thought for 14 s · 5 steps", which can be reopened. It is saved with the card history.
4. **Prompts visible and editable.**
   - The user turn shows the action chip *and* a **Prompt ▸** fold with the exact text sent.
   - **Edit & resend** lets you adjust it for this card. **Save as preset** stores it.
   - Prompts come from Part I's general prompt plus the action's short intent.
5. **Flow polish.**
   - The toolbar's model logo shows the current host clearly (name on hover).
   - **Custom** focuses the card field right away.
   - **Recapture** keeps the area outline while it runs.
   - A capture error goes to the activity indicator (Part H) instead of a silent console warning.
6. **Code.**
   - Split `QuickAsk.tsx` (2,221 lines) into `cards/` (layout and pinning), `chatStream.ts` (event handling, turn queue), `ThinkingView.tsx` and `AnswerView.tsx`.
   - Move the page-script strings out of `commands.rs` into `src-tauri/src/chat/scripts/*.js` (included with `include_str!`), so they can be read, linted and tested.
   - One `chat_session` Rust module owns the background views (today the logic sits in the 3,287-line `commands.rs`).

## H. Background activity: one calm indicator (M)

### Today
Status is scattered: the sync chip (bottom left), the Moodle status line, Ask pane sentences, "Waiting for the other answer" in cards, Brief "writing", export toasts, the update download. Nothing shows work that has no window open, such as a podcast generating.

### Design
- **Where:** one small **activity indicator** at the right end of the header row, left of the Quick question field. It's on screen in every view (Home, notebook, standalone) and sits where you already look for AI tools.
  - **Idle:** invisible. It takes no space; the field shifts by its width only while something runs.
  - **Working:** a thin progress ring around the icon of the newest task (model logo, sync arrows, export page, podcast waveform), with a small count when more than one task runs. A determinate ring when progress is known, a slow sweep when not.
  - **Done:** one soft pulse, then a dot until you look. Results that need you, like "Podcast ready", stay as a dot.
  - **Failed:** an amber dot; the reason is one click away.
- **Click** opens a compact list, one row per task:

  | Icon | Title | State / progress | Action |
  |---|---|---|---|
  | 🎧 | Podcast · Internal forces | generating · ~3 min | Cancel |
  | ⇅ | Sync github | synced 12:40 | Sync now |
  | ▣ | Export · EM1 (12 notes) | 7 / 12 | Cancel |
  | ✓ | Analyze · Solve | done | Show |

  Finished rows fade out after 10 minutes. Failed rows stay until dismissed.
- **Show it where it started, too.** A tiny spinner on the origin, only while it runs: the area outline (Analyze), the note-list entry (export, linked PDF), the course row (Study sync). The indicator is the overview; the origin gives local feedback.
- **When the window is in the background:** the Windows taskbar shows progress (`ITaskbarList3`) for long jobs, and a Windows notification appears only for jobs that took more than 30 s *and* finished while you were away (podcast ready, export done).
- **Engineering:** one `tasks` store in the front end. Rust jobs emit `task` events `{ id, kind, title, state, progress?, origin?, actions[] }`; front-end jobs register the same way.
  - The sync chip, Moodle download status, Ask/Quick waiting states, Brief writing, exports, linked PDFs, the updater, and Study uploads/podcasts all report here.
  - The sync chip and its conflict card move into it (the conflict card still opens on its own, since it needs a decision).

## I. Prompts and options: general, personal, adjustable (M)

1. **One general prompt per purpose, not fixed scripts.**
   - Purposes: *answer/explain*, *study with course material*, *podcast*, *quiz*.
   - Each is a short, general instruction describing the goal and the student. It includes the **context** Paperlike knows: course, note, selected area or text, the exercise and solution if present, your attempt, what you said you're stuck on, the method's status. It lets the model choose format and depth: a hint, a step-by-step walkthrough, a comparison, a worked example, a question back to you.
   - Actions (Explain, Solve, Check, Learn method, Podcast) add only a one-line intent.
   - Example (study with course material), as the shape, not final wording:
     > You're helping a student understand material from their course "{course}". Use the course sources and their notation; cite where things come from. Here is what they're looking at: {context}. {their words, if any}. Work out what would help most right now and answer in that form. If the goal is unclear, ask one short question first. Answer in {language}.
   - Prompts live in one file (`src/prompts.ts`, documented in `brief.md`). Settings → Study → **Prompts** (advanced) shows them editable, with **Reset**.
2. **"About me" profile** (Settings → Study, free text, optional), e.g. "First-semester aerospace engineering at TUM; I like intuition before formulas." It goes into every general prompt, so nothing personal is hard-coded.
3. **Your languages.**
   - Pick a set of languages (e.g. EN + HU, or RU + EN + GR) and a default.
   - Every AI feature offers only that set: answer language, podcast language, quiz language.
   - Each feature can override the default and remembers your choice.
4. **Gemini Notebook options, discovered rather than hard-coded.** For every generation feature (Audio/Video Overview, reports, flashcards, quiz, …), the Study pane reads the option controls Google currently shows (format, length, language, focus…) and offers them in Paperlike's own small sheet, with your saved defaults per feature. When Google adds or renames an option, it appears without an app update. Unknown options fall back to Google's own UI in the pane.

## E. Order of work

| Phase | Items | Why first |
|---|---|---|
| 1 | **C1**, A5, **G1** (clean capture), **G3** (thinking extraction + rendering), G4 | Small; stops repo bloat now; fixes the Analyze issues you see daily |
| 1b | **H** (activity indicator), **F1–F2, F5** (one-press send, attach once, calm status) | Daily convenience; the indicator is needed by everything after it |
| 2 | **A1** (P1→P4) | Prerequisite; also speeds up every existing note with PDFs |
| 3 | A2, A3, A6, A7 | The Material goal itself (A4 dropped, D2) |
| 4 | **B1** (`paperlike-core` split → `paperlike-render` → app sidecar → Docker), B2 | Export quality + identical app/CLI/server output |
| 5 | **I** (general prompts, profile, languages), B3, N0, N1 (course mirror, Explain from course), **Method trainer** (your EM1 case), N3 (podcast) | Standalone MD + pdftext enable NotebookLM; the method trainer is the main study value |
| 6 | F3–F4, F6–F7, G2 (render-based capture), G5–G6, B4b, C2, C3, N2, N4 | Larger or optional pieces |

Every phase updates `index.md` and the affected spec in the same change (`index.md` §8.6).
