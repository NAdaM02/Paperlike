// Everything Paperlike knows about the Gemini Notebook page lives here (see notebook.rs).
// Google shows it in the account's language, so buttons are found by icon names (Material
// ligatures such as "arrow_upward"), data-testid values and element types, never by label.
// Each function is a plain expression returning JSON; a failure carries a short `why`.
// Checked against the live page on 2026-11-27.
(() => {
  const vis = (e) => {
    const r = e.getBoundingClientRect();
    return r.width > 2 && r.height > 2 && getComputedStyle(e).visibility !== "hidden";
  };
  const all = (sel, root = document) => [...root.querySelectorAll(sel)].filter(vis);
  const icon = (b) => (b.querySelector("mat-icon")?.textContent || "").trim();
  const centre = (e) => {
    e.scrollIntoView({ block: "nearest", inline: "nearest" });
    const r = e.getBoundingClientRect();
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  };
  const buttons = (root = document) => all("button, [role=button]", root);
  const withIcon = (name, root) => buttons(root).find((b) => icon(b) === name);
  /** Visible leaf elements (no child elements) outside the chat whose trimmed, lower-cased text is in
   * `wanted`, first one per text. Text is compared before anything is measured: measuring every
   * element of the page forces layout thousands of times, which made each look cost tens of ms. */
  const leaves = (wanted) => {
    const out = new Map();
    if (!wanted.size) return out;
    for (const e of document.body.querySelectorAll("*")) {
      if (e.children.length) continue;
      const t = (e.textContent || "").trim().toLowerCase();
      if (!t || !wanted.has(t) || out.has(t) || e.closest("chat-message") || !vis(e)) continue;
      out.set(t, e);
    }
    return out;
  };
  const leaf = (name) => leaves(new Set([name.trim().toLowerCase()])).get(name.trim().toLowerCase()) || null;
  const sourceRows = () => all("[data-testid=source-item]");
  const rowTitle = (r) => {
    const t = r.querySelector("[data-testid=source-item-title]");
    return ((t && (t.getAttribute("aria-label") || t.textContent)) || "").trim();
  };
  const tabs = { sources: "notebook-mobile-tab-source", chat: "notebook-mobile-tab-chat", studio: "notebook-mobile-tab-studio" };

  const api = {
    /** Where the pane is: the notebook list, or one notebook. */
    state() {
      const m = /\/notebook\/([\w-]+)/.exec(location.pathname);
      const title = document.querySelector("notebook input[type=text], header input[type=text]");
      const signedOut = /accounts\.google\./.test(location.host);
      const order = ["sources", "chat", "studio"];
      const byRole = all("[role=tab]");
      const sel = byRole.findIndex((t) => t.getAttribute("aria-selected") === "true");
      const tab = byRole.length === 3 && sel >= 0 ? order[sel] : null;
      const src = document.querySelector(".source-title");
      const source = src && vis(src) ? src.textContent.trim() : null;
      // A notebook address that shows no notebook: another account's, or one that is gone.
      const broken = !!m && !title?.value && !document.querySelector("chat-panel, textarea");
      // The signed-in account, from the account button (its label holds the address in any language).
      const mail = /[\w.+-]+@[\w-]+\.[\w.-]+/;
      const acct = [...document.querySelectorAll("a[aria-label], button[aria-label]")].map((e) => e.getAttribute("aria-label") || "").find((l) => mail.test(l));
      const account = acct ? mail.exec(acct)[0] : null;
      return { url: location.href, id: m ? m[1] : null, title: title ? title.value : null, signedOut, tab, source, broken, account };
    },
    /** Point to click to show a tab (the narrow layout has tabs, the wide one shows all). */
    tab(name) {
      // Tabs are found by role and order (Sources, Chat, Studio): ids and labels change with width and language.
      const order = ["sources", "chat", "studio"];
      const byRole = all("[role=tab]");
      const t = (byRole.length === 3 ? byRole[order.indexOf(name)] : null) || document.querySelector(`[data-testid="${tabs[name]}"]`);
      if (!t || !vis(t)) return { ok: true, x: null };
      return { ok: true, ...centre(t), selected: t.getAttribute("aria-selected") === "true" };
    },
    /** Anything left over that hides the Sources list: a dialog, an open menu, or a source opened in the viewer. */
    strayUi() {
      const dlg = document.querySelector("mat-dialog-container");
      if (dlg) {
        const x = [...dlg.querySelectorAll("button")].find((b) => vis(b) && icon(b) === "close");
        return x ? { ok: true, kind: "click", ...centre(x) } : { ok: true, kind: "escape" };
      }
      if (all("[role=menu]").length) return { ok: true, kind: "escape" };
      const back = buttons().find((b) => icon(b) === "arrow_back");
      if (back) return { ok: true, kind: "click", ...centre(back) };
      return { ok: false };
    },
    /** "Add sources" in the Sources panel: the first labelled button with a plus icon below the header. */
    addSources() {
      const b = buttons().filter((b) => icon(b) === "add_2" && b.innerText.trim().length > 6 && b.getBoundingClientRect().y > 60)[0];
      return b ? { ok: true, ...centre(b) } : { ok: false, why: "no Add sources button" };
    },
    /** Starts catching the file input Notebook creates, so no system dialog opens. */
    catchUpload() {
      if (!window.__plHook) {
        window.__plHook = true;
        const orig = HTMLInputElement.prototype.click;
        HTMLInputElement.prototype.click = function () {
          if (this.type === "file") {
            window.__plFile = this;
            return;
          }
          return orig.apply(this, arguments);
        };
      }
      window.__plFile = null;
      const b = buttons().find((b) => icon(b) === "upload");
      return b ? { ok: true, ...centre(b) } : { ok: false, why: "no Upload files button" };
    },
    /** How many sources the notebook shows. */
    sourceCount() {
      const t = document.body.innerText;
      const m = /(\d+)\s+source/i.exec(t) || /(\d+)\s+forr/i.exec(t);
      return m ? Number(m[1]) : null;
    },
    /** The "more" button of the source called `name` in the Sources list (found by its title text). */
    sourceRow(name) {
      let row = leaf(name);
      for (let i = 0; i < 8 && row; i++, row = row.parentElement) {
        const more = [...row.querySelectorAll("button")].find((b) => vis(b) && icon(b) === "more_vert");
        if (more) return { ok: true, ...centre(more) };
      }
      return { ok: false, why: "source not listed" };
    },
    /** The titles of the Sources list, in the order shown (the sort the page is set to). Null when the
     * rows cannot be found (the page changed), so callers fall back to looking by name. Checked
     * against the live page on 2026-12-15: rows are `[data-testid=source-item]`, the exact name is the
     * `aria-label` of `[data-testid=source-item-title]`. */
    sourceTitles() {
      const rows = sourceRows();
      if (!rows.length) return this.sourcesEmpty() === true ? [] : null;
      return rows.map(rowTitle);
    },
    /** The "more" button of a row of the Sources list: the `nth` row called `name` (in list order;
     * -1 is the last one), or with no name the `nth` row of the list. */
    sourceMoreAt(name, nth) {
      let rows = sourceRows();
      if (name != null) {
        const want = name.trim().toLowerCase();
        rows = rows.filter((r) => rowTitle(r).toLowerCase() === want);
      }
      const r = nth < 0 ? rows[rows.length - 1] : rows[nth];
      if (!r) return { ok: false, why: "source not listed" };
      const more = r.querySelector("[data-testid=source-item-more-button]") || [...r.querySelectorAll("button")].find((b) => vis(b) && icon(b) === "more_vert");
      return more ? { ok: true, ...centre(more) } : { ok: false, why: "no menu button on the source" };
    },
    /** The Sources list's sort button (icon `sort`). */
    sortButton() {
      const b = withIcon("sort");
      return b ? { ok: true, ...centre(b) } : { ok: false, why: "no sort button" };
    },
    /** The open sort menu's choices in order (Recent, Title, Type), with the one in use ticked. */
    sortChoices() {
      return all("[role=menuitem]").map((m, k) => ({ k, checked: [...m.querySelectorAll("mat-icon")].some((i) => i.textContent.trim() === "check"), ...centre(m) }));
    },
    /** True when the notebook has no sources at all: "0 sources", or the Sources panel is up (its
     * Add sources button shows) with no source checkboxes in it. Null when that cannot be told. */
    sourcesEmpty() {
      const n = this.sourceCount();
      if (n !== null) return n === 0;
      if (!this.addSources().ok) return null;
      return !all("input[type=checkbox], mat-checkbox, [role=checkbox]").some(vis);
    },
    /** For each name: is a source of that name in the list? (One pass, for deletions made in Google's own page.) */
    sourcesListed(names) {
      const found = leaves(new Set(names.map((n) => n.trim().toLowerCase())));
      return names.map((n) => found.has(n.trim().toLowerCase()));
    },
    /** The Sources list row called `name`: click it to open that source. */
    openSource(name) {
      const e = leaf(name);
      return e ? { ok: true, ...centre(e) } : { ok: false, why: "source not listed" };
    },
    /** "Delete" in the open source menu (icon delete). */
    menuDelete() {
      const it = all("[role=menuitem]").find((m) => [...m.querySelectorAll("mat-icon")].some((i) => i.textContent.trim() === "delete"));
      return it ? { ok: true, ...centre(it) } : { ok: false, why: "no Delete item" };
    },
    /** The confirm button of the dialog that follows: the last button of the dialog. */
    confirmDelete() {
      const dlg = document.querySelector("mat-dialog-container");
      const b = dlg && [...dlg.querySelectorAll("button")].filter(vis).pop();
      return b ? { ok: true, ...centre(b) } : { ok: false, why: "no confirm button" };
    },
    /** The question box and its send button. */
    composer() {
      const box = all("textarea").find((t) => t.closest("chat-panel") || t.getAttribute("aria-label"));
      const send = box && withIcon("arrow_upward", box.closest("chat-panel") || document);
      if (!box || !send) return { ok: false, why: "no message box" };
      return { ok: true, send: centre(send), disabled: send.disabled };
    },
    type(text) {
      const box = all("textarea").find((t) => t.closest("chat-panel"));
      if (!box) return { ok: false, why: "no message box" };
      box.focus();
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set.call(box, text);
      box.dispatchEvent(new Event("input", { bubbles: true }));
      return { ok: true };
    },
    /** Reply progress: how many answers there are and whether Notebook is still writing. */
    reply() {
      const msgs = [...document.querySelectorAll("chat-message")].filter((m) => m.querySelector(".to-user-message-card-content"));
      const last = msgs[msgs.length - 1];
      const send = withIcon("arrow_upward", document);
      const stop = buttons().find((b) => icon(b) === "stop" || icon(b) === "stop_circle");
      const done = last && !!withIcon("copy", last);
      return { count: msgs.length, busy: !!stop || (last && !done), done: !!done };
    },
    /** Where the last answer's Copy button is. Its text on the clipboard is Markdown. */
    copyLast() {
      const msgs = [...document.querySelectorAll("chat-message")].filter((m) => m.querySelector(".to-user-message-card-content"));
      const last = msgs[msgs.length - 1];
      const b = last && withIcon("copy", last);
      return b ? { ok: true, ...centre(b) } : { ok: false, why: "no answer to copy" };
    },
    plainLast() {
      const msgs = [...document.querySelectorAll("chat-message .to-user-message-inner-content")];
      const last = msgs[msgs.length - 1];
      return last ? last.innerText.replace(/^\s*Thoughts\s*\n\s*expand_more\s*\n?/, "").trim() : "";
    },
    /** The Audio Overview tile in Studio; clicking it opens the customize dialog. */
    audioTile() {
      const t = document.querySelector('[data-testid="create-artifact-tile"][data-artifact-type="1"]');
      return t && vis(t) ? { ok: true, ...centre(t) } : { ok: false, why: "no Audio Overview tile" };
    },
    /** Every option the customize dialog shows, for Paperlike's own sheet. */
    audioOptions() {
      const dlg = document.querySelector("mat-dialog-container");
      if (!dlg) return { ok: false, why: "dialog is not open" };
      const groups = [];
      const head = (e) => {
        // The label of a group is the nearest text line above it.
        let n = e.previousElementSibling;
        while (n) {
          const t = n.innerText && n.innerText.trim();
          if (t && t.length < 40 && !n.querySelector("mat-radio-button")) return t;
          n = n.previousElementSibling;
        }
        return "";
      };
      dlg.querySelectorAll("mat-radio-group").forEach((g, i) => {
        const items = [...g.querySelectorAll("mat-radio-button")].map((r, k) => ({
          label: r.innerText.replace(/\bcheck\b/g, "").trim().split("\n")[0],
          checked: !!r.querySelector("input:checked") || r.classList.contains("mdc-radio--checked"),
          k,
        }));
        groups.push({ kind: "radio", index: i, label: head(g) || "Format", items });
      });
      dlg.querySelectorAll("mat-button-toggle-group").forEach((g, i) => {
        const items = [...g.querySelectorAll("button[role=radio]")].map((b, k) => ({
          label: b.innerText.trim(),
          checked: b.getAttribute("aria-checked") === "true",
          k,
        }));
        groups.push({ kind: "toggle", index: i, label: head(g) || "Length", items });
      });
      const drops = [...dlg.querySelectorAll("button")].filter((b) => icon(b) === "keyboard_arrow_down" || /keyboard_arrow_down/.test(b.innerText));
      drops.forEach((b, i) => groups.push({ kind: "dropdown", index: i, label: head(b.parentElement) || "", value: b.innerText.replace("keyboard_arrow_down", "").trim() }));
      const focus = dlg.querySelector("textarea");
      return { ok: true, groups, hasFocus: !!focus };
    },
    /** Point to click for option `k` of a radio or toggle group. */
    pickOption(kind, index, k) {
      const dlg = document.querySelector("mat-dialog-container");
      const sel = kind === "radio" ? "mat-radio-group" : "mat-button-toggle-group";
      const g = dlg && dlg.querySelectorAll(sel)[index];
      const el = g && (kind === "radio" ? g.querySelectorAll("mat-radio-button")[k] : g.querySelectorAll("button[role=radio]")[k]);
      return el ? { ok: true, ...centre(el) } : { ok: false, why: "option missing" };
    },
    /** Open a dropdown of the dialog, and later read its choices. */
    openDropdown(index) {
      const dlg = document.querySelector("mat-dialog-container");
      const b = [...(dlg ? dlg.querySelectorAll("button") : [])].filter((b) => /keyboard_arrow_down/.test(b.innerText) || icon(b) === "keyboard_arrow_down")[index];
      return b ? { ok: true, ...centre(b) } : { ok: false, why: "dropdown missing" };
    },
    dropdownChoices() {
      return [...document.querySelectorAll("[role=option], mat-option, [role=menuitem], [role=menuitemradio]")]
        .filter(vis)
        .map((o, k) => ({ k, label: o.innerText.replace(/\s+/g, " ").trim(), ...centre(o) }));
    },
    /** Close the Audio Overview dialog so a download click can reach the Studio list. */
    closeDialog() {
      const dlg = document.querySelector("mat-dialog-container");
      if (!dlg || !vis(dlg)) return { ok: true };
      const b = [...dlg.querySelectorAll("button")].find((b) => icon(b) === "close" && vis(b));
      if (b) return { ok: true, ...centre(b) };
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      return { ok: true };
    },
    /** The audio overviews listed in Studio, newest first: title, and the point of its "more" button. */
    audioItems() {
      return [...document.querySelectorAll("artifact-library-item")]
        .filter((it) => [...it.querySelectorAll("mat-icon")].some((i) => i.textContent.trim() === "audio_spark"))
        .map((it) => {
          const title = (it.querySelector('[data-testid="artifact-title"]')?.textContent || "").trim();
          const more = [...it.querySelectorAll("button")].find((b) => icon(b) === "more_vert");
          const busy = !!it.querySelector("mat-spinner, mat-progress-spinner, mat-progress-bar, [role=progressbar]");
          return { title, ready: !!more && !busy, more: more && vis(more) ? centre(more) : null };
        });
    },
    /** "Download" in the open artifact menu (its icon is save_alt). */
    menuDownload() {
      const it = [...document.querySelectorAll("[role=menuitem]")].find((m) => vis(m) && [...m.querySelectorAll("mat-icon")].some((i) => i.textContent.trim() === "save_alt"));
      return it ? { ok: true, ...centre(it) } : { ok: false, why: "no Download item" };
    },
    /** Citation chips on the last answer. Clicking one opens Notebook's source viewer. */
    citations() {
      return all("button.citation-marker").filter(vis).map((b, i) => ({ i, label: b.innerText.replace(/\s+/g, " ").trim().slice(0, 80), ...centre(b) }));
    },
    /** The file name in that viewer. It has no page number. */
    sourceTitle() {
      const t = document.querySelector("div.source-title");
      return t && vis(t) ? t.innerText.replace(/\s+/g, " ").trim() : "";
    },
    focusAndGenerate(text) {
      const dlg = document.querySelector("mat-dialog-container");
      if (!dlg) return { ok: false, why: "dialog is not open" };
      const box = dlg.querySelector("textarea");
      if (box && text) {
        box.focus();
        Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set.call(box, text);
        box.dispatchEvent(new Event("input", { bubbles: true }));
      }
      const gen = [...dlg.querySelectorAll("button")].filter(vis).pop();
      return gen ? { ok: true, ...centre(gen) } : { ok: false, why: "no Generate button" };
    },
  };
  return api;
})()
