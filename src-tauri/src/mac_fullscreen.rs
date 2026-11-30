//! macOS full screen, two fixes:
//!
//! - The title bar (close, minimize and full screen buttons) lives in a separate window over
//!   the top of the screen. macOS fades it in when the pointer reaches the top edge, and while
//!   it shows it covers Paperlike's top bar and takes its clicks. The moment it starts to show,
//!   this sets `--mac-titlebar` on the page to its height, and the page's top padding follows
//!   with a short transition (`src/mac.css`): the page gets shorter from the top while its
//!   bottom stays where it is. That happens inside WebKit, which lays out and draws each frame
//!   together, so the resize is smooth; resizing the web view itself would lag a frame behind
//!   and make the bottom of the page jump. The room comes back the same way when the title bar
//!   hides. While the pointer is still on the top bar the page stays short, so nothing moves
//!   under a click. In a normal window WebKit already keeps the page below the title bar.
//! - Tao hands keyboard focus to its own view whenever the window enters or leaves full screen
//!   (it resets the window's style mask). Typing and shortcuts such as ⌘S then did nothing
//!   until a click in the page. Focus goes back to the page after each change.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::OnceLock;
use std::thread::Thread;
use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{NSApplication, NSEvent, NSView, NSWindow, NSWindowButton, NSWindowStyleMask};
use objc2_foundation::{ns_string, NSKeyValueObservingOptions, NSObjectNSKeyValueObserverRegistration, NSString};
use tauri::{AppHandle, Manager, WebviewWindow};

/// How far below the title bar still counts as "on the top bar", in points.
const TOP_BAR_ZONE: f64 = 72.0;
/// The title bar itself is observed; this only notices the pointer leaving the top bar.
const FAST_TICK: Duration = Duration::from_millis(30);
/// Otherwise only a safety net: window resizes wake the watcher at once.
const WINDOWED_TICK: Duration = Duration::from_secs(2);
/// Tao moves focus asynchronously, so keep putting it back for about a second after a change.
const REFOCUS_TICKS: u32 = 30;
/// While the page makes room, tell it again about once a second, in case it reloaded.
const RESEND_TICKS: u32 = 30;

static WATCHER: OnceLock<Thread> = OnceLock::new();
/// How many times the title bar's fade was observed (the test hook reports it).
pub static TITLE_BAR_CHANGES: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// Lives on the main thread.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct State {
    webview: WebviewWindow,
    window: Retained<NSWindow>,
    page: Retained<NSView>,
    observer: Retained<TitleBarObserver>,
    /// The title bar window being observed (only in full screen).
    observed: Option<Retained<NSWindow>>,
    /// Points the page leaves free at the top for the title bar.
    room: f64,
    since_sent: u32,
    was_full: bool,
    refocus: u32,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this type doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PaperlikeTitleBarObserver"]
    struct TitleBarObserver;

    impl TitleBarObserver {
        /// The title bar started to fade in or out (its alphaValue changed).
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe(&self, _key: *mut NSString, _object: *mut AnyObject, _change: *mut AnyObject, _context: *mut c_void) {
            TITLE_BAR_CHANGES.fetch_add(1, Ordering::Relaxed);
            update();
        }
    }
);

impl TitleBarObserver {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: plain NSObject init.
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}

/// Look now: the window changed size, so it may have entered or left full screen.
pub fn nudge() {
    if let Some(t) = WATCHER.get() {
        t.unpark();
    }
}

/// Main thread. Returns whether to look again soon (in full screen, or just after a change).
fn update() -> bool {
    STATE.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else { return true };
        slot.as_mut().is_some_and(State::update)
    })
}

/// In full screen the window's own buttons move into the title bar window.
fn title_bar(win: &NSWindow) -> Option<Retained<NSWindow>> {
    let bar = win.standardWindowButton(NSWindowButton::CloseButton)?.window()?;
    (!std::ptr::eq(&*bar, win)).then_some(bar)
}

/// Height of the title bar over the window, in points; 0 while it's hidden.
fn title_bar_over(win: &NSWindow, bar: &NSWindow) -> f64 {
    if !bar.isVisible() || bar.alphaValue() < 0.05 {
        return 0.0;
    }
    let w = win.frame();
    let b = bar.frame();
    let top = w.origin.y + w.size.height;
    if b.origin.y >= top || b.origin.y + b.size.height <= w.origin.y {
        return 0.0;
    }
    b.size.height.round()
}

impl State {
    fn update(&mut self) -> bool {
        let full = self.window.styleMask().contains(NSWindowStyleMask::FullScreen);
        if full != self.was_full {
            self.was_full = full;
            self.refocus = REFOCUS_TICKS;
        }
        if self.refocus > 0 {
            self.refocus -= 1;
            self.refocus_page();
        }
        let bar = if full { title_bar(&self.window) } else { None };
        self.observe(bar.as_deref());
        let shown = bar.as_deref().map_or(0.0, |b| title_bar_over(&self.window, b));
        let room = if shown > 0.0 {
            shown
        } else if full && self.room > 0.0 && self.pointer_on_top_bar() {
            self.room
        } else {
            0.0
        };
        self.since_sent += 1;
        if (room - self.room).abs() >= 0.5 || (room > 0.0 && self.since_sent >= RESEND_TICKS) {
            self.room = room;
            self.since_sent = 0;
            let js = if room > 0.0 {
                format!("document.documentElement.style.setProperty('--mac-titlebar', '{room}px')")
            } else {
                "document.documentElement.style.removeProperty('--mac-titlebar')".to_string()
            };
            let _ = self.webview.eval(&js);
        }
        full || self.refocus > 0
    }

    /// Watches the title bar's fade, so the page moves the moment it starts.
    fn observe(&mut self, bar: Option<&NSWindow>) {
        let same_bar = match (&self.observed, bar) {
            (Some(old), Some(new)) => std::ptr::eq(&**old, new),
            (None, None) => true,
            _ => false,
        };
        if same_bar {
            return;
        }
        let key = ns_string!("alphaValue");
        if let Some(old) = self.observed.take() {
            // SAFETY: the observer was added to this window for this key path below.
            unsafe { old.removeObserver_forKeyPath(&self.observer, key) };
        }
        if let Some(bar) = bar {
            // SAFETY: the observer outlives the observation (removed above, or kept for the app's life).
            unsafe {
                bar.addObserver_forKeyPath_options_context(&self.observer, key, NSKeyValueObservingOptions(0), std::ptr::null_mut())
            };
            self.observed = Some(bar.retain());
        }
    }

    /// Whether the pointer is still on Paperlike's top bar (or above it), in the front app.
    fn pointer_on_top_bar(&self) -> bool {
        let Some(mtm) = MainThreadMarker::new() else { return false };
        if !NSApplication::sharedApplication(mtm).isActive() {
            return false;
        }
        let p = NSEvent::mouseLocation();
        let f = self.window.frame();
        let top = f.origin.y + f.size.height;
        p.x >= f.origin.x && p.x <= f.origin.x + f.size.width && p.y >= top - self.room - TOP_BAR_ZONE
    }

    /// Gives keyboard focus back to the page if Tao's own view (the window's content view) took it.
    fn refocus_page(&self) {
        let (Some(responder), Some(content)) = (self.window.firstResponder(), self.window.contentView()) else { return };
        if std::ptr::eq(&*responder as *const _ as *const u8, &*content as *const _ as *const u8) {
            self.window.makeFirstResponder(Some(&self.page));
        }
    }
}

pub fn watch(app: &AppHandle) {
    if let Some(webview) = app.get_webview_window("main") {
        let handle = webview.clone();
        let _ = webview.with_webview(move |pw| {
            let Some(mtm) = MainThreadMarker::new() else { return };
            // SAFETY: on macOS these are Tauri's NSWindow and the WKWebView in it; retaining them
            // keeps them valid, and this runs on the main thread.
            let (window, page) = unsafe {
                (Retained::retain(pw.ns_window() as *mut NSWindow), Retained::retain(pw.inner() as *mut NSView))
            };
            let (Some(window), Some(page)) = (window, page) else { return };
            STATE.with(|cell| {
                *cell.borrow_mut() = Some(State {
                    webview: handle,
                    window,
                    page,
                    observer: TitleBarObserver::new(mtm),
                    observed: None,
                    room: 0.0,
                    since_sent: 0,
                    was_full: false,
                    refocus: 0,
                })
            });
        });
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("mac-fullscreen".into()).spawn(move || loop {
        if app.get_webview_window("main").is_none() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let soon = match app.run_on_main_thread(move || {
            let _ = tx.send(update());
        }) {
            Ok(()) => rx.recv_timeout(Duration::from_secs(5)).unwrap_or(false),
            Err(_) => false,
        };
        if soon {
            std::thread::sleep(FAST_TICK);
        } else {
            std::thread::park_timeout(WINDOWED_TICK);
        }
    });
    if let Ok(handle) = spawned {
        let _ = WATCHER.set(handle.thread().clone());
    }
}
