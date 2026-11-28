// Saves the Gemini Notebook page the pane shows as a test page for driver.test.mjs.
//
//   node dev-tools/gnb/capture.mjs <name> [port]
//
// Put the pane in the state first, then capture it. The names the tests look for:
//   list       the notebook list (before opening a notebook)
//   chat       a notebook on the Chat tab
//   sources    the Add sources dialog open (Sources tab)
//   studio     the Studio tab with a finished Audio Overview listed
//   customize  the Customize Audio Overview dialog open
//   menu       the "more" menu of a source or an overview open
// Scripts are removed and text that looks like an address or an email is blanked, so nothing personal is saved.
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const [name, portArg] = process.argv.slice(2);
if (!name) throw new Error("usage: node capture.mjs <name> [port]");
const port = portArg || (await import("node:child_process")).execFileSync("powershell", ["-NoProfile", "-File", join(dirname(fileURLToPath(import.meta.url)), "port.ps1")]).toString().trim();
const target = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === "page");
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r, { once: true }));
ws.send(JSON.stringify({
  id: 1,
  method: "Runtime.evaluate",
  params: {
    returnByValue: true,
    expression: `(() => {
      const root = document.documentElement.cloneNode(true);
      root.querySelectorAll("script, style, link, noscript, iframe, img, svg").forEach((e) => e.remove());
      const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
      let n;
      while ((n = walk.nextNode())) n.data = n.data.replace(/[\\w.+-]+@[\\w-]+\\.[\\w.]+/g, "user@example.com");
      root.querySelectorAll("[aria-label], [title], a[href]").forEach((e) => {
        for (const a of ["aria-label", "title", "href"]) if (e.hasAttribute(a)) e.setAttribute(a, e.getAttribute(a).replace(/[\\w.+-]+@[\\w-]+\\.[\\w.]+/g, "user@example.com"));
      });
      root.querySelectorAll("[jslog]").forEach((e) => e.removeAttribute("jslog"));
      return "<!doctype html>" + root.outerHTML;
    })()`,
  },
}));
const html = await new Promise((resolve) =>
  ws.addEventListener("message", (e) => {
    const m = JSON.parse(e.data);
    if (m.id === 1) resolve(m.result.result.value);
  }),
);
const dir = join(dirname(fileURLToPath(import.meta.url)), "../../src-tauri/tests/gnb");
mkdirSync(dir, { recursive: true });
writeFileSync(join(dir, `${name}.html`), html);
console.log(`saved ${name}.html (${Math.round(html.length / 1024)} KB)`);
ws.close();
