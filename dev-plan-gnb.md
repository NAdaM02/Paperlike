# Gemini Notebook: Unlink, and the gaps found around it

Written 2026-12-15 from a read of `gnotebook.rs`, `notebook_page.js`, `NotebookBar.tsx`, `gnbWatch.ts`,
`gnbSource.ts`, `podcast.ts`, `HomeView.tsx`, `specs/ui-flows.md` §9 and `dev-test-gnb.md`.
Each item stands on its own and can ship alone. Order = value ÷ risk. Decisions are marked **[D#]**;
the owner settled all of them on 2026-12-15 (list at the end), and the text below already follows them. Same house rules as before: smallest change, the page-specific code goes only in
`notebook_page.js`, update `specs/ui-flows.md` §9, run `cargo test`, `cargo clippy`, `npx tsc --noEmit`, `npm test`.

## Status (2026-12-15): built, not yet run against the live page

Done in code, with `cargo test` (143), `npm test` (82), `tsc`, clippy (no new warnings) and `vite build` passing:
G1, G2, G3, G6 (wording only), G7, G8, G9.2–G9.5, G10, G5 (as Tidy sources). Differences from the text below:
- **G5**: no per-note mapping in the manifest. A note's source name is fixed (`<folder> - <title>.pdf`), so
  `gnb_orphans` compares the manifest's names with the names the course's (and twin's) notes would get now;
  the longest folder prefix decides which notebook a name belongs to. Renames are caught by Tidy, not
  replaced automatically on the next Add.
- **G6**: a clearer status line that mentions unlinking, not activity-row buttons (the row has one action only).
- **G9.1**: no extra confirm; the menu item says **Link this one instead**, which is explicit enough.
- **G8**: `sourceCount` still reads the page text, but only when the names did not already settle a batch.
- Not verified: the driver-snapshot test (`dev-tools/gnb`) has no captured pages yet, and the clipboard
  restore and pane lock need a live run (Add course while switching notes; To note with an image copied).

---

## G1. Unlink (the request)

### What exists
- A link is `gemini_notebook_url` + `gemini_view` in the Paperlike notebook's `.notebook_data`
  (`notebook.rs:38-43`). Written by `gnb_remember` (Link / chip), `gnb_sync` (auto-follow) and, for the
  Lectures/Exercises twin, by `gnb_remember(also=true)`.
- Readers: `gnb_linked`, `gnb_open_linked`, `gnb_sibling`, `home_tiles` (`commands.rs:95`, the
  "Open Gemini Notebook" item), `watchGemini`.
- Nothing ever writes `None`. The only way out today is editing `.notebook_data` by hand.

### Meaning of Unlink
Unlink removes the link to the Google notebook from the Paperlike notebook, and nothing else:
- It does **not** touch the Google notebook, its sources, or the upload manifest
  (`cache/gnb/<google id>.json`, which is keyed by the Google notebook and stays correct if the link comes back).
- It does **not** cancel a podcast job in progress (`podcast.ts` keeps its own `url` per job).
- It does **not** navigate the pane away from the notebook.

### Backend (`gnotebook.rs`)
```rust
/// Forgets the Gemini notebook saved on this Paperlike notebook (and, with `also`, on its
/// Lectures/Exercises twin when that one points at the same Gemini notebook). Google is not touched.
#[tauri::command]
pub fn gnb_unlink(notebook: String, also: Option<bool>) -> Result<Value, String>
```
- `notebook` is a notebook folder (not a note path), so Home tiles and the Study bar use the same command.
  Reject when `!notebook::is_notebook(dir)`: "That folder is not a notebook."
- Load, remember `old = data.gemini_notebook_url`, set `gemini_notebook_url = None`, `gemini_view = None`, save.
  If `old` is already `None`, return `{ "unlinked": [] }` without writing (idempotent, no mtime churn for sync).
- With `also == Some(true)`: `sibling_of(dir)`; clear it **only if** its URL equals `old` (never unlink a twin that
  points somewhere else).
- Return `{ "unlinked": [<folder names>], "url": old }`.
- Register in `lib.rs` `invoke_handler`; `api.ts`: `gnbUnlink(notebook: string, also?: boolean)`.
- Extract the shared "load → mutate → save" into `fn edit_link(dir, f: impl FnOnce(&mut NotebookData)) -> Result<bool>`
  and use it in `gnb_remember`, `gnb_sync`, `gnb_unlink` (three copies of the same lines today).

Tests (`gnotebook.rs` `mod tests`, temp dirs like `a_course_finds_its_other_notebook`):
1. Unlink clears URL and view; the file no longer contains either key (`skip_serializing_if`).
2. Unlink twice: second call returns `[]` and does not rewrite the file (compare mtime).
3. `also`: twin with the same URL is cleared; twin with a different URL is left alone.
4. Non-notebook folder → error.

### Watcher (`gnbWatch.ts`)
After an unlink the watcher must not re-create the link. Today `gnb_sync` already refuses when the URL is
`None` (`gnotebook.rs:770`), so the only change is: on the `pl:gnb-link-changed` event (new, dispatched by
every Link/Unlink call site) reset `restored = true; saved = ""; stable = 0` so it neither restores nor saves
on the next tick.

### UI
Three entry points, one confirm component.

1. **Study bar → More**: the item list becomes state-aware.
   | Pane shows | Linked? | Items |
   |---|---|---|
   | the linked notebook | yes | **Unlink** |
   | another notebook | yes | **Link this one instead**, **Unlink** |
   | a notebook | no | **Link** (+ "also *twin*" checkbox as today) |
   | the list / signed out | any | Link disabled ("Open one of your notebooks first"); Unlink if linked |
   Needs `paneId` in `NotebookBar` state: the bar already polls nothing itself, so take it from `watchGemini`
   (add an `onState(s)` callback; no extra polling).
2. **Course chip** (pane header): keep click = "go back". Add `onContextMenu` → the app's existing context
   menu with *Go to notebook*, *Unlink*. Tooltip gains "Right-click for more." **[D1]**
3. **Home → notebook tile right-click**: under "Open Gemini Notebook" add **Unlink Gemini Notebook** (same
   condition `tile.gemini_url`). After success `refresh()` so the item disappears.

Confirm: a small `Modal` "Unlink *EM 1*?" with body "The Gemini notebook stays in Google with its sources.
Link it again any time from the Study pane." and, when the twin shares the link, a checkbox
"Also unlink *EM 1 – Exercise*" (default **on**, because the twin was linked together). Buttons: Cancel / Unlink.
Afterwards the status line (bar) or toast (Home) says "Unlinked." **[D2]**

Bar state after unlink: `setLinked(false)`, `setLinkTick(n+1)` (re-fetches sibling), chip turns into the dashed
"Link to *course*". `courses` falls back correctly because `sibling.linked` is refreshed.

### Spec
`ui-flows.md` §9: one paragraph "**Unlink** (More, right-click on the chip, or the notebook's tile on Home)
forgets the Gemini notebook for this course, and for its twin if ticked. Nothing in Google changes."
The Home right-click list (`ui-flows.md:130`) gets the new item.

### Acceptance
- Link EM 1 + twin → Unlink with box ticked → both `.notebook_data` lose both keys; chip dashed; Home menu has
  no Gemini items for either; pane still shows the notebook; 30 s later the files are still unlinked (watcher
  did not write).
- Unlink with box unticked → twin keeps its link; chip shows "Link to EM 1" and the twin's tile still opens it.
- Re-Link → Add notes sends nothing new (manifest kept).

---

## G2. Auto-follow silently re-points a link (correctness, high)

`gnb_sync` (`gnotebook.rs:758-780`) writes **any** notebook URL the pane stays on for 9 s (3 polls) into the linked
course. Browsing to another Gemini notebook for a minute re-links the course, only on this side of the twin pair,
so Lectures and Exercises drift apart and `gnb_sibling.linked` turns false without the user doing anything.
This is also the main reason a user would *need* Unlink/Relink.

Fix (recommended): `gnb_sync` updates `gemini_view` only when the pane's URL equals the linked one; it never
changes `gemini_notebook_url`. Changing the notebook is explicit (Link this one instead, G1). The chip shows a
third state when the pane is on another notebook: outline style, text "*course* · other notebook", click =
go back. **[D3]**

Test: unit-test the pure decision `fn sync_decision(linked: Option<&str>, pane: &str, view_same: bool) -> SyncAction`
(Skip / UpdateView) extracted from `gnb_sync`.

---

## G3. One driver at a time in the pane (correctness, high)

Nothing serialises the commands that click/navigate in the pane. Real cases:
- Add course is uploading into notebook A; the user opens a note of another course; `watchGemini` calls
  `gnb_open_linked` → pane navigates to B mid-batch → the remaining clicks land in B, and A's manifest records
  files that went to B (they are then skipped forever for A).
- `gnb_added` (opening Add source) runs `prune_manifest` → `show_tab("sources")` while an Explain answer is
  being awaited on the Chat tab; `waitAnswer` is fine, but `gnb_last_answer` then switches back. Visible tab flicker.

Fix:
- `static PANE: tokio::sync::Mutex<()>` in `gnotebook.rs`. Every command that clicks or navigates
  (`add_notes`, `add_media`, `ask`, `last_answer`, `show_source`, `listen`, `audio_*`, `open_linked`, `go`,
  `goto_list`, `gnb_podcast_*`) takes it. Read-only ones (`state`, `reply`, `linked`, `sibling`) do not.
- Navigation commands use `try_lock`; if busy they return `Err("busy")` and `watchGemini` treats that as
  "try again next tick" (do not set `restored = true`). The user's own clicks on Go/chip get the message
  "Gemini Notebook is busy sending notes. Cancel it or wait."
- `open_notebook()` captures the notebook id at the start; `upload()` re-checks `state().id` before each batch
  and stops with "The notebook changed in the pane. Sent N." if it differs (belt and braces for the user
  clicking inside Google's page themselves).

---

## G4. Source budget — dropped **[D4]**

The owner chose no limit check. Nothing to build; Add course keeps its existing cap of 50 notes per run.

---

## G5. Renamed or deleted notes leave orphans (data hygiene, medium)

Source names are `<folder> - <note title>.pdf`, and the manifest is `name → hash`.
- Renaming a note or its notebook: next change uploads under the new name; the old source stays → duplicate.
- Deleting a note: its source stays forever and counts against the 50.

Fix: the manifest gains `notes: { "<note path relative to notebook>": "<source name>" }`, written on upload.
- On Add notes/Add course, if a note's recorded source name differs from the one it would get now, mark it
  `replaces` with the **old** name (delete old, upload new). Rename of note/notebook in Paperlike updates the key
  (hook in the existing rename commands; or detect by `created` timestamp when the path is gone).
- **Tidy sources** (More menu, new): lists sources in the manifest whose note no longer exists; "Remove 3 from
  Google" deletes them via the existing `delete_source`. Never touches sources Paperlike did not upload
  (`files_added` and unknown names are left alone). **[D5]**

---

## G6. Broken link recovery (UX, medium)

When the linked notebook was deleted in Google or belongs to another account, `watchGemini` says "This notebook
belongs to another Google account. Use the account button, or Link again." — but it cannot tell those apart, and
offers no action.
- Wording: "Can't open the linked Gemini notebook (deleted, or on another Google account)."
- Put it on the activity row with actions **Switch account** (opens the account menu as today) and **Unlink** (G1).
- Home tile: no change (opening still works for the other-account case).

---

## G7. Clipboard is overwritten by To note / Cards / Save method (privacy/UX, medium)

`gnb_last_answer` clicks Google's Copy button and reads `navigator.clipboard` — the user's clipboard is replaced
by the answer every time. Fix: read the clipboard first (`tauri-plugin-clipboard-manager` or the page's
`readText`) and write it back after reading, or prefer a DOM → Markdown path and use Copy only as the fallback.
Recommended: restore. Smallest change, keeps the Markdown quality from Google's own copy. **[D6]**

---

## G8. Performance of the page driver (performance, medium)

- `sourcesListed`, `sourceRow`, `openSource` run `all("*")`, which calls `getBoundingClientRect` and
  `getComputedStyle` on **every element** of the page (thousands) and forces layout each time. During an upload
  this runs every 1.5 s, and once per name in `delete_source`. Change to: walk leaf text first
  (`TreeWalker` over text nodes inside the Sources panel root), compare, call `vis()` only on matches. Expected
  10–50× cheaper; verify with `dev-tools/gnb/driver.test.mjs` snapshots that results are unchanged.
- `sourceCount` reads `document.body.innerText` (forces layout of the whole page, every 1.5 s during uploads).
  Scope it to the Sources panel/header element.
- `call()` sends the whole ~300-line `notebook_page.js` with **every** evaluation (`gnotebook.rs:21`), including
  the 3-second `state()` poll. Install once: `window.__plNb ??= (<PAGE>)` and call `window.__plNb.state()`;
  re-install on `ReferenceError`/navigation (the eval falls back to the full script when `__plNb` is missing, so
  it is self-healing).
- `watchGemini` polls every 3 s even when the window is minimised or the note is unchanged for minutes. Pause
  while `document.hidden`, back off to 10 s after 1 min of no change, back to 3 s on any change or user action.

---

## G9. Smaller gaps (low effort)

1. **Link overwrites without saying so**: Link when the course is already linked to a *different* notebook gets a
   one-line confirm "Replace the link to “Old title”?" (needs G10's stored title).
2. **Link "also" twin overwrites a twin linked elsewhere**: `gnb_remember(also)` should skip a twin linked to
   another URL unless the user ticks the box explicitly (the box is only shown when `!sibling.linked`, but `addCourse`
   calls `gnbRemember(note.path, true)` whenever `alsoSibling` is on, its default).
3. **Home tile has no Gemini indicator**: a small link glyph on linked notebook tiles (data is already in
   `HomeTile.gemini_url`).
4. **Add source switches the pane's tab** (prune → `show_tab("sources")`) just to show the sheet. Skip the prune in
   `gnb_added` when it ran <60 s ago for that notebook (cache the timestamp in memory).
5. **`gnb_audio_choose` duplicates `gnb_audio_menu` + `gnb_audio_pick`**; check callers, delete if unused.

## G10. Store the Gemini notebook's title with the link (enabler)

`gnb_remember` already reads `s["title"]` but only returns it. Save `gemini_title: Option<String>` in
`.notebook_data` (refreshed by `gnb_sync` when it changes). Used by: Unlink confirm ("Unlink “Mechanics WS26”?"),
G9.1, chip tooltip, Home menu ("Open “Mechanics WS26”"). Serde default, so old files load; add to the
`gemini_view_tests` round-trip test. **[D7]**

---

## Suggested order

1. G10 + G1 (Unlink) — the request; G10 makes its confirm readable. ~1 day.
2. G2 (no silent re-link) and G3 (pane lock) — correctness; both small.
3. G8 performance — no UX change, measurable.
4. G6, G7, G9 — small UX fixes.
5. G5 — the biggest item, last.

## Decisions (settled 2026-12-15)

- **D1** Unlink on the chip: **right-click menu** (Go to notebook, Unlink); the More menu and Home tile have it too.
- **D2** Confirm on Unlink: **always**, a Modal with "Also unlink *twin*" (default on) when the twin shares the link.
- **D3** Auto-follow: **view only**. `gnb_sync` never changes the URL; only Link / "Link this one instead" does.
- **D4** Source limit: **no check**. G4 dropped.
- **D5** Orphan sources: **Tidy sources** on request, in the More menu; rename handling of G5 included.
- **D6** Clipboard: **restore** it after reading the answer through Google's Copy.
- **D7** **Store** `gemini_title` in `.notebook_data` (synced; it is the Google notebook's own title, no account data).
