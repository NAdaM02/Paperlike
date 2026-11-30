// Front-end profile of the editor on a heavy note.
//
//   1. cargo test --lib --release large_note_times -- --ignored --nocapture   (writes %TEMP%\paperlike-perf\large.note)
//   2. Start the app with the DevTools port open:
//        $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9333"; npm run tauri dev
//   3. node dev-tools/perf/large-note.mjs ipc      time the calls the editor makes to open and save it
//   4. Open large.note in the app, then:
//      node dev-tools/perf/large-note.mjs frames 10   pan and zoom for 10 s meanwhile; prints frame times
//
// The numbers go into specs/editor.md ("Measured").
import { tmpdir } from "node:os";
import { join } from "node:path";

const port = process.env.PL_PORT || 9333;
const note = join(tmpdir(), "paperlike-perf", "large.note");
const [mode, secs = "10"] = process.argv.slice(2);

const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
const page = targets.find((t) => t.type === "page" && /localhost:1420|tauri\.localhost/.test(t.url));
if (!page) throw new Error("no Paperlike page on port " + port);
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r, { once: true }));
let id = 0;
const waiting = new Map();
ws.addEventListener("message", (e) => {
  const m = JSON.parse(e.data);
  if (m.id && waiting.has(m.id)) waiting.get(m.id)(m);
});
const ev = (expression) =>
  new Promise((resolve, reject) => {
    const n = ++id;
    waiting.set(n, (m) => (m.result?.exceptionDetails ? reject(new Error(JSON.stringify(m.result.exceptionDetails).slice(0, 400))) : resolve(m.result?.result?.value)));
    ws.send(JSON.stringify({ id: n, method: "Runtime.evaluate", params: { expression: `(async () => (${expression}))()`, awaitPromise: true, returnByValue: true } }));
  });

if (mode === "ipc") {
  const out = await ev(`(async () => {
    const inv = window.__TAURI_INTERNALS__.invoke;
    const t0 = performance.now();
    const n = await inv("load_note", { path: ${JSON.stringify(note)} });
    const t1 = performance.now();
    return { loadMs: Math.round(t1 - t0), objects: n.doc.canvas.objects.length, mediaFiles: Object.keys(n.media).length, jsonKB: Math.round(JSON.stringify(n).length / 1024) };
  })()`);
  console.log(JSON.stringify(out, null, 1));
} else if (mode === "frames") {
  const out = await ev(`new Promise((resolve) => {
    const deltas = [];
    let last = performance.now();
    let longTasks = 0;
    try { new PerformanceObserver((l) => (longTasks += l.getEntries().length)).observe({ entryTypes: ["longtask"] }); } catch {}
    const end = last + ${Number(secs) * 1000};
    const tick = (t) => {
      deltas.push(t - last);
      last = t;
      if (t < end) requestAnimationFrame(tick);
      else {
        deltas.sort((a, b) => a - b);
        const q = (p) => Math.round(deltas[Math.floor(deltas.length * p)] * 10) / 10;
        resolve({ frames: deltas.length, fps: Math.round(deltas.length / ${Number(secs)}), p50ms: q(0.5), p95ms: q(0.95), worstMs: Math.round(deltas[deltas.length - 1]), longTasks, heapMB: performance.memory ? Math.round(performance.memory.usedJSHeapSize / 1e6) : null });
      }
    };
    requestAnimationFrame(tick);
  })`);
  console.log(JSON.stringify(out, null, 1));
} else {
  console.log("usage: node large-note.mjs ipc | frames [seconds]");
}
ws.close();
