> **Status note (2026-11-29).** This file is the handover written while the Study pane was being built. Most of the work listed in it has since been done (see the Progress list at the end of `dev-plan-next.md`); several "not built" items below are built, and the task lists for Cursor are historical. What still needs a person: the live checks in `dev-plan-next.md` (Phase 4, "Needs the owner").

# Gemini Notebook: what is built, how to test, what is left

Handover for whoever tests next (Cursor). Nothing here is committed. Do not add Claude attribution to commits or PRs.

## Built (type-checked, `cargo check` and one unit test pass; **not yet run end to end**)

| Piece | Where |
|---|---|
| Notebook pane (host `notebook`, shares the Gemini login, account switch stays in the pane) | `src-tauri/src/commands.rs` (`assistant_*`, `chat_builder`), `src/CalendarPane.tsx` (`host="notebook"`), `src/StudyMenu.tsx` (entry N) |
| Page driver: finds buttons by icon name / `data-testid`, never by label (Google shows the page in the account's language) | `src-tauri/src/notebook_page.js` |
| Commands `gnb_state`, `gnb_add_notes`, `gnb_ask`, `gnb_reply`, `gnb_last_answer` | `src-tauri/src/gnotebook.rs`, registered in `lib.rs`, wrappers in `src/api.ts` |
| Toolbar: Add notes, Explain, Method, Practice, To note, language chip | `src/NotebookBar.tsx` |
| Prompts, About me, languages (stored in localStorage, edited in Settings → Study) | `src/prompts.ts`, `src/customer.tsx` |
| Markdown answer → text window with math chips (`pl:insert-markdown`) | `src/mdBlocks.ts`, `src/NotebookView.tsx` |
| Dev only: DevTools port 0 on every chat pane | `chat_builder` under `cfg(debug_assertions)` |

## Added after the first handover

- `gemini_notebook_url` on `.notebook_data`. Opening the pane on the notebook list goes there. **Link** saves the page that is open. Nothing is saved until a notebook page is actually open.
- Right-click a selection (or a selected area): **Explain from course**, **Learn this method**. They open the pane and send the study prompt.
- **Listen** opens Audio Overview, writes a short focus line, and presses Generate. The audio stays in the pane; it is not downloaded into a note yet.
- An audio file chip (mp3, m4a, wav, ogg, aac, flac, opus) shows a player. No new object type.

## Not built yet

- Download hook for the notebook pane, then import that audio with `media::import_path` into a Podcasts note.
- The option sheet (format, length, language) read from `audioOptions`. Listen uses whatever the page already has selected.
- Show slide, method cards, course mirror, pinning a fold beside the selection.
- End-to-end run of any of this against the live page.

## How to inspect the live page

1. Run the app with `npm run tauri dev` and make sure `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` is **not** set in the shell (it overrides the dev port and breaks it).
2. Open Study → Gemini Notebook, open a notebook (click the card yourself, or with a CDP mouse click: screenshots are at 1.5×, so CSS px = screenshot px / 1.5).
3. The pane's browser listens on a random port: find the `msedgewebview2.exe` browser process whose command line contains `browser\gemini` and read its listening port; `http://127.0.0.1:<port>/json` lists the page.
4. Script clicks (`element.click()`) did not navigate the notebook list; use CDP `Input.dispatchMouseEvent`.

## Test cases (pane open on a notebook with at least one source)

1. **State**: `gnb_state` returns `id` and `title` on a notebook, `id: null` on the list.
2. **Add notes**: with a saved note open that holds a lecture PDF, press *Add notes*.
   Expect: the source count rises by the number of staged files; no system file dialog opens; a second press says "Already there." (manifest `%LOCALAPPDATA%\Paperlike\cache\gnb\<notebook id>.json`).
   Check: the same lecture PDF in two notes uploads once.
3. **Explain**: select text in the note, press *Explain*, type nothing, Enter.
   Expect: the prompt (see `studyPrompt`) appears in the notebook chat, an answer arrives, the activity indicator shows then clears the task, the status line says "Answered."
4. **Explain on handwriting**: select a drawing area; expect the default AI to transcribe it first, then the question goes out with that text.
5. **Method**, then **Practice**: answers arrive; Practice asks for a similar problem without the answer.
6. **To note**: places the last answer as a text window at the centre of the view. Check bold, numbered steps and `$…$` math chips; undo removes it; saving and reopening keeps it.
7. **Languages**: set "English, Hungarian" in Settings → Study; the chip appears and cycles; the answer comes in that language.
8. **Failure paths**: pane on the notebook list → "Open one of your notebooks in the pane first."; pane closed → "Open the Gemini Notebook pane first."; signed out → clear message, no hang.
9. **Narrow and wide layouts**: the pane is narrow (tabs Sources / Chat / Studio) by default; widen it (double-click the left edge) and repeat 2 and 3. The page driver was only checked in the narrow layout.

## Known risks

- Selectors in `notebook_page.js` were checked on 2026-11-27 only. `reply()` decides "done" by the presence of the answer's Copy button; verify with a long answer.
- `gnb_last_answer` reads the clipboard through the page (`navigator.clipboard.readText`); it falls back to the answer's plain text.
- `fresh_files` dedups by content hash of the staged files; the note's own PDF and Markdown change whenever the note changes, so they re-upload and duplicate older versions (Notebook has no delete in the API; the pane can delete sources by hand).
- Free plan: 50 sources per notebook, 20 uploads per minute (batches of 10 with a wait).

---

# Remaining work, in order (planned 2026-11-27)

The link, right-click, Listen and player have still not been run against the live page. A code pass fixed two things that would fail that run: the right-click keeps the selection text from the moment the menu item is clicked (opening the pane was clearing it), and aac, flac and opus chips are served as audio so the player can play them. mp3, m4a, wav and ogg already were.

Started, also not run on the live page: Listen opens a sheet of the options the page reports (format, length, language, sources) and remembers the last pick per label; if the page won't list them, Make uses the page's own settings. **Add course** uploads this notebook's notes, newest first, up to 50. **Save method** appends the last answer to a Methods note in the same notebook.

## 1. Catch the finished podcast (the missing half of Listen)

## 1. Catch the finished podcast (the missing half of Listen)

Goal: the audio ends up in the note as a player chip, with no clicks.

- **Download hook for the notebook pane.** Move Moodle's `DownloadStarting` code (`moodle.rs` `install`/`on_download`) into a shared `download_hook.rs` taking an accept function and a callback. Moodle keeps PDF-only. In `assistant_show`, keep the `Webview` that `add_child` returns and install the hook for `notebook` with an audio filter (`audio/*`, `.wav .m4a .mp3 .ogg`). Use a per-label guard instead of Moodle's global `HOOKED`. Save to `cache_dir("downloads")`, then `media::import_path(MAX_FILE)`, emit `notebook-download {key, mime, size, name}`.
- **Ready and download in the page** (`notebook_page.js`): `audioReady()` finds the finished item in the Studio list (a row with an audio icon and a play control); `audioDownload()` opens its `more_vert` menu and returns the point of the menu item whose icon is `download`. The live page must be inspected once with a finished overview: row element, menu item icons. Generate one with the notebook's source and read the DOM the same way as the first spike.
- **`gnb_listen` follow-up**: after Generate, poll `audioReady()` every 20 s (up to 30 min), click download, wait for `notebook-download`. Report progress as an activity row ("Podcast · <course>", Cancel).
- **Into the note**: the front end handles `notebook-download` by placing a file chip (`makeFileObject`, as Moodle's insert does) in the note that was open when Listen was pressed. If it was closed, the activity row offers **Insert** into the current note.
- Size: 10–40 MB, inside `MAX_FILE` (100 MB).

## 2. The Listen options sheet (format, length, language, sources)

Goal: one small Paperlike sheet instead of Google's dialog, with options read from the page.

- `notebook_page.js` already has `audioOptions()`, `pickOption()`, `openDropdown()`, `dropdownChoices()`, `focusAndGenerate()`. Add commands `gnb_audio_options` (opens Studio → tile, returns groups: radio Format, toggle Length, dropdown Language and Sources), `gnb_audio_set(kind, index, k)`, `gnb_audio_generate(focus)`.
- Sheet: one control per discovered group, labels as Google shows them (they are localized), the focus line, **Make**. Defaults remembered in `localStorage` per group label. If `audioOptions()` fails, **Make** falls back to today's behaviour (focus only, Google's defaults).
- Unknown group kinds are ignored, so a Google redesign degrades to the fallback.

## 3. Course mirror: Lectures + Exercises in one notebook

- Link both Paperlike notebooks of a course (`moodleMatch.unifiedCourseName`) to the same Google notebook: **Link** offers "also link *<sibling>*".
- **Add notes** uploads the open note; add **Add course** that uploads every note of the linked Paperlike notebooks (manifest already dedups by content), in batches of 10 with a progress row. Cap by the plan's source limit (50 on the free plan): if over, upload the newest notes first and say so.

## 4. Show slide (citations → your note)

- Notebook cites sources as `file name · page`. Parse the citation chips in the last answer (`notebook_page.js` `citations()`), map the file name back to the staged PDF → media key (the staged name is `<base> - <pdf name>.pdf`; keep a small name → key map in the manifest), and jump to that PDF object and page in the open note via the existing PDF placement code. If the PDF is not in the open note, open the note that holds it.
- Needs one look at the citation DOM in a live answer.

## 5. Method cards

- Not a new feature: save the **Method** answer as a note. Button **Save method** (next to To note) creates or appends to a *Methods* note in the course's Paperlike notebook, one text window per method with the title the user typed. Reuses `markdownBlocks` and the Brief `saveNote` path. Status (*new → practising → confident*) stays out until it is wanted.

## 6. Flashcards into the quiz desk (optional)

- Ask for cards in the format `quiz.ts parseCards` already accepts (`<<<PAPERLIKE_CARDS>>> {json} <<<END>>>`), send as a chat question, import the answer with `parseCards`. No Studio flashcards, no download. Uses the existing quiz desk and history.

## 7. Cleanup before release

- Specs: `ui-flows.md` (Study pane, toolbar, right-click, Listen), `brief.md` (prompts, About me, languages, user-initiated sending), `index.md` §4 (policy), `file-formats.md` (`gemini_notebook_url`, audio chip), `editor.md` §2.7 (audio player), `app-state.md` (`cache\gnb\`).
- `dev-plan.md` status table: N0, N1, N3, Part I done; N2 and method trainer partly.
- Run `cargo test --lib`, `cargo clippy --lib`, `npx tsc --noEmit`, `npx vite build`.
- Remove the dev-only DevTools port? It is already `cfg(debug_assertions)`; keep.
- Do not commit until asked; no Claude attribution anywhere.

---

## Update (live look at a finished overview and a cited answer, 2026-11-27)

Built from it, **page script verified live, Rust download hook not yet run**:
- `notebook_page.js`: `audioItems()` (rows of `artifact-library-item` with an `audio_spark` icon; `ready` = has a `more_vert` button and no progress element) and `menuDownload()` (`[role=menuitem]` with a `save_alt` icon).
- `src-tauri/src/gnb_podcast.rs`: `gnb_audio_titles`, `gnb_podcast_ready(known)`, `gnb_podcast_download(title)`, and the audio-only `DownloadStarting` hook (per-browser guard) that imports the file into the media store and emits `gnb-download {key, mime, size, name, error}`. Moodle's hook was left alone on purpose (not testable here).
- `src/podcast.ts`: `followPodcast` waits (poll 20 s, give up at 30 min), downloads, and inserts the chip through `pl:insert-media` (handled in `NotebookView`), or offers Insert on the activity row when another note is open. `NotebookBar.makePodcast` calls it after Generate.

**To test:** press Listen, wait for the overview, expect an activity row "Podcast · <course>" → "Added to the note" and an audio chip with a player. If the download does not start, check `gnb-download` in the main window's devtools and that `HOOKED` was set (pane recreated → a new hook is installed on the next download).

**Show slide, as found:** clicking a citation (`button.citation-marker`) makes Notebook open the cited source in its own viewer (Sources tab). The viewer exposes only the file name (`div.source-title`) and a picture of the page, **no page number or text**. So "Show slide" can only mean "open the cited PDF in my note" (map the file name `<note> - <pdf>.pdf` back to the PDF in the note). Not built; decide whether that is worth it.

**Flashcards:** not started (see item 6 above).

---

# CURSOR: next tasks, in order (written 2026-11-27 when Claude's usage ran low)

Rules: do not commit; no Claude attribution anywhere; keep changes small; the owner values minimalism. Helpers for inspecting the live pane are in `dev-tools/gnb/` (see its README).

## 0. Two fixes just made, untested
- `NotebookBar.tsx`: `alive` ref was reset to false by React's dev-mode effect cleanup, so `busy` never cleared and **Make stayed faded** after Listen. Fixed (`alive.current = true` in the effect body). Check that Explain, Method, Practice, Listen and Make stay usable after one use.
- `notebook_page.js` `tab()`: the narrow pane (about 440 px) has Sources / Chat / Studio tabs **without** the `notebook-mobile-tab-*` test ids, so Studio was never shown and Listen failed with "Couldn't open Audio Overview: no Audio Overview tile". Tabs are now found by `[role=tab]` order. Verify with `tab('sources'|'chat'|'studio')` at pane widths 440, 540, 675 and wide (double-click the pane's left edge); in wide layout there are no tabs and `x` is null.

## 1. Run the Listen flow end to end (the main test)
1. Open a saved note, open the pane on a notebook that has sources, press **Listen**. Expect a sheet with the page's options (format, length, language, sources) and a focus field, **Make** enabled.
2. Press **Make**. Expect: the activity indicator (header row, left of "Quick question") shows "Podcast · <course>"; Studio in the pane shows a generating row.
3. When it finishes (about 3 to 15 min): expect the row to say "Added to the note" and an **audio chip with a player** in the middle of the visible note area. If another note is open by then, the row has **Insert**.
4. Save and reopen the note: the chip and its audio persist (`media/` entry) and play with seek and speed.
If the download does not start: the hook is `gnb_podcast.rs` `dl::hook` (installed on first `gnb_podcast_download`; the notebook pane must be the same webview). Add logging there; `gnb-download` carries `error`. If `audioItems()` never reports `ready`, inspect the generating row's DOM (`artifact-library-item`, progress element) and fix `ready` in `notebook_page.js`.

## 2. Run the other flows from the list above (cases 1 to 9)
Add notes, Explain (typed and handwritten selection), Method, Practice, To note, languages, failure paths, narrow and wide. Record failures with the DOM evidence; selectors only need to be fixed in `notebook_page.js`.

## 3. Untested earlier work (from before the Notebook pane)
Moodle download into the media store (A2), Ask pane one-press send and thinking text with live Claude/Gemini, Home right-click **Export…**, export dialog Save-to / Keep both / Replace, background PDF browser download. Report, do not rewrite.

## 4. Still to build (small)
- **Show source**: clicking a citation (`button.citation-marker`) opens Notebook's own source viewer whose only readable text is the file name (`div.source-title`); no page number. Build only "open the cited PDF in my note": map `<note> - <pdf name>.pdf` (the staged name) back to the PDF object in the open note and select/scroll to it. Skip if awkward.
- **Flashcards**: ask the chat for cards in the format `quiz.ts parseCards` accepts, import the answer into the quiz desk. No Studio flashcards.
- **Shared download hook**: `gnb_podcast.rs::dl` duplicates Moodle's `DownloadStarting` code on purpose. Merge them only if you can test Moodle downloads.

## 5. Release cleanup
Specs: `ui-flows.md` (Study pane, toolbar, right-click, Listen), `brief.md` (prompts, About me, languages, user-initiated sending), `index.md` §4 (policy), `file-formats.md` (`gemini_notebook_url`, audio chip), `editor.md` §2.7 (audio player), `app-state.md` (`cache\gnb\`, `cache\downloads\`). Update the `dev-plan.md` status table. Then `cargo test --lib`, `cargo clippy --lib`, `npx tsc --noEmit`, `npx vite build`.

---

# CURSOR: bigger hand-off (after the tasks above)

The design is already decided in `dev-plan.md` (decisions D1 to D12 are final). Each item below names its section there; do not redesign, build it as written, smallest change that fits the app, no new settings unless the section asks. After each item: run `cargo test --lib`, `cargo clippy --lib` (no new warnings in touched code), `npx tsc --noEmit`, `npx vite build`; update the matching spec in `specs/`; report what you could not test. Do not commit. Stop and ask the owner only for a real design question or anything that needs their accounts.

Order (value first):

1. **B3, Markdown that stands alone** (`dev-plan.md` B3). The note's `.md` export must read well without the note: lecture PDF text included where it matters (`pdftext` cache), no references to files that are not sent. It is what Gemini Notebook and Claude receive, so it directly improves the Study pane. Acceptance: export a note holding a lecture PDF and typed text; the `.md` contains both, in reading order, with page markers for the PDF text; a test in `export.rs`.
2. **F, Ask pane revision** (`dev-plan.md` F, items 2 to 7). Items 1 (one-press send) is done. Do: attach the note only on the first message of a conversation with a "Note changed: attach the new version" chip; remember the conversation URL per note (`ui-state.json`) with a small History menu; "Pin to note" using `markdownBlocks` and the `pl:insert-markdown` event already built; prompt presets via `src/prompts.ts` instead of fixed strings; keyboard (Ctrl+J focuses the composer, Esc returns, Ctrl+Enter sends).
3. **G, Analyze** (`dev-plan.md` G, items 3 to 6): visible and editable prompt (Prompt fold, Edit and resend, Save as preset); flow polish; thinking display is partly done. Route the prompt text through `src/prompts.ts` so About me and the language apply (add an `analyze` intent). Split `QuickAsk.tsx` only if you can keep behaviour identical; add a test per extracted module.
4. **N2, topic notebooks** (`dev-plan.md` N2), reusing `gnb_add_notes` and its manifest: a Topic is a saved search plus manual picks; "Make a study notebook for *Fourier series*" collects the matching notes and lecture PDFs across notebooks, creates a Google notebook by opening `notebook.google.com` "New notebook" (find the button by icon `add_2` in the header, rename via the title input), uploads in batches of 10, and stores the URL. Respect the 50-source cap (bundle by week when over).
5. **C2 extras and C3** (`dev-plan.md` C): large-file guard for the sync folder (warn, never block); C3 object-level merge for `.note` only if it fits in one focused change, otherwise write a short design note and stop.
6. **B1 step 6, Linux render crate + Docker** (`dev-plan.md` B1, "step 6"): the list of needs is in the status table (pdf_render `cfg(windows)`, Tauri-free progress hook, `crates/render` binary, linux64 chrome-headless-shell URL and SHA-256, Docker with Noto fonts). Needs a Linux machine or CI to verify; if there is none, build it and mark it unverified.
7. **A6 size limits in one place, A7 specs** and any remaining spec drift found while doing the above.

Definition of done for the whole hand-off: the checklist at the end of the first handover block (specs, `dev-plan.md` status table, all four commands green), plus a short list in this file of what was verified live and what was not.

---

# Done in this pass (code only, 2026-11-27)

- **Show source**: `citations()` and `sourceTitle()` in the page script, `gnb_show_source` clicks the last citation and returns the viewer's file name, the open note selects the PDF whose media file matches the part after ` - `.
- **Cards**: asks the notebook for eight cards in the `parseCards` block, opens the quiz desk, and on submit asks for a review and stores it on the open note.
- A finished podcast stays on the activity indicator (other finished AI tasks still do not).
- Specs: `ui-flows.md` §9, `editor.md` §2.7 audio player, `app-state.md` `cache\gnb\` and `cache\downloads\`. `dev-plan.md` N1 row updated.

Not run, because this pass had no signed-in notebook page: Listen end to end, cases 1–9, the two untested fixes (`alive` reset, `tab()` at 440/540/675/wide), Moodle download, Ask one-press, Home Export, the export dialog, the background PDF browser. The shared download hook was left as two copies; Moodle could not be retested here.

**Listen survives quitting.** The job is written to local storage (`pl.gnb.podcasts`) before Generate. Next launch shows the activity row, opens the pane once, downloads when the overview is ready, and writes the chip into that note (through the editor when the note is open, otherwise by saving the file). Cancel forgets the job. A deleted note offers to put the audio on the open note. It keeps trying for a day, including while the pane is closed or Google is signed out.

---

# CURSOR: remember the Google notebook and where you were, across restarts and logouts

Problem (owner): the pane only comes back to the right Google notebook until the app exits; after a restart or a Google logout it lands on the notebook list again, and the position inside the notebook (tab, opened source, scroll) is lost.

What exists: `gnb_remember` saves the page URL only when the **Link** button is pressed (or once automatically when none is saved), `gnb_linked` / `gnb_open_linked` read it back. The URL Google shows contains `?authuser=2`, the account's slot in the browser at that moment.

## Causes to fix
1. **Only an explicit Link saves it.** Navigating to another notebook inside the pane never updates `.notebook_data`, so the next open uses the old one (or none).
2. **`authuser=<n>` is saved with the URL.** It is the account's position in the signed-in list. After a logout/login or with accounts in another order it opens the wrong account or an error. Strip it before saving and let Google choose (the pane's login decides).
3. **Position is not stored at all** (only the notebook).
4. **After logout the pane shows a Google sign-in page**; nothing waits for the sign-in to finish and then returns to the saved notebook.

## Design (smallest change)
- **What is stored, in `.notebook_data` of the Paperlike notebook** (same file as `gemini_notebook_url`; optional fields, older files load unchanged, spec in `file-formats.md` §2.1):
  - `gemini_notebook_url`: `https://notebook.google.com/notebook/<id>` only, no query string.
  - `gemini_view`: `{ "tab": "sources"|"chat"|"studio", "source": "<source title or null>" }`. No scroll offsets (Google's lists reflow; titles are stable). No account name or email (the file is synced through git).
- **Save automatically.** While the pane is open on a note, poll `gnb_state` every 3 s (cheap) and when the notebook id or tab or open-source title changed for **three polls in a row**, write it (debounced, atomic via `save_notebook_data`). Skip when `id` is null (list page), when signed out, or when the pane was opened for a different Paperlike notebook than the note's. **Link** stays as the explicit "use this notebook for this course" action and also asks before replacing a different saved notebook.
- **`notebook_page.js`**: extend `state()` with `tab` (the selected `[role=tab]` index mapped to sources/chat/studio, null in wide layout) and `source` (text of `div.source-title` when a source viewer is open, else null). Add `openSource(title)` returning the click point of the source row whose title equals `title` (Sources list rows; find the row element in a live notebook first).
- **Restore.** `gnb_open_linked` navigates to the stored URL, waits for `state().id` (up to 10 s), then clicks the stored tab (`show_tab`), then the stored source if present. Failure to restore the source or tab is silent: the notebook is open, that is enough.
- **Logout and sign-in.** In `gnb_state` return `signedOut: true` when the host is `accounts.google.com` (already done). In `NotebookBar`, when `signedOut` is seen, remember that a restore is pending; when `signedOut` turns false and the pane is on `notebook.google.com` without a notebook id (Google's landing page after sign-in), run the restore once. Never loop: one attempt per sign-in.
- **Wrong account.** If the stored notebook opens an error or "no access" page (detect: URL is `/notebook/<id>` but `state().title` stays empty for 8 s, or the page text has no `chat-panel`), show one line in the pane status: "This notebook belongs to another Google account. Use the account button, or Link again." Do not delete the stored link.
- **Which note decides.** Use the open note's Paperlike notebook (`notebook_of_note`), as today. A loose note (not in a notebook) stores nothing.

## Acceptance
1. Link EM1, switch the pane to the Studio tab and open a source, quit the app, start it, open a note in EM1, open Study → Gemini Notebook: it lands on the same Google notebook, Studio tab, same source open.
2. Switch the pane to another Google notebook without pressing Link: after about 10 s `.notebook_data` has the new URL (check the file), and a restart opens that one.
3. Sign out of Google in the pane (account menu), sign in again with the same account: the pane returns to the saved notebook once, without a loop.
4. The saved URL never contains `authuser`; `.notebook_data` contains no email or account name.
5. Two Paperlike notebooks (Lectures and Exercises) can store different or the same Google notebook; switching notes between them switches the pane's notebook.
6. Unit tests in `notebook.rs` for the round trip of `gemini_view` and for stripping `authuser` (a pure function `clean_notebook_url`), and old `.notebook_data` without the new fields still loads.

---

# CURSOR: more work (same rules: no commits, no Claude attribution, smallest change, run the four commands, update specs)

## M1. Stop duplicate and stale sources piling up (matters: free plan allows 50 sources)
`Add notes` re-uploads a note's PDF and Markdown whenever the note changed, so old versions stay in the Google notebook. Add **replace instead of add**:
- Give staged files a stable name per note (`<note title>.pdf`, `<note title>.md`) and keep `name → content hash` in the manifest (`cache\gnb\<id>.json`, currently a hash list: migrate it, old files still load).
- Before uploading a changed note, delete its old source in the page: Sources tab, find the source row by title, open its `more_vert` menu, click the item with icon `delete`, confirm the dialog (find the confirm button as the last button in `mat-dialog-container`). Add `deleteSource(title)` to `notebook_page.js` and a `gnb_delete_source` command; verify the row disappears and the count drops before uploading.
- Lecture PDFs (unchanged content) are never touched.
- Acceptance: edit a note twice and press Add notes twice; the notebook shows one source per note, source count stays flat.

## M2. Show source
As described in "Still to build" above. Citation click opens Notebook's own viewer; only the file name is readable. Build `Show source` as a small button on the status line after an answer that has citations: read `citations()` (new page function: marker numbers in the last answer), click marker 1, read `div.source-title`, map to the PDF in the open note by name, select it on the canvas. If no match, say "That source is not in this note."

## M3. Podcasts note and playback
- Save every downloaded overview into a **Podcasts** note of the course's notebook as well when the user presses **Keep** on the activity row (`also` action), one chip per episode with the overview's title as the chip name. Reuse `makeFileObject` and the Methods-note code path in `NotebookBar.saveMethod`.
- File chip player: show title and total time; remember the resume position per media key in localStorage; space toggles play when the chip is selected. Check dragging the chip still works.

## M4. Smoke test that survives Google redesigns
- Save sanitized DOM snapshots of the pages the driver depends on (notebook list, chat tab, sources tab with the add dialog, Studio with a finished overview, customize dialog) to `src-tauri/tests/gnb/*.html`, captured from the live pane with `dev-tools/gnb/nb.mjs` (`document.documentElement.outerHTML`, with scripts, text content of user data and emails removed).
- Add a Node test (`dev-tools/gnb/driver.test.mjs`, `node --test`, using `jsdom` as a dev dependency only for this folder) that loads each snapshot, runs the functions from `notebook_page.js` and asserts what they return (`audioTile().ok`, `composer().ok`, `audioItems()[0].ready`, `tab()` for the three tabs, ...). Set `getBoundingClientRect` in the test to fixed sizes since jsdom has no layout.
- Document in the README how to refresh snapshots when Google changes the page.

## M5. Failure visibility
- Every `gnb_*` command logs one line on failure to the existing quick log (`quick_log` in `commands.rs`: command, the `why` string, page URL, tab). No page text or notes content.
- The pane status line shows the plain reason; the activity row gets a **Details** action that opens the log folder.

## M6. Privacy wording and cache hygiene
- Settings → Study: one line under About me and Languages: "These are sent to your Google notebook with each study question." Also state in the pane's first-use hint that notes sent with Add notes go to Google.
- `cache\chat` (staged note files) and `cache\downloads`, `cache\gnb`: prune files older than 7 days at startup next to the existing `clean_chat_cache`, keeping anything a pane may still hold open (same rule as the chat folder).
- Check `about_me` and `languages` are not written into notes, exports or sync files.

## M7. Narrow pane layout
The toolbar wraps into three rows at 440 px. Make it two rows: primary buttons (Add notes, Explain, Method, Listen, To note) and a **More** menu for Add course, Practice, Save method, Link, language. Remember the pane width per host (`pl.ask.width` is shared with Ask and Calendar today). Keep keyboard access.

## M8. Method status (optional, only if M1 to M3 are done)
`dev-plan.md` Part D, "Learn a method", item "method list with status". Store `methods: [{ name, status: "new"|"practising"|"confident", updated }]` in `.notebook_data` of the course notebook. **Save method** adds an entry; the Methods note shows the status as the first line of each method window; a small menu on **Method** lists them. No scheduling or reminders.

## M9. Exam prep (optional, later)
A **Revise** button next to Listen: one question to the notebook chat asking for a study guide covering all sources with the not-yet-confident methods (M8) first; the answer goes to a note through To note. No Studio generation.

---

# CURSOR: more work on the notes app itself (not Gemini)

All designed in `dev-plan.md`; decisions D1 to D12 are final. Same rules: no commits, no Claude attribution, smallest change, run the four commands, update the spec, say what you could not test. Order is by value to daily use.

## W1. Notes on other devices: PDF copies in the synced repo (`dev-plan.md` B4b, D8 = b)
- Settings → Files, under Sync github: switch "Keep PDFs of my notes in the repo", folder `_PDF` (changeable), switch "Leave out lecture slides" (on).
- When a changed note closes (same trigger as the sync's 2-minute rule), export it with the headless exporter to `<repo>/_PDF/<notebook>/<note>.pdf`; skip when the note's doc hash is unchanged (store hash → in `ui-state.json` or a `.pdfstate` file in `_PDF`, gitignored not needed). Delete or rename the PDF when the note is deleted or renamed. Never let a failed export fail the sync; show it in the activity indicator.
- "Leave out lecture slides" must make the PDF a few hundred KB: pass a flag to `render_export` that leaves PDF objects out.
- Acceptance: create a note with a 20 MB lecture PDF and ink, close it, sync: `_PDF/.../note.pdf` exists, is under 1 MB, opens on GitHub; edit again, it changes; delete the note, it disappears in the next sync. Test: export-flag unit test plus a gitsync test on a temp repo.

## W2. Merge two devices' `.note` files (`dev-plan.md` C3)
Do it in this order and stop at step 2 if it grows past one focused change:
1. `paperlike merge-note <base> <ours> <theirs> <path>` in the CLI: 3-way merge by object `id` (add on one side keeps, delete on one side deletes, both changed = conflict, media union). Pure function in `note.rs` with unit tests for each rule and a round trip through `save_note_streaming`.
2. Register the merge driver in the synced repo (`.gitattributes` managed block next to the existing `.gitignore` block in `gitsync.rs`, and `git config merge.paperlike.driver`) so most "Pick a version" cards never appear. On a real conflict the driver exits non-zero and the existing card flow runs unchanged.

## W3. Analyze from a render instead of a screenshot (`dev-plan.md` G2)
`paperlike-render` gets an `area` command (a note rectangle to PNG at a chosen dpi, from the current document sent with the request, media from the store). The screenshot path (`capturePaintedArea`) stays as the fallback. Acceptance: Analyze an area that is partly off screen: the PNG shows the whole area, no minimap, no panning; an area of a note that is not open works. Compare output size and speed with the screenshot path and write the numbers in the spec.

## W4. Ask pane leftovers and Analyze polish (`dev-plan.md` F3 to F7, G5, G6)
F3 history menu of conversations per note, F4 pin an answer to the note (use `markdownBlocks` + `pl:insert-markdown`), F6 preset prompts, F7 keyboard (Ctrl+J focus, Esc back, Ctrl+Enter send). G5 flow polish (toolbar model name, Custom focuses at once, Recapture keeps the outline, errors to the activity indicator), G6 the code split of `QuickAsk.tsx` and the page scripts out of `commands.rs` into `src-tauri/src/chat/scripts/*.js` (`include_str!`). Only split when behaviour stays identical; add a test per extracted module.

## W5. Large-file guard follow-ups (`dev-plan.md` C2)
Done: staging guard at 95 MB, warning from 50 MB. Add: the note header warns when a note goes over 50 MB while git sync is on; and when a push is rejected with GitHub's size message (`GH001`) offer **Undo the unpushed commit that holds it** (`reset --soft` to the upstream, re-stage without the big file). Test with a temp repo and a fake remote that rejects.

## W6. Hardening the media pipeline (new, no design needed)
The pipeline in `media.rs`, `note.rs`, `commands.rs` is new and only had unit tests. Add:
- A stress test: 30 PDFs of 10 MB (generate them), insert, save, close, reopen, save again; assert peak memory stays under a bound (measure RSS before and after), save time under a bound, and the `.note` stays valid (zip lists hash-named Stored entries).
- Crash recovery end to end: kill the app during an autosave-off edit with media added, restart, Recover; assert the media is intact. A scripted run over the DevTools port like `dev-tools/gnb` is enough.
- Concurrency: save while a `plmedia` range read is in flight and while a sync tool holds the file (the rename-retry path); no corruption, no leaked `.tmp`.
Report numbers in `specs/app-state.md` under a "Measured" heading.

## W7. Spec and plan hygiene
Audit `specs/*.md` against the code for everything touched since the last release (media pipeline, exporter, activity indicator, Ask pane, Moodle downloads, prompts) and fix drift. Update the `dev-plan.md` status table. List untracked files that should be committed or ignored (`print.html`, `public/licenses/`, `dev-plan.md`, `dev-test-gnb.md`, `dev-tools/`) and say which; do not commit.

---

# CURSOR: even more work (quality, speed, release; the owner's main goal is quality and performance)

Same rules. Each item is independent; do them in any order, report numbers where measured, and never trade behaviour for speed without saying so.

## X1. Unit tests for the pure front-end modules
There is no front-end test runner. Add `vitest` as a dev dependency (nothing in the shipped app) and tests next to the modules for: `mdBlocks.ts` (headings, lists, `$…$` / `\(…\)` / `$$…$$` math, bold/italic, empty lines), `prompts.ts` (with and without About me, language, context), `quiz.ts` `parseCards` and `parseReview` (curly quotes, fenced JSON, short keys, raw line breaks), `moodleMatch.ts` (`normalize`, `score`, `bestMatch`, `unifiedCourseName` with German and English course names), `relativeDate.ts`, `noteRender`/`pageCapture` math that does not need a DOM. Add `npm run test`. Aim for the logic that has broken before, not coverage numbers.

## X2. CI that runs everything on every push
`.github/workflows/ci.yml` on `windows-latest`: `npm ci`, `npx tsc --noEmit`, `npm run test`, `npx vite build`, `cargo test --lib`, `cargo clippy --lib -- -D warnings` limited to files changed since `main` (use a baseline allowlist for the existing warnings, so new ones fail but old ones do not), and cache `~/.cargo` and `target`. Do not add secrets or release steps. A second job on `ubuntu-latest` builds only the Tauri-free crates once W-series Linux work exists.

## X3. Editor performance profile on a large note
Make a generated test note (200 pages of PDF, 2,000 ink strokes, 300 text windows, 50 images). Measure and record in `specs/editor.md` under "Measured": time to open, time to first paint, pan and zoom frame rate (use `performance.now` frame deltas over a scripted pan on the DevTools port, like `dev-tools/gnb`), memory (RSS of the renderer), autosave time. Find the top two costs with the browser profiler and fix only those if the fix is local and safe. Keep a regression script (`dev-tools/perf/large-note.mjs`) that regenerates the note and prints the numbers.

## X4. Search over lecture PDF text
Global search covers note text. Index the text of embedded PDFs too (`pdftext` cache from the Markdown work), per media key so a lecture PDF used in ten notes is indexed once, stored under `%APPDATA%\Paperlike\index\`. Results show the note and the PDF page; click opens the note at that PDF. Index in the background with an activity row, skip PDFs over 100 pages until idle, and keep the index small (text only, no positions beyond page). Acceptance: a word that appears only on lecture slide 14 finds the note that embeds it; re-indexing an unchanged PDF is a no-op; index rebuild after deleting the folder works.

## X5. Split the two giant files without changing behaviour
`src-tauri/src/commands.rs` (about 3,400 lines) and `src/QuickAsk.tsx` (about 2,200), `src/CanvasEditor.tsx` and `src/NotebookView.tsx` are hard to review. Extract by feature, one commit-sized step at a time, each step green on the four commands: from `commands.rs` the chat/page-script code into `src-tauri/src/chat/` (scripts as `.js` files with `include_str!`), attachments staging, assistant panes; from `QuickAsk.tsx` the thinking view, the answer view and the turn queue. No renames of public commands or events, no logic edits; the diff of each step should be moves plus `mod`/`import` lines. Do this last, only after the other items are merged, to avoid conflicts.

## X6. Installer and update smoke test
Build the NSIS installer (`npm run tauri build`), install into a temp location in a clean user profile (or a Windows Sandbox if available), and check: first run, the welcome tour, creating a notebook, a note with a PDF, export (the print bundle in `print\` beside the exe, the pinned render browser download and its progress row, offline fallback to Chrome/Edge then to `printpdf`), CLI `paperlike export` from the installed folder, update-on-exit prompt, uninstall leaves `%APPDATA%\Paperlike` alone. Write the checklist and results into `specs/index.md` (release section) and fix what breaks.

## X7. Accessibility and keyboard pass on the new UI
Study menu, Notebook bar, the Listen sheet, activity indicator popover, export dialog: all reachable and usable by keyboard (Tab order, Enter/Escape, focus returns where it came from), visible focus rings, `aria-label` on icon-only buttons, `role="status"` on short status lines, and enough contrast in all three themes (`mix`, `bright`, `dark`). List what you changed in `specs/ui-flows.md`.

## X8. Error reporting that helps without leaking
The existing Feedback button: attach the last 200 lines of the app log, app and WebView2 versions, OS, settings with paths and emails removed, and the note's size/object counts (never contents). Preview exactly what will be sent before sending; sending stays user-initiated. Add a "Copy details" button as an alternative to sending.

---

# CURSOR: URGENT data-loss bug, fix before anything else (found 2026-11-27 22:55)

**Symptom:** `~/TUM/Exercises/Engineering Mechanics 1 - Exercise/Week 5.note`: the four lecture PDFs no longer render. `note.json` still lists the four `pdf` objects, but the `.note` zip contains **only the two `.m4a` podcast files**, and the `.m4a` entry `media/2453bfbe0aec1670.m4a` has a **bad CRC-32** (header says 18,251,720 bytes; data does not match). A save wrote a valid-looking zip that silently dropped media and corrupted an entry. `git show b2a9139:<note>` (the 22:37 sync commit) has all six media entries and passes CRC; the next commit `7ff511a` (22:51) does not. Backups are no help: the 22:43 backup already lacks the PDFs (backups are throttled to every 10 minutes).

**Likely cause, to confirm:** two saves of the same note running at once. The podcast code path (`src/podcast.ts` `place()`: `api.loadNote(path)` then `api.saveNote(note)`) writes the note **while the open editor's autosave also saves it**, both through `save_note_streaming` into the same sibling `.tmp` and over a note whose Zip sources are re-indexed under them. Also check: `resolve()` re-index when the note's mtime changes during a save; `rename_media` / `raw_copy_file` reading an entry from a zip another save is replacing; staged media (`cache\media`) rewritten while copied.

**Why the PDFs were dropped silently:** `save_note_streaming` skips keys it cannot resolve ("unresolvable keys are skipped, the object still opens and saves"). That rule turns any resolution failure into permanent data loss.

**Fix, all of it:**
1. One save at a time per note path: a per-path async mutex in Rust around load-for-save and `save_note_streaming`; the second save waits and re-reads. `place()` must not write a note that is open in the editor (it already asks the editor first; make the "no editor answered" timeout longer than 500 ms and refuse to write when the note is open or its path is in the open-notes set).
2. **Never write a note that has lost media.** Before the rename in `save_note_streaming`, compare the keys the document uses with the entries written; if any used key is unresolvable and the **old file contained it**, abort the save with an error ("a media file could not be read"), keep the old file, keep the recovery copy. Unresolvable keys that were never in the old file (genuinely missing) may still be skipped, as the spec says.
3. **Verify after writing:** open the new temp zip, check every entry's CRC (stream through `ZipArchive` and `by_index`), and only then rename. Cheap relative to the write (one more read pass); skip the CRC pass for entries copied raw from a source that was just verified.
4. Atomic temp name per save (`<note>.<pid>-<n>.tmp`), cleaned up on failure and at startup.
5. Tests: two concurrent `save_note_streaming` calls on one path produce a valid zip with all media; a save whose source zip entry is unreadable aborts and leaves the old file; a corrupted source entry is detected by the CRC pass; the podcast `place()` path with the note open in the editor does not write.
6. Document in `specs/file-formats.md` (save rules) and `specs/app-state.md` (backups: also take a backup before any save that changes the media set by removing entries).

**Status 2026-11-27: points 1 to 4 done (lock, media-loss guard, CRC verify, unique temp names; plus forced backup when media is dropped and old-temp cleanup), tests for 5 partly (race and damaged entry).**

**Recovery of this note (done by the owner's assistant, not by you):** a repaired copy (current `note.json` with all media from commit `b2a9139`, checked against their content keys) is saved outside the repo; replacing the live file needs the app closed. Do not overwrite `Week 5.note` yourself.
