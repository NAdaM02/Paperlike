# Paperlike: everything left to do (plan for the implementer)

Written 2026-11-27 for Sonnet to carry out. Long specs that already exist in `dev-test-gnb.md` are referenced by heading instead of being repeated; read those headings in full before starting an item. The original design is `dev-plan.md` (decisions D1 to D12 are final).

## Ground rules (apply to every item)

- **Do not commit. No Claude attribution anywhere** (no Co-Authored-By, no "Generated with" in commits, PRs or comments).
- Smallest change that fits the app. Minimalism over bloat: no new settings unless the item says so.
- After each item: `cargo test --lib`, `cargo clippy --lib` (no new warnings in touched files), `npx tsc --noEmit`, `npx vite build`. Update the matching spec in `specs/`. Write one line per item into the **Progress** list at the end of this file: done / partly / blocked, and what was verified live vs only by tests.
- Keep files' line endings (most are CRLF). Use the Edit tool, not shell heredocs, for code containing quotes or backslashes.
- Editing anything under `src-tauri/` restarts `npm run tauri dev`; the Gemini pane must be reopened afterwards.
- Live inspection of the Gemini pane: `dev-tools/gnb/README.md`. Google shows the page in the account's language: find elements by icon names, `data-testid`, roles and order, never by label text.
- If an item needs a real design decision not covered here, or the owner's accounts, stop that item, note it in Progress, and continue with the next one.
- **Out of scope:** the Linux build of the PDF exporter (B1 step 6, Docker, the Ubuntu CI job).

---

## Phase 0: stabilize what exists (do first, in order)

### 0.1 Save safety follow-ups
The save race was fixed (unique temp names in `atomic.rs::sibling_tmp`, per-note lock and CRC verify and media-loss guard in `note.rs::save_note_streaming`, two tests). Remaining:
1. `src/podcast.ts` `place()`: raise the editor-answer timeout from 500 ms to 2 s, and never write a note through `api.loadNote`/`api.saveNote` when the editor reports the note as open in any state; return `"later"` instead.
2. Backups: in `save_note_locked`, when the set of media keys written is smaller than the set the old file held (an object was deleted), force a backup for that save even inside the 10-minute throttle (`backup_due` → pass `true`).
3. Stale temp files: in `atomic_write_verified`, before creating the temp, delete siblings named `<name>.*.tmp` older than 1 hour (left by a crash).
4. Spec: `specs/file-formats.md` (save rules: one save at a time, verify, refuse to drop held media) and `specs/app-state.md` (backups, temp names).
5. In `dev-test-gnb.md`, section "CURSOR: URGENT data-loss bug": mark points 1 to 4 done, point 5 partly.

### 0.2 Media pipeline stress tests (`dev-test-gnb.md` → W6)
Rust integration tests (not live): 30 generated PDFs of 10 MB, insert via `media::put_bytes`, save, reload, save again; assert valid zip, all media present, peak RSS bound (measure with `GetProcessMemoryInfo`), save time bound (generous, e.g. 20 s). A save while a `media::read_range` runs on another thread. Record the numbers in `specs/app-state.md` under "Measured".

### 0.3 The flaky export test
`render_export::tests::headless_export_contains_the_note_text` failed once with the dev app running (it asserts the PDF contains `HeadlessChrome`). Cause to confirm: tests share `cache\render\profile` and the warm browser with the running app. Fix: let tests use their own render cache folder (an internal override used only by `#[cfg(test)]`, e.g. `cache_dir("render-test")`), and make the producer assertion accept both `HeadlessChrome` and `Skia/PDF` (Edge and the pinned shell differ). Run all four render tests with the app open and closed.

### 0.4 Audio card spec and checks
The audio chip now scales one layout continuously (`fileChip.tsx` `audioMetrics`, base 280×72), minimum 100×28, height capped at half the width (`audioMaxHeight`), small play button beside the current time. Update `specs/editor.md` §2.7 to match (remove any mention of a slim layout or hidden elements). Check by eye in the app: tiny, default and large sizes; collapse and expand; play keeps going through collapse; seeking; right-click menu.

---

## Phase 1: Gemini Notebook

### 1.1 Replace changed notes instead of adding duplicates (`dev-test-gnb.md` → M1)
Build as written there: stable staged names per note, manifest `name → hash` (migrate the old hash list), `deleteSource(title)` in `notebook_page.js` plus `gnb_delete_source`, delete the old version before uploading the new one; lecture PDFs untouched. First inspect a source row and its menu live to confirm the selectors (`more_vert`, menu item with icon `delete`, confirm dialog's last button).

### 1.2 Remember the Google notebook and position across restarts and logouts
Build exactly the section "CURSOR: remember the Google notebook and where you were, across restarts and logouts" in `dev-test-gnb.md` (strip `authuser`, `gemini_view {tab, source}` in `.notebook_data`, autosave after three stable polls, restore on open, one restore after sign-in, wrong-account hint, the six acceptance checks and unit tests).

### 1.3 One Google notebook for Lectures and Exercises
**Link** offers a checkbox "also link *<sibling>*" when `moodleMatch.unifiedCourseName` maps the open notebook's folder name and another Home notebook's folder name to the same course (one under `Lectures`, one under `Exercises`). Checked: write the same `gemini_notebook_url` into both `.notebook_data` files. **Add course** then uploads the notes of both linked notebooks (newest first, 50-source cap as today).

### 1.4 Failure visibility, privacy wording, cache pruning (`dev-test-gnb.md` → M5, M6)
As written there. Pruning: `cache\chat`, `cache\downloads`, `cache\gnb` older than 7 days at startup, beside the existing `clean_chat_cache`.

### 1.5 Narrow pane toolbar (`dev-test-gnb.md` → M7)
Two rows at 440 px: Add notes, Explain, Method, Listen, To note, then a **More** menu (Add course, Practice, Save method, Cards, Link, language). Remember the pane width per host (keys `pl.ask.width`, `pl.calendar.width`, `pl.notebook.width`).

### 1.6 Driver snapshot test (`dev-test-gnb.md` → M4)
As written: sanitized DOM snapshots in `src-tauri/tests/gnb/`, a `node --test` file with `jsdom` (dev dependency), README on refreshing. This is what tells you, after a Google redesign, which function broke.

### 1.7 Live run (owner present)
With the owner signed in, run every case in `dev-test-gnb.md` → "Test cases" plus Listen end to end (`→ "CURSOR: next tasks" → 1`) and the acceptance checks of 1.1 to 1.3. Fix selectors only in `notebook_page.js`. Use a throwaway note for Listen.

### 1.8 Optional, only after 1.1 to 1.7
`dev-test-gnb.md` → M3 (Podcasts note and Keep), M8 (method status), M9 (Revise), and N2 topic notebooks (`dev-test-gnb.md` → "bigger hand-off" item 4). Ask the owner before starting any of them.

---

## Phase 2: the notes app

### 2.1 Markdown that stands alone, with lecture text (`dev-plan.md` B3)
Decision: extract PDF text in Rust with `lopdf` (already a dependency), not with pdf.js.
- New `src-tauri/src/pdftext.rs`: `page_texts(key) -> Vec<String>` (one string per page, `lopdf::Document::extract_text`), cached as JSON at `%LOCALAPPDATA%\Paperlike\index\pdftext\<16hex>.json` keyed by the media key (content-addressed, never stale). Bytes come from `media::read_all`. Failure (scanned PDF, encrypted) → empty strings, cached too.
- `export.rs` `note_to_md`: for each PDF object, in the same reading order the export already uses, emit `#### <pdf name or "Lecture PDF">, page N` and that page's text for the pages the object shows (`pages`), collapsing whitespace. No links to files that are not sent.
- Tests: a generated PDF with known text round-trips into the `.md`; a PDF with no text gives a heading only; the cache is hit on the second call.
- This improves what Gemini Notebook and Claude receive (both get the `.md`), so no other change is needed there.

### 2.2 Search inside lecture PDFs (`dev-test-gnb.md` → X4)
Build on 2.1's cache: index each media key once, results show note + PDF page, click opens the note scrolled to that PDF object. Background indexing with an activity row; PDFs over 100 pages wait until idle.

### 2.3 PDF copies in the synced repo (`dev-test-gnb.md` → W1, `dev-plan.md` B4b)
As written: the switch under Sync github, `_PDF/<notebook>/<note>.pdf` on close of a changed note, doc-hash skip (store hashes in `_PDF/.paperlike-pdf.json`, committed with the PDFs), delete/rename with the note, "Leave out lecture slides" via a flag to `render_export` that omits PDF objects. Failures never fail the sync.

### 2.4 Merge two devices' notes (`dev-test-gnb.md` → W2, `dev-plan.md` C3)
Step 1 (CLI `paperlike merge-note` + pure merge function with tests) always; step 2 (registering the git merge driver in the managed `.gitattributes` block) only if step 1 is solid. A real conflict still goes to the existing "Pick a version" card.

### 2.5 Large-file follow-ups (`dev-test-gnb.md` → W5)
Note-header warning over 50 MB with sync on; "Undo the unpushed commit that holds it" on GitHub's `GH001` rejection. Test with a temp repo and a rejecting fake remote.

### 2.6 Analyze from a render (`dev-test-gnb.md` → W3, `dev-plan.md` G2)
`area` render through the headless exporter; screenshot stays as the fallback. Compare speed and size with the screenshot path and write the numbers into the spec.

### 2.7 Ask pane and Analyze leftovers (`dev-test-gnb.md` → W4, `dev-plan.md` F3 to F7, G4 to G5)
History of conversations per note, Pin to note (`markdownBlocks` + `pl:insert-markdown`), presets through `src/prompts.ts` (add an `analyze` intent so About me and the language apply), keyboard (Ctrl+J, Esc, Ctrl+Enter), Analyze prompt fold with Edit and resend. The code split is in Phase 3.

---

## Phase 3: quality

Do in this order; X5 last.
1. **Front-end unit tests** (`dev-test-gnb.md` → X1): `vitest`, tests for `mdBlocks`, `prompts`, `quiz` parsers, `moodleMatch`, `relativeDate`, the `podcast.ts` pure helpers (`podcastChipName`), `fileChip.tsx` `audioMetrics`/`audioMaxHeight`/`fileChipBox`. `npm run test`.
2. **CI** (`dev-test-gnb.md` → X2): new `.github/workflows/ci.yml`, Windows only, beside the existing `release.yml` (do not change `release.yml`). Clippy with a baseline of existing warnings.
3. **Large-note performance** (`→ X3`): generated note, numbers into `specs/editor.md` "Measured", fix the top two costs only if local and safe, keep `dev-tools/perf/large-note.mjs`.
4. **Accessibility and keyboard** (`→ X7`).
5. **Feedback with a preview** (`→ X8`).
6. **Installer smoke test** (`→ X6`): needs the owner for a clean profile or Windows Sandbox; prepare the checklist, run what you can.
7. **Split the giant files** (`→ X5`): moves only, one step at a time, all four commands green after each.

---

## Phase 4: wrap-up

- Spec drift audit across `specs/*.md` for everything touched since the last release.
- `dev-plan.md` status table brought up to date.
- List of untracked files with a recommendation each (commit / ignore): `print.html`, `public/licenses/`, `dev-plan.md`, `dev-plan-next.md`, `dev-test-gnb.md`, `dev-tools/`, the new source files. Do not commit.
- Final run of the four commands; summary of what was verified live and what only by tests.

---

## Phase 5: Orbit Home (designed with the owner 2026-11-29)

Goal: Home groups stay open as floating clusters, Lectures and Exercises side by side, and Home keeps itself tidy. Not a free canvas: only a zone and an order are stored, never pixels.

**What the owner sees**
- **Clusters.** Every group is open in place. Its name sits on a small tab on top. Its tiles are in centred rows offset by half a tile (honeycomb), widest in the middle, so a cluster reads as a rounded blob (7 → 2-3-2, 10 → 3-4-3; the widest row fits the zone). A soft backdrop tinted from the name-hash colour sits behind it. The centred group overlay goes away.
- **Planets.** Click the name tab and the cluster collapses into a round bubble with 2–3 stacked covers, the name and a count. Click again and the tiles bloom out of it (FLIP). Meant for old semesters.
- **Zones.** Left · centre · right. Drag a cluster by its tab: on release it glides to the nearest zone and place, and the neighbours ease aside (FLIP with CSS transitions on transform; nothing animates while Home is still). Loose notebooks and notes live in the centre, under the sun.
- **Pairs.** Right-click a cluster tab → "Pair with ‹cluster›" (and "Unpair"). A pair always sits left and right and shares one order. Courses that match by `course_key` (gnotebook.rs) sit at the same spot on both sides, unmatched ones after them. Both clusters use the row pattern of the larger one, so partners line up and the shorter side just ends earlier. Same reading order on both sides (not mirror-reversed): EM1 is top-left in both. Moving a course on one side moves its partner too. In the paired Exercises cluster, tiles show the name without " – Exercise" / " – Tutorial" (full name on hover). Hovering or holding a tile makes its partner glow. More pairs stack downwards. No manual pairing for names `course_key` does not match; Moodle's Add course already names them so they match.
- **Satellites.** Hover a notebook tile for about 300 ms (pen hover counts): its 3 most recently changed notes fan out as pills with a relative date ("Week 5 · today"). Clicking one opens that note directly. They replace the description tooltip (a description shows as a faint line above the pills). Pills are at least 32 px tall and stay inside the Home area, never under a docked pane.
- **Continue (the sun).** At the top of the centre: a card for `last_note` (title, notebook, relative time). A click opens it where it was left (`cams`). Two smaller lines under it for the next most recently changed notes. Hidden when there is no last note.

**Rules that keep it tidy in real use**
- New items land with their folder-mates. `add_paths_to_home` (used by Add, Detect and Moodle's Add course, study.rs:246) puts a new notebook into the open (not collapsed) cluster holding the most notebooks from the same parent folder, at its pair position; otherwise it goes loose. A new semester's courses then appear in Lectures and Exercises with no dragging. At the semester change the owner collapses the old clusters; the next new course goes loose, and dropping it on another makes the new cluster.
- A cluster no longer dissolves at one member (a pair needs it in the first week). Only an empty one goes, and its pair ends.
- Widths come from the Home container (ResizeObserver), not the window, so an open Ask or Study pane narrows the layout. Wide: left · sun · right. When the sides cannot fit three tiles a row at the current tile size (slider 112–240, default 168, so about 1500 px for the wide layout): the sun becomes a one-line strip on top, left · right under it. Narrow (under about 760 px): one column, a pair one after the other.
- Input: the mouse drags after 5 px, the pen after 10 px; touch picks up after a 400 ms hold, so a swipe still scrolls. Hold and release without moving shows the satellites and a "⋯" chip that opens the context menu (touch has no hover or right-click). Dropping a tile on a tile makes a cluster (as today); dropping it on a planet adds it to that cluster.
- Positions stay where the owner put them; nothing reorders by recency.
- Satellite data comes from one call after the first paint (`home_recent(paths)` → top 3 notes per notebook by modified time, using the notebook view's note listing), so Home never waits on the disk.

**Stored** (`home.json`, `HomeItem::Group`, all optional so old files load): `id` (made on load when missing; pairs refer to it, so a rename keeps the pair), `zone` ("left" | "center" | "right", default center), `collapsed`, `pair` (the partner's id). The order within a zone is the order in `items`. Loose items are in the centre.

**Code**
- `src/homeLayout.ts` (new, pure): items, container width and tile size → rectangles for tiles, tabs, planets and the sun. vitest: the three widths, a pair with unmatched courses at the end, honeycomb row lengths, planets, no overlaps.
- `HomeView.tsx`: tiles positioned from that layout. Reuse the pointer drag, `flipHomeTiles`, the drop hints, `makeGroupName` and the context menus. Remove the group overlay and `groupOpen`.
- Rust: the new fields and the id fill-in (`state.rs`), the folder-mates rule in `add_paths_to_home`, `home_recent`. Tests: an old `home.json` round trip, the rule, `home_recent` on a temp folder.
- `styles.css`: backdrop, tab, planet, pills, sun. Check the text with `dev-tools/contrast.mjs` in the three themes. Under `prefers-reduced-motion`: no transitions.
- Spec: rewrite `specs/ui-flows.md` §1.2–1.3 (1.3 still describes a manage mode that no longer exists).

**Not in this phase:** a zoomed-out planets view, idle drift, lines between partners (the glow is enough; lines would cross the sun), nested clusters, syncing Home between devices.

**Live check (owner):** pair Lectures and Exercises; Add course from Moodle lands in both; collapse an old semester; resize with the Ask pane open; satellites with the mouse, the pen and a finger.

---

## Progress

(One line per item: `0.1 done (tests) …`, `1.2 partly: restore works, sign-in restore untested`, …)
0.1 done (tests: race, damaged entry; forced backup, temp cleanup, podcast place() waits for the editor; specs and handover note updated)
0.2 done (ignored release test `stress_thirty…`: 30×10 MB PDFs save in about 0.55 s, no memory growth; numbers in specs/app-state.md §7)
0.3 done (render tests use their own profile folder; passes with the app running)
0.4 done (spec updated; the by-eye check in the app is the owner's)
1.1 done in code (stable names, name→hash manifest with legacy migration, replace-by-delete, test); the source-row selectors (sourceRow, menuDelete, confirmDelete) are guesses and need the live check in 1.7
1.2 done in code (gemini_view, clean URL, gnb_sync, restore of tab and source, sign-in restore, wrong-account hint, watcher in src/gnbWatch.ts, tests); live check in 1.7
1.3 done (sibling by course key, "also link" checkbox, Add course covers both)
1.4 done (gnb_log + Details on the activity row, privacy line in Settings, pruning of downloads and upload copies)
1.5 done (More menu, per-pane remembered widths)
2.1 done (pdftext.rs, md carries PDF text, tests; render test flaked once under full parallel load, passes alone)
2.2 done (lecture PDF text in the search index, background pass, activity row, hit opens the PDF, test)
2.3 done (pdf_copies.rs, two switches under Sync github, hash skip, delete/rename, tests; not run against a real GitHub remote)
2.4 done (note_merge.rs + `paperlike merge-note` + managed .gitattributes and driver config; unit tests and a direct CLI run; not run through a real two-device merge)
2.5 done (toast for notes over 50 MB, "too-big" status for GH001, Undo the unpushed commit with a temp-repo test)
2.6 done in code (try_render_area, Analyze prefers it, painted capture and built-in redraw stay as fallbacks; one headless test; not compared for speed, not checked by eye in Analyze)
2.7 done in part (Ask: conversations per note + History, Pin selection to the note, Alt+1/2/3, Esc; About me and language on the fixed Ask and Analyze prompts). Not done: Ctrl+J focusing the box (it opens the Study menu), Analyze toolbar polish, the QuickAsk split (Phase 3)
3.X1 done (vitest, 34 tests: mdBlocks, prompts, quiz parsers, moodleMatch, relativeDate, fileChip audio, podcast name; npm run test)
3.X2 done (.github/workflows/ci.yml, Windows only: tsc, vitest, vite build, cargo test, clippy against a 23-warning baseline; not run on GitHub yet)
3.X3 partly (Rust side measured and recorded in specs/editor.md; the frame-rate script dev-tools/perf/large-note.mjs is written but needs the owner to open the note and pan; no code fixed because nothing measured slow)
3.X7 done in part (status lines announce, aria-pressed on toggles and option buttons, labelled groups and fields, Escape in the More menu returns focus, focus rings; contrast in the three themes not checked by eye)
3.X8 done (Include technical details: versions, system, redacted settings, Study log tail; preview before sending; Copy instead; redaction test; there is no app log to attach)
3.X6 prepared (checklist in index.md section 9; not run: needs a clean profile and the signed installer)
3.X5 done in part (page-script strings moved out of commands.rs into src/chat/scripts/*.js; answer view moved out of QuickAsk.tsx into src/cards/AnswerView.tsx; moves only, tests and build unchanged; CanvasEditor, NotebookView and the rest of commands.rs and QuickAsk.tsx not split)
5 done in code, not seen live (src/HomeOrbit.tsx, src/homeLayout.ts + 7 vitest tests; home.json group fields id/zone/collapsed/pair with id fill-in, folder-mates rule in add_paths_to_home, drop_empty_groups, home_recent, 4 Rust tests; group overlay and its CSS removed; specs ui-flows §1.2 (old §1.3 manage mode gone) and app-state home.json). Changes from the plan: Continue shows the most recently changed note (file time) rather than `last_note`, which has no time; touch moves groups through the menu's "Move to…" instead of dragging. Needs the owner's live check (list above)
5 follow-ups 2026-11-29, released in v1.3.23: groups are rings around their name (not honeycomb rows); pairs have shared places with `gaps` in home.json (lined up by name once, then the owner's: same half trades places with their partners, the other half puts a tile opposite); fold animation and new planet; Rotate left/right; Home never scrolls (tiles shrink, Continue moves on top below 104 px tiles, groups never stack on landscape); Continue and recent notes open at the saved view (NotebookView no longer loads the note twice); one-row top bars on Home and in the notebook (container queries). Seen live by the owner in screenshots; touch and pen not tried
#6 rest done: the search index is written only when something changed (test)
Night round 2026-11-29 (uncommitted, after v1.3.24): Home's rearranging moved out of HomeView into src/homeEdit.ts with 18 vitest tests (every drop rule, pairs, rotate, fold, pair/unpair, ungroup); a drop that changes nothing slides back at once; a new course added to a paired group lands opposite its partner (Rust, test); a Study PDF is no longer sent without its lecture pages when the PDF renderer is missing (it asks to retry); flaky Rust test did not reproduce in 12 more runs (it only failed while another build or the app was running)
1.6 harness done (dev-tools/gnb: driver.test.mjs with jsdom, capture.mjs, README; runs and skips until the pages are captured from the live pane, which needs the owner)

## Phase 4 (wrap-up)

Final run 2026-11-28: `cargo test --lib` 105 passed (2 ignored: the 30-PDF stress and the heavy-note timing), run three times in a row; `cargo clippy --lib` 23 warnings (= the baseline, none new); `npx tsc --noEmit` clean; `npm run test` 34 passed; `npx vite build` ok. (From the bash tool Vitest fails with "failed to find the current suite": its path is `c:\` instead of `C:\`. PowerShell and CI are fine.)

Spec drift fixed for what was touched: `specs/file-formats.md` (save safety, `gemini_view`), `app-state.md` (temp names, backups, PDF copies, merge driver, big files, measured numbers), `export.md` (PDF text in Markdown, area render), `search.md` (lecture PDFs), `brief.md` (conversations per note, Pin, Alt+1/2/3, profile), `ui-flows.md` (Study row, More, remembering position, replace), `editor.md` (audio chip, measured), `index.md` (sending policy, §9 release smoke test). `dev-plan.md` status table updated.

**Needs the owner (not done):**
- 1.7 the live run of the Study pane: delete/replace of sources (the `sourceRow`, `menuDelete`, `confirmDelete` selectors are guesses), restore of notebook and position, Listen end to end, the case list in `dev-test-gnb.md`.
- 1.6 capturing the saved pages for the driver test (`node dev-tools/gnb/capture.mjs <name>`), then `npm test` in `dev-tools/gnb`.
- X3 frame rate on the heavy note (`dev-tools/perf/large-note.mjs frames`).
- X6 the installer smoke test; CI run on GitHub; a real GitHub remote for PDF copies and the merge driver; the by-eye checks (audio card sizes, Analyze with the page renderer, contrast in the three themes).
- 1.8 optional extras (Podcasts note, method status, Revise, topic notebooks): not started, ask first.
- Not done by design: B1 step 6 (Linux render crate, Docker), Ctrl+J change in the Ask pane, splitting CanvasEditor/NotebookView and the rest of commands.rs/QuickAsk.tsx.

**Untracked files, what to do with them** (nothing is committed):
- Commit with the work: `src-tauri/src/{gnotebook,gnb_podcast,media,pdfstamp,pdftext,pdf_copies,note_merge,render_export}.rs`, `src-tauri/src/notebook_page.js`, `src-tauri/src/chat/scripts/*.js`, `src-tauri/clippy-baseline.txt`, `src/` new files (`NotebookBar.tsx`, `ActivityIndicator.tsx`, `activity.ts`, `media.ts`, `prompts.ts`, `mdBlocks.ts`, `podcast.ts`, `gnbWatch.ts`, `askHistory.ts`, `cards/`, `render/`, the `*.test.ts` files), `print.html`, `public/licenses/`, `.github/workflows/ci.yml`.
- Keep as developer tools: `dev-tools/` (the `node_modules` inside is ignored).
- Notes to yourself, commit or drop as you like: `dev-plan.md`, `dev-plan-next.md`, `dev-test-gnb.md`.
Study follow-up 2026-11-28: Add notes sends PDFs only (no .md; an old .md source is removed), uploads note by note with progress and Cancel and bounded waits, new Add source for Moodle downloads with Added marks (gnb_add_media, gnb_added, moodleLog.ts). The cause of the stuck "Working..." on Add course was not found (no log read); the progress line will show where it stops.

Autonomous round 2026-11-29 (owner away; nothing committed):
- clippy at zero warnings, CI allowance set to 0 (uncommitted); old Moodle-source temp files pruned
- found that the Analyze overlay never used the page renderer (still painted capture on purpose); specs corrected
- text contrast measured (dev-tools/contrast.mjs); ink-3 and bright ink-2 and warn adjusted so all text is at least 4.5:1
