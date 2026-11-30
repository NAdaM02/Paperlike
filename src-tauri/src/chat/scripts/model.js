// What a chat site lets you choose about how it answers (its model, thinking level, a "Think"
// switch), read from the page. Needs composer.js first (owBox).
//
// The sites' markup is not known in advance, so nothing here is tied to one site's selectors:
// the picker is found by what it is (a menu button in the composer or header whose menu holds
// choices), and its menu is read by roles, switches and the headings above each run of items.
// Every function is synchronous and returns plain data; the clicks themselves are real mouse
// clicks made by the app at the coordinates returned here (script clicks do not always count).
const plmNorm = (s) => String(s || "").toLowerCase().replace(/[^\p{L}\p{N}.+]+/gu, " ").trim();
const plmShown = (el) => {
  if (!el || !el.isConnected) return false;
  const r = el.getBoundingClientRect();
  const s = getComputedStyle(el);
  return r.width > 4 && r.height > 4 && s.visibility !== "hidden" && s.display !== "none" && +s.opacity > 0.05;
};
const plmLines = (el) =>
  String(el.innerText || el.textContent || "")
    .split("\n")
    .map((l) => l.replace(/\s+/g, " ").trim())
    .filter(Boolean);
const plmName = (el) => plmLines(el)[0] || (el.getAttribute("aria-label") || "").trim();
const plmCentre = (el) => {
  el.scrollIntoView({ block: "nearest", inline: "nearest" });
  const r = el.getBoundingClientRect();
  return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) };
};
const plmAttrs = (el) => `${el.getAttribute("aria-label") || ""} ${el.getAttribute("data-testid") || ""} ${el.getAttribute("data-test-id") || ""}`;

// ---------- the switch on the composer ("Think" on/off) ----------
const PLM_THINK = /^(think(ing)?( longer| mode)?|extended thinking|deep think(ing)?|reason(ing)?)$/i;
const plmOn = (el) => {
  const a = ["aria-pressed", "aria-checked", "aria-selected"].map((n) => el.getAttribute(n)).find((v) => v === "true" || v === "false");
  if (a) return a === "true";
  const d = el.getAttribute("data-state");
  if (d) return /^(on|checked|active|open)$/i.test(d);
  const c = el.className && typeof el.className === "string" ? el.className : "";
  if (/\b(is-)?(active|selected|pressed|checked|enabled)\b/i.test(c)) return true;
  const inner = el.querySelector("[role=switch],input[type=checkbox],[aria-checked],[aria-pressed],[data-state]");
  return inner && inner !== el ? plmOn(inner) : null;
};
const plmToggles = () => {
  const out = [];
  for (const el of document.querySelectorAll("button, [role=button], [role=switch], [role=checkbox]")) {
    if (!plmShown(el) || el.closest('[role="menu"], [role="listbox"], [data-radix-popper-content-wrapper]')) continue;
    const label = (el.getAttribute("aria-label") || plmName(el)).trim();
    if (!PLM_THINK.test(label) || out.some((o) => o.label === label)) continue;
    out.push({ label, on: plmOn(el), ...plmCentre(el) });
  }
  return out;
};

// ---------- the picker button ----------
const PLM_WORDS = {
  claude: /claude|opus|sonnet|haiku|fable/i,
  chatgpt: /gpt|\bo\d\b|instant|thinking|\bauto\b|\bpro\b|\d\.\d/i,
  gemini: /gemini|\bauto\b|\bfast\b|\bpro\b|flash|thinking|\d\.\d/i,
};
const PLM_NOT = /\b(attach|upload|files?|photos?|images?|voice|dictat|microphone|\bmic\b|send|stop|share|history|sidebar|account|profile|new chat|more options|user menu|log ?out|sign|help|feedback|copy|edit)\b/i;
const plmSite = () => (/claude\.ai/.test(location.host) ? "claude" : /gemini\.google/.test(location.host) ? "gemini" : "chatgpt");

// Where the message box is, to tell the buttons next to it from the page's other buttons.
const plmBoxRect = () => {
  const box = typeof owBox === "function" ? owBox() : null;
  return box ? box.getBoundingClientRect() : null;
};
// Buttons in the sidebar or a chat list belong to chats, not to how the site answers.
const plmChrome = (el) =>
  el.closest('nav, aside, [role="navigation"], [role="menu"], [role="listbox"], [role="dialog"], [data-radix-popper-content-wrapper], mat-sidenav, side-nav-container, bard-sidenav, conversations-list');
// Near the message box (above, below or beside it), or in the strip along the top of the page.
const plmNear = (el, box) => {
  const r = el.getBoundingClientRect();
  if (r.bottom < 100) return true;
  return !!box && r.bottom > box.top - 90 && r.top < box.bottom + 90;
};

// Buttons that could be the picker, best guess first. The picker shows the chosen entry's own
// text (an icon-only button, like "add files", is not it), and opens a menu.
const plmCandidates = () => {
  const box = plmBoxRect();
  const site = plmSite();
  const out = [];
  for (const el of document.querySelectorAll("button, [role=button]")) {
    if (!plmShown(el) || el.tagName === "A" || plmChrome(el) || !plmNear(el, box)) continue;
    const pop = el.getAttribute("aria-haspopup");
    const popup = !!pop && pop !== "false";
    const meta = plmAttrs(el);
    const cls = (n) => (n && typeof n.className === "string" ? n.className : "");
    const hinted =
      /model|mode[-_ ]?(menu|picker|switch)|switcher|selector|picker/i.test(meta) ||
      /mode[-_]?switch|model[-_]?(picker|select|switch)/i.test(`${cls(el)} ${cls(el.parentElement)}`);
    if (!popup && !el.hasAttribute("aria-expanded") && !hinted) continue;
    const name = plmLines(el)[0] || "";
    if (!name || name.length > 32 || PLM_NOT.test(`${meta} ${name}`)) continue;
    const score = (hinted ? 4 : 0) + (PLM_WORDS[site].test(name) ? 2 : 0) + (popup ? 1 : 0) + 1;
    out.push({ el, score, label: plmLines(el).join(" ").slice(0, 40), ...plmCentre(el) });
  }
  return out.sort((a, b) => b.score - a.score).slice(0, 4);
};

// What there is to see without opening anything.
const plmState = () => {
  const cands = plmCandidates().map(({ label, score, x, y }) => ({ label, score, x, y }));
  const toggles = plmToggles();
  return { ok: cands.length > 0 || toggles.length > 0, candidates: cands, toggles, site: plmSite() };
};

// ---------- the open menu ----------
const PLM_POPUP =
  '[role="menu"], [role="listbox"], .mat-mdc-menu-panel, [data-radix-popper-content-wrapper], [data-radix-menu-content], .cdk-overlay-pane, [role="dialog"][data-state="open"]';
const PLM_ITEM =
  '[role="menuitem"], [role="menuitemradio"], [role="menuitemcheckbox"], [role="option"], [role="radio"], [role="switch"], [role="tab"], mat-option, .mat-mdc-menu-item, mat-button-toggle, .mat-button-toggle-button, mat-radio-button, [role="checkbox"]';
const PLM_MORE = /^(more models|other models|legacy models?|all models|more)$/i;
const PLM_LOCKED = /\b(upgrade|unlock|requires? (a )?(plus|pro|max|team|paid)|(plus|pro|max|team) (plan )?only|available (on|with|for) (plus|pro|max|team|paid))\b/i;

// Open menus, topmost last. A wrapper that holds another popup is left to its inner one.
const plmPopups = () => {
  const all = [...document.querySelectorAll(PLM_POPUP)].filter(plmShown);
  return all.filter((p) => !all.some((q) => q !== p && p.contains(q) && q.querySelector(PLM_ITEM)) && p.querySelector(PLM_ITEM));
};
const plmMenuOpen = () => plmPopups().length > 0;

const plmSelected = (it) => {
  const on = plmOn(it);
  if (on !== null) return on;
  const inner = it.querySelector('[aria-checked="true"], [aria-selected="true"], [data-state="checked"]');
  return !!inner;
};

// The menu(s) as groups of choices or switches. `current` is the picker's own text, which names
// the chosen entry when the markup does not say so.
const plmMenu = (current) => {
  const popups = plmPopups();
  const groups = [];
  const subs = [];
  popups.forEach((pop, pi) => {
    let title = "";
    const items = [];
    for (const el of pop.querySelectorAll("*")) {
      if (el.closest(PLM_ITEM) && el.closest(PLM_ITEM) !== el) continue;
      if (el.matches(PLM_ITEM)) {
        // An entry that holds more entries (a thinking level, opened in place) names them.
        if (el.querySelector(PLM_ITEM)) {
          // Folded, its entries are not on screen yet: it is opened like a submenu.
          if (![...el.querySelectorAll(PLM_ITEM)].some(plmShown)) {
            items.push({ el, title });
            continue;
          }
          title = plmLines(el)[0] || title;
          continue;
        }
        items.push({ el, title });
        continue;
      }
      if (!el.children.length && !el.closest(PLM_ITEM)) {
        const t = (el.textContent || "").replace(/\s+/g, " ").trim();
        if (t.length >= 2 && t.length <= 32 && plmShown(el)) title = t;
      }
    }
    const withIcon = items.filter((i) => i.el.querySelector("svg") && !i.el.matches("[role=switch], [role=checkbox]"));
    for (const { el, title: t } of items) {
      if (!plmShown(el) || el.tagName === "A") continue;
      const lines = plmLines(el);
      const label = lines[0] || (el.getAttribute("aria-label") || "").trim();
      if (!label || label.length > 60) continue;
      const disabled =
        el.getAttribute("aria-disabled") === "true" ||
        el.hasAttribute("data-disabled") ||
        el.hasAttribute("disabled") ||
        el.matches(".mdc-list-item--disabled, .mat-mdc-menu-item[disabled]") ||
        PLM_LOCKED.test(lines.slice(1).join(" ")) ||
        /upsell|locked|paywall/i.test(plmAttrs(el)) ||
        +getComputedStyle(el).opacity < 0.5;
      if (disabled) continue;
      const hasPopup = el.getAttribute("aria-haspopup") && el.getAttribute("aria-haspopup") !== "false";
      const c = plmCentre(el);
      const collapsed = el.getAttribute("aria-expanded") === "false" && !hasPopup;
      if (hasPopup || collapsed || PLM_MORE.test(label)) {
        subs.push({ label, ...c });
        continue;
      }
      const sw = el.matches("[role=switch], [role=checkbox], [role=menuitemcheckbox]") ? el : el.querySelector("[role=switch], [role=checkbox], input[type=checkbox]");
      const toggle = !!sw;
      let selected;
      if (toggle) selected = !!plmOn(sw) || sw.checked === true;
      else {
        selected = plmSelected(el) || (!!current && plmNorm(label) === plmNorm(current));
        if (!selected && withIcon.length === 1 && withIcon[0].el === el) selected = true;
      }
      const grp = el.closest('[role="group"], [role="radiogroup"], [role="tablist"], mat-button-toggle-group');
      const at = sw ? plmCentre(sw) : c;
      groups.push({ title: t, pop: pi, grp: grp ? [...pop.querySelectorAll('[role="group"], [role="radiogroup"], [role="tablist"], mat-button-toggle-group')].indexOf(grp) : -1, toggle, label, desc: lines[1] || "", selected, x: at.x, y: at.y });
    }
  });
  // Runs of entries under the same heading (and in the same widget) are one group.
  const out = [];
  for (const g of groups) {
    const last = out[out.length - 1];
    if (last && last.title === g.title && last.pop === g.pop && last.grp === g.grp && last.toggle === g.toggle) last.options.push(g);
    else out.push({ title: g.title, pop: g.pop, grp: g.grp, toggle: g.toggle, options: [g] });
  }
  return { open: popups.length > 0, groups: out, subs };
};
