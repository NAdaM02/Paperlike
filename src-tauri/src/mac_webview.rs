//! What the chat panes need from a WKWebView on macOS. On Windows the same steps go through
//! WebView2's DevTools Protocol (`cdp` in commands.rs); WKWebView has no such protocol, so
//! each one uses the WebKit or AppKit call that does the same job:
//!
//! - page script: `callAsyncJavaScript` in the page's own world (it waits for a returned promise);
//! - a picture of part of the page: `takeSnapshotWithConfiguration`, painted at the asked size;
//! - ⌘V: the web view's own `paste:` action, so the page gets a trusted paste event with the
//!   files on the pasteboard, as when the user presses ⌘V;
//! - Return: a key event handed to the web view, so the page sees a trusted key press.
//! - mouse clicks and Escape: NSEvents handed to the web view, as the user's own input.

use std::sync::{mpsc, Mutex};
use std::time::Duration;

use block2::RcBlock;
use objc2::runtime::AnyObject;
use objc2::{msg_send, Encoding, MainThreadMarker};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSEvent, NSEventModifierFlags, NSEventType, NSImage};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNull, NSNumber, NSPoint, NSString};
use objc2_web_kit::{WKContentWorld, WKSnapshotConfiguration, WKWebView};

/// What the page script failed with, when it threw (WKErrorJavaScriptExceptionOccurred).
const WK_ERROR_EXCEPTION: isize = 4;

type Reply<T> = mpsc::Sender<Result<T, String>>;

/// Sends the first result only; a completion block may in principle run more than once.
struct Once<T>(Mutex<Option<Reply<T>>>);

impl<T> Once<T> {
    fn new(tx: Reply<T>) -> Self {
        Self(Mutex::new(Some(tx)))
    }
    fn send(&self, value: Result<T, String>) {
        if let Some(tx) = self.0.lock().ok().and_then(|mut t| t.take()) {
            let _ = tx.send(value);
        }
    }
}

/// Runs `f` with the view's WKWebView on the main thread, then waits (off the async runtime)
/// for the answer `f` or its completion block sends.
async fn on_webkit<T: Send + 'static>(
    view: &tauri::Webview,
    wait: Duration,
    f: impl FnOnce(&WKWebView, MainThreadMarker, Reply<T>) + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    view.with_webview(move |pw| {
        // SAFETY: on macOS the platform webview is the WKWebView wry created; it lives as long
        // as the Tauri webview, and this closure runs on the main thread.
        let wk = unsafe { &*(pw.inner() as *const WKWebView) };
        match MainThreadMarker::new() {
            Some(mtm) => f(wk, mtm, tx),
            None => {
                let _ = tx.send(Err("not on the main thread".into()));
            }
        }
    })
    .map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(wait))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|_| "The chat page did not answer.".to_string())?
}

pub fn error_text(err: &NSError) -> String {
    let mut text = err.localizedDescription().to_string();
    let info = err.userInfo();
    if let Some(msg) = info.objectForKey(&NSString::from_str("WKJavaScriptExceptionMessage")) {
        if let Some(s) = msg.downcast_ref::<NSString>() {
            text = format!("{text}: {s}");
        }
    }
    text
}

/// What `callAsyncJavaScript` hands back (NSString, NSNumber, NSArray, NSDictionary, NSNull), as JSON.
pub fn to_json(obj: &AnyObject) -> serde_json::Value {
    use serde_json::Value;
    if let Some(s) = obj.downcast_ref::<NSString>() {
        return Value::String(s.to_string());
    }
    if let Some(n) = obj.downcast_ref::<NSNumber>() {
        // JavaScript booleans arrive as the CFBoolean singletons, whose type is `char`.
        return match n.encoding() {
            Encoding::Char | Encoding::UChar | Encoding::Bool => Value::Bool(n.boolValue()),
            _ => {
                let v = n.doubleValue();
                if v.fract() == 0.0 && v.abs() < 9.0e15 {
                    Value::from(v as i64)
                } else {
                    serde_json::Number::from_f64(v).map(Value::Number).unwrap_or(Value::Null)
                }
            }
        };
    }
    if let Some(list) = obj.downcast_ref::<NSArray>() {
        return Value::Array(list.iter().map(|item| to_json(&item)).collect());
    }
    if let Some(dict) = obj.downcast_ref::<NSDictionary>() {
        let mut map = serde_json::Map::new();
        for key in dict.allKeys().iter() {
            let name = key.downcast_ref::<NSString>().map(|s| s.to_string()).unwrap_or_else(|| format!("{key:?}"));
            let value = dict.objectForKey(&key).map(|v| to_json(&v)).unwrap_or(Value::Null);
            map.insert(name, value);
        }
        return Value::Object(map);
    }
    if obj.downcast_ref::<NSNull>().is_some() {
        return Value::Null;
    }
    Value::Null
}

/// Runs a JavaScript expression in the page (its own world, as the page's scripts see it),
/// waits for it when it is a promise, and returns its value as JSON. A thrown error comes
/// back as "The chat page couldn't take that step.", like the Windows version.
pub async fn eval(view: &tauri::Webview, expression: &str) -> Result<serde_json::Value, String> {
    // callAsyncJavaScript takes a function body. The line break keeps a trailing `//` comment
    // in the expression from swallowing the closing parenthesis.
    let body = format!("return ({expression}\n);");
    on_webkit(view, Duration::from_secs(25), move |wk, mtm, tx| {
        let tx = Once::new(tx);
        let done = RcBlock::new(move |res: *mut AnyObject, err: *mut NSError| {
            // SAFETY: WebKit passes either a valid error or nil, and a valid result or nil.
            let out = match unsafe { err.as_ref() } {
                Some(err) if err.code() == WK_ERROR_EXCEPTION && err.domain().to_string() == "WKErrorDomain" => {
                    eprintln!("page script threw: {}", error_text(err));
                    Err("The chat page couldn't take that step.".to_string())
                }
                Some(err) => Err(error_text(err)),
                None => Ok(unsafe { res.as_ref() }.map(to_json).unwrap_or(serde_json::Value::Null)),
            };
            tx.send(out);
        });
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
    .await
}

fn png_of(img: &NSImage) -> Result<Vec<u8>, String> {
    let tiff = img.TIFFRepresentation().ok_or("no TIFF data")?;
    let rep = NSBitmapImageRep::imageRepWithData(&tiff).ok_or("no bitmap")?;
    // SAFETY: an empty property dictionary is valid for PNG.
    let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }
        .ok_or("no PNG data")?;
    Ok(png.to_vec())
}

/// Paints a rectangle of the page (CSS pixels from the page's top left) into a PNG
/// `px_width` pixels wide. WebKit paints it again at that size, so type and ink stay sharp.
pub async fn snapshot_png(view: &tauri::Webview, x: f64, y: f64, w: f64, h: f64, px_width: f64) -> Result<Vec<u8>, String> {
    on_webkit(view, Duration::from_secs(25), move |wk, mtm, tx| {
        let tx = Once::new(tx);
        // The snapshot width is in points; WebKit multiplies it by the screen's scale.
        let device = wk.window().map(|win| win.backingScaleFactor()).filter(|s| *s > 0.0).unwrap_or(1.0);
        let done = RcBlock::new(move |img: *mut NSImage, err: *mut NSError| {
            // SAFETY: WebKit passes either a valid error or nil, and a valid image or nil.
            let out = match (unsafe { err.as_ref() }, unsafe { img.as_ref() }) {
                (Some(err), _) => Err(error_text(err)),
                (None, Some(img)) => png_of(img),
                (None, None) => Err("no image".to_string()),
            };
            tx.send(out);
        });
        unsafe {
            let config = WKSnapshotConfiguration::new(mtm);
            // The rectangle is in page coordinates: WebKit itself allows for the title bar
            // the page is inset below (obscuredContentInsets).
            config.setRect(CGRect::new(CGPoint::new(x, y), CGSize::new(w, h)));
            config.setSnapshotWidth(Some(&NSNumber::new_f64(px_width / device)));
            wk.takeSnapshotWithConfiguration_completionHandler(Some(&config), &done);
        }
    })
    .await
}

/// Sends ⌘V's action to the web view: WebKit reads the general pasteboard (file URLs
/// included) and gives the page a trusted paste event at its focused element.
pub async fn paste(view: &tauri::Webview) -> Result<(), String> {
    on_webkit(view, Duration::from_secs(10), |wk, _mtm, tx| {
        // SAFETY: WKWebView implements the standard `paste:` editing action.
        let _: () = unsafe { msg_send![wk, paste: None::<&AnyObject>] };
        let _ = tx.send(Ok(()));
    })
    .await
}

/// A key press (down and up) handed to the web view, as press_return does. `key` is the DevTools
/// name of the key: "Enter" or "Escape".
pub async fn press_key(view: &tauri::Webview, key: &str) -> Result<(), String> {
    let (chars, code): (&'static str, u16) = match key {
        "Enter" => ("\r", 36),        // kVK_Return
        "Escape" => ("\u{1b}", 53),   // kVK_Escape
        other => return Err(format!("The {other} key isn't available on macOS.")),
    };
    on_webkit(view, Duration::from_secs(10), move |wk, _mtm, tx| {
        let win = wk.window().map(|w| w.windowNumber()).unwrap_or(0);
        let make = |kind| {
            NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind,
                NSPoint::new(0.0, 0.0),
                NSEventModifierFlags(0),
                0.0,
                win,
                None,
                &NSString::from_str(chars),
                &NSString::from_str(chars),
                false,
                code,
            )
        };
        let (Some(down), Some(up)) = (make(NSEventType::KeyDown), make(NSEventType::KeyUp)) else {
            let _ = tx.send(Err("NSEvent refused the key".into()));
            return;
        };
        wk.keyDown(&down);
        wk.keyUp(&up);
        let _ = tx.send(Ok(()));
    })
    .await
}

/// Presses Return in the web view: a key event handed to the view itself, so it reaches the
/// focused element as a trusted key press even while the view isn't the window's first responder.
pub async fn press_return(view: &tauri::Webview) -> Result<(), String> {
    press_key(view, "Enter").await
}

/// A left-button mouse event at a point of the page (CSS pixels from its top left, as
/// Input.dispatchMouseEvent takes them), handed to the web view itself so the page sees the
/// user's own (trusted) event. The window's keyboard focus is put back afterwards: on Windows a
/// DevTools click doesn't move it either, and a click in the hidden quick view must not take it.
pub async fn mouse(view: &tauri::Webview, kind: &str, x: f64, y: f64, clicks: isize) -> Result<(), String> {
    let kind = match kind {
        "mouseMoved" => NSEventType::MouseMoved,
        "mousePressed" => NSEventType::LeftMouseDown,
        "mouseReleased" => NSEventType::LeftMouseUp,
        other => return Err(format!("The {other} mouse event isn't available on macOS.")),
    };
    on_webkit(view, Duration::from_secs(10), move |wk, _mtm, tx| {
        let window = wk.window();
        let win = window.as_ref().map(|w| w.windowNumber()).unwrap_or(0);
        let before = window.as_ref().and_then(|w| w.firstResponder());
        let local = if wk.isFlipped() { NSPoint::new(x, y) } else { NSPoint::new(x, wk.bounds().size.height - y) };
        let at = wk.convertPoint_toView(local, None);
        let pressure = if kind == NSEventType::LeftMouseDown { 1.0 } else { 0.0 };
        let Some(ev) = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind, at, NSEventModifierFlags(0), 0.0, win, None, 0, clicks, pressure,
        ) else {
            let _ = tx.send(Err("NSEvent refused the mouse event".into()));
            return;
        };
        if kind == NSEventType::LeftMouseDown { wk.mouseDown(&ev) }
        else if kind == NSEventType::LeftMouseUp { wk.mouseUp(&ev) }
        else { wk.mouseMoved(&ev) }
        if let (Some(w), Some(prev)) = (window.as_ref(), before.as_ref()) {
            let _ = w.makeFirstResponder(Some(prev));
        }
        let _ = tx.send(Ok(()));
    })
    .await
}

/// The DevTools Protocol calls the chat code makes (commands::cdp), done the WebKit way.
pub async fn cdp(view: &tauri::Webview, method: &str, params: serde_json::Value) -> Result<serde_json::Value, String> {
    match method {
        "Runtime.evaluate" => {
            let expression = params["expression"].as_str().ok_or("Runtime.evaluate needs an expression")?;
            Ok(serde_json::json!({ "result": { "value": eval(view, expression).await? } }))
        }
        "Input.dispatchKeyEvent" => {
            // DevTools sends a key down and a key up; WebKit gets the whole press on the key down.
            if params["type"].as_str() == Some("keyDown") {
                press_key(view, params["key"].as_str().unwrap_or_default()).await?;
            }
            Ok(serde_json::json!({}))
        }
        "Input.dispatchMouseEvent" => {
            let (x, y) = (params["x"].as_f64().unwrap_or(0.0), params["y"].as_f64().unwrap_or(0.0));
            mouse(view, params["type"].as_str().unwrap_or_default(), x, y, params["clickCount"].as_i64().unwrap_or(0) as isize).await?;
            Ok(serde_json::json!({}))
        }
        other => Err(format!("{other} isn't available on macOS.")),
    }
}

#[cfg(test)]
mod tests {
    use super::to_json;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSArray, NSDictionary, NSNull, NSNumber, NSString};
    use serde_json::json;

    fn any<T: objc2::Message>(obj: &T) -> &AnyObject {
        // SAFETY: every Objective-C object is an AnyObject.
        unsafe { &*(obj as *const T as *const AnyObject) }
    }

    /// Script results come back as Foundation objects; booleans must stay booleans, since the
    /// chat code compares them with `Value::Bool(true)`.
    #[test]
    fn script_results_convert_to_json() {
        assert_eq!(to_json(any(&*NSString::from_str("hi ü"))), json!("hi ü"));
        assert_eq!(to_json(any(&*NSNumber::new_bool(true))), json!(true));
        assert_eq!(to_json(any(&*NSNumber::new_bool(false))), json!(false));
        assert_eq!(to_json(any(&*NSNumber::new_f64(3.0))), json!(3));
        assert_eq!(to_json(any(&*NSNumber::new_f64(2.5))), json!(2.5));
        assert_eq!(to_json(any(&*NSNumber::new_i64(-7))), json!(-7));
        assert_eq!(to_json(any(&*NSNull::null())), json!(null));

        let one = NSNumber::new_f64(1.0);
        let yes = NSNumber::new_bool(true);
        let list: objc2::rc::Retained<NSArray<AnyObject>> = NSArray::from_slice(&[any(&*one), any(&*yes)]);
        assert_eq!(to_json(any(&*list)), json!([1, true]));

        let key = NSString::from_str("found");
        let dict: objc2::rc::Retained<NSDictionary<NSString, AnyObject>> =
            NSDictionary::from_slices(&[&*key], &[any(&*list)]);
        assert_eq!(to_json(any(&*dict)), json!({ "found": [1, true] }));
    }
}
