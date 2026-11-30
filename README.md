# Paperlike

Paperlike is a Windows app for notes. The page is an open sheet: write, draw, and place images and PDFs wherever you want. Each notebook is a folder on your computer.

It is free and open source under the [MIT license](LICENSE).

## Install

Go to [https://paperlike.duckdns.org/app](https://paperlike.duckdns.org/app) and download the installer.

That is the way to get Paperlike. The installer is for Windows. Your notes stay in the folders you create. They are not uploaded. The only exception is what you send yourself: the Ask, Quick question, Analyze and Study tools pass the notes or areas you choose to your own Claude, ChatGPT or Gemini account, and nothing goes to Paperlike's server.

## Build it yourself

You do not need this to use the app. Use it when you want to edit Paperlike or run your own copy.

Install these once:

1. [Node.js](https://nodejs.org) (the LTS version).
2. [Rust](https://rustup.rs). When the installer asks, accept the default MSVC toolchain.

Then open this folder, and run:

```powershell
.\build.ps1
```

The first time takes several minutes. It downloads what the build needs, then compiles the app. When it finishes, this folder contains **Paperlike.lnk**. Double-click that shortcut to open your build.

## macOS

Paperlike also builds for macOS 13 or later (Apple Silicon and Intel). You need the Xcode Command Line Tools, Node.js and Rust. Then, in this folder:

```bash
npm ci
npm run tauri build -- --bundles app,dmg
```

The app is `src-tauri/target/release/bundle/macos/Paperlike.app` and the disk image is in `bundle/dmg`. Add `CI=true` in front of the build command if you don't want the disk-image step to script Finder for its window layout. For day-to-day work, use `npm run tauri dev`.

To check a build end to end (drawing, shortcuts, PDF export, opening notes from Finder, quitting, and the chat features against a local stand-in chat page), build the test variant and run the script. It opens Paperlike on your screen and puts your settings back when it is done:

```bash
npm run tauri build -- --bundles app --features e2e
python3 scripts/e2e-mac.py
```

Never ship the `e2e` build: it accepts test commands from your own user account on a local port.

The command-line tool is inside the app: `/Applications/Paperlike.app/Contents/MacOS/paperlike`. To type just `paperlike`, link it into a folder on your PATH, for example `ln -s /Applications/Paperlike.app/Contents/MacOS/paperlike /usr/local/bin/paperlike`. `paperlike completion zsh` prints Tab completion for zsh.

The chat features work on macOS too: Quick ask, and sending notes or an Analyze capture to the chat. Windows drives the chat page through WebView2's DevTools Protocol; a Mac uses WebKit's own calls instead: page script, WebKit's paste (⌘V) for the files, a Return key press, and WebKit snapshots for Analyze. On a Mac the Claude pane gives WebKit's own browser name, because claude.ai's security check stops a WebKit page that calls itself Chrome. The Google sign-in capture uses the same page script but hasn't been tried with a real Google sign-in on a Mac yet.

PDF export on a Mac prints with Google Chrome, Microsoft Edge or Chromium (headless, as on Windows) when one is in Applications. Paperlike doesn't download its own copy of the browser on a Mac; without one, export uses the built-in writer, and sending a note with lecture slides to Gemini Notebook asks you to install Chrome or Edge first.

The Study pane (Gemini Notebook) and the model choices for quick questions work the same way as the chat features: WebKit's own mouse clicks and key presses instead of the DevTools Protocol. They haven't been tried against the real sites on a Mac yet.

Sync github merges two versions of a note with the `paperlike` tool inside the app, as on Windows.

Working files (chat attachments, Analyze shots, the export browser's profile) go to ~/Library/Caches/Paperlike; files of notes that aren't saved yet wait in ~/Library/Application Support/Paperlike/cache/media.

`tauri.macos.conf.json` repeats the content security policy of `tauri.conf.json` with `plmedia:` added (WebKit loads note media from plmedia://localhost). When the policy changes there, change it here too.

Not on macOS yet: Moodle and saved Moodle sign-ins (they depend on WebView2 and Windows encryption), downloading Audio Overviews from the Study pane, and remembering the Study pane's Google account between launches. Builds are ad-hoc signed, so another Mac shows a Gatekeeper warning until the app is signed with a Developer ID and notarized. Automatic updates need macOS packages on the update server.

## Free up disk space

A build leaves a few gigabytes of temporary files. To remove them:

```powershell
.\clean.ps1
```

It lists what it will delete and asks before doing it. It does not delete your notes, and it does not delete the shortcut. The shortcut will not open until you run `.\build.ps1` again.

## Recap of the commands

| Command | What it does |
| --- | --- |
| `.\build.ps1` | Builds Paperlike executables and puts **Paperlike.lnk** in the root folder. |
| `.\clean.ps1` | Shows the build files and, if you answer `y`, deletes them. |
| `.\clean.ps1 -WhatIf` | Only lists those files. Nothing is deleted. |
| `.\clean.ps1 -Force` | Deletes them without asking. |
| `.\clean.ps1 -All` | Also deletes `node_modules`, the folder of downloaded build pieces. The next `.\build.ps1` downloads them again. |

## Command line

After installation, `paperlike` is on your PATH. It works in PowerShell, Command Prompt and Windows Terminal.

Wherever a command takes a name, you can type the start of a notebook or note name on Home (case doesn't matter) or a full path.

### Open

| Command | What it does |
| --- | --- |
| `paperlike` | Opens the Paperlike window at Home, or brings it to the front. |
| `paperlike open "Advanced Math"` | Opens the first notebook or note whose name starts with "Advanced Math". |
| `paperlike open "C:\Notes\todo.note"` | Opens a note by its full path. |
| `paperlike list` | Shows everything on Home, with groups indented. |
| `paperlike list "Advanced Math"` | Shows the notes inside a notebook. |

### Export

| Command | What it does |
| --- | --- |
| `paperlike export todo` | Exports the note "todo" to a PDF next to the note. |
| `paperlike export "Mechanics 1/Week 3"` | Exports a note inside a notebook. The note's name alone works too. |
| `paperlike export todo --format md` | Exports it to Markdown instead. |
| `paperlike export todo -o "C:\Exports\todo.pdf"` | Writes the file to a path you choose (one note at a time). |
| `paperlike export "Week 1" "Week 2"` | Exports several notes at once. |

Page numbers, the export date and the other options follow the export defaults you set in the app.

PDFs are printed by a small headless browser, so they look like the page on screen, with real text and sharp lecture slides. The first export uses Chrome or Edge if your PC has one, and Paperlike downloads its own copy once in the background (about 130 MB, checked against a fixed hash). Export falls back to a plainer built-in writer if no browser is available.

### Help

| Command | What it does |
| --- | --- |
| `paperlike --help` | Lists the commands with examples. |
| `paperlike export --help` | Shows the details of one command. |

### Tab completion (PowerShell)

Open your profile with `notepad $PROFILE` and add this line:

```powershell
paperlike completion powershell | Out-String | Invoke-Expression
```

Open a new terminal. Now `paperlike open Adv` + <kbd>Tab</kbd> completes to names on Home, such as `"Advanced Math 1"`.

## Work on the app

```powershell
npm install
npm run tauri dev
```

That opens a live copy you can change while it is running. `.\build.ps1` is the copy you actually use.

How the app is supposed to behave is written in [`index.md`](index.md) and [`specs/`](specs/).
