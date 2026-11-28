// usage: node nb.mjs <port> "<js expression>" | shot <file>
import { writeFileSync } from "node:fs";
const [port, expr, out] = process.argv.slice(2);
const t = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((x) => x.type === "page");
const ws = new WebSocket(t.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r, { once: true }));
let id = 0; const w = new Map();
ws.addEventListener("message", (e) => { const m = JSON.parse(e.data); if (m.id && w.has(m.id)) w.get(m.id)(m); });
const cdp = (method, params = {}) => new Promise((r) => { const n = ++id; w.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });
if (expr === "hover") { const [x,y]=out.split(",").map(Number); await cdp("Input.dispatchMouseEvent",{type:"mouseMoved",x,y}); console.log("hovered"); } else if (expr === "click") {
  const [x, y] = out.split(",").map(Number);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"])
    await cdp("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
  console.log("clicked");
} else if (expr === "shot") {
  const s = await cdp("Page.captureScreenshot", { format: "png" });
  writeFileSync(out, Buffer.from(s.result.data, "base64")); console.log("saved");
} else {
  const r = await cdp("Runtime.evaluate", { expression: `(async()=>(${expr}))()`, awaitPromise: true, returnByValue: true });
  console.log(JSON.stringify(r.result?.result?.value ?? r.result, null, 1));
}
ws.close();
