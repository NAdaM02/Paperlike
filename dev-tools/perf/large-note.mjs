// Front-end profile of the editor on a heavy note.
//
//   1. cargo test --lib --release large_note_times -- --ignored --nocapture   (writes %TEMP%\paperlike-perf\large.note)
//   2. Start the app with the DevTools port open:
//        $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9333"; npm run tauri dev
//   3. node dev-tools/perf/large-note.mjs ipc      time the calls the editor makes to open and save it
//   4. Open large.note in the app, then:
//      node dev-tools/perf/large-note.mjs frames 10   pan and zoom for 10 s meanwhile; prints frame times
//
// Drawing on a paged note:
//   1. cd src-tauri; cargo test --lib paged_perf_note -- --ignored --nocapture   (writes %TEMP%\paperlike-perf\paged.notp)
//   2. node dev-tools/perf/large-note.mjs open          opens paged.notp in the running app (or: open <path>)
//   3. node dev-tools/perf/large-note.mjs draw 60       writes 60 strokes with the Pen; add "pen" to use pen input
//      Prints frame times while writing, the work each pointer event and each stroke's commit
//      cost, and long tasks. The strokes stay in the note: open a fresh copy for each build compared.
//   4. node dev-tools/perf/large-note.mjs wheel 120     scrolls and Ctrl+wheel zooms; prints frame times
//
// To compare builds, run one app and swap the Vite server behind it (`npx vite --port 1420` in each
// checkout, then reload). The app is target\debug\paperlike-app.exe; target\debug\paperlike.exe is the
// command line tool, and starting that one with no arguments makes it start itself again in a loop.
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
} else if (mode === "open") {
  const target = process.argv[3] || join(tmpdir(), "paperlike-perf", "paged.notp");
  await ev(`window.__TAURI_INTERNALS__.invoke("plugin:event|emit", { event: "open-file", payload: ["paperlike", ${JSON.stringify(target)}] })`);
  console.log("asked the app to open " + target);
} else if (mode === "draw") {
  const strokes = Number(process.argv[3] || 60);
  const pen = process.argv.includes("pen");
  const cdp = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const n = ++id;
      waiting.set(n, (m) => (m.error ? reject(new Error(JSON.stringify(m.error))) : resolve(m.result)));
      ws.send(JSON.stringify({ id: n, method, params }));
    });
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  // Pen tool by its shortcut; the canvas must not be typing into a text box.
  await ev(`(document.activeElement && document.activeElement.blur && document.activeElement.blur(), true)`);
  for (const type of ["keyDown", "keyUp"]) {
    await cdp("Input.dispatchKeyEvent", { type, key: "p", code: "KeyP", windowsVirtualKeyCode: 80, ...(type === "keyDown" ? { text: "p" } : {}) });
  }
  await sleep(300);
  const area = await ev(`(() => {
    const wrap = document.querySelector(".canvas-wrap");
    if (!wrap) return null;
    const w = wrap.getBoundingClientRect();
    const sheet = [...document.querySelectorAll(".paged-sheet")]
      .map((s) => s.getBoundingClientRect())
      .find((r) => r.bottom > w.top + 150 && r.top < w.bottom - 150);
    const r = sheet ?? w;
    const left = Math.max(r.left, w.left) + 40, top = Math.max(r.top, w.top) + 60;
    const right = Math.min(r.right, w.right) - 40, bottom = Math.min(r.bottom, w.bottom) - 40;
    const tool = document.querySelector(".draw-ribbon .btn.active")?.title ?? null;
    return { left, top, right, bottom, tool, paged: !!sheet };
  })()`);
  if (!area) throw new Error("no open note (.canvas-wrap) in the app");
  if (!/^Pen/.test(area.tool ?? "")) throw new Error("the Pen tool did not turn on (active: " + area.tool + ")");
  await ev(`(() => {
    const p = (window.__plPerf = { frames: [], moves: [], downs: [], ups: [], frameAfterUp: [], long: [], last: performance.now(), on: true });
    const tick = (t) => { p.frames.push(t - p.last); p.last = t; if (p.on) requestAnimationFrame(tick); };
    requestAnimationFrame(tick);
    try { p.obs = new PerformanceObserver((l) => l.getEntries().forEach((e) => p.long.push(e.duration))); p.obs.observe({ entryTypes: ["longtask"] }); } catch {}
    let t0 = 0;
    const start = () => (t0 = performance.now());
    window.addEventListener("pointermove", start, true);
    window.addEventListener("pointerup", start, true);
    window.addEventListener("pointerdown", start, true);
    window.addEventListener("pointermove", () => p.moves.push(performance.now() - t0));
    // The canvas stops pen-downs from bubbling, so the work is timed to the end of the task.
    window.addEventListener("pointerdown", () => { const t = t0; setTimeout(() => p.downs.push(performance.now() - t), 0); }, true);
    window.addEventListener("pointerup", () => {
      const tUp = t0;
      p.ups.push(performance.now() - tUp);
      requestAnimationFrame(() => p.frameAfterUp.push(performance.now() - tUp));
    });
    return true;
  })()`);
  const width = area.right - area.left;
  const perRow = Math.max(1, Math.floor(width / 60));
  const pointer = pen ? { pointerType: "pen", force: 0.5 } : {};
  const profile = process.argv.includes("profile");
  if (profile) {
    await cdp("Profiler.enable");
    await cdp("Profiler.setSamplingInterval", { interval: 100 });
    await cdp("Profiler.start");
  }
  for (let s = 0; s < strokes; s++) {
    const x0 = area.left + (s % perRow) * 60;
    const y0 = area.top + (Math.floor(s / perRow) * 50) % Math.max(50, area.bottom - area.top - 30);
    await cdp("Input.dispatchMouseEvent", { type: "mousePressed", x: x0, y: y0, button: "left", buttons: 1, clickCount: 1, ...pointer });
    for (let k = 1; k <= 30; k++) {
      await cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x: x0 + k * 1.5, y: y0 + Math.sin(k / 2.5) * 12, button: "left", buttons: 1, ...pointer });
      await sleep(4);
    }
    await cdp("Input.dispatchMouseEvent", { type: "mouseReleased", x: x0 + 45, y: y0 + Math.sin(12) * 12, button: "left", buttons: 0, clickCount: 1, ...pointer });
    await sleep(80);
  }
  await sleep(400);
  if (profile) {
    // Saved for DevTools (Performance → load profile); the busiest functions are printed too.
    const { profile: prof } = await cdp("Profiler.stop");
    const { writeFileSync } = await import("node:fs");
    const file = join(tmpdir(), "paperlike-perf", "draw.cpuprofile");
    writeFileSync(file, JSON.stringify(prof));
    const dt = new Map();
    for (let i = 0; i < prof.samples.length; i++) dt.set(prof.samples[i], (dt.get(prof.samples[i]) ?? 0) + (prof.timeDeltas[i] ?? 0) / 1000);
    const byId = new Map(prof.nodes.map((n) => [n.id, n]));
    const label = (n) => `${n.callFrame.functionName || "(anonymous)"} ${n.callFrame.url.split("/").pop()}:${n.callFrame.lineNumber + 1}`;
    const inclusive = (n) => {
      let t = dt.get(n.id) ?? 0;
      for (const c of n.children ?? []) t += inclusive(byId.get(c));
      n.incl = t;
      return t;
    };
    inclusive(prof.nodes[0]);
    const self = new Map();
    for (const n of prof.nodes) self.set(label(n), (self.get(label(n)) ?? 0) + (dt.get(n.id) ?? 0));
    // Inclusive time per function, counted once per call stack (not again for recursion).
    const total = new Map();
    const walk = (n, seen) => {
      const k = label(n);
      const add = !seen.has(k);
      if (add) total.set(k, (total.get(k) ?? 0) + n.incl);
      const next = add ? new Set([...seen, k]) : seen;
      for (const c of n.children ?? []) walk(byId.get(c), next);
    };
    walk(prof.nodes[0], new Set());
    const top = (m, n, skip) =>
      [...m].filter(([k]) => !skip.test(k)).sort((a, b) => b[1] - a[1]).slice(0, n).map(([k, v]) => `${v.toFixed(1).padStart(8)} ms  ${k}`);
    console.log(`profile: ${file}`);
    console.log("self time:\n" + top(self, 25, /^\((idle|program|root|garbage collector)\)/).join("\n"));
    console.log("total time:\n" + top(total, 40, /^\((idle|program|root)\)/).join("\n"));
  }
  const out = await ev(`(() => {
    const p = window.__plPerf;
    p.on = false;
    p.obs?.disconnect();
    const stat = (xs) => {
      const a = [...xs].sort((x, y) => x - y);
      const q = (f) => (a.length ? Math.round(a[Math.min(a.length - 1, Math.floor(a.length * f))] * 10) / 10 : null);
      return { n: a.length, p50: q(0.5), p95: q(0.95), max: q(1) };
    };
    return {
      framesMs: stat(p.frames.slice(1)),
      pointerMoveMs: stat(p.moves),
      penDownToIdleMs: stat(p.downs),
      strokeCommitMs: stat(p.ups),
      upToNextFrameMs: stat(p.frameAfterUp),
      longTasks: p.long.length,
      longTaskMsTotal: Math.round(p.long.reduce((a, b) => a + b, 0)),
      objects: document.querySelectorAll(".draw-obj").length,
    };
  })()`);
  console.log(JSON.stringify({ strokes, input: pen ? "pen" : "mouse", paged: area.paged, ...out }, null, 1));
} else if (mode === "wheel") {
  // Scroll down and back, then Ctrl+wheel zoom in and out, over the middle of the canvas.
  const steps = Number(process.argv[3] || 120);
  const cdp = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const n = ++id;
      waiting.set(n, (m) => (m.error ? reject(new Error(JSON.stringify(m.error))) : resolve(m.result)));
      ws.send(JSON.stringify({ id: n, method, params }));
    });
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const mid = await ev(`(() => { const r = document.querySelector(".canvas-wrap")?.getBoundingClientRect(); return r ? { x: r.left + r.width / 2, y: r.top + r.height / 2 } : null; })()`);
  if (!mid) throw new Error("no open note (.canvas-wrap) in the app");
  await ev(`(() => {
    const p = (window.__plPerf = { frames: [], long: [], last: performance.now(), on: true });
    const tick = (t) => { p.frames.push(t - p.last); p.last = t; if (p.on) requestAnimationFrame(tick); };
    requestAnimationFrame(tick);
    try { p.obs = new PerformanceObserver((l) => l.getEntries().forEach((e) => p.long.push(e.duration))); p.obs.observe({ entryTypes: ["longtask"] }); } catch {}
    return true;
  })()`);
  const wheel = (deltaY, modifiers = 0) => cdp("Input.dispatchMouseEvent", { type: "mouseWheel", x: mid.x, y: mid.y, deltaX: 0, deltaY, modifiers });
  for (let i = 0; i < steps; i++) { await wheel(i < steps / 2 ? 60 : -60); await sleep(8); }
  for (let i = 0; i < steps; i++) { await wheel(i < steps / 2 ? -40 : 40, 2); await sleep(8); }
  await sleep(400);
  const out = await ev(`(() => {
    const p = window.__plPerf;
    p.on = false;
    p.obs?.disconnect();
    const a = p.frames.slice(1).sort((x, y) => x - y);
    const q = (f) => Math.round(a[Math.min(a.length - 1, Math.floor(a.length * f))] * 10) / 10;
    return { frames: a.length, p50: q(0.5), p95: q(0.95), p99: q(0.99), max: q(1), over16ms: a.filter((x) => x > 16.7).length, longTasks: p.long.length, longTaskMsTotal: Math.round(p.long.reduce((s, x) => s + x, 0)) };
  })()`);
  console.log(JSON.stringify({ wheelSteps: steps * 2, ...out }));
} else {
  console.log("usage: node large-note.mjs ipc | frames [seconds] | open [path] | draw [strokes] [pen] | wheel [steps]");
}
ws.close();
