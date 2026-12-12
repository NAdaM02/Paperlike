//! Test-only automation for `scripts/e2e-mac.py`. Compiled only with `--features e2e`;
//! a normal `tauri build` never contains it.
//!
//! macOS has no WebDriver for WKWebView, so the script talks to the running app instead:
//! one JSON request per line on 127.0.0.1, port and token in `$TMPDIR/paperlike-e2e.port`
//! (readable only by this user). Requests:
//!
//! - `{"token": "…", "js": "<async function body>"}` runs in the page and returns what the
//!   body returns (return a string, for example `JSON.stringify(x)`). With `"view": "<label>"`
//!   it runs in that child webview instead (a chat pane such as `ask-claude`).
//! - `{"token": "…", "childView": {"label": "ask-claude", "url": "http://127.0.0.1:…/chat.html",
//!   "x": 0, "y": 0, "w": 400, "h": 600}}` opens (or moves and navigates) a child webview on the
//!   main window, set up as the chat panes are, so the chat commands can be run against a
//!   test page instead of a real chat site. `"userAgent"` overrides the browser's name.
//! - `{"token": "…", "paste": ["/path/file.pdf", …], "view": "<label>"}` puts the files on the
//!   general pasteboard and sends ⌘V's action to that webview, as the chat code does.
//! - `{"token": "…", "cdp": {"method": "Input.dispatchMouseEvent", "params": {…}}, "view": "<label>"}`
//!   makes one DevTools-style call through commands::cdp, as the Study pane and the model picker
//!   do: on macOS WebKit's own mouse clicks and key presses, reaching the page as the user's own.
//!   The reply is the call's JSON result.
//! - `{"token": "…", "snap": "/path/file.png"}` saves the page as the window shows it (with
//!   `"view": "<label>"`, that child webview's page).
//! - `{"token": "…", "key": {"code": 6, "chars": "z", "mods": ["cmd", "shift"]}}` posts a real
//!   key press (NSEvent with a macOS virtual key code) into the app's event queue. It takes
//!   the path a keyboard press takes: menu key equivalents, then WKWebView, then the page.
//! - `{"token": "…", "window": true}` reports whether the main window is visible and focused,
//!   and whether Paperlike is the active app (only the active app receives key presses).
//! - `{"token": "…", "activate": true}` brings Paperlike and its window to the front.
//! - `{"token": "…", "mouse": [{"type": "down", "x": 10, "y": 20}, …]}` posts left-button
//!   mouse events (down, drag, up, or move without a button) at CSS pixel positions in the
//!   window, as a trackpad would.
//! - `{"token": "…", "frames": true}` lists the app's windows (in full screen, the title bar
//!   is a window of its own) and the main window's layout.
//! - `{"token": "…", "warp": [x, y]}` moves the pointer to a screen position in points.
//! - `{"token": "…", "titlebarAlpha": 1}` shows (1) or hides (0) the full screen title bar
//!   as macOS does when a hand moves the pointer to the top edge.
//!
//! Each reply is one line: `{"ok": true, "value": "…"}` or `{"ok": false, "error": "…"}`.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSBitmapImageFileType, NSBitmapImageRep, NSEvent, NSEventModifierFlags, NSEventType, NSImage,
    NSWindow,
};
use objc2_foundation::{NSDictionary, NSError, NSPoint, NSString};
use objc2_web_kit::{WKContentWorld, WKWebView};
use tauri::{AppHandle, Manager};

pub fn port_file() -> std::path::PathBuf {
    std::env::temp_dir().join("paperlike-e2e.port")
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let listener = TcpListener::bind("127.0.0.1:0").expect("e2e listener");
        let port = listener.local_addr().expect("e2e port").port();
        let token = uuid::Uuid::new_v4().to_string();
        let file = port_file();
        let _ = std::fs::write(&file, format!("{port} {token}"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
        }
        eprintln!("e2e: listening on 127.0.0.1:{port}");
        for stream in listener.incoming().flatten() {
            let app = app.clone();
            let token = token.clone();
            std::thread::spawn(move || serve(app, stream, &token));
        }
    });
}

fn serve(app: AppHandle, stream: TcpStream, token: &str) {
    let Ok(mut out) = stream.try_clone() else { return };
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        let reply = match serde_json::from_str::<serde_json::Value>(&line) {
            Err(e) => Err(format!("bad request: {e}")),
            Ok(req) if req.get("token").and_then(|t| t.as_str()) != Some(token) => Err("bad token".into()),
            Ok(req) => {
                if let Some(js) = req.get("js").and_then(|v| v.as_str()) {
                    let label = req.get("view").and_then(|v| v.as_str()).unwrap_or("main").to_string();
                    run_js(&app, &label, js.to_string())
                } else if let Some(files) = req.get("paste").and_then(|v| v.as_array()) {
                    let label = req.get("view").and_then(|v| v.as_str()).unwrap_or("main").to_string();
                    let files: Vec<String> = files.iter().filter_map(|f| f.as_str().map(String::from)).collect();
                    paste_files(&app, &label, &files).map(|()| "pasted".to_string())
                } else if let Some(call) = req.get("cdp") {
                    let label = req.get("view").and_then(|v| v.as_str()).unwrap_or("main").to_string();
                    cdp_call(&app, &label, call.clone())
                } else if let Some(spec) = req.get("childView") {
                    child_view(&app, spec).map(|()| "open".to_string())
                } else if let Some(path) = req.get("snap").and_then(|v| v.as_str()) {
                    let label = req.get("view").and_then(|v| v.as_str()).unwrap_or("main").to_string();
                    snapshot(&app, &label, path.to_string()).map(|()| "saved".to_string())
                } else if let Some(key) = req.get("key") {
                    post_key(&app, key.clone()).map(|()| "posted".to_string())
                } else if let Some(steps) = req.get("mouse").and_then(|v| v.as_array()) {
                    post_mouse(&app, steps.clone()).map(|()| "posted".to_string())
                } else if req.get("window").is_some() {
                    window_state(&app)
                } else if req.get("activate").is_some() {
                    activate(&app).and_then(|()| window_state(&app))
                } else if req.get("frames").is_some() {
                    frames(&app)
                } else if let Some(alpha) = req.get("titlebarAlpha").and_then(|v| v.as_f64()) {
                    title_bar_alpha(&app, alpha).map(|()| "set".to_string())
                } else if let Some(at) = req.get("warp").and_then(|v| v.as_array()) {
                    let x = at.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let y = at.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0);
                    warp(x, y).map(|()| "moved".to_string())
                } else {
                    Err("unknown request".into())
                }
            }
        };
        let json = match reply {
            Ok(value) => serde_json::json!({ "ok": true, "value": value }),
            Err(error) => serde_json::json!({ "ok": false, "error": error }),
        };
        if writeln!(out, "{json}").is_err() {
            return;
        }
    }
}

type Reply = mpsc::Sender<Result<String, String>>;

/// Runs `f` with a webview's WKWebView on the main thread and waits for its reply.
fn on_webview(app: &AppHandle, label: &str, f: impl FnOnce(&WKWebView, Reply) + Send + 'static) -> Result<String, String> {
    let view = app.get_webview(label).ok_or_else(|| format!("The {label} webview isn't open."))?;
    let (tx, rx) = mpsc::channel();
    view.with_webview(move |pw| {
        // SAFETY: on macOS the platform webview is the WKWebView Tauri created; it lives as long as the window.
        let wk = unsafe { &*(pw.inner() as *const WKWebView) };
        f(wk, tx);
    })
    .map_err(|e| e.to_string())?;
    rx.recv_timeout(Duration::from_secs(120)).map_err(|_| "timed out".to_string())?
}

use crate::mac_webview::error_text;

fn run_js(app: &AppHandle, label: &str, body: String) -> Result<String, String> {
    on_webview(app, label, move |wk, tx| {
        let tx = Mutex::new(Some(tx));
        let done = RcBlock::new(move |res: *mut AnyObject, err: *mut NSError| {
            let out = if let Some(err) = unsafe { err.as_ref() } {
                Err(error_text(err))
            } else if let Some(res) = unsafe { res.as_ref() } {
                Ok(res.downcast_ref::<NSString>().map(|s| s.to_string()).unwrap_or_else(|| format!("{res:?}")))
            } else {
                Ok("null".to_string())
            };
            if let Some(tx) = tx.lock().ok().and_then(|mut t| t.take()) {
                let _ = tx.send(out);
            }
        });
        let mtm = MainThreadMarker::new().expect("main thread");
        unsafe {
            let world = WKContentWorld::pageWorld(mtm);
            wk.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(&body),
                None,
                None,
                &world,
                Some(&done),
            );
        }
    })
}

fn snapshot(app: &AppHandle, label: &str, path: String) -> Result<(), String> {
    on_webview(app, label, move |wk, tx| {
        let tx = Mutex::new(Some(tx));
        let done = RcBlock::new(move |img: *mut NSImage, err: *mut NSError| {
            let out = (|| {
                if let Some(err) = unsafe { err.as_ref() } {
                    return Err(error_text(err));
                }
                let img = unsafe { img.as_ref() }.ok_or("no image")?;
                let tiff = img.TIFFRepresentation().ok_or("no TIFF data")?;
                let rep = NSBitmapImageRep::imageRepWithData(&tiff).ok_or("no bitmap")?;
                let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }
                    .ok_or("no PNG data")?;
                std::fs::write(&path, png.to_vec()).map_err(|e| e.to_string())?;
                Ok(String::new())
            })();
            if let Some(tx) = tx.lock().ok().and_then(|mut t| t.take()) {
                let _ = tx.send(out);
            }
        });
        unsafe { wk.takeSnapshotWithConfiguration_completionHandler(None, &done) };
    })
    .map(|_| ())
}

fn mods(list: Option<&serde_json::Value>) -> NSEventModifierFlags {
    let mut flags = NSEventModifierFlags(0);
    for m in list.and_then(|v| v.as_array()).into_iter().flatten().filter_map(|m| m.as_str()) {
        flags.0 |= match m {
            "cmd" => NSEventModifierFlags::Command.0,
            "shift" => NSEventModifierFlags::Shift.0,
            "alt" | "option" => NSEventModifierFlags::Option.0,
            "ctrl" | "control" => NSEventModifierFlags::Control.0,
            _ => 0,
        };
    }
    flags
}

/// Runs `f` on the main thread with the app and the main NSWindow (number, content height).
fn on_main(
    app: &AppHandle,
    f: impl FnOnce(&NSApplication, isize, f64) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    let window = app.get_window("main").ok_or("The main window isn't open.")?;
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let out = (|| {
            let ns = window.ns_window().map_err(|e| e.to_string())? as *const NSWindow;
            // SAFETY: Tauri's main window is an NSWindow that outlives this call on the main thread.
            let ns = unsafe { &*ns };
            let height = ns.contentView().map(|v| v.frame().size.height).unwrap_or(0.0);
            let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
            f(&NSApplication::sharedApplication(mtm), ns.windowNumber(), height)
        })();
        let _ = tx.send(out);
    })
    .map_err(|e| e.to_string())?;
    rx.recv_timeout(Duration::from_secs(30)).map_err(|_| "timed out".to_string())?
}

fn post_key(app: &AppHandle, key: serde_json::Value) -> Result<(), String> {
    let code = key.get("code").and_then(|v| v.as_u64()).ok_or("key.code is required")? as u16;
    let chars = key.get("chars").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let flags = mods(key.get("mods"));
    on_main(app, move |nsapp, win, _| {
        // Shift changes the typed character the way a keyboard would.
        let typed = if flags.0 & NSEventModifierFlags::Shift.0 != 0 { chars.to_uppercase() } else { chars.clone() };
        for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
            let ev = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind,
                NSPoint::new(0.0, 0.0),
                flags,
                0.0,
                win,
                None,
                &NSString::from_str(&typed),
                // Like a keyboard: this ignores every modifier except Shift.
                &NSString::from_str(&typed),
                false,
                code,
            )
            .ok_or("NSEvent refused the key")?;
            nsapp.postEvent_atStart(&ev, false);
        }
        Ok(())
    })
}

fn post_mouse(app: &AppHandle, steps: Vec<serde_json::Value>) -> Result<(), String> {
    on_main(app, move |nsapp, win, height| {
        for (i, step) in steps.iter().enumerate() {
            let kind = match step.get("type").and_then(|v| v.as_str()) {
                Some("down") => NSEventType::LeftMouseDown,
                Some("drag") => NSEventType::LeftMouseDragged,
                Some("up") => NSEventType::LeftMouseUp,
                Some("move") => NSEventType::MouseMoved,
                other => return Err(format!("unknown mouse step {other:?}")),
            };
            let x = step.get("x").and_then(|v| v.as_f64()).ok_or("mouse x")?;
            let y = step.get("y").and_then(|v| v.as_f64()).ok_or("mouse y")?;
            // Window coordinates start at the bottom left; CSS pixels at the top left.
            let at = NSPoint::new(x, height - y);
            let pressure = if kind == NSEventType::LeftMouseUp { 0.0 } else { 1.0 };
            let ev = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind,
                at,
                mods(step.get("mods")),
                i as f64 * 0.016,
                win,
                None,
                i as isize,
                1,
                pressure,
            )
            .ok_or("NSEvent refused the mouse event")?;
            nsapp.postEvent_atStart(&ev, false);
        }
        Ok(())
    })
}

fn window_state(app: &AppHandle) -> Result<String, String> {
    let w = app.get_window("main").ok_or("The main window isn't open.")?;
    let visible = w.is_visible().map_err(|e| e.to_string())?;
    let focused = w.is_focused().map_err(|e| e.to_string())?;
    let minimized = w.is_minimized().map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let active = MainThreadMarker::new().map(|mtm| NSApplication::sharedApplication(mtm).isActive());
        let _ = tx.send(active.unwrap_or(false));
    })
    .map_err(|e| e.to_string())?;
    let active = rx.recv_timeout(Duration::from_secs(10)).map_err(|_| "timed out".to_string())?;
    Ok(serde_json::json!({ "visible": visible, "focused": focused, "minimized": minimized, "active": active }).to_string())
}

fn rect(r: objc2_foundation::NSRect) -> serde_json::Value {
    serde_json::json!([r.origin.x, r.origin.y, r.size.width, r.size.height])
}

/// Every window of the app (title bar windows in full screen included) and the main window's layout.
fn frames(app: &AppHandle) -> Result<String, String> {
    let window = app.get_window("main").ok_or("The main window isn't open.")?;
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let out = (|| {
            let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
            let ns = window.ns_window().map_err(|e| e.to_string())? as *const NSWindow;
            // SAFETY: Tauri's main window is an NSWindow that outlives this call on the main thread.
            let ns = unsafe { &*ns };
            let all: Vec<serde_json::Value> = NSApplication::sharedApplication(mtm)
                .windows()
                .iter()
                .map(|w| {
                    serde_json::json!({
                        "class": w.class().name().to_string_lossy(),
                        "frame": rect(w.frame()),
                        "visible": w.isVisible(),
                        "alpha": w.alphaValue(),
                    })
                })
                .collect();
            let f = ns.frame();
            // The window a click 10 points below the top edge would go to.
            let probe = NSPoint::new(f.origin.x + f.size.width / 2.0, f.origin.y + f.size.height - 10.0);
            let hit = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(probe, 0, mtm);
            let close_window = ns
                .standardWindowButton(objc2_app_kit::NSWindowButton::CloseButton)
                .and_then(|b| b.window())
                .map(|w| w.class().name().to_string_lossy().into_owned());
            let nsapp = NSApplication::sharedApplication(mtm);
            let key_window = nsapp.keyWindow();
            let name = |o: &AnyObject| o.class().name().to_string_lossy().into_owned();
            // The web view: how far its top is below the top of the window's content, in points.
            let content = ns.contentView();
            let page = content.as_ref().and_then(|c| c.subviews().iter().find(|v| name(v).contains("WebView")));
            // Where the web view's top is (the page itself may be inset further, see below).
            let page_top = match (&content, &page) {
                (Some(c), Some(p)) => {
                    let f = p.frame();
                    Some(if c.isFlipped() { f.origin.y } else { c.bounds().size.height - f.origin.y - f.size.height })
                }
                _ => None,
            };
            let srgb = |c: Retained<objc2_app_kit::NSColor>| {
                c.colorUsingColorSpace(&objc2_app_kit::NSColorSpace::sRGBColorSpace())
                    .map(|c| [c.redComponent(), c.greenComponent(), c.blueComponent()].map(|v| (v * 255.0).round()))
            };
            // SAFETY: WKWebView's underPageBackgroundColor (macOS 12+).
            let page_color: Option<Retained<objc2_app_kit::NSColor>> =
                page.as_ref().and_then(|p| unsafe { objc2::msg_send![&**p, underPageBackgroundColor] });
            let page_in_window = page.as_ref().map(|p| rect(p.convertRect_toView(p.bounds(), None)));
            let safe_top = page.as_ref().map(|p| p.safeAreaInsets().top);
            let obscured_top: Option<f64> = page.as_ref().and_then(|p| {
                let responds: bool = unsafe { objc2::msg_send![&**p, respondsToSelector: objc2::sel!(obscuredContentInsets)] };
                responds.then(|| {
                    let insets: objc2_foundation::NSEdgeInsets = unsafe { objc2::msg_send![&**p, obscuredContentInsets] };
                    insets.top
                })
            });
            // WebKit insets the page itself below a window's title bar (obscured content insets).
            let page_top = page_top.map(|t| t + obscured_top.unwrap_or(0.0));
            Ok(serde_json::json!({
                "titleBarChanges": crate::mac_fullscreen::TITLE_BAR_CHANGES.load(std::sync::atomic::Ordering::Relaxed),
                "pageInWindow": page_in_window,
                "pageSafeAreaTop": safe_top,
                "pageObscuredTop": obscured_top,
                "contentFlipped": content.as_ref().map(|c| c.isFlipped()),
                "pageTop": page_top,
                "pageHeight": page.as_ref().map(|p| p.frame().size.height),
                "windowBackground": srgb(ns.backgroundColor()),
                "pageBackground": page_color.and_then(srgb),
                "keyWindow": key_window.as_deref().map(|w| name(w)),
                "keyWindowIsMain": key_window.as_deref().is_some_and(|w| std::ptr::eq(w, ns)),
                "firstResponder": ns.firstResponder().as_deref().map(|r| name(r)),
                "topClickGoesToMain": hit == ns.windowNumber(),
                "closeButtonWindow": close_window,
                "main": {
                    "frame": rect(ns.frame()),
                    "styleMask": ns.styleMask().0,
                    "contentLayout": rect(ns.contentLayoutRect()),
                    "content": ns.contentView().map(|v| rect(v.frame())),
                    "screen": ns.screen().map(|s| rect(s.frame())),
                },
                "windows": all,
            })
            .to_string())
        })();
        let _ = tx.send(out);
    })
    .map_err(|e| e.to_string())?;
    rx.recv_timeout(Duration::from_secs(10)).map_err(|_| "timed out".to_string())?
}

/// In full screen, shows (1) or hides (0) the title bar window the way macOS does when the
/// pointer reaches the top edge: macOS only reacts to a hand on the mouse, not to a script.
fn title_bar_alpha(app: &AppHandle, alpha: f64) -> Result<(), String> {
    let window = app.get_window("main").ok_or("The main window isn't open.")?;
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let out = (|| {
            let ns = window.ns_window().map_err(|e| e.to_string())? as *const NSWindow;
            // SAFETY: Tauri's main window is an NSWindow that outlives this call on the main thread.
            let ns = unsafe { &*ns };
            let bar = ns
                .standardWindowButton(objc2_app_kit::NSWindowButton::CloseButton)
                .and_then(|b| b.window())
                .filter(|w| !std::ptr::eq(&**w, ns))
                .ok_or("not in full screen: the title bar is part of the window")?;
            bar.setAlphaValue(alpha);
            Ok(())
        })();
        let _ = tx.send(out);
    })
    .map_err(|e| e.to_string())?;
    rx.recv_timeout(Duration::from_secs(10)).map_err(|_| "timed out".to_string())?
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWarpMouseCursorPosition(point: CGPoint) -> i32;
}

/// Moves the pointer to a screen position (points, top-left origin), as a hand on the trackpad would.
fn warp(x: f64, y: f64) -> Result<(), String> {
    match unsafe { CGWarpMouseCursorPosition(CGPoint { x, y }) } {
        0 => Ok(()),
        err => Err(format!("CGWarpMouseCursorPosition failed ({err})")),
    }
}

fn activate(app: &AppHandle) -> Result<(), String> {
    on_main(app, |nsapp, _, _| {
        #[allow(deprecated)]
        nsapp.activateIgnoringOtherApps(true);
        Ok(())
    })?;
    let w = app.get_window("main").ok_or("The main window isn't open.")?;
    w.show().map_err(|e| e.to_string())?;
    w.set_focus().map_err(|e| e.to_string())
}

/// Opens a child webview the way the chat panes are opened (clipboard access, WebKit's own
/// drag and drop), or moves an open one and loads `url` in it.
fn child_view(app: &AppHandle, spec: &serde_json::Value) -> Result<(), String> {
    use tauri::{LogicalPosition, LogicalSize};
    let label = spec.get("label").and_then(|v| v.as_str()).ok_or("childView.label")?;
    let url: url::Url = spec.get("url").and_then(|v| v.as_str()).ok_or("childView.url")?.parse().map_err(|e: url::ParseError| e.to_string())?;
    let num = |k: &str, d: f64| spec.get(k).and_then(|v| v.as_f64()).unwrap_or(d);
    let (at, size) = (LogicalPosition::new(num("x", 0.0), num("y", 0.0)), LogicalSize::new(num("w", 400.0), num("h", 500.0)));
    if let Some(view) = app.get_webview(label) {
        view.set_position(at).map_err(|e| e.to_string())?;
        view.set_size(size).map_err(|e| e.to_string())?;
        return view.navigate(url).map_err(|e| e.to_string());
    }
    let window = app.get_window("main").ok_or("The main window isn't open.")?;
    let mut builder = tauri::WebviewBuilder::new(label, tauri::WebviewUrl::External(url))
        .enable_clipboard_access()
        .disable_drag_drop_handler();
    if let Some(ua) = spec.get("userAgent").and_then(|v| v.as_str()) {
        builder = builder.user_agent(ua);
    }
    window.add_child(builder, at, size).map(|_| ()).map_err(|e| e.to_string())
}

fn paste_files(app: &AppHandle, label: &str, files: &[String]) -> Result<(), String> {
    let view = app.get_webview(label).ok_or_else(|| format!("The {label} webview isn't open."))?;
    if !files.is_empty() {
        crate::commands::copy_files_to_clipboard(files).map_err(|e| e.to_string())?;
    }
    tauri::async_runtime::block_on(crate::mac_webview::paste(&view))
}

/// One DevTools-style call through commands::cdp, as the Study pane and the model picker make it.
fn cdp_call(app: &AppHandle, label: &str, call: serde_json::Value) -> Result<String, String> {
    let view = app.get_webview(label).ok_or_else(|| format!("The {label} webview isn't open."))?;
    let method = call.get("method").and_then(|v| v.as_str()).ok_or("cdp.method")?.to_string();
    let params = call.get("params").cloned().unwrap_or_else(|| serde_json::json!({}));
    tauri::async_runtime::block_on(crate::commands::cdp(&view, &method, params)).map(|v| v.to_string())
}
