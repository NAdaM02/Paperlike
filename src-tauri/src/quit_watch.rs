//! Quitting, made to finish.
//!
//! A close request hides the window at once; the page then saves the note, syncs, installs a
//! downloaded update and calls `exit_app` (App.tsx, NotebookView.tsx). On macOS that flow has
//! been seen to go quiet with the window already hidden, leaving Paperlike running invisibly.
//! So each step is written to `quit-log.txt` in the app data folder, and on macOS a watchdog
//! exits once the flow makes no progress for a while. The page stops the watchdog whenever it
//! stays open on purpose (Keep running in the tray, or a question for the user), and never
//! while a step is running: each step gives the next one time.

use std::io::Write;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};

/// No step at all after the close request: the page isn't handling it.
#[cfg(target_os = "macos")]
const FIRST_STEP: Duration = Duration::from_secs(15);
/// After a step: longer than the update check's and the exit sync's own 30 s limits.
const NEXT_STEP: Duration = Duration::from_secs(40);
/// Keep the log small: the newest lines are the useful ones.
const MAX_LOG_BYTES: u64 = 64 * 1024;

/// When the watchdog gives up, if it is running.
static DEADLINE: Mutex<Option<Instant>> = Mutex::new(None);

/// Appends a timestamped line to `quit-log.txt` (macOS, where quitting has stalled).
pub fn log(app: &AppHandle, line: &str) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let Some(state) = app.try_state::<crate::commands::AppState>() else { return };
    let path = state.paths.root.join("quit-log.txt");
    if std::fs::metadata(&path).map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{}] {line}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"));
    }
}

/// The window was asked to close and is now hidden: start (or restart) the watchdog.
pub fn close_requested(app: &AppHandle, quitting: bool) {
    log(app, if quitting { "quit requested; window hidden" } else { "window close requested; window hidden" });
    #[cfg(target_os = "macos")]
    {
        let mut deadline = DEADLINE.lock().unwrap_or_else(|e| e.into_inner());
        let start = deadline.is_none();
        *deadline = Some(Instant::now() + FIRST_STEP);
        if start {
            let app = app.clone();
            std::thread::spawn(move || watch(app));
        }
    }
}

#[cfg(target_os = "macos")]
fn watch(app: AppHandle) {
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let due = match *DEADLINE.lock().unwrap_or_else(|e| e.into_inner()) {
            None => return,
            Some(at) => Instant::now() >= at,
        };
        if due {
            log(&app, "no progress: exiting so Paperlike doesn't keep running hidden");
            crate::leave(&app);
        }
    }
}

/// The page finished a step of quitting; the next one gets its time.
#[tauri::command]
pub fn quit_step(app: AppHandle, step: String) {
    log(&app, &step);
    let mut deadline = DEADLINE.lock().unwrap_or_else(|e| e.into_inner());
    if deadline.is_some() {
        *deadline = Some(Instant::now() + NEXT_STEP);
    }
}

/// The page stays open on purpose (tray, or a question for the user): no exit.
#[tauri::command]
pub fn quit_cancel(app: AppHandle, reason: String) {
    log(&app, &format!("staying open: {reason}"));
    *DEADLINE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
