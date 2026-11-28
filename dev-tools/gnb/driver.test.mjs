// Runs the page script (src-tauri/src/notebook_page.js) against saved copies of the Gemini
// Notebook page, so a Google redesign shows up as a failing test instead of a broken pane.
//
//   cd dev-tools/gnb && npm test
//
// The saved pages live in src-tauri/tests/gnb/*.html (capture.mjs makes them; see README.md).
// A page that is not saved yet is skipped.
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { JSDOM } from "jsdom";

const here = dirname(fileURLToPath(import.meta.url));
const script = readFileSync(join(here, "../../src-tauri/src/notebook_page.js"), "utf8");
const fixtures = join(here, "../../src-tauri/tests/gnb");

/** The page script's functions over one saved page. jsdom has no layout, so every box is 100 x 30. */
function driver(name, url = "https://notebook.google.com/notebook/abc-123?authuser=2") {
  const file = join(fixtures, `${name}.html`);
  if (!existsSync(file)) return null;
  const dom = new JSDOM(readFileSync(file, "utf8"), { url, runScripts: "outside-only", pretendToBeVisual: true });
  const w = dom.window;
  w.Element.prototype.getBoundingClientRect = function () {
    return { x: 10, y: 100, width: 100, height: 30, top: 100, left: 10, right: 110, bottom: 130, toJSON() {} };
  };
  w.Element.prototype.scrollIntoView = () => {};
  return w.eval(`(${script}\n)`);
}

const needs = (name, fn) =>
  test(`${name}`, { skip: !existsSync(join(fixtures, `${name.split(":")[0]}.html`)) && "no saved page yet" }, () => fn(driver(name.split(":")[0])));

needs("list: the notebook list has no notebook open", (d) => {
  const s = d.state();
  assert.equal(s.id, null);
});

needs("chat: a notebook with its chat box", (d) => {
  const s = d.state();
  assert.ok(s.id, "a notebook id");
  assert.equal(d.composer().ok, true, "the message box and its send button");
  assert.ok(["sources", "chat", "studio", null].includes(s.tab));
});

needs("sources: the Add sources dialog", (d) => {
  assert.equal(d.addSources().ok, true);
  assert.equal(d.catchUpload().ok, true, "the Upload files button");
});

needs("studio: the Studio tiles and a finished overview", (d) => {
  assert.equal(d.audioTile().ok, true);
  const items = d.audioItems();
  assert.ok(items.length >= 1, "an audio overview is listed");
  assert.equal(items[0].ready, true);
  assert.ok(items[0].title.length > 0);
});

needs("customize: the Customize Audio Overview dialog", (d) => {
  const o = d.audioOptions();
  assert.equal(o.ok, true);
  assert.ok(o.groups.length >= 3, "format, length and a dropdown at least");
  assert.ok(o.groups.some((g) => g.kind === "radio"));
  assert.equal(d.focusAndGenerate("").ok, true, "the Generate button");
});

needs("menu: an open source or overview menu", (d) => {
  assert.ok(d.menuDelete().ok || d.menuDownload().ok, "a Delete or Download item");
});
