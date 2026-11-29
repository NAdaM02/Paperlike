# Spec: App State & Data Safety

Everything Paperlike stores **outside** notebooks, plus saving, crash recovery, and
external-change handling.

Owner decision: per-user config directory at `%APPDATA%\Paperlike`.

---

## 1. Directory layout

```
%APPDATA%\Paperlike\
├── settings.json      ← user preferences
├── home.json          ← Home grid content, order, groups
├── ignored.json       ← "Detect" ignore list
├── ui-state.json      ← window geometry, per-notebook sidebar state (volatile-ish)
├── checklist.md       ← app-wide checklist (top-right tools; overridable in Settings)
├── icons\             ← generated .ico files for notebook folder covers (<hash>.ico)
├── recovery\          ← crash-recovery journals (§4)
└── index\             ← search index cache (see search.md)
```

App-made working files that are not settings live in `%LOCALAPPDATA%\Paperlike\cache\`
— never inside a notebook or Documents, not synced: `chat\` (chat attachments, Analyze
shots; pruned after a week), `media\` (media added to a note that no save has
written yet; pruned after 30 days unless a recovery copy still uses it), `render\`
(the pinned PDF browser, about 290 MB once unpacked, and its profile folder),
`gnb\` (which lecture files were already sent to a Gemini notebook, one JSON per
notebook id) and `downloads\` (files the Moodle pane and the notebook pane save
before they are copied into a note). A Listen that has not been written into its
note yet is kept in the window's local storage (`pl.gnb.podcasts`), not in the
note and not synced, so quitting the app can finish it on the next launch.

All JSON files: UTF-8, pretty-printed, with a top-level `"version": 1`. Corrupt
file → rename to `<name>.corrupt-<timestamp>` and start fresh (never crash on bad
state files).

## 2. Schemas

### `settings.json`

```jsonc
{
  "version": 1,
  "theme": "mix" | "bright" | "dark",   // default for new installs: mix
  "autosave": true,                    // File → Auto-save toggle (app-global)
  "export_defaults": { "page_numbers": true, "title_headers": true, "export_date": false, "geometry_block": false },
  "last_export_dir": "C:\\…",
  "update_on_exit": true,              // prefetch + install on close (Settings → General)
  "autostart": false,
  "tray": false,
  "welcome_dismissed": false,
  "study_prompted": false,            // first-run study card answered
  "study_preset": null,               // e.g. "tum-aerospace" after the setup is created
  "study_root": null,                 // folder the preset was written into
  "moodle_enabled": false,            // Moodle course browser switch
  "git_sync": false,                  // Sync github (§6), off by default
  "git_sync_dir": null,               // the repository folder it syncs
  "pdf_copies": false,                // keep a PDF of each changed note in the synced folder (§6)
  "pdf_copies_slides": false,         // …including the lecture slides (off: only the note's own writing and drawing)
  "checklist_path": null,             // absolute path of checklist.md; null → AppData default
  "sidebar_auto_hide": false,         // note list hides to a rail, slides out on hover
  "invert_horizontal_scroll": false   // sideways pan and Shift+scroll go the other way
}
```

`study_prompted`, `study_preset`, `study_root`, `moodle_enabled`, `git_sync`,
`git_sync_dir` and `checklist_path` are optional on read. A settings file from before those fields existed still loads; the missing
ones default to false / empty. Saving writes them back.

### `checklist.md`

Human-readable Markdown (UTF-8), so it can live in a git repo and be edited outside
Paperlike. Settings → Files → Checklist file sets `checklist_path`; when that is
empty the file is `%APPDATA%\Paperlike\checklist.md`.

```markdown
# Checklist

- [ ] Buy paper
- [x] Pack bag
- Exam on Friday
```

`- [ ]` / `- [x]` lines are tasks; other `- …` lines (no checkbox) are plain notes.
Written whole (atomic, no `.bak`) 400 ms after the last change and when the panel
closes. Missing or unreadable file: an empty list. An older `checklist.json` in
AppData is migrated into the chosen path (or the AppData `checklist.md`) when that file is missing or empty, then removed.

### `home.json`

```jsonc
{
  "version": 1,
  "items": [                           // grid order = array order
    { "kind": "notebook", "path": "C:\\Notes\\Aerospace" },
    { "kind": "note",     "path": "C:\\Notes\\loose.note" },
    { "kind": "group", "name": "Lectures", "items": [
        { "kind": "notebook", "path": "C:\\Notes\\Calc" },
        { "kind": "notebook", "path": "C:\\Notes\\Physics" }
      ],
      "id": "g18c2f3a1b9e0",   // stable; made on load when missing
      "zone": "left",          // "left" | "center" | "right", default center
      "collapsed": false,      // folded into a planet; left out when false
      "pair": "g18c2f3a1c004", // the partner group's id, if paired
      "gaps": [2]              // paired only: empty places (indices), so both halves line up
    }
  ]
}
```

Groups are Home-only and never nest (a group cannot contain a group). The order within a
zone is the array order; loose items are in the middle (ui-flows §1.2).

### `ignored.json`

```jsonc
{ "version": 1, "paths": [ "C:\\Old\\ArchivedNotes", "C:\\tmp\\test.note" ] }
```

Detect results found at these paths appear **unchecked**. Adding one from a Detect
run removes it from this list.

### `ui-state.json`

```jsonc
{
  "version": 1,
  "window": { "x": 0, "y": 0, "w": 1280, "h": 800, "maximized": false },
  "notebooks": {                       // keyed by notebook path
    "C:\\Notes\\Aerospace": { "sort": "created_desc", "sidebar_width": 220,
                               "sidebar_collapsed": false, "last_note": "10-21",
                               "cams": { "10-21": [-120, 40, 0.75] } }
  }
}
```

Entries for notebooks no longer on Home are pruned on save.

`last_note` is the note open last in a notebook and `cams` where each note was last looked at (pan x, pan y, zoom). Both are written
every few seconds while the view moves, when a note is left and when the notebook is closed, and a notebook opens there after a
restart too (a notebook never opened before starts at its top note). Only `ui-state.json` is written for this, never `.notebook_data`.

---

## 3. Saving model

- **Manual save**: Ctrl+S / File → Save. Saves the open note (and `.notebook_data`
  if dirty).
- **Auto-save** (when toggled on): saves about 0.4 s after the last edit, and also
  before leaving the note, closing the window, or exporting it. A failed save
  keeps the edits in the recovery copy.
- **Atomic writes, always**: write to a temp file of its own beside the target
  (`<file>.<pid>-<n>.tmp`; leftovers older than an hour are deleted), flush,
  then rename over the target (retried a few times when a sync tool or scanner holds
  the file for a moment). Applies to `.note`, `.notebook_data`, and all state JSONs.
- **Backups**: before a `.note` is replaced, the previous version is copied to
  `backups\<path-hash>_<name>.bak` — on its first save in a session, then at most every
  10 minutes (autosave runs every few seconds), and always before a save that removes
  media from the file. Never beside the note.
  A backup that cannot be made (for instance, the old copy of a hidden file such as `.notebook_data` is
  removed first, because Windows will not copy over a hidden file) never refuses the save.
- "Open backup" recovery path offered when a `.note` fails to parse
  ([`file-formats.md`](file-formats.md) §1.4) loads that backup.

## 4. Crash recovery

- While a note has unsaved changes, a snapshot is written to
  `recovery\<sha256-of-path>.json` (with auto-save, just before the save; without
  it, about 1.5 s after the last edit, and again if a save fails). It holds the
  document and media **keys** only, so it stays small; staged media it uses is kept
  until it is recovered or discarded.
- A clean save, or Discard in the unsaved-changes dialog, deletes the copy.
- On startup, copies that are still newer than the note on disk (or whose note
  went missing within the last 30 days) are offered one by one: **Recover**
  writes the copy over the note, keeping the replaced file in `backups\`, and
  opens it. If the note's folder is gone it is written to
  Documents\Paperlike\Recovered. **Discard** deletes the copy. **Decide later**
  leaves them for the next start. A copy older than a saved note is dropped.

## 5. External changes & sync tools

Notebooks may live in Dropbox/OneDrive-synced folders; Paperlike must tolerate
files changing under it.

- A filesystem watcher runs on the open notebook folder.
- `.note` changed on disk while open:
  - if the in-app note is **clean** → silently reload;
  - if **dirty** → non-modal banner: "This note changed on disk." with
    [Keep mine] (next save overwrites) / [Load theirs] (discard local edits) /
    [Save a copy] (writes `<title> (conflict yyyy-mm-dd hh-mm).note`, then loads
    theirs).
- `.note` added/removed/renamed externally → sidebar refreshes; if the open note
  was deleted externally, banner: "This note was deleted on disk" with
  [Save it back] / [Close].
- `.notebook_data` changed externally → reload if clean; if dirty, last-writer-wins
  with a toast.
- Never auto-resolve by deleting user data; every destructive branch requires the
  explicit button click above.

## 6. Sync github

Settings › Files › **Sync github** ("Synchronize with the repository where you keep
your notes"). Off by default and not part of the welcome tour. Turning it on asks
for the folder first (a git clone); "Change folder" picks another. The folder is
checked right away (git missing, not a repository, no remote) and the remote URL
is shown under it. Code: `src-tauri/src/gitsync.rs`, `src/GitSync.tsx`.

**When it runs.** Only these, never on a timer or after each save:
- on startup (about 1.5 s after launch);
- on window close: the window hides to the tray, one sync runs (at most 30 s), then
  any pending update installs; afterward the app quits — unless **Keep running in
  the tray** is on and there was no update, in which case it stays in the tray after
  the sync. Tray Quit always exits after the same jobs;
- about 2 minutes after a note that was saved while open is closed (switching
  notes, leaving the notebook) and not reopened. The wait is per note; reopening
  cancels it. A deleted note counts as closed. Notes outside the folder are ignored;
- when **Sync now** is pressed in Settings › Files (disabled while a sync runs or
  the folder can't be synced).

One sync runs at a time; a trigger during a run queues one more run.

**Steps** (the `sync` command line script): once the repository has a commit, keep a
marked block (`# >>> Paperlike (managed)` … `# <<< Paperlike`) in its `.gitignore`
that ignores `*.tmp` (atomic saves write one for a moment), and untrack any `.tmp` an
earlier sync committed; lines outside the block are the user's and stay as they are;
`add -A`; commit only when something is
staged (`yyyy. MM. dd. - HH:mm`, so a nested repository that cannot be staged makes
no empty commit); `fetch`; push with `-u` when the branch is not on the remote yet;
merge `<remote>/<branch>` when behind; push when ahead. It uses the current branch
(an empty repository starts on `main`), `origin` or else the first remote, and the
system git with its credential helper (`GIT_TERMINAL_PROMPT=0`, no console window).
After a pull, the notebook list refreshes and the open note reloads when it has no
unsaved edits.

**Status.** In the activity indicator ([`ui-flows.md`](ui-flows.md) §3): a ring only
when a sync takes over 0.6 s, then a "Synced" row; on an error an amber dot and a row
with the reason and git's last line (click opens Settings › Files); while files wait,
a row that reopens the "Pick a version" card. The settings block shows the last
sync time or the error in words: git missing, folder missing, not a repository, no
remote, detached HEAD, sign-in refused, offline, push rejected, files that could not
be added, commit failed (identity), merge failed.

**PDF copies** (Settings › Files › under Sync github, off by default). With "Keep PDFs of my notes in the folder" on, a changed note that closes gets `_PDF/<its path in the repository>.pdf` (same renderer as Export, `pdf_copies.rs`), written just before the sync that carries it, so GitHub or a phone can show it. "Include lecture slides" is off by default and keeps each PDF to the note's own writing and drawing (a few hundred KB). `_PDF/.paperlike-pdf.json` remembers the content hash each copy was made from, so an unchanged note is not exported again. A deleted note removes its copy, a renamed note removes the old name's copy and gets a new one when it next closes. A failed copy is a warning line on the sync status and never fails the sync.

**Two devices, one note.** The sync keeps a managed block in the repository's `.gitattributes` (`*.note merge=paperlike`) and registers git's merge driver `paperlike.exe merge-note %O %A %B %P` in the repository's own config (only when the command line program sits beside the app). The driver merges the two versions of a note by object id (`note_merge.rs`): an object added on one side is kept; deleted on one side and untouched on the other is gone; changed on one side only, that change wins; media is the union. Only an object changed on both sides, or deleted on one side and changed on the other, is a conflict: the driver exits non-zero, git leaves the file conflicted and the card below takes over.

**Big files.** A note of 50 MB or more is mentioned once per session after a save, while sync is on (a toast); the sync status warns for files from 50 MB and leaves out files from 95 MB. If GitHub still refuses a push for size (its `GH001` message; sync status "too-big"), **Undo the unpushed commit** next to Sync now takes the unpushed commits back (`reset --soft` to the remote branch), un-stages the files of 95 MB and up, and syncs again; their changes stay on disk and everything else goes up.

**Conflicts** are the only interruption. The merge is left in progress and each
conflicted file is set to the local version, so the app never reads conflict
markers. A card ("Pick a version") lists each file with the last local and remote
commit times and **Keep mine** / **Keep theirs** / **Open note**; it opens once per
new conflict, "Later" closes it and the chip reopens it. Keep mine stages the local
file (edits made since the conflict included). Keep theirs first copies the local
file to `<name> (my edits).<ext>` when it changed since the conflict, then checks
out the remote version. When no file is left, the merge commit is made and pushed.
Until then every sync stops at the conflict. Both versions stay in git history.

## 7. Measured

- **Saving a big note** (release build, 2026-11-27, `note::tests::stress_thirty_large_pdfs…`,
  run with `cargo test --lib --release stress_thirty -- --ignored --nocapture`): 30 PDFs of
  10 MB (300 MB of media): first save 0.54 s, second save (copying from the file it just
  wrote) 0.55 s, the process's peak memory did not rise above what generating the files
  took (saving holds none of the media in memory). Every entry passes the CRC check.
