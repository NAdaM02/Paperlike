# Inspecting the Gemini Notebook pane (dev builds only)

The pane's browser listens on a random DevTools port in `tauri dev` (see `chat_builder`).
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` must NOT be set in the shell.

    powershell -NoProfile -File dev-tools/gnb/port.ps1            # prints the port
    node dev-tools/gnb/nb.mjs <port> "<js expression>"            # evaluate in the page
    node dev-tools/gnb/nb.mjs <port> shot out.png                 # screenshot (pixels = CSS px x devicePixelRatio, usually 1.5)
    node dev-tools/gnb/nb.mjs <port> click <x>,<y>                # real mouse click, CSS px
    node dev-tools/gnb/nb.mjs <port> hover <x>,<y>

Call a page-script function: `node nb.mjs <port> "($(cat src-tauri/src/notebook_page.js)).audioItems()"`.
Editing any file under `src-tauri/` restarts the app, so the pane has to be reopened afterwards.

## Saved pages and the driver test

`driver.test.mjs` runs `notebook_page.js` against saved copies of the page (`src-tauri/tests/gnb/*.html`),
so a Google redesign fails a test instead of quietly breaking the pane.

    cd dev-tools/gnb && npm install      # once (jsdom)
    npm test                              # pages not saved yet are skipped

Save a page: put the pane in the state, then `node capture.mjs <name>` with the names in the header of
`capture.mjs` (list, chat, sources, studio, customize, menu). Scripts, pictures and emails are stripped.
Refresh them when Google changes the page and a test fails: capture again, rerun, then fix `notebook_page.js`.
