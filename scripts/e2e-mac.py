#!/usr/bin/env python3
"""End-to-end check of the macOS app, driven through the test hook in src-tauri/src/e2e.rs.

Build the test variant first (the hook is not in a normal build):

    npm run tauri build -- --bundles app --features e2e

Then run:

    python3 scripts/e2e-mac.py [--app path/to/Paperlike.app] [--out DIR]

Keys and mouse drags are real NSEvents posted into the app, so they take the path a
keyboard or trackpad takes. Pinch and file drops are DOM/Tauri events (macOS has no
public way to synthesise a magnify gesture or a Finder drag). In full screen, macOS only
shows its title bar for a hand on the mouse, so the script fades it in the way macOS does. Notebooks are created in a
temporary folder; screenshots of the window and exported PDFs land in --out.

The app's settings and Home live in ~/Library/Application Support/Paperlike. The script
backs that folder up first and puts it back at the end.
"""

from __future__ import annotations

import argparse
import functools
import http.server
import json
import os
import plistlib
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
APP_SUPPORT = Path.home() / "Library" / "Application Support" / "Paperlike"
PORT_FILE = Path(tempfile.gettempdir()) / "paperlike-e2e.port"

# macOS virtual key codes (US layout positions).
KEY = {"a": 0, "s": 1, "z": 6, "n": 45, "p": 35, "0": 29, "q": 12, "w": 13, "y": 16, "[": 33, "h": 4, "k": 40, "esc": 53, "c": 8, "v": 9, "m": 46, "f": 3}

results: list[tuple[str, bool, str]] = []


def check(name: str, ok: bool, detail: str = "") -> bool:
    results.append((name, bool(ok), detail))
    print(f"{'PASS' if ok else 'FAIL'}  {name}{'  — ' + detail if detail else ''}", flush=True)
    return bool(ok)


class App:
    def __init__(self, timeout: float = 60):
        deadline = time.time() + timeout
        while time.time() < deadline:
            if PORT_FILE.exists():
                port, token = PORT_FILE.read_text().split()
                try:
                    self.sock = socket.create_connection(("127.0.0.1", int(port)), timeout=130)
                    self.token = token
                    self.reader = self.sock.makefile("r")
                    return
                except OSError:
                    pass
            time.sleep(0.25)
        raise RuntimeError("the app's test hook never came up (built without --features e2e?)")

    def _ask(self, req: dict):
        req["token"] = self.token
        self.sock.sendall((json.dumps(req) + "\n").encode())
        reply = json.loads(self.reader.readline())
        if not reply["ok"]:
            raise RuntimeError(reply["error"])
        return reply["value"]

    def js(self, body: str, view: str | None = None):
        """Run an async function body in the page (or in the child webview `view`); it should
        return JSON.stringify(...)."""
        req = {"js": body}
        if view:
            req["view"] = view
        raw = self._ask(req)
        try:
            return json.loads(raw)
        except (TypeError, ValueError):
            return raw

    def invoke(self, cmd: str, args: dict | None = None):
        return self.js(f"return JSON.stringify(await window.__TAURI_INTERNALS__.invoke({json.dumps(cmd)}, {json.dumps(args or {})}));")

    def snap(self, path: Path):
        self._ask({"snap": str(path)})

    def key(self, ch: str, *mods: str):
        self._ask({"key": {"code": KEY[ch], "chars": "\x1b" if ch == "esc" else ch, "mods": list(mods)}})
        time.sleep(0.4)

    def drag(self, points: list[tuple[float, float]]):
        steps = [{"type": "down", "x": points[0][0], "y": points[0][1]}]
        steps += [{"type": "drag", "x": x, "y": y} for x, y in points[1:]]
        steps.append({"type": "up", "x": points[-1][0], "y": points[-1][1]})
        self._ask({"mouse": steps})
        time.sleep(0.5)

    def click(self, x: float, y: float):
        self.drag([(x, y)])

    def window(self) -> dict:
        return json.loads(self._ask({"window": True}))

    def front(self) -> dict:
        """Make Paperlike the active app: macOS only delivers key presses to the active app."""
        state = {}
        for _ in range(20):
            state = json.loads(self._ask({"activate": True}))
            if state.get("active") and state.get("focused"):
                break
            time.sleep(0.25)
        time.sleep(0.3)
        return state

    def center(self, selector: str):
        r = self.js(
            f"const e = document.querySelector({json.dumps(selector)}); if (!e) return 'null';"
            "const r = e.getBoundingClientRect(); return JSON.stringify([r.x + r.width / 2, r.y + r.height / 2, r.width, r.height]);"
        )
        return r

    def wait(self, cond_js: str, timeout: float = 20) -> bool:
        deadline = time.time() + timeout
        while time.time() < deadline:
            try:
                if self.js(f"return JSON.stringify(!!({cond_js}));") is True:
                    return True
            except RuntimeError:
                pass
            time.sleep(0.25)
        return False


def make_pdf(path: Path):
    """Two Letter pages. Page 1: red bar along the top, blue square bottom left, big text."""
    pages = [
        "1 0 0 rg 0 742 612 50 re f 0 0 1 rg 40 40 120 120 re f "
        "0 0 0 rg BT /F1 48 Tf 60 600 Td (PAPERLIKE TOP) Tj ET "
        "BT /F1 14 Tf 60 560 Td (Small text must stay sharp in the export: 0123456789) Tj ET",
        "0 0.6 0 rg 0 742 612 50 re f 0 0 0 rg BT /F1 48 Tf 60 600 Td (PAGE TWO) Tj ET",
    ]
    objs = ["<< /Type /Catalog /Pages 2 0 R >>", None, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"]
    kids = []
    for content in pages:
        page_no = len(objs) + 1
        kids.append(f"{page_no} 0 R")
        objs.append(f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {page_no + 1} 0 R >>")
        objs.append(f"<< /Length {len(content)} >>\nstream\n{content}\nendstream")
    objs[1] = f"<< /Type /Pages /Kids [{' '.join(kids)}] /Count {len(pages)} >>"
    out, offsets = "%PDF-1.4\n", []
    for i, body in enumerate(objs):
        offsets.append(len(out))
        out += f"{i + 1} 0 obj\n{body}\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n" + "".join(f"{o:010} 00000 n \n" for o in offsets)
    out += f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    path.write_bytes(out.encode("latin-1"))


SWIFT_RENDER = r"""
import PDFKit
import AppKit
let args = CommandLine.arguments
guard let doc = PDFDocument(url: URL(fileURLWithPath: args[1])) else { print("{\"error\":\"unreadable\"}"); exit(1) }
var pages: [[String: Any]] = []
for i in 0..<doc.pageCount {
  let page = doc.page(at: i)!
  let box = page.bounds(for: .mediaBox)
  let scale: CGFloat = 2
  let w = Int(box.width * scale), h = Int(box.height * scale)
  let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: h, bitsPerSample: 8,
    samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
  NSGraphicsContext.saveGraphicsState()
  let ctx = NSGraphicsContext(bitmapImageRep: rep)!
  NSGraphicsContext.current = ctx
  ctx.cgContext.setFillColor(NSColor.white.cgColor); ctx.cgContext.fill(CGRect(x: 0, y: 0, width: w, height: h))
  ctx.cgContext.scaleBy(x: scale, y: scale)
  page.draw(with: .mediaBox, to: ctx.cgContext)
  NSGraphicsContext.restoreGraphicsState()
  let png = rep.representation(using: .png, properties: [:])!
  let out = "\(args[2])-p\(i + 1).png"
  try! png.write(to: URL(fileURLWithPath: out))
  // Mean row (0 = top) of strongly red and strongly blue pixels: the page's orientation.
  var red = (0.0, 0), blue = (0.0, 0)
  for y in stride(from: 0, to: h, by: 2) { for x in stride(from: 0, to: w, by: 2) {
    guard let c = rep.colorAt(x: x, y: y) else { continue }
    if c.redComponent > 0.8 && c.greenComponent < 0.3 && c.blueComponent < 0.3 { red.0 += Double(y); red.1 += 1 }
    if c.blueComponent > 0.8 && c.redComponent < 0.3 && c.greenComponent < 0.3 { blue.0 += Double(y); blue.1 += 1 }
  }}
  pages.append(["png": out, "height": h, "redRow": red.1 > 0 ? red.0 / Double(red.1) : -1,
    "blueRow": blue.1 > 0 ? blue.0 / Double(blue.1) : -1, "redCount": red.1, "blueCount": blue.1])
}
let data = try! JSONSerialization.data(withJSONObject: ["pages": pages])
print(String(data: data, encoding: .utf8)!)
"""


def render_pdf(pdf: Path, prefix: Path) -> dict:
    swift = prefix.parent / "render.swift"
    swift.write_text(SWIFT_RENDER)
    out = subprocess.run(["xcrun", "swift", str(swift), str(pdf), str(prefix)], capture_output=True, text=True, timeout=300)
    if out.returncode != 0:
        raise RuntimeError(out.stderr[-2000:])
    return json.loads(out.stdout.strip().splitlines()[-1])


def executable(app_path: Path) -> Path:
    info = plistlib.loads((app_path / "Contents" / "Info.plist").read_bytes())
    return app_path / "Contents" / "MacOS" / info["CFBundleExecutable"]


def quit_app(app_path: Path):
    subprocess.run(["pkill", "-f", str(executable(app_path))], check=False)
    for _ in range(40):
        if not running(app_path):
            break
        time.sleep(0.25)
    # A headless Chrome kept warm for export outlives a killed app.
    subprocess.run(["pkill", "-f", "Paperlike/cache/render/profile"], check=False)


def running(app_path: Path) -> bool:
    return subprocess.run(["pgrep", "-f", str(executable(app_path))], capture_output=True).returncode == 0


def launch(app_path: Path, *files: Path) -> App:
    PORT_FILE.unlink(missing_ok=True)
    subprocess.run(["open", "-a", str(app_path), *map(str, files)], check=True)
    return App()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--app", default=str(ROOT / "src-tauri/target/release/bundle/macos/Paperlike.app"))
    ap.add_argument("--out", default=str(Path(tempfile.gettempdir()) / "paperlike-e2e-out"))
    opts = ap.parse_args()
    app_path = Path(opts.app).resolve()
    out = Path(opts.out)
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    work = Path(tempfile.mkdtemp(prefix="paperlike-e2e-"))
    backup = None
    if APP_SUPPORT.exists():
        backup = work / "app-support-backup"
        shutil.copytree(APP_SUPPORT, backup)
    docs_existed = (Path.home() / "Documents" / "Paperlike").exists()
    caches = Path.home() / "Library" / "Caches" / "Paperlike"
    caches_existed = caches.exists()
    agent = Path.home() / "Library/LaunchAgents/Paperlike.plist"
    agent_existed = agent.exists()

    quit_app(app_path)
    # Launch Services must know this build, so .note files and `open` find it.
    subprocess.run(["/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister", "-f", str(app_path)], check=False)
    try:
        run(app_path, out, work, agent)
    finally:
        quit_app(app_path)
        shutil.rmtree(APP_SUPPORT, ignore_errors=True)
        if backup:
            shutil.copytree(backup, APP_SUPPORT)
        if not docs_existed:
            shutil.rmtree(Path.home() / "Documents" / "Paperlike", ignore_errors=True)
        if not caches_existed:
            shutil.rmtree(caches, ignore_errors=True)
        if not agent_existed:
            agent.unlink(missing_ok=True)
        shutil.rmtree(work, ignore_errors=True)
        PORT_FILE.unlink(missing_ok=True)
    failed = [r for r in results if not r[1]]
    print(f"\n{len(results) - len(failed)} passed, {len(failed)} failed. Screenshots and exports: {out}")
    sys.exit(1 if failed else 0)


def run(app_path: Path, out: Path, work: Path, agent: Path):
    # ── 1. Starts, shows Home, app data in Application Support ──────────────────────
    app = launch(app_path)
    check("app starts and its test hook answers", True)
    check("Home renders", app.wait("document.querySelector('.home-topbar')", 30))
    time.sleep(1.5)
    app.snap(out / "01-home.png")
    check("app data folder is ~/Library/Application Support/Paperlike", APP_SUPPORT.is_dir(), str(APP_SUPPORT))
    platform = app.js("return JSON.stringify(navigator.platform);")
    check("WebKit reports a Mac", str(platform).startswith("Mac"), str(platform))

    # ── 2. Create a notebook and open it from its Home tile with a real click ──────
    nb = app.invoke("create_notebook", {"parent": str(work), "name": "Mac Test"})
    check("create_notebook", Path(nb).is_dir() and (Path(nb) / ".notebook_data").is_file(), nb)
    tiles = app.invoke("get_home_tiles")
    check("new notebook is on Home", any(t.get("path") == nb for t in tiles))
    app.js("location.reload(); return '1';")
    time.sleep(1)
    app = App()
    tile = None
    if app.wait(f"document.querySelector('.tile[data-path=\"{nb}\"]')", 20):
        time.sleep(0.8)
        tile = app.center(f".tile[data-path=\"{nb}\"]")
    if check("notebook tile shows on Home", isinstance(tile, list)):
        app.snap(out / "02-home-with-notebook.png")
        # A click on a window of an app that isn't in front only brings it forward.
        app.front()
        app.click(tile[0], tile[1])
    check("clicking the tile opens the notebook", app.wait("document.querySelector('.nb-shell') && !document.querySelector('.home-topbar')", 20))
    time.sleep(1)
    notes_before = app.invoke("open_notebook", {"path": nb})["notes"]

    # ── 3. ⌘N makes a new note ────────────────────────────────────────────────────
    app.key("n", "cmd")
    time.sleep(1.5)
    notes_after = app.invoke("open_notebook", {"path": nb})["notes"]
    check("⌘N creates a note", len(notes_after) == len(notes_before) + 1, f"{len(notes_before)} → {len(notes_after)}")
    newest = max(notes_after, key=lambda n: n.get("modified", ""))["path"] if notes_after else None
    app.snap(out / "03-new-note.png")

    def strokes(path: str) -> int:
        doc = app.invoke("load_note", {"path": path})["doc"]
        return sum(1 for o in doc["canvas"]["objects"] if o.get("type") == "drawing")

    def current_note() -> str:
        return app.js("return JSON.stringify(document.querySelector('[data-note-path]')?.getAttribute('data-note-path') ?? null);")

    # ── 4. Pen (P) + trackpad-style drag draws; ⌘S saves ───────────────────────────
    # A new note focuses its title. Leave it, put the pointer on the page, then pick the pen.
    app.key("esc")
    wrap = app.center(".canvas-wrap")
    cx, cy = wrap[0], wrap[1]
    app.js("document.activeElement?.blur?.(); return '1';")
    app.key("p")
    pts = [(cx - 150 + i * 6, cy + 40 * __import__("math").sin(i / 6)) for i in range(50)]
    app.drag(pts)
    app.key("s", "cmd")
    time.sleep(1)
    app.snap(out / "04-drawn.png")
    n1 = strokes(newest)
    check("mouse/trackpad drag draws a stroke, ⌘S saves it", n1 >= 1, f"{n1} drawing object(s) in {Path(newest).name}")

    # ── 5. ⌘Z / ⇧⌘Z ────────────────────────────────────────────────────────────────
    app.key("z", "cmd")
    app.key("s", "cmd")
    time.sleep(0.8)
    n2 = strokes(newest)
    check("⌘Z undoes the stroke", n2 == n1 - 1, f"{n1} → {n2}")
    app.key("z", "cmd", "shift")
    app.key("s", "cmd")
    time.sleep(0.8)
    n3 = strokes(newest)
    check("⇧⌘Z redoes it", n3 == n1, f"{n2} → {n3}")

    # ── 5b. ⌘A / ⌘C / ⌘V on canvas objects, ⌘M inserts math (menu items share these keys) ──
    def objects(path: str) -> int:
        return len(app.invoke("load_note", {"path": path})["doc"]["canvas"]["objects"])

    app.js("document.activeElement?.blur?.(); return '1';")
    if objects(newest) == 0:
        app.key("p")
        app.drag([(cx - 100 + i * 8, cy - 80) for i in range(25)])
        app.key("s", "cmd")
        time.sleep(0.8)
    o0 = objects(newest)
    app.key("a", "cmd")
    selected = app.js("return JSON.stringify(document.querySelectorAll('.sel-box, .selection-box, [data-selected=\"true\"], .obj.selected').length);")
    app.key("c", "cmd")
    app.key("v", "cmd")
    app.key("s", "cmd")
    time.sleep(1)
    o1 = objects(newest)
    check("⌘A then ⌘C, ⌘V duplicates the canvas objects", o1 == 2 * o0 and o0 > 0, f"{o0} → {o1} objects")
    app.key("z", "cmd")
    app.key("s", "cmd")
    time.sleep(0.8)
    check("⌘Z takes the paste back", objects(newest) == o0, f"{objects(newest)} objects")
    m0 = app.js("return JSON.stringify(document.querySelectorAll('.pl-math').length);")
    app.js("document.activeElement?.blur?.(); return '1';")
    app.key("m", "cmd")
    time.sleep(1)
    m1 = app.js("return JSON.stringify(document.querySelectorAll('.pl-math').length);")
    hint = app.js("return JSON.stringify(document.body.innerText.includes('Click into a text window first'));")
    win = app.window()
    check("⌘M reaches Insert math in a note instead of minimizing", (m1 > m0 or hint is True) and win["visible"] and not win.get("minimized"),
          f"math chips {m0} → {m1}, prompt shown={hint}, {win}")
    app.snap(out / "04b-math.png")
    app.key("esc")
    app.key("esc")
    app.js("document.activeElement?.blur?.(); return '1';")
    app.key("z", "cmd")
    app.key("s", "cmd")

    # ── 6. Pinch (WebKit gesture events), ⌘0, ⌘+wheel ──────────────────────────────
    zoom = "document.querySelector('.zoom-chip:not(.zoom-fit)')?.textContent ?? ''"
    z0 = app.js(f"return JSON.stringify({zoom});")
    app.js(
        "const el = document.querySelector('.canvas-wrap'); const r = el.getBoundingClientRect();"
        "const fire = (type, scale) => { const e = new Event(type, { bubbles: true, cancelable: true });"
        "  Object.assign(e, { scale, clientX: r.x + r.width / 2, clientY: r.y + r.height / 2 }); el.dispatchEvent(e); };"
        "fire('gesturestart', 1); for (let s = 1.1; s <= 2.001; s += 0.1) fire('gesturechange', s); fire('gestureend', 2);"
        "await new Promise(r => setTimeout(r, 400)); return '1';"
    )
    z1 = app.js(f"return JSON.stringify({zoom});")
    check("trackpad pinch zooms the canvas", z1 != z0 and z1.rstrip("%").isdigit() and int(z1.rstrip("%")) > int(z0.rstrip("%")), f"{z0} → {z1}")
    app.snap(out / "05-pinched.png")
    app.key("0", "cmd")
    time.sleep(0.6)
    z2 = app.js(f"return JSON.stringify({zoom});")
    check("⌘0 resets zoom to 100%", z2 == "100%", z2)
    app.js(
        "const el = document.querySelector('.canvas-wrap'); const r = el.getBoundingClientRect();"
        "for (let i = 0; i < 5; i++) el.dispatchEvent(new WheelEvent('wheel', { bubbles: true, cancelable: true, metaKey: true, deltaY: -100,"
        "  clientX: r.x + r.width / 2, clientY: r.y + r.height / 2 }));"
        "await new Promise(r => setTimeout(r, 400)); return '1';"
    )
    z3 = app.js(f"return JSON.stringify({zoom});")
    check("⌘+scroll zooms", z3 != "100%", z3)
    app.key("0", "cmd")

    # ── 6b. Full screen: macOS's title bar never covers the top bar ─────────────────
    full_screen(app, out)

    # ── 7. A PDF dropped on the page ──────────────────────────────────────────────
    pdf = work / "Lecture slides.pdf"
    make_pdf(pdf)
    # Drop where macOS (wry) reports it: in points, the same units as CSS pixels.
    wrap = app.center(".canvas-wrap")
    drop_x, drop_y = round(wrap[0] - wrap[2] / 4), round(wrap[1])
    app.js(
        "await window.__TAURI_INTERNALS__.invoke('plugin:event|emit', { event: 'tauri://drag-drop',"
        f" payload: {{ paths: [{json.dumps(str(pdf))}], position: {{ x: {drop_x}, y: {drop_y} }} }} }}); return '1';"
    )
    time.sleep(3)
    box = app.js("const p = document.querySelector('.pdf-obj')?.getBoundingClientRect();"
                 "return JSON.stringify(p ? [p.left, p.top, p.right, p.bottom] : null);")
    check("a dropped file lands where it was dropped (Retina coordinates)",
          isinstance(box, list) and box[0] - 2 <= drop_x <= box[2] + 2 and box[1] - 2 <= drop_y <= box[3] + 2,
          f"drop at ({drop_x}, {drop_y}), PDF at {[round(v) for v in box] if isinstance(box, list) else box}")
    app.key("s", "cmd")
    time.sleep(1.5)
    doc = app.invoke("load_note", {"path": newest})["doc"]
    pdfs = [o for o in doc["canvas"]["objects"] if o.get("type") == "pdf"]
    check("dropping a PDF places it on the page", len(pdfs) == 1 and pdfs[0].get("pages") == [1, 2],
          f"{len(pdfs)} PDF object(s), pages {pdfs[0].get('pages') if pdfs else None}")
    # The PDF's bytes load over plmedia:// (WebKit's custom protocol, which the CSP must allow).
    media_name = pdfs[0]["media"].removeprefix("media/") if pdfs else ""
    loaded = app.js(
        "try { const url = window.__TAURI_INTERNALS__.convertFileSrc(" + json.dumps(media_name) + ", 'plmedia');"
        " const r = await fetch(url, { headers: { Range: 'bytes=0-3' } });"
        " return JSON.stringify({ url, status: r.status, head: [...new Uint8Array(await r.arrayBuffer())] }); }"
        " catch (e) { return JSON.stringify({ error: String(e) }); }"
    )
    check("note media loads over plmedia:// (WebKit custom protocol, allowed by the CSP)",
          isinstance(loaded, dict) and loaded.get("status") in (200, 206) and loaded.get("head") == [37, 80, 68, 70],
          json.dumps(loaded)[:300])
    app.snap(out / "06-pdf-placed.png")

    # ── 8. Export to PDF: the embedded page comes through upright and sharp ───────
    dest = out / "export.pdf"
    app.invoke("export_note", {"args": {"notePath": newest, "dest": str(dest), "format": "pdf", "pageNumbers": True,
                                        "titleHeader": None, "exportDate": False, "geometryBlock": False}})
    check("export_note writes a PDF", dest.is_file() and dest.read_bytes()[:5] == b"%PDF-", f"{dest.stat().st_size if dest.exists() else 0} bytes")
    browser_installed = any(Path("/Applications", name).exists() for name in ("Google Chrome.app", "Microsoft Edge.app", "Chromium.app"))
    if browser_installed and dest.is_file():
        # Chromium's PDF writer (Skia) made the file, so the installed browser printed it.
        check("PDF export prints with the installed Chrome/Edge (headless)", b"Skia/PDF" in dest.read_bytes(), "marker Skia/PDF")
    if dest.is_file():
        info = render_pdf(dest, out / "export")
        pages = info["pages"]
        red_page = next((p for p in pages if p["redCount"] > 200 and p["blueCount"] > 200), None)
        check("exported embedded page is upright (red top bar above blue corner)",
              red_page is not None and red_page["redRow"] < red_page["blueRow"],
              json.dumps({k: (round(v) if isinstance(v, float) else v) for k, v in (red_page or {}).items() if k != "png"}))
        check("export has the drawing and both PDF pages", len(pages) >= 2, f"{len(pages)} page(s)")

    # ── 9. Markdown export too (no platform code, but cheap to cover) ─────────────
    md = out / "export.md"
    app.invoke("export_note", {"args": {"notePath": newest, "dest": str(md), "format": "md", "pageNumbers": False,
                                        "titleHeader": None, "exportDate": False, "geometryBlock": True}})
    check("Markdown export", md.is_file() and md.stat().st_size > 0)

    # ── 10. Blank note lands in ~/Documents/Paperlike ─────────────────────────────
    blank = app.invoke("create_blank_note")
    check("blank note goes to ~/Documents/Paperlike", str(blank).startswith(str(Path.home() / "Documents" / "Paperlike")) and Path(blank).is_file(), blank)
    # The folder may hold your own notes; leave only those.
    Path(blank).unlink(missing_ok=True)

    # ── 10b. Chat pane automation (WKWebView) against a stand-in chat page ────────
    chat_pane(app, out, newest)

    # ── 11. Notebook cover becomes the Finder folder icon (no stray desktop.ini) ──
    png = out / "01-home.png"
    import base64
    app.invoke("set_notebook_cover", {"path": nb, "imageB64": base64.b64encode(png.read_bytes()).decode()})
    has_icon = (Path(nb) / "Icon\r").exists()
    finfo = subprocess.run(["xattr", "-px", "com.apple.FinderInfo", nb], capture_output=True, text=True).stdout.split()
    custom = len(finfo) > 8 and int(finfo[8], 16) & 0x04 != 0  # kHasCustomIcon (0x0400, high byte)
    check("cover sets a Finder folder icon", has_icon and custom, f"Icon\\r={has_icon}, kHasCustomIcon={custom}")
    check("no desktop.ini written on macOS", not (Path(nb) / "desktop.ini").exists())

    # ── 12. Opening attachments: documents open, scripts are only revealed ────────
    textedit_was_running = subprocess.run(["pgrep", "-x", "TextEdit"], capture_output=True).returncode == 0
    readme = work / "readme.txt"
    readme.write_bytes(b"hello from a note\n")
    evil = work / "evil.command"
    evil.write_bytes(b"#!/bin/sh\ntouch /tmp/paperlike-evil\n")
    txt_key = app.invoke("media_import", {"path": str(readme)})["key"]
    how_txt = app.invoke("media_open", {"key": txt_key, "name": "readme.txt"})
    cmd_key = app.invoke("media_import", {"path": str(evil)})["key"]
    how_cmd = app.invoke("media_open", {"key": cmd_key, "name": "evil.command"})
    time.sleep(2)
    check("a .txt attachment opens in its app", how_txt.get("how") == "opened", json.dumps(how_txt))
    check("a .command attachment is revealed, never run", how_cmd.get("how") == "shown" and not Path("/tmp/paperlike-evil").exists(), json.dumps(how_cmd))
    if not textedit_was_running:  # only close what this test opened; no Apple events (they need a permission prompt)
        subprocess.run(["pkill", "-x", "TextEdit"], check=False)
    check("reveal_path (Finder)", app.invoke("reveal_path", {"path": str(pdf)}) is None)
    # An exported file opens in its default app (Finder's open, not explorer's).
    preview_was_running = subprocess.run(["pgrep", "-x", "Preview"], capture_output=True).returncode == 0
    check("open_exported opens an exported PDF in its app", app.invoke("open_exported", {"path": str(dest)}) is None)
    time.sleep(2)
    if not preview_was_running:  # close only the app this test opened
        subprocess.run(["pkill", "-x", "Preview"], check=False)

    # TextEdit and Finder came to the front; bring Paperlike back.
    time.sleep(2)
    app.front()

    # ── 13. Autostart writes and removes a LaunchAgent ─────────────────────────────
    app.invoke("plugin:autostart|enable")
    on = app.invoke("plugin:autostart|is_enabled")
    plist = plistlib.loads(agent.read_bytes()) if agent.exists() else {}
    args = plist.get("ProgramArguments", [])
    check("Open at login creates a LaunchAgent for this app", on is True and args and Path(args[0]).resolve() == executable(app_path).resolve(),
          f"{agent.name}: {args}")
    app.invoke("plugin:autostart|disable")
    check("turning it off removes the LaunchAgent", app.invoke("plugin:autostart|is_enabled") is False and not agent.exists())

    # ── 14. Tray setting, close to tray, reopen from the Dock ─────────────────────
    settings = app.invoke("get_settings")
    settings["tray"] = True
    app.invoke("save_settings", {"settings": settings})
    app.js("location.reload(); return '1';")  # the page reads settings when it loads
    time.sleep(1)
    app = App()
    app.wait("document.querySelector('.home-topbar')", 20)
    time.sleep(1)
    app.front()
    app.key("w", "cmd")  # Window → Close Window
    time.sleep(2.5)
    hidden = app.window()["visible"]
    check("with the tray on, ⌘W hides the window and Paperlike keeps running", running(app_path) and hidden is False, f"visible={hidden}")
    subprocess.run(["open", "-a", str(app_path)], check=True)  # what a Dock click sends: reopen
    time.sleep(2)
    shown = app.window()["visible"]
    check("clicking the Dock icon (reopen) shows the window again", shown is True, f"visible={shown}")

    # ── 15. A .note from Finder opens in the running app ──────────────────────────
    other = app.invoke("create_note", {"notebookPath": nb})["path"]
    other = app.invoke("rename_note", {"path": other, "newTitle": "Opened From Finder"})
    subprocess.run(["open", other], check=True)
    ok = app.wait("document.querySelector('.note-item.active')?.textContent?.includes('Opened From Finder')", 15)
    app.snap(out / "07-opened-from-finder.png")
    check("double-clicking a .note in Finder opens it in the running app", ok, Path(other).name)
    handler = subprocess.run(["osascript", "-l", "JavaScript", "-e",
        "ObjC.import('AppKit'); $.NSWorkspace.sharedWorkspace.URLForApplicationToOpenURL($.NSURL.fileURLWithPath("
        f"{json.dumps(other)})).path.js"], capture_output=True, text=True).stdout.strip()
    check(".note files belong to Paperlike in Launch Services", handler.endswith("Paperlike.app"), handler)

    # ── 16. ⌘Q goes through the window's close flow, which saves, then quits ──────
    settings = app.invoke("get_settings")
    settings["tray"] = False
    app.invoke("save_settings", {"settings": settings})
    app.js("location.reload(); return '1';")
    time.sleep(1)
    app = App()
    subprocess.run(["open", other], check=True)
    app.wait("document.querySelector('.note-item.active')?.textContent?.includes('Opened From Finder') && document.querySelector('.canvas-wrap')", 20)
    time.sleep(1)
    before_q = sum(1 for o in load_doc(other)["canvas"]["objects"] if o.get("type") == "drawing")
    wrap = app.center(".canvas-wrap")
    app.js("document.activeElement?.blur?.(); return '1';")
    app.key("p")
    app.drag([(wrap[0] - 120 + i * 8, wrap[1] - 60 + (i % 5) * 6) for i in range(25)])
    # Record what the close flow does, for the report if ⌘Q doesn't finish.
    app.js("""const inv = window.__TAURI_INTERNALS__.invoke; const t0 = performance.now(); window.__trace = [];
      const log = (s) => window.__trace.push(Math.round(performance.now() - t0) + ' ' + s);
      window.__TAURI_INTERNALS__.invoke = (cmd, args, opts) => { log(cmd);
        return inv(cmd, args, opts).then(v => { log('ok ' + cmd); return v; }, e => { log('ERR ' + cmd + ' ' + e); throw e; }); };
      window.addEventListener('error', e => log('error ' + e.message));
      window.addEventListener('unhandledrejection', e => log('rejection ' + e.reason)); return '1';""")
    focus = app.front()
    time.sleep(0.1)  # well inside the autosave delay: the stroke is still unsaved
    app._ask({"key": {"code": KEY["q"], "chars": "q", "mods": ["cmd"]}})
    gone = False
    for _ in range(80):
        if not running(app_path):
            gone = True
            break
        time.sleep(0.5)
    detail = f"window before ⌘Q: {focus}"
    if not gone:
        try:
            detail += f"; after: {app.window()}; page calls: {app.js('return JSON.stringify(window.__trace);')}"
            app.snap(out / "09-after-cmd-q.png")
        except Exception as ex:
            detail += f"; hook: {ex}"
    check("⌘Q quits the app", gone, detail)
    after_q = sum(1 for o in load_doc(other)["canvas"]["objects"] if o.get("type") == "drawing")
    check("⌘Q saves the unsaved stroke before quitting", after_q == before_q + 1, f"drawings on disk {before_q} → {after_q}")

    # ── 17. Cold start from a .note ───────────────────────────────────────────────
    PORT_FILE.unlink(missing_ok=True)
    subprocess.run(["open", other], check=True)
    app = App()
    ok = app.wait("document.querySelector('.note-item.active')?.textContent?.includes('Opened From Finder') && document.querySelector('.canvas-wrap')", 25)
    app.snap(out / "08-cold-open.png")
    check("opening a .note when Paperlike is closed starts it on that note", ok)

    # ── 18. Quitting always finishes, or shows why it doesn't ─────────────────────
    quitting_safely(app, app_path, other)


def serve_chat_fixture() -> str:
    """Serves scripts/e2e-chat on 127.0.0.1 (a stand-in chat site); returns its base URL."""
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(ROOT / "scripts" / "e2e-chat"))
    handler.log_message = lambda *a: None
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_address[1]}"


def png_bytes(w: int, h: int, rgb: tuple[int, int, int]) -> bytes:
    """A plain one-colour PNG."""
    def chunk(kind: bytes, data: bytes) -> bytes:
        return len(data).to_bytes(4, "big") + kind + data + zlib.crc32(kind + data).to_bytes(4, "big")
    raw = b"".join(b"\x00" + bytes(rgb) * w for _ in range(h))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", w.to_bytes(4, "big") + h.to_bytes(4, "big") + bytes([8, 2, 0, 0, 0]))
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


def chat_pane(app: App, out: Path, note: str):
    """Ask pane, quick questions and Analyze captures go through WebKit on macOS (page script,
    WebKit's own ⌘V and Return, snapshots). A stand-in chat page records what reached it and
    whether WebKit marked it as the user's own; real chat sites are checked by hand."""
    base = serve_chat_fixture()
    pane = {"x": 560, "y": 90, "w": 440, "h": 520}

    def open_view(label: str, query: str = "", at: dict | None = None) -> bool:
        spec = {"label": label, "url": f"{base}/chat.html{query}", **(at or pane)}
        app._ask({"childView": spec})
        return view_wait(label, "document.readyState === 'complete' && location.search === " + json.dumps(query)
                         + " && !!(document.querySelector('.ProseMirror') || document.querySelector('h1'))")

    def view_js(label: str, body: str):
        return app.js(body, view=label)

    def view_wait(label: str, cond: str, timeout: float = 15) -> bool:
        deadline = time.time() + timeout
        while time.time() < deadline:
            try:
                if view_js(label, f"return JSON.stringify(!!({cond}));") is True:
                    return True
            except RuntimeError:
                pass
            time.sleep(0.25)
        return False

    def fx(label: str) -> dict:
        return view_js(label, "return JSON.stringify(window.__fx);")

    # Page script in a chat pane: what the Ask pane's sign-in check reads.
    open_view("ask-claude")
    check("chat_status reads the chat page through WebKit (message box → signed in)",
          app.invoke("chat_status", {"host": "claude"}) == "in")
    open_view("ask-claude", "?login=1")
    check("chat_status sees a login wall", app.invoke("chat_status", {"host": "claude"}) == "out")

    # Send to chat: the note as PDF + Markdown through the page's file input, then the question.
    open_view("ask-claude")
    res = app.invoke("assistant_attach", {"host": "claude", "notePaths": [note], "text": "What is on this page?"})
    got = fx("ask-claude")
    typed = view_js("ask-claude", "return JSON.stringify(document.querySelector('.ProseMirror').innerText);")
    names = [f["name"] for f in got["files"]]
    pdf = next((f for f in got["files"] if f["name"].endswith(".pdf")), {})
    check("Send to chat: the note goes in through the chat's file input, the question is typed",
          res.get("found_box") and res.get("attached") and any(e["way"] == "input" and e["taken"] for e in got["events"])
          and any(n.endswith(".md") for n in names) and pdf.get("head") == "25504446" and pdf.get("size", 0) > 100
          and "What is on this page?" in str(typed),
          json.dumps({"result": res, "files": got["files"], "typed": typed}))
    chat_cache = Path.home() / "Library" / "Caches" / "Paperlike" / "cache" / "chat"
    check("chat attachments are staged in ~/Library/Caches/Paperlike/cache/chat",
          chat_cache.is_dir() and any(chat_cache.iterdir()), str(chat_cache))

    # A chat that takes files only from the user's own paste: WebKit's ⌘V with the files on the pasteboard.
    open_view("ask-claude", "?only=paste&trusted=1")
    res = app.invoke("assistant_attach", {"host": "claude", "notePaths": [note], "text": ""})
    got = fx("ask-claude")
    pasted = [e for e in got["events"] if e["way"] == "paste"]
    check("Send to chat: a chat that takes only the user's own paste gets the files from ⌘V (trusted)",
          res.get("attached") and any(e["trusted"] and e["taken"] for e in pasted)
          and any(f["head"] == "25504446" for f in got["files"]),
          json.dumps({"result": res, "events": got["events"], "files": got["files"]}))

    # Quick question with a picture, in the hidden background view; the reply is read back.
    app.js("""window.__quick = [];
      const cb = window.__TAURI_INTERNALS__.transformCallback((e) => window.__quick.push(e.payload));
      await window.__TAURI_INTERNALS__.invoke('plugin:event|listen', { event: 'quick', target: { kind: 'Any' }, handler: cb });
      return '1';""")
    hidden = {"x": -6000, "y": -6000, "w": 900, "h": 1000}
    pic = out / "chat-pic.png"
    pic.write_bytes(png_bytes(40, 30, (200, 30, 30)))
    open_view("quick-claude", "", hidden)
    app.invoke("quick_ask", {"id": 9101, "host": "claude", "text": "What is 2+2?", "fresh": False, "private": False,
                             "notePaths": None, "filePaths": [str(pic)], "resume": None})
    events = app.js("return JSON.stringify(window.__quick.filter((e) => e.id === 9101));")
    last = events[-1] if events else {}
    check("Quick question: the picture is attached, the question sent and the reply read back",
          last.get("done") and not last.get("error") and "Echo: What is 2+2?" in last.get("text", "")
          and f"chat-pic.png ({pic.stat().st_size} bytes, 89504e47)" in last.get("text", ""),
          json.dumps(last)[:400])

    # No send button: the question goes out with Return, which the page must see as the user's own.
    open_view("quick-claude", "?nosend=1&trusted=1", hidden)
    app.invoke("quick_ask", {"id": 9102, "host": "claude", "text": "Return test", "fresh": False, "private": False,
                             "notePaths": None, "filePaths": None, "resume": None})
    events = app.js("return JSON.stringify(window.__quick.filter((e) => e.id === 9102));")
    last = events[-1] if events else {}
    check("Quick question: with no send button, Return sends it (a trusted key press)",
          last.get("done") and "Echo: Return test" in last.get("text", "") and "Sent by enter, trusted=true" in last.get("text", ""),
          json.dumps(last)[:400])

    # Study and model-picker clicks and Escape: WebKit's own mouse and key events, as the user's.
    open_view("ask-notebook")
    sx, sy = view_js("ask-notebook", "const r = document.querySelector('#send').getBoundingClientRect();"
                     " return JSON.stringify([r.x + r.width / 2, r.y + r.height / 2]);")

    def cdp(method: str, params: dict):
        app._ask({"cdp": {"method": method, "params": params}, "view": "ask-notebook"})

    cdp("Input.dispatchMouseEvent", {"type": "mouseMoved", "x": sx, "y": sy})
    cdp("Input.dispatchMouseEvent", {"type": "mousePressed", "x": sx, "y": sy, "button": "left", "clickCount": 1})
    cdp("Input.dispatchMouseEvent", {"type": "mouseReleased", "x": sx, "y": sy, "button": "left", "clickCount": 1})
    cdp("Input.dispatchKeyEvent", {"type": "keyDown", "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27})
    cdp("Input.dispatchKeyEvent", {"type": "keyUp", "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27})
    # WebKit hands the click to the page a moment later (the app's own clicks wait 250 ms or more
    # before they look at the page), so read the page until it has arrived, for up to 2 s.
    got, clicked, escaped, sent = {"events": [], "sent": []}, False, False, False
    for _ in range(20):
        got = fx("ask-notebook")
        clicked = any(e["way"] == "click" and e["trusted"] and e["target"] == "send" for e in got["events"])
        escaped = any(e["way"] == "key" and e["key"] == "Escape" and e["trusted"] for e in got["events"])
        sent = any(x["how"] == "button" and x["trusted"] for x in got["sent"])
        if clicked and escaped and sent:
            break
        time.sleep(0.1)
    check("Study and model-picker clicks and Escape reach the page as the user's own", clicked and escaped and sent,
          json.dumps({"events": got["events"][-4:], "sent": got["sent"]})[:400])

    # Send to chat leaves the keyboard in the chat pane; closing the pane gives it back to the page.
    app.invoke("assistant_hide")
    app.front()
    app.js("window.__keys = []; addEventListener('keydown', (e) => window.__keys.push(e.key), true); return '1';")
    app.key("esc")
    keys = app.js("return JSON.stringify(window.__keys);")
    check("closing the Ask pane gives the keyboard back to the page", "Escape" in keys,
          f"keys the page saw: {keys}; first responder: {json.loads(app._ask({'frames': True}))['firstResponder']}")

    # Analyze's capture: a page rectangle painted again at 3×, in the right place (no green band above).
    app.js("""const d = document.createElement('div'); d.id = 'e2e-cap';
      d.style.cssText = 'position:fixed;left:40px;top:120px;width:60px;height:50px;z-index:99999;'
        + 'background:linear-gradient(to bottom,#00c800 0 10px,transparent 10px),linear-gradient(to right,#e00000 0 30px,#0000e0 30px 60px)';
      document.body.appendChild(d); return '1';""")
    time.sleep(0.3)
    b64 = app.invoke("capture_view_region", {"x": 40, "y": 130, "width": 60, "height": 40, "scale": 3})
    probe = app.js(f"""document.getElementById('e2e-cap').remove();
      const img = new Image(); img.src = 'data:image/png;base64,{b64}'; await img.decode();
      const c = document.createElement('canvas'); c.width = img.naturalWidth; c.height = img.naturalHeight;
      const g = c.getContext('2d'); g.drawImage(img, 0, 0);
      const at = (x, y) => [...g.getImageData(x, y, 1, 1).data.slice(0, 3)];
      const w = c.width, h = c.height;
      return JSON.stringify({{ w, h, topLeft: at(3, 3), topRight: at(w - 4, 3), bottomLeft: at(3, h - 4), bottomRight: at(w - 4, h - 4) }});""")
    red = lambda p: p[0] > 180 and p[1] < 60 and p[2] < 60
    blue = lambda p: p[2] > 180 and p[0] < 60 and p[1] < 60
    check("Analyze capture: a page rectangle painted at 3× (180×120), in the right place",
          probe["w"] == 180 and probe["h"] == 120 and red(probe["topLeft"]) and red(probe["bottomLeft"])
          and blue(probe["topRight"]) and blue(probe["bottomRight"]), json.dumps(probe))


def quit_log() -> str:
    log = APP_SUPPORT / "quit-log.txt"
    return log.read_text() if log.exists() else ""


def quitting_safely(app: App, app_path: Path, note: str):
    """Quitting hides the window, then the page saves, syncs and exits. A save that fails must
    bring the window back (and keep Paperlike open); a page that doesn't answer must not leave
    Paperlike running hidden."""
    folder = Path(note).parent
    time.sleep(1)
    app.front()
    wrap = app.center(".canvas-wrap")
    # A click gives the page keyboard focus (after a cold start the window has it), then the pen.
    app.click(wrap[0] + 200, wrap[1] + 150)
    app.js("document.activeElement?.blur?.(); return '1';")
    app.key("p")
    # The note's folder turns read-only, so its save fails for real (as with a permissions problem).
    folder.chmod(0o555)
    try:
        app.drag([(wrap[0] - 80 + i * 8, wrap[1] + (i % 4) * 6) for i in range(20)])
        app.front()
        app._ask({"key": {"code": KEY["q"], "chars": "q", "mods": ["cmd"]}})
        time.sleep(3)
        if not running(app_path):
            check("a note that can't be saved brings the window back instead of quitting hidden", False,
                  f"Paperlike quit. quit-log: {quit_log()[-600:]}")
            return
        shown = app.window()
        time.sleep(20)
        log = quit_log()
        check("a note that can't be saved brings the window back instead of quitting hidden",
              shown["visible"] and running(app_path) and "staying open: the note could not be saved" in log,
              f"window after 3 s: {shown}; running after 23 s: {running(app_path)}; log: {log[-500:]!r}")
    finally:
        folder.chmod(0o755)
    app.front()
    app.key("s", "cmd")
    time.sleep(1.5)

    # Nothing in the page answers the quit (an empty page stands in for one that went quiet).
    app.js("location.href = 'about:blank'; return '1';")
    time.sleep(1.5)
    app.front()
    t0 = time.time()
    app._ask({"key": {"code": KEY["q"], "chars": "q", "mods": ["cmd"]}})
    gone = False
    for _ in range(60):
        if not running(app_path):
            gone = True
            break
        time.sleep(0.5)
    took = round(time.time() - t0)
    log = quit_log()
    check("if the page doesn't finish quitting, Paperlike still exits instead of running hidden",
          gone and "no progress: exiting" in log and took <= 25, f"exited={gone} after {took} s; log: {log[-300:]!r}")
    check("each step of quitting is logged",
          all(line in log for line in ("quit requested; window hidden", "page: quitting", "page: done", "exit")),
          f"{len(log.splitlines())} lines in quit-log.txt")


def full_screen(app: App, out: Path):
    """In full screen macOS fades a title bar window in over the top of the screen when the pointer
    reaches the top edge. The moment it starts to show, the page must get shorter from the top,
    smoothly and with its bottom in place in every frame it draws, and get the room back afterwards.
    Keyboard focus must stay on the page through every change (Tao takes it for its own view)."""

    def layout() -> dict:
        return json.loads(app._ask({"frames": True}))

    def title_bar(f: dict):
        return next((w for w in f["windows"] if w["visible"] and "FullScreen" in w["class"]), None)

    def page_has_focus(f: dict) -> bool:
        return "WebView" in (f.get("firstResponder") or "")

    def is_full(f: dict) -> bool:
        return f["main"]["styleMask"] & (1 << 14) != 0

    def header_top() -> float:
        return app.js("return JSON.stringify(document.querySelector('.nb-header').getBoundingClientRect().top);")

    def screen_point(f: dict, below_top: float) -> list[float]:
        """A pointer position `below_top` points under the window's top edge, in screen coordinates."""
        win, screen_h = f["main"]["frame"], f["main"]["screen"][3]
        return [win[0] + win[2] / 2, screen_h - (win[1] + win[3]) + below_top]

    def record(ms: int = 600):
        """From the next frame on, note every frame the page draws: its time, the top bar's top
        edge, and the bottom edges of the canvas area and the zoom button in its corner."""
        app.js(f"window.__rec = []; const t0 = performance.now(); const end = t0 + {ms};"
               "const r = (s) => document.querySelector(s)?.getBoundingClientRect();"
               "const tick = (t) => { const h = r('.nb-header'), w = r('.canvas-wrap'), z = r('.zoom-chip');"
               "  window.__rec.push([t - t0, h?.top ?? null, w?.bottom ?? null, z?.bottom ?? null]);"
               "  if (t < end) requestAnimationFrame(tick); };"
               "requestAnimationFrame(tick); return '1';")

    def recorded(ms: int = 600) -> list[list[float]]:
        time.sleep(ms / 1000 + 0.2)
        return app.js("return JSON.stringify(window.__rec);")

    def bottoms_still(rec: list[list[float]]) -> bool:
        return all(abs(row[i] - rec[0][i]) < 0.5 for row in rec for i in (2, 3) if row[i] is not None)

    f = layout()
    title_h = f["main"]["content"][3] - f["main"]["contentLayout"][3]
    page_h = app.js("return JSON.stringify(innerHeight);")
    check("in a window, the page starts below the title bar",
          f["pageTop"] == title_h and page_h == f["main"]["contentLayout"][3],
          f"page top {f['pageTop']} pt, title bar {title_h} pt, page {page_h} pt tall")
    if not page_has_focus(f):
        # Earlier steps clicked into the page, which gives it focus; make sure, so the checks below mean something.
        wrap = app.center(".canvas-wrap")
        app.click(wrap[0], wrap[1])

    app.key("f", "ctrl", "cmd")
    time.sleep(2.5)
    f = layout()
    if not check("⌃⌘F enters full screen", is_full(f), f"styleMask {f['main']['styleMask']}"):
        return
    check("entering full screen keeps keyboard focus on the page", page_has_focus(f), f"focus on {f['firstResponder']}")
    bar = title_bar(f)
    check("full screen, title bar hidden: the page fills the screen and takes clicks at the top",
          bar is not None and bar["alpha"] == 0 and header_top() == 0 and f["topClickGoesToMain"],
          f"top bar at {header_top()} pt, title bar {bar}")

    try:
        changes = f["titleBarChanges"]
        record()
        app._ask({"titlebarAlpha": 1})
        rec = recorded()
        f = layout()
        bar = title_bar(f)
        height = bar["frame"][3] if bar else 0
        moving = [row for row in rec if 0 < row[1] < height]
        started = next((row[0] for row in rec if row[1] > 0), None)
        check("title bar shown: the page starts making room straight away",
              f["titleBarChanges"] > changes and started is not None and started < 100,
              f"observer calls {changes} → {f['titleBarChanges']}, top bar first moved {started and round(started)} ms in")
        check("the page gets shorter from the top: its bottom stays put in every frame",
              bottoms_still(rec) and rec[-1][1] == height,
              f"{len(rec)} frames, canvas bottom {sorted({round(r[2]) for r in rec if r[2]})}, "
              f"zoom button bottom {sorted({round(r[3]) for r in rec if r[3]})}, top bar ends at {rec[-1][1]} pt")
        tops = [row[1] for row in rec]
        check("the top bar moves down smoothly, frame by frame",
              len(moving) >= 3 and all(b >= a - 0.01 for a, b in zip(tops, tops[1:])),
              f"top bar at {[round(t, 1) for t in tops[:14]]} …")
        gaps = [b[0] - a[0] for a, b in zip(rec, rec[1:])]
        check("the page draws every frame while it resizes (no stall)",
              gaps and max(gaps) < 50, f"{len(rec)} frames, longest gap {round(max(gaps)) if gaps else None} ms")

        # The pointer is on the top bar when the title bar hides: nothing may move under the click.
        app._ask({"warp": screen_point(f, height + 20)})
        app._ask({"titlebarAlpha": 0})
        time.sleep(0.4)
        held = header_top()
        record()
        app._ask({"warp": screen_point(f, 500)})
        rec = recorded()
        f = layout()
        check("title bar hidden: the page stays put under the pointer on the top bar, then takes the room back",
              held == height and rec[-1][1] == 0 and f["topClickGoesToMain"],
              f"pointer on the top bar: top bar at {held} pt; pointer lower: {rec[-1][1]} pt")
        check("taking the room back keeps the bottom in place in every frame too",
              bottoms_still(rec), f"{len(rec)} frames, canvas bottom {sorted({round(r[2]) for r in rec if r[2]})}")
        app.snap(out / "05b-full-screen.png")
    finally:
        app._ask({"titlebarAlpha": 0})

    # Leave full screen while the title bar shows (the green button is in it).
    app._ask({"titlebarAlpha": 1})
    time.sleep(0.3)
    app.key("f", "ctrl", "cmd")
    time.sleep(2.5)
    f = layout()
    page_h = app.js("return JSON.stringify(innerHeight);")
    check("leaving full screen: the page is below the title bar again, with no gap",
          not is_full(f) and f["pageTop"] == title_h and page_h == f["main"]["contentLayout"][3] and header_top() == 0,
          f"page top {f['pageTop']} pt, {page_h} pt tall, top bar at {header_top()} pt")
    check("leaving full screen gives keyboard focus back to the page", page_has_focus(f), f"focus on {f['firstResponder']}")

    # F11 is Paperlike's own full screen key; it goes through Tao's set_fullscreen instead of the menu.
    for want in (True, False):
        app._ask({"key": {"code": 103, "chars": "\uf70e", "mods": []}})
        time.sleep(2.5)
        f = layout()
        check(f"F11 {'enters' if want else 'leaves'} full screen and the page keeps keyboard focus",
              is_full(f) == want and page_has_focus(f) and header_top() == 0,
              f"full screen={is_full(f)}, top bar at {header_top()} pt, focus on {f['firstResponder']}")
    app._ask({"warp": screen_point(f, f["main"]["frame"][3] / 2)})


def load_doc(path: str) -> dict:
    import zipfile
    with zipfile.ZipFile(path) as z:
        name = next(n for n in z.namelist() if n.endswith(".json"))
        return json.loads(z.read(name))


if __name__ == "__main__":
    main()
