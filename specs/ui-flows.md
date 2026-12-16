# Spec: UI Flows

Screen-by-screen behavior. Editor internals are in [`editor.md`](editor.md),
export dialogs in [`export.md`](export.md), persistence locations in
[`app-state.md`](app-state.md).

General style: modern flat UI, generous spacing, rounded corners, subtle shadows.
Three themes — **mix** (default: dark chrome, bright page), **bright** (dark text on light), and **dark** (light text on dark) —
switchable from View; choice persists in settings. All dialogs are in-app modals
(not native windows) except OS file pickers.

---

## 1. Home

Layout: top bar · notebook grid (scrollable) · nothing else. Home is the start
screen on every launch.

### 1.1 Top bar

One row at every width: as it narrows, the button labels give way to their icons (below
about 1120 px), then the Ctrl+K hint (960 px). The notebook
header (§2.1) does the same: the title shortens first, then Study and PDF Preview lose their
labels (1240 px), then the tabs tighten (1060 px) and the idle Quick question field narrows.

Left side:

**"Blank note"**

Creates `Untitled.note` (then `Untitled 2.note`, …) in `Documents\Paperlike`,
pins it on Home, and opens it. The note starts with an empty title.

**"Add note or notebook to Home"**

1. Opens the native file picker in "any" mode: user can select folders and/or
   `.note` files, multi-select allowed. (Implementation note: Windows pickers can't
   mix files+folders in one dialog — acceptable to implement as a two-tab in-app
   modal: "Notebooks (folders)" / "Notes (files)", each opening the matching native
   picker; both selections accumulate in a staging list shown in the modal.)
2. Validation per item: folder without `.notebook_data` → offer "Make this a
   notebook?" (creates a minimal `.notebook_data`); `.note` file → added as
   standalone note; duplicates of already-added items are skipped with a toast.
3. Confirm → items appended to the end of the grid; `home.json` saved.

**"Detect notes and notebooks"**

1. Scan sources, in order of preference:
   - If **Everything** (voidtools) is installed and its IPC/SDK responds: query
     `.notebook_data` and `*.note` — instant results.
   - Fallback: background walk of all fixed-drive user-accessible directories,
     skipping junctions, `Windows`, `Program Files*`, `AppData`, `node_modules`,
     `.git`. Progress bar with cancel; results stream in live.
2. Results modal: a checkbox list of found notebooks and standalone notes
   (path shown small under the name). Checked by default **unless** the item is on
   the ignore list — those appear **unchecked** (owner rule: ignored items keep
   showing up, just unchecked).
   Already-added items are not listed at all.
3. Buttons: "Add selected" (adds checked; *unchecked items get added to the ignore
   list*), "Cancel" (no changes, ignore list untouched).

Right side: search (Ctrl+Shift+F, [`search.md`](search.md)), the **Quick
question** field (Ctrl+K; answer in a floating card, see [`brief.md`](brief.md)),
then:

**"Brief"**

Opens the summary desk ([`brief.md`](brief.md)). From Home it searches every
notebook on Home once a topic is typed.

**"Ask"** (also Ctrl+J, anywhere)

Opens the Claude / Gemini pane on the right ([`brief.md`](brief.md), "Asking
beside the note"). On Home nothing is attached.

### 1.2 Home layout (Orbit Home)

Code: `src/HomeOrbit.tsx` (layout, gestures, animation), `src/homeLayout.ts` (pure layout,
tested), data changes in `HomeView.tsx`.

- **Tiles**: cover image (or a notebook glyph on a colour from the name hash), name
  beneath; standalone notes use a note glyph. Their size is not set by hand: Home uses
  the largest that fits (up to 240 px).
- **Groups are clusters**, always open in place: the tiles sit on a ring (more rings
  past ten) around the group's name and count in the middle, clockwise from the top.
  Nothing outlines a group; while something is dragged, groups get a faint background
  and empty places a dashed outline.
- **Folding**: click the name (or **Fold away**) → the tiles draw into the middle and
  the group becomes a **planet**: up to five covers circling a small orb, with the same
  name-and-count pill below. Click it and the tiles fly back out to their places. A pair
  folds and opens together.
- **Zones**: left · middle · right. Drag a cluster by its name (or a planet) to another
  zone or place; it settles there and the others ease aside. Only the zone and the
  order are stored, never positions, so Home fits any width. Loose notebooks and notes
  sit in the middle.
- **Fitting**: Home never scrolls. The layout comes from the Home area (a docked Ask or
  Study pane narrows it); the tiles start at 240 px and shrink until it fits. On a landscape area the side groups always stay beside
  each other with Continue between them; on a portrait one they may stack.
- **Pairs**: right-click a group's name → **Pair with ‹group›** (and **Unpair**). A pair
  always sits left and right with the same number of places on the same ring; where
  one half has nothing, its place stays empty. When paired, courses whose names match
  after dropping " – Exercise" / " – Tutorial" (`courseKey`, same rule as the Study
  pane) share a place; after that the places are the owner's, and one rule holds: a
  place is a course together with the one opposite it. Dropping a tile on another
  place of its own half makes the two places trade, each with what is opposite it
  (nothing else moves; the tile opposite the target is marked while dragging).
  Dropping it on a place of the other half moves it opposite that place, trading with
  whatever was there: this is how two courses with different names become partners.
  A tile brought in from outside the pair fills an empty place, or gets a new place
  (empty opposite) when dropped on a tile. Places empty on both
  sides close up. In the paired Exercises group a tile whose partner matches shows the
  course name without the suffix (full name on hover); hovering a tile makes the one
  at the same place opposite glow. Folding or moving one half does the same to the
  other; more pairs stack downwards.
- **Recent notes**: hovering a notebook about 300 ms (mouse or pen) fans out its three
  most recently changed notes (by file time) with a relative date; a click opens that
  note in its notebook. A description, if any, shows above them.
- **Continue**: the most recently changed note on Home (title, notebook, relative
  date) and two more below it; a click opens it at the view it was left at (the same
  for the recent notes). Recent notes open upwards near the bottom of Home. Hidden when there
  is none.
- **Drag and drop** (mouse after 5 px, pen after 10 px; touch after holding 400 ms so a
  swipe still scrolls): in a group, drop a tile on another to take its place; between
  loose tiles, beside one to reorder or on its middle to make a new group; on a
  group's free space or a planet to add it; anywhere outside a
  group's circle to take it out of its group (the middle lights up). A group stays with one member; an emptied group goes
  (and its pair ends).
- **Touch**: holding a tile shows its recent notes and a "⋯" chip for the menu; holding a
  group's name opens its menu, whose **Move to the left / middle / right** also serves
  the keyboard.
- **Right click** (notebooks): **Open “*Gemini notebook title*”** and **Unlink Gemini Notebook**
  (only when one is linked; Open opens the Study pane on it, as the account used last; Unlink
  asks first, see §9), Rename (renames the folder), Change cover,
  Open Moodle for this course, Export…, Change description, ──, Remove from Home (only
  `home.json`, never the disk). Standalone notes: Rename / ── / Remove from Home.
- **Right click** (group name or planet): Rename group, Fold away / Open, Pair with…,
  Move to…, **Rotate left / Rotate right** (every place moves one step anticlockwise /
  clockwise, empty places too; a pair turns together), Unpair, ──, Ungroup (the
  members become loose).
- Missing-on-disk items gray out with a badge; the menu offers **Locate…**.
- New notebooks (Add, Detect, Moodle's Add course) join the open cluster that holds
  the most notebooks from the same folder; otherwise they are loose. In half of a pair a
  new course goes opposite its course in the other half when that place is free, else
  to a new place after both halves, so the pair stays lined up.
- Groups are **Home-only** (owner decision): stored in `home.json` (`id`, `zone`,
  `collapsed`, `pair`, `gaps` — the empty places of a paired group — all optional), no
  filesystem effect. Removing a notebook from a paired group leaves its place empty.
- Motion uses transforms only and nothing moves while Home is still; with reduced
  motion there is none.

---

## 2. Notebook view

Layout: header row (top-left controls + section bar) · action bar (contents of the
selected section) · below, side by side: note-list sidebar (left) + editor.

### 2.1 Top-left controls

- **Home button** (house icon) → back to Home. If the open note has unsaved
  changes and auto-save is off → save prompt (Save / Discard / Cancel).
- **Notebook name + dropdown chevron** → click opens a quick-switch popover
  listing all Home notebooks (covers as 20 px thumbnails, groups as flat
  sections). Click switches notebook in place (same unsaved-changes guard).
  Typing in the popover filters the list.

Right end of the header row, after the unsaved-changes dot:

- **Quick question** field (Ctrl+K) → a floating answer card
  ([`brief.md`](brief.md), "Quick question").

- **Brief** → the summary desk ([`brief.md`](brief.md)), with this notebook’s
  notes listed and the open note checked. A standalone note opens Brief with
  that note checked.
- **Ask** (Ctrl+J) → the chat pane beside the note, with the open note attached
  ([`brief.md`](brief.md)). Switching notes while it is open attaches the new one.

### 2.2 Section bar (ribbon)

Tabs left to right: **File · Edit · Draw · View**. Selecting a tab swaps the action
bar beneath. The action bar contents:

- **File**: Auto-save toggle (switch with label; state persists per app, not per
  notebook) · Save (Ctrl+S; disabled when auto-save on and clean) · Export note
  (grayed out when no note open) · Export multiple · Import .md.
  Flows: [`export.md`](export.md) §3, [`md.md`](md.md) §4.
- **Edit**: text, lists, then Table, Math, Fold and Media (Pdf, Image, Gif, File) per [`editor.md`](editor.md) §2.3–2.6.
- **Draw**: tools per [`editor.md`](editor.md) §3.
- **View**: theme toggle · **Paper** (Blank / Dots / Lines / Grid — per note, saved
  in the note, undoable, never printed; see [`file-formats.md`](file-formats.md)
  §1.2) · PDF Preview toggle ([`export.md`](export.md) §2).

### 2.3 Note-list sidebar

- Lists the notebook's notes; entry = title (dim "Untitled" if empty-named) +
  small creation date (hover shows the relative label from `relativeDay` plus the
  full timestamp). Current note highlighted.
- **Sort control** (top of sidebar): Name ↑ / Name ↓ / Created ↑ / Created ↓.
  Persisted per notebook in `.notebook_data` (`sort`), so the order follows the
  folder.
- **Separators** ([`file-formats.md`](file-formats.md) §2.3): thin lines between
  entries. Right-click **in the gap between two entries** → "Add separator";
  right-click a separator → "Remove separator". Separator sets are independent per
  sort mode; switching sort shows that mode's set.
- **Quick create**: "+" button pinned at the sidebar bottom (and Ctrl+N): creates
  an empty-named note (file per naming rules), opens it, focuses the title field.
- **Filter** (shown when the notebook has 2+ notes): field under "New note";
  filters live by title or date (substring, case-insensitive). Separators are
  hidden while filtering. In the field: ↑/↓ open the previous/next visible note,
  Enter opens the first match and moves focus to the list, Esc clears (second Esc
  leaves the field). Empty result → "No notes match …".
- **Keyboard navigation**: after clicking an entry (or Enter in the filter) the list
  has focus; ↑/↓ open the previous/next visible note (canvas shortcuts are inactive
  while the sidebar has focus). The active entry is kept scrolled into view.
- **Quick-rename**: double-click an entry title (or F2, or right-click → Rename)
  → inline edit box; Enter commits (filename rename + separator-reference update),
  Esc cancels.
- Right-click an entry: Open · Rename · Export… (single-note export dialog) · ──
  · Delete (confirmation dialog; moves the file to the Recycle Bin, not permanent
  delete).
- **Resize**: drag the sidebar/editor divider (min 140, max 480 DIP). **Collapse**:
  chevron button in the sidebar header collapses to a 28 px rail with only the
  chevron (expand restores previous width). Width and collapsed state persist.
- Selecting a note with unsaved changes in the current one: same guard as §2.1.

### 2.4 Editor area

Per [`editor.md`](editor.md). When **no note is open** (fresh notebook or after a
delete): empty-state graphic + "Create a note" button; File → Export note grayed
out.

---

## 3. Window & app chrome

- Single main window, standard Windows chrome, min size 900×600.
- Window size/position/maximized state persist.
- Closing the window with unsaved changes → same Save/Discard/Cancel guard.
- With Sync github on, closing hides the window and runs one last sync before the
  app exits ([`app-state.md`](app-state.md) §6). Its status shows in the activity
  indicator (below); a merge conflict opens the "Pick a version" card.
- **Activity indicator** — first of the tools left of the Quick question field, on
  Home and in notes. Invisible while nothing runs. Work that takes over 0.6 s (AI
  answers in cards, Brief writing and quiz marking, exports, Sync github) shows a thin
  ring around the newest task's icon, filling when progress is known, with a count when
  several run. Something that finished after more than 4 s leaves an accent dot; a
  failure leaves an amber dot. Click: the list (title, state or progress, reason when
  it failed); a row opens its card, the exported file in Explorer, or Settings; × removes
  a finished row. Finished rows leave after 10 minutes; failed ones stay until removed.
- Global search entry point: Ctrl+Shift+F anywhere → [`search.md`](search.md).

---

## 4. Standalone note view

Opening a standalone `.note` from Home (owner decision: "like a notebook, except
no note list panel and no export-multiple"):

- Identical to Notebook view **without the sidebar** (no divider, editor takes the
  full width) and with **"Export multiple" hidden** from File.
- Top-left shows the note title instead of a notebook name; the dropdown chevron
  still works and lists Home items for quick switching.
- Everything else (ribbon, editing, single export, PDF Preview) behaves the same.

---

## 5. Study presets

On launch, when `study_prompted` is false, a card asks **"Are you a TUM Aerospace
student?"** before the customer welcome tour (personal and customer builds). It
shows the preset thumbnail when `resources/presets/tum-aerospace/thumbnail.png`
is present, otherwise a plain placeholder.

**Yes, set it up** writes the bundled `tum-aerospace` preset into the chosen
folder (default `%USERPROFILE%\TUM`): a notebook for each first-semester lecture
at `Lectures/<course>` and `Exercises/<course>`. (Older versions also made a
`Material` folder in each notebook; existing ones are left as they are.) Existing files are kept, including a
`.notebook_data` that is already there. Each of those notebooks (new or already
present) is added to Home, and its cover is applied as the folder icon. The card
then lists what was created. **No** records the answer and creates nothing.
**Ask me later** closes the card until the next launch.

The same card opens from **Settings → Study**, which also has the Moodle course
browser switch (`moodle_enabled`). The tour step after the Home explanation says
what was created and where when `study_preset` is set, and otherwise points at
Settings → Study.

The preset ships inside the app binary (covers included). Those cover images
come from the example setup's artwork; confirm the rights before a customer build.

---

## 6. Moodle course browser

In a notebook, a **Moodle** button sits beside Ask when Settings → Study has the course browser on (`moodle_enabled`). If that value is missing from settings, the button also shows when the notebook path contains a `Lectures` folder or `localStorage` `paperlike-moodle` is `1`.

Home's top bar has a **Moodle** button (shown unless Settings turns Moodle off) that opens the Moodle window with no notebook: browsing, downloads and Save to Downloads work, but no course is linked to a notebook from there. The pane docks on the right, about 46% of the notebook. Sign in inside the pane, including two-factor prompts on `tum.de` and `aai.dfn.de`. Other links open in the system browser. A saved course opens directly; otherwise a confident name match (notebook "Mechanics 1" with "Engineering Mechanics I – Statics") opens and is stored on the notebook. The current week section is expanded and scrolled to, the first time the course page opens. Coming back to the course page (from a submenu or a file, by Back or the breadcrumb) keeps the place it was last left at (kept per page, always, until you leave it at another place); the week is not scrolled to again. Nothing is saved next to the notes: a downloaded PDF or picture goes into the app's media store (`%LOCALAPPDATA%\Paperlike\cache\media`, by content key) and the note embeds it when it is added. **Add to note** (on a file page, or by dragging a file onto the note) places it on the canvas at once. A normal download shows "Downloaded … · Add to note" and joins **Recent downloads** (history button in the pane's bar): downloads from the last 14 days not yet added, newest first.

## 7. Analyze (screen area)

Ctrl+Shift+A (Settings → Controls) starts it from Home or a note, and presses it
again to leave. Drag a rectangle over the note; objects already selected start
framed. Sides and corners resize it, arrows move it (Alt+arrows resize, Shift for
10 px), and a click or pen tap without a drag keeps the frame. The frame lives in
note coordinates: scrolling or zooming while dragging extends it from where the
drag began, and dragging near the note's edge scrolls the note. It is drawn only
inside the note view (never over the bars); a side that runs past the view shows
no line. A toolbar sits under it (or above/inside when there is no room), always
inside the window. From left: the model logo (click or wheel cycles Claude → ChatGPT →
Gemini and sets the app-wide default model), **Explain**, **Solve**, **Verify**,
**Custom**, close. The preset actions capture the area and open the quick-question
card beside it with the preset prompt already sent. **Custom** opens the card with
the capture and an empty field ("Ask {model} about this area…"); the image goes with
the first question typed. **Recapture** in the card footer captures the same area
again and re-asks the preset prompt, or for Custom the first question. The picture
is the open page as it is painted — folds, type and ink included — at about 300 dpi
and never coarser than the screen. On a canvas the view zooms in on the area for the
shot (piece by piece when it is larger than the view) and then returns to exactly
where it was when the button was pressed; a page view keeps its zoom and the
picture is repainted at the higher resolution instead. App chrome that can float over the note (minimap,
zoom chip, cards and their outlines, menus, toasts, selection handles, the caret) is
hidden while the picture is taken (`body.capturing`). If that capture fails, the same rectangle of
the screen is used.

## 8. Checklist and note-list auto-hide

**Checklist.** The check-mark button among the top-right tools (beside the
calculator) opens an app-wide checklist under it, the same in every notebook.
Enter in the bottom field adds a task, Shift+Enter a plain note line. Tasks have a
checkbox (done ones are struck through); any row's text is edited in place, and
clearing it or the hover × deletes it. "Clear N done" removes finished tasks. Esc,
the button, or a click outside closes it. Saved as Markdown (`checklist.md`, path
chosen in Settings → Files; app-state.md).

**Note-list auto-hide.** The button left of Collapse in the note list's header turns
auto-hide on (setting `sidebar_auto_hide`). The list then shrinks to the 6 px rail;
moving onto the rail slides the list out over the editor (no layout shift), and it
slides away 350 ms after the mouse leaves, unless a field in it has focus. While open
over the editor it also auto-closes when note content sits under the strip, with ~48 px
of pad past the list edge (and a smaller hysteresis so the edge does not flicker). The
Switch to… popover in the note header sits above the list (header z-index 80, popover 90;
list slot 70).

**Answer cards.** Several Quick question and Analyze cards can be open at once (up to 8); the one
used last is on top, and plain questions fan out 28 px down and left of each other. Questions go
one at a time across cards, since the hidden chat views are shared: a card waiting its turn shows
"Waiting for the other answer to finish". When a model's view shows another card's chat, the card
goes back to its own chat's address first (or, for a private chat with no address, starts over
with the conversation so far). An Analyze card opens **pinned**: it sits beside its area on the
note, pans and zooms with it, hides while that note isn't shown, and is cut at the edges of the
note's view; a small pin in its header says so. Dragging or resizing frees it, and it then stays
where it is on screen. Each card draws its own area outline. Closed cards go to the session
history with their area, image and place, so reopening puts them back and Recapture works.

**Site and model in a card.** The header's logo tabs (click, or scroll over them) choose the site.
Switching sends nothing: the card keeps what it shows and adds "Not sent to {site} yet · Ask {site}
this"; the next question, or that button, starts a fresh chat there with the capture and what was
said so far. Beside the tabs a quiet **model name ▾** shows how the site answers (read from the
site's own controls after each answer, last known name before) and opens what that account can
choose there: models (those it can't use are left out), a thinking level, a Think switch. Each is
read and set through real clicks on the site's own picker. The model and switches are remembered
per site, so new chats start the same way. It is unavailable while any card waits for an answer,
since the chat view is shared. When a site says the account is out of messages ("You hit your
5-hour message limit. It resets at 10:30 PM…"), the card shows that text with "Ask {other site}
instead" buttons.

**Moving the note while selecting.** With the Analyze overlay up, the wheel scrolls and
Ctrl+wheel zooms the note underneath, and a right or middle drag pans it, so the area can be
framed without leaving the overlay. Cards and outlines are hidden while selecting.

---

## 9. Gemini Notebook pane

Study → Gemini Notebook opens a pane on `notebook.google.com` (the same Google
sign-in as the other chat panes). A row above the page sends the open note
(**Add note**), every note in that Paperlike notebook up to 50 (**Add course**),
or a course question (**Explain**, **Method**, **Practice**). **To note** puts the
last answer on the page. **Save method** appends it to a Methods note. **Listen**
reads the Audio Overview options the page is showing and starts one; when it
finishes, the audio is downloaded into the note that was open. Finished
overviews already in that Gemini notebook are listed under **Already made**;
choosing one downloads it into the open note without generating another. Closing the app
(or the pane) while it generates does not drop it: the next launch opens the
pane, downloads the overview, and writes the chip into that same note, even if
another note is on screen. Cancel on the activity row is what forgets it. If
that note was deleted, the row adds the audio to the note that is open instead. **Show source**
opens the PDF named by the last citation, in the open note. **Cards** asks for
eight cards and opens them in the quiz desk. **Link** stores the open Gemini
notebook (and its title) on this Paperlike notebook and reopens it next time. While the Study pane is
open, a linked notebook's tile on Home has a small link mark in its cover's corner.

**Unlink** (More, a right-click on the course chip, or the notebook's tile on Home) forgets the
Gemini notebook for this course after a short confirmation ("Unlink *EM 1*? “*Mechanics WS26*”
stays in Google with its sources."). When the twin (Lectures/Exercises) uses the same Gemini
notebook, a box, ticked by default, unlinks it too. Nothing in Google changes and what was sent is
still known, so linking it again sends nothing twice. The More menu shows **Link** while the
course is not linked, **Unlink** while it is, and **Link this one instead** beside Unlink when the
pane shows another Gemini notebook than the linked one; then the chip is outlined and reads
"*course* · other notebook" (a click goes back). Linking the twin along never replaces a twin's
link to another Gemini notebook: it keeps that one and the line says so.

**Tidy sources** (More) lists two kinds of sources, and removes them after you confirm:
- **Duplicates**: a title that is in the Gemini notebook more than once (any source). The newest
  copy stays and the older ones go. Which copy is older comes from the list's own **Recent** sort:
  Tidy switches the list to it for the moment and then puts back the sort you had.
- **Notes that are gone**: sources sent from notes of this course (and its twin) that no longer
  exist under that name, because they were deleted or renamed. Sources added in Google or from
  Moodle are never in this part.

**Clear all sources…** (More) removes every source from the Gemini notebook in the pane, one by one,
after a confirmation that names the notebook. It also removes sources added in Google or from Moodle.
What was sent is forgotten, so Add note and Add course send everything again. Both Tidy and Clear show
progress on the activity row, and **Cancel** stops after the source being removed.
Replacing a changed note removes every older copy of its source, not just one.

Beside "Gemini Notebook" in the pane's header sits the **course chip**: the linked course notebooks ("EM 1 + EM 1 –
Exercise"); a click goes back to their Gemini notebook. Unlinked, it is a dashed "Link to
*course*" that links the open Gemini notebook. The row below has, each with an icon: **Add note, Add
source** | **Explain, Method, Listen, To note** and a **More** menu (Add course, Practice,
Show source, Cards, Save method, Tidy sources, Clear all sources…, Link or Unlink, the answer language).
**Add note** sends the open note only.
Link also offers "also *<the other notebook of the course>*" (Lectures and Exercises
share a course name) so both use one Gemini notebook, and **Add course** then sends
the notes of both. Add course includes the twin only while it is linked to the same Gemini
notebook, and never links anything itself: an unlinked twin stays out. The pane keeps its own width, apart from Ask and Calendar.

In the Moodle pane, each file on the course page has an **As source** pill beside **Add to note**, and a download's banner and each row of its Recent list have **Save to Downloads** (**Save** in the list: a copy in your Downloads folder under the file's name, never overwriting, "Week 5 (2).pdf" when the name is taken; the banner stays so Add to note still works) and **Add as source** (**As source** in the list): it opens the Study pane if it is closed, waits for one of your Gemini notebooks, and sends that file; one that is already in the notebook is not sent again. Several **Add as source** presses (and Add source sends) go into one queue: files pressed while an upload runs wait and go up together as the next batch, shown as one activity row with "2 / 5 · name" and one **Cancel** (drops the waiting files and stops after the one being sent). **Add source** lists the PDFs downloaded in the Moodle pane in the last 14 days (`moodleLog.ts`), each with **Add** or "Added ✓" (its content is already in the notebook, from an earlier source or a lecture PDF in a note), and **Add all new**. A long send (Add course) goes note by note: the activity row shows "3 / 8 · Week 5", **Cancel** stops after the file it is on, and what was sent before a failure or a Cancel stays counted.

**Remembering where you were.** The tab and source open in the linked Gemini notebook (and its
title) are saved on the Paperlike notebook (`.notebook_data`) automatically. Only Link changes
*which* notebook is linked: browsing another Gemini notebook in the pane never does. The
pane goes back there when it opens, when you switch to a note of another course, and once
after a Google sign-in. If the linked notebook can't be opened (deleted, or on another Google account) a line says so,
suggests switching account or unlinking, and the link is kept. The Google account last used in the pane (its address, read from the
page's account button) is remembered on this PC only, encrypted for this Windows user (`gemini_account.dpapi`, like the Moodle sign-in), never in a notebook. The Google sign-in itself stays in the pane's own browser profile. The pane starts on that account (`authuser=<address>`); if it still opens on another one, it goes back to that one (`authuser=<address>`, which stays right when the order
of signed-in accounts changes).

**A changed note replaces its old sources.** Each note is sent as a PDF only, under one name
(`<notebook> - <title>.pdf`, so a "Week 5" in Lectures and one in Exercises do not replace each other): a Gemini notebook counts every file as a source, so there is no Markdown copy (an old one is deleted the next time the note is sent) and no separate copy of the lecture PDFs on its page, which the note's PDF already shows with your writing on them. Lecture PDFs themselves go in with **Add source** (Moodle downloads). When a note has changed,
its old source is deleted in the notebook first (a note counts as changed when its own file changed since it was sent, so an unchanged note is not even exported; Chrome stamps the time into every PDF, which makes the PDF's bytes useless for that). Everything that is new goes up in batches of 10, so the source count stays flat (the free
plan allows 50); a lecture PDF that is already there is never sent twice. Failures are
logged (what failed and where, never page text) and the activity row's **Details** opens the
log (`cache\gnb\log.txt`).

**One step at a time.** Only one step drives the pane at once (sending, asking, Listen, a podcast
check, going back to the linked notebook). Another one says "Gemini Notebook is busy *sending
notes*. Wait, or press Cancel." The pane watcher and the podcast row just wait and try again. A
send also stops if another notebook opens in Google's page meanwhile. **To note**, **Cards** and
**Save method** read the answer with Google's own Copy button and then put back what you had on
the clipboard (text, pictures, files). The pane is checked every 3 s, every 10 s after a minute
without change, and rarely while the window is hidden.

**Menus and dialogs over the panes.** The pages in the Ask, Calendar, Study and Moodle panes are native
views, which draw over anything the app draws beneath them. While any popup, menu or dialog is open
(the quick-question history and model list, the Study menu, the activity list, context menus, every
dialog) the pages that popup lies over (every page, for a dialog over the whole window) are moved off screen (not resized or hidden, so a step the app is driving in one, such as an upload, goes on unaffected) and come back where they were when the last one closes
(`nativeCover.ts`, `native_views_cover`).

Right-click a selection (or a selected area): **Explain from course**, **Learn
this method**. They open the pane and send that text. The answer language is the
chip on the row, edited under Settings → Study with About me. Nothing is sent
until one of these buttons is pressed.

## Contrast

Every text colour (`--ink`, `--ink-2`, `--ink-3`, `--accent`, `--danger`, `--warn`, text on primary buttons) is at least 4.5:1 against the page and panel backgrounds in the Bright, Dark and Mix themes. `node dev-tools/contrast.mjs` measures it from `src/styles.css`. Borders are decorative and stay softer than 3:1 on purpose.
