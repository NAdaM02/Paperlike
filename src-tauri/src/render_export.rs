//! Headless PDF export (`paperlike-render`, dev-plan B1, first slice).
//!
//! The app and the `paperlike` CLI both call `try_export`. It serves the print
//! page (`print.html`, the same `PdfStatic` component as PDF Preview) and the
//! note's media, then asks Chrome or Edge to print that page over the DevTools
//! protocol. If the print bundle or a browser is missing, the caller falls back
//! to the built-in printpdf exporter.
//!
//! `request_cancel` stops the browser for the export that is running and
//! returns "export cancelled", which must not fall through to printpdf.
//!
//! The browser is a pinned `chrome-headless-shell` (downloaded once into
//! `%LOCALAPPDATA%\Paperlike\cache\render`, checked against a fixed SHA-256). Until it
//! is there, Chrome or Edge on this PC prints. One browser stays warm for a minute after
//! an export, so a run of exports starts it once; each export gets its own tab.
//! On macOS the installed Chrome, Edge or Chromium prints instead, and nothing is downloaded.
//!
//! Not in this slice: a separate crate without Tauri, vector PDF pages via lopdf, bundled
//! fonts, or the Docker image. Set `PAPERLIKE_RENDER=0` to skip this path.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};

use crate::export::{self, ExportOptions};
use crate::media::{self, MediaInfo};
use crate::naming;
use crate::note::{self, NoteDocument};

/// Bumped at the start of each export. Cancel stores this value, so a click
/// only stops the export that was running, not the next one.
static EXPORT_GEN: AtomicU64 = AtomicU64::new(0);
static CANCEL_GEN: AtomicU64 = AtomicU64::new(0);
static RENDER_PID: AtomicU32 = AtomicU32::new(0);
static RENDER_PORT: AtomicU16 = AtomicU16::new(0);
static APP: OnceLock<AppHandle> = OnceLock::new();

/// Lets the pinned-browser download report its progress to the activity indicator.
pub fn install(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

fn begin_export() -> u64 {
    EXPORT_GEN.fetch_add(1, Ordering::SeqCst) + 1
}

fn is_cancelled(gen: u64) -> bool {
    gen != 0 && CANCEL_GEN.load(Ordering::SeqCst) == gen
}

/// True when Cancel was pressed for the PDF export that is running now, also while the
/// built-in exporter has taken over (it cannot be interrupted, so its file is dropped).
pub fn cancelled() -> bool {
    is_cancelled(EXPORT_GEN.load(Ordering::SeqCst))
}

/// Stops the headless browser for the export that is running now.
pub fn request_cancel() {
    let gen = EXPORT_GEN.load(Ordering::SeqCst);
    if gen == 0 {
        return;
    }
    CANCEL_GEN.store(gen, Ordering::SeqCst);
    let port = RENDER_PORT.load(Ordering::SeqCst);
    if port != 0 {
        close_browser(port);
    }
    let pid = RENDER_PID.load(Ordering::SeqCst);
    if pid != 0 {
        kill_pid(pid);
    }
}

fn kill_pid(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("/bin/kill").args(["-9", &pid.to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

/// Marks an error from placing the lecture pages, which a plain print can still recover from.
const STAMP_FAILED: &str = "lecture pages: ";

/// One browser job at a time (a PDF or an area picture): they share one profile folder.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// One note to print: its path, the file-stem title, and the optional header.
pub fn try_export(notes: &[(PathBuf, String, Option<String>)], dest: &Path, opts: &ExportOptions) -> Result<()> {
    // One export at a time: they share one browser profile, and a second browser on it would
    // take over from (and later close) the first. Cancel is counted only once the lock is ours.
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
    let gen = begin_export();
    if std::env::var("PAPERLIKE_RENDER").ok().as_deref() == Some("0") {
        bail!("paperlike-render is turned off");
    }
    if is_cancelled(gen) {
        bail!("export cancelled");
    }
    if notes.is_empty() {
        bail!("no notes to export");
    }
    let dist = print_dist().context("print bundle not built (npm run build)")?;
    let browser = find_browser().context("no Chrome or Edge to print with")?;
    match print_job(gen, &dist, &browser, notes, dest, opts, true) {
        // A lecture PDF that cannot be placed as vector pages is printed as pictures instead.
        Err(e) if !is_cancelled(gen) && e.to_string().starts_with(STAMP_FAILED) => {
            eprintln!("paperlike-render: {e:#}; printing the lecture pages as pictures");
            print_job(gen, &dist, &browser, notes, dest, opts, false)
        }
        other => other,
    }
}

/// One note rectangle as a PNG, drawn by the same page the PDF export prints (so math, ink and
/// highlighter blending match). `objects` are the editor's current ones, saved or not; their media
/// comes from the store. `dpi` 96 is one pixel per note unit.
pub fn try_render_area(objects: &[note::CanvasObject], x: f64, y: f64, w: f64, h: f64, dpi: f64, dest: &Path) -> Result<()> {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
    let gen = begin_export();
    if std::env::var("PAPERLIKE_RENDER").ok().as_deref() == Some("0") {
        bail!("paperlike-render is turned off");
    }
    let dist = print_dist().context("print bundle not built (npm run build)")?;
    let browser = find_browser().context("no Chrome or Edge to print with")?;
    let mut doc = note::NoteFile::new_empty().doc;
    doc.canvas.objects = objects.to_vec();
    let mut media: HashMap<String, MediaInfo> = HashMap::new();
    for o in objects {
        let key = match o {
            note::CanvasObject::Image(i) => &i.media,
            note::CanvasObject::Pdf(p) => &p.media,
            _ => continue,
        };
        if let Some(info) = media::info(key) {
            media.insert(key.clone(), info);
        }
    }
    let now = note::ts_rfc3339(doc.meta.created);
    let job = Job {
        stamp_ids: Vec::new(),
        page_numbers: false,
        export_date: false,
        date: String::new(),
        notes: vec![JobNote {
            payload: Payload {
                path: String::new(),
                title: "area".into(),
                display_title: "area".into(),
                empty_named: false,
                created: now.clone(),
                modified: now,
                doc,
                media,
            },
            sheet: SheetSize { w, h, margin: 0.0 },
            pages: vec![PrintPage {
                x,
                y,
                w,
                h,
                scale: 1.0,
                ox: 0.0,
                oy: 0.0,
                clip: true,
                ids: None,
                pdf_slots: None,
                title: None,
                title_block: 0.0,
                number: 1,
                total: 1,
                sections: None,
            }],
            fold_labels: HashMap::new(),
        }],
    };
    run_job(gen, &dist, &browser, job, &Output::Png { scale: (dpi / 96.0).clamp(0.75, 4.2), dest: dest.to_path_buf() }, false)
}

fn print_job(
    gen: u64,
    dist: &Path,
    browser: &Path,
    notes: &[(PathBuf, String, Option<String>)],
    dest: &Path,
    opts: &ExportOptions,
    stamp: bool,
) -> Result<()> {
    let job = build_job(notes, opts, stamp)?;
    run_job(gen, dist, browser, job, &Output::Pdf(dest.to_path_buf()), stamp)
}

/// What a job produces: a PDF of the sheets, or one PNG of a single sheet at `scale` pixels per DIP.
enum Output {
    Pdf(PathBuf),
    Png { scale: f64, dest: PathBuf },
}

fn run_job(gen: u64, dist: &Path, browser: &Path, job: Job, out: &Output, stamp: bool) -> Result<()> {
    let dest = match out {
        Output::Pdf(d) | Output::Png { dest: d, .. } => d.as_path(),
    };
    let (paper_w, paper_h) = job
        .notes
        .first()
        .map(|n| (n.sheet.w / 96.0, n.sheet.h / 96.0))
        .unwrap_or((794.0 / 96.0, 1123.0 / 96.0));
    let job_stamp_ids = job.stamp_ids.clone();
    let job_sheet = job.notes.first().map(|n| (n.sheet.w, n.sheet.h));
    let job_bytes = serde_json::to_vec(&job)?;

    let listener = TcpListener::bind("127.0.0.1:0").context("print server")?;
    let listener_port = listener.local_addr()?.port();
    let stop = Arc::new(AtomicBool::new(false));
    let server = spawn_server(listener, dist.to_path_buf(), job_bytes, Arc::clone(&stop));

    let mut session: Option<Browser> = None;
    let printed = (|| {
        if is_cancelled(gen) {
            bail!("export cancelled");
        }
        let b = checkout(browser)?;
        let port = b.port;
        session = Some(b);
        let (ws, tab) = new_tab(port)?;
        let mut socket = connect_devtools(&ws)?;
        cdp(
            &mut socket,
            gen,
            1,
            "Page.navigate",
            serde_json::json!({ "url": format!("http://127.0.0.1:{}/print.html", listener_port) }),
        )?;
        wait_ready(&mut socket, gen)?;
        if is_cancelled(gen) {
            bail!("export cancelled");
        }
        let stamps: Vec<crate::pdfstamp::Stamp> = if stamp && !job_stamp_ids.is_empty() {
            let r = cdp(
                &mut socket,
                gen,
                2,
                "Runtime.evaluate",
                serde_json::json!({ "expression": "JSON.stringify(window.__plStamps || [])", "returnByValue": true }),
            )?;
            let text = r.pointer("/result/value").and_then(|v| v.as_str()).unwrap_or("[]");
            serde_json::from_str(text).context("lecture page positions")?
        } else {
            Vec::new()
        };
        if let Output::Png { scale, .. } = out {
            let (w, h) = job_sheet.unwrap_or((800.0, 600.0));
            cdp(
                &mut socket,
                gen,
                4,
                "Emulation.setDeviceMetricsOverride",
                serde_json::json!({ "width": w.ceil(), "height": h.ceil(), "deviceScaleFactor": scale, "mobile": false }),
            )?;
            let shot = cdp(
                &mut socket,
                gen,
                5,
                "Page.captureScreenshot",
                serde_json::json!({
                    "format": "png",
                    "clip": { "x": 0, "y": 0, "width": w, "height": h, "scale": 1 },
                    "captureBeyondViewport": false
                }),
            )?;
            let data = shot.get("data").and_then(|v| v.as_str()).context("Chrome returned no picture")?;
            let bytes = B64.decode(data).context("picture was not base64")?;
            drop(socket);
            close_tab(port, &tab);
            if let Some(parent) = dest.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            fs::write(dest, &bytes).with_context(|| format!("write {}", dest.display()))?;
            return Ok(());
        }
        let result = cdp(
            &mut socket,
            gen,
            3,
            "Page.printToPDF",
            serde_json::json!({
                "printBackground": true,
                "preferCSSPageSize": true,
                "displayHeaderFooter": false,
                "paperWidth": paper_w,
                "paperHeight": paper_h,
                "scale": 1,
                "marginTop": 0,
                "marginBottom": 0,
                "marginLeft": 0,
                "marginRight": 0
            }),
        );
        if is_cancelled(gen) {
            bail!("export cancelled");
        }
        let result = result?;
        let data = result
            .get("data")
            .and_then(|v| v.as_str())
            .context("Chrome returned no PDF")?;
        let mut bytes = B64.decode(data).context("PDF was not base64")?;
        if !bytes.starts_with(b"%PDF") {
            bail!("Chrome did not return a PDF");
        }
        if !stamps.is_empty() {
            bytes = crate::pdfstamp::apply(&bytes, &stamps, media::read_all)
                .map_err(|e| anyhow::anyhow!("{STAMP_FAILED}{e:#}"))?;
        }
        drop(socket);
        close_tab(port, &tab);
        if let Some(parent) = dest.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        fs::write(dest, &bytes).with_context(|| format!("write {}", dest.display()))?;
        Ok(())
    })();
    // A browser that printed fine stays warm for the next export; any other one is closed.
    if let (Ok(()), Some(b)) = (&printed, session.take()) {
        checkin(b, browser);
    }

    stop.store(true, Ordering::SeqCst);
    let _ = server.join();
    match printed {
        Err(_) if is_cancelled(gen) => bail!("export cancelled"),
        other => other,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Job {
    /// PDF objects (by id) whose pages are placed as vector graphics after printing.
    stamp_ids: Vec<String>,
    page_numbers: bool,
    export_date: bool,
    date: String,
    notes: Vec<JobNote>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JobNote {
    payload: Payload,
    sheet: SheetSize,
    pages: Vec<PrintPage>,
    /// Collapsed folds' labels (L1, ...), drawn beside their markers.
    fold_labels: HashMap<String, String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Payload {
    path: String,
    title: String,
    display_title: String,
    empty_named: bool,
    created: String,
    modified: String,
    doc: NoteDocument,
    media: HashMap<String, MediaInfo>,
}

#[derive(Serialize)]
struct SheetSize {
    w: f64,
    h: f64,
    margin: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PrintPage {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    scale: f64,
    ox: f64,
    oy: f64,
    clip: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pdf_slots: Option<Vec<[f64; 4]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    title_block: f64,
    number: usize,
    total: usize,
    /// A fold appendix sheet (`export::fold_appendix`); `from_page` counts across the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    sections: Option<Vec<export::FoldSection>>,
}

fn build_job(notes: &[(PathBuf, String, Option<String>)], opts: &ExportOptions, stamp: bool) -> Result<Job> {
    let mut built = Vec::with_capacity(notes.len());
    let mut page_count = 0usize;
    for (path, title, header) in notes {
        let indexed = media::index_note(path).with_context(|| format!("read {}", path.display()))?;
        let mut doc = note::load_note_document(path).with_context(|| format!("read {}", path.display()))?;
        note::rename_media(&mut doc, &indexed.renames);
        let file = note::NoteFile { doc: doc.clone(), media: HashMap::new() };
        let paged = export::is_paged(&file);
        let with_title = !paged && header.as_ref().is_some_and(|h| !h.trim().is_empty());
        let rects = export::layout_pages(&file, with_title);
        if rects.is_empty() {
            bail!("{} has no pages", path.display());
        }
        let (w, h) = export::sheet_dip(&file);
        page_count += rects.len();
        built.push((path, title, header, doc, indexed.media, w, h, paged, with_title, rects));
    }
    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
    let mut number = 1usize;
    let mut out = Vec::with_capacity(built.len());
    for (path, title, header, doc, media, w, h, paged, with_title, rects) in built {
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| title.clone());
        let fold_labels = export::fold_label_map(&note::NoteFile { doc: doc.clone(), media: HashMap::new() });
        let first_page = number - 1;
        let pages = rects
            .into_iter()
            .enumerate()
            .map(|(i, r)| {
                let page = PrintPage {
                    x: r.x,
                    y: r.y,
                    w: r.w,
                    h: r.h,
                    scale: r.scale,
                    ox: r.ox,
                    oy: r.oy,
                    clip: r.clip,
                    ids: r.ids,
                    pdf_slots: r.pdf_slots,
                    title: (i == 0 && with_title).then(|| header.clone().unwrap_or_default()),
                    title_block: if i == 0 && with_title { export::EXPORT_TITLE_BLOCK_DIP } else { 0.0 },
                    number,
                    total: page_count,
                    sections: r.sections.map(|secs| {
                        secs.into_iter()
                            .map(|mut s| {
                                s.from_page = s.from_page.map(|p| p + first_page);
                                s
                            })
                            .collect()
                    }),
                };
                number += 1;
                page
            })
            .collect();
        out.push(JobNote {
            payload: Payload {
                path: path.display().to_string(),
                title: title.clone(),
                display_title: naming::display_title(&stem),
                empty_named: naming::is_empty_named(&stem),
                created: note::ts_rfc3339(doc.meta.created),
                modified: note::ts_rfc3339(doc.meta.modified),
                doc,
                media,
            },
            sheet: SheetSize {
                w,
                h,
                margin: if paged { 0.0 } else { export::EXPORT_MARGIN_DIP },
            },
            pages,
            fold_labels,
        });
    }
    let mut stamp_ids: Vec<String> = Vec::new();
    if stamp {
        for n in &out {
            stamp_ids.extend(stampable_pdfs(&n.payload.doc.canvas.objects));
        }
    }
    Ok(Job {
        stamp_ids,
        page_numbers: opts.page_numbers,
        export_date: opts.export_date,
        date,
        notes: out,
    })
}

/// The PDF objects that can go in as vector pages. Those pages sit under everything Chrome
/// prints, so a PDF cannot be one when a PDF that is printed as pictures (cover-up masks, or a
/// file that is missing) lies over the same area at a lower z: that one would draw over it.
fn stampable_pdfs(objects: &[note::CanvasObject]) -> Vec<String> {
    // (id, z, bounding box, printed as pictures)
    type Entry<'a> = (&'a str, i32, (f64, f64, f64, f64), bool);
    let pdfs: Vec<Entry> = objects
        .iter()
        .filter_map(|o| match o {
            note::CanvasObject::Pdf(p) => Some((p.id.as_str(), p.z, o.bbox(), !p.masks.is_empty() || !media::exists(&p.media))),
            _ => None,
        })
        .collect();
    let overlaps = |a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)| a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3;
    let mut pictures: std::collections::HashSet<&str> = pdfs.iter().filter(|p| p.3).map(|p| p.0).collect();
    loop {
        let before = pictures.len();
        for t in &pdfs {
            if !pictures.contains(t.0) && pdfs.iter().any(|r| pictures.contains(r.0) && r.1 < t.1 && overlaps(r.2, t.2)) {
                pictures.insert(t.0);
            }
        }
        if pictures.len() == before {
            break;
        }
    }
    pdfs.iter().filter(|p| !pictures.contains(p.0)).map(|p| p.0.to_string()).collect()
}

/// The app folder, when `dir` is the `cli` folder the Windows installer puts the command line
/// program in.
pub(crate) fn above_cli(dir: &Path) -> Option<&Path> {
    dir.parent().filter(|_| dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("cli")))
}

fn print_dist() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(p) = std::env::var("PAPERLIKE_PRINT_DIST") {
        candidates.push(PathBuf::from(p));
    }
    // An installed app (and its `paperlike` CLI) uses the bundle shipped beside it.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("print"));
            candidates.push(dir.join("resources").join("print"));
            candidates.extend(above_cli(dir).map(|app| app.join("print")));
            // macOS: the exe is in Paperlike.app/Contents/MacOS and bundled resources in Contents/Resources
            // (tauri.macos.conf.json lists the folder, so it keeps its resources/print path).
            #[cfg(target_os = "macos")]
            if let Some(contents) = dir.parent() {
                candidates.push(contents.join("Resources").join("resources").join("print"));
                candidates.push(contents.join("Resources").join("print"));
            }
        }
    }
    // Development: the frontend as `npm run build` made it.
    candidates.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../dist")));
    candidates.into_iter().find(|p| p.join("print.html").is_file())
}

fn find_browser() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("PAPERLIKE_BROWSER") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let pinned = shell_exe();
    if pinned.is_file() {
        return Some(pinned);
    }
    // This export uses a browser already on the PC; the pinned one arrives for the next.
    fetch_shell_in_background();
    let local = std::env::var("LOCALAPPDATA").ok();
    let mut candidates = Vec::new();
    if let Some(local) = &local {
        candidates.push(PathBuf::from(local).join("Google").join("Chrome").join("Application").join("chrome.exe"));
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        candidates.push(PathBuf::from(&pf).join("Google").join("Chrome").join("Application").join("chrome.exe"));
        candidates.push(PathBuf::from(&pf).join("Microsoft").join("Edge").join("Application").join("msedge.exe"));
    }
    if let Ok(pf) = std::env::var("ProgramFiles(x86)") {
        candidates.push(PathBuf::from(&pf).join("Microsoft").join("Edge").join("Application").join("msedge.exe"));
        candidates.push(PathBuf::from(pf).join("Google").join("Chrome").join("Application").join("chrome.exe"));
    }
    // macOS: Chrome, Edge or Chromium where their installers put them. No pinned copy is downloaded on a Mac.
    #[cfg(target_os = "macos")]
    {
        let apps = ["Google Chrome.app/Contents/MacOS/Google Chrome", "Microsoft Edge.app/Contents/MacOS/Microsoft Edge", "Chromium.app/Contents/MacOS/Chromium"];
        let mut roots = vec![PathBuf::from("/Applications")];
        if let Some(home) = crate::state::home_dir() { roots.push(home.join("Applications")); }
        for root in &roots { for app in apps { candidates.push(root.join(app)); } }
    }
    candidates.into_iter().find(|p| p.is_file())
}

// ---- the pinned browser -----------------------------------------------------------------

/// Chrome for Testing build the PDFs are made with: same engine on every PC (and a server).
const SHELL_VERSION: &str = "158.0.8127.88";
const SHELL_URL: &str =
    "https://storage.googleapis.com/chrome-for-testing-public/158.0.8127.88/win64/chrome-headless-shell-win64.zip";
const SHELL_SHA256: &str = "e935ea2d4633495b5e9ab7bc66bcd982806329c0ee9ecbafc1ac9596a3b34cdb";
const SHELL_BYTES: u64 = 127_879_225;

fn render_root() -> PathBuf {
    crate::state::cache_dir("render")
}

/// The browser's profile folder. Tests get their own, so they never stop or share the browser
/// of an app that is running.
fn profile_dir() -> PathBuf {
    #[cfg(test)]
    return crate::state::cache_dir("render-test").join("profile");
    #[cfg(not(test))]
    render_root().join("profile")
}

fn shell_exe() -> PathBuf {
    render_root().join(SHELL_VERSION).join("chrome-headless-shell-win64").join("chrome-headless-shell.exe")
}

fn emit_download(state: &str, percent: u64) {
    if let Some(app) = APP.get() {
        let _ = app.emit("render-download", serde_json::json!({ "state": state, "percent": percent }));
    }
}

/// Starts the one-time download unless it is running, failed already this session, or
/// this is a test or another platform.
fn fetch_shell_in_background() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !cfg!(windows) || cfg!(test) || std::env::var_os("PAPERLIKE_NO_DOWNLOAD").is_some() {
        return;
    }
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    thread::spawn(|| {
        emit_download("running", 0);
        match fetch_shell() {
            Ok(()) => emit_download("done", 100),
            Err(e) => {
                eprintln!("paperlike-render: could not get the pinned browser: {e:#}");
                emit_download("error", 0);
            }
        }
    });
}

fn fetch_shell() -> Result<()> {
    let root = render_root();
    fs::create_dir_all(&root)?;
    let part = root.join(format!("{SHELL_VERSION}.zip.part"));
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .build();
    let mut reader = agent.get(SHELL_URL).call().context("download")?.into_reader();
    let mut file = File::create(&part)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let (mut got, mut shown) = (0u64, 0u64);
    loop {
        let n = reader.read(&mut buf).context("download")?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        got += n as u64;
        let percent = (got * 100 / SHELL_BYTES).min(99);
        if percent != shown {
            shown = percent;
            emit_download("running", percent);
        }
    }
    drop(file);
    if crate::atomic::hex(&hasher.finalize()) != SHELL_SHA256 {
        let _ = fs::remove_file(&part);
        bail!("the download does not match the pinned hash");
    }
    let tmp = root.join(format!("{SHELL_VERSION}.tmp"));
    let _ = fs::remove_dir_all(&tmp);
    zip::ZipArchive::new(File::open(&part)?)?.extract(&tmp).context("unpack")?;
    let dest = root.join(SHELL_VERSION);
    let _ = fs::remove_dir_all(&dest);
    fs::rename(&tmp, &dest)?;
    let _ = fs::remove_file(&part);
    // Older pinned versions are no longer used.
    for e in fs::read_dir(&root)?.flatten() {
        if e.file_name().to_string_lossy() != SHELL_VERSION && e.path().is_dir() {
            let _ = fs::remove_dir_all(e.path());
        }
    }
    Ok(())
}

// ---- one warm browser -------------------------------------------------------------------

struct Warm {
    browser: Browser,
    exe: PathBuf,
    idle_since: Instant,
}

static WARM: Mutex<Option<Warm>> = Mutex::new(None);
/// A browser left running after an export closes itself after this long.
const WARM_FOR: Duration = Duration::from_secs(60);

fn warm() -> std::sync::MutexGuard<'static, Option<Warm>> {
    WARM.lock().unwrap_or_else(|p| p.into_inner())
}

/// The warm browser if it is the right one and still answers, else a new one.
fn checkout(exe: &Path) -> Result<Browser> {
    let held = warm().take();
    if let Some(w) = held {
        if w.exe == exe && w.browser.answers() {
            w.browser.claim();
            return Ok(w.browser);
        }
    }
    Browser::launch(exe)
}

fn checkin(browser: Browser, exe: &Path) {
    browser.release();
    *warm() = Some(Warm { browser, exe: exe.to_path_buf(), idle_since: Instant::now() });
    static REAPER: AtomicBool = AtomicBool::new(false);
    if !REAPER.swap(true, Ordering::SeqCst) {
        thread::spawn(|| loop {
            thread::sleep(Duration::from_secs(10));
            let mut held = warm();
            if held.as_ref().is_some_and(|w| w.idle_since.elapsed() > WARM_FOR) {
                held.take();
            }
        });
    }
}

/// Closes the warm browser: call when the app or the CLI is about to exit.
pub fn shutdown() {
    warm().take();
}

/// Calls `shutdown` when dropped (the CLI keeps one for a whole run).
pub struct ShutdownGuard;

impl Drop for ShutdownGuard {
    fn drop(&mut self) {
        shutdown();
    }
}

fn http() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(5)).build()
}

/// A fresh tab for one export: its DevTools address and id.
fn new_tab(port: u16) -> Result<(String, String)> {
    let body = http().put(&format!("http://127.0.0.1:{port}/json/new?about:blank")).call().context("new tab")?.into_string()?;
    let v: serde_json::Value = serde_json::from_str(&body).context("new tab")?;
    let ws = v.get("webSocketDebuggerUrl").and_then(|x| x.as_str()).context("tab has no DevTools address")?;
    let id = v.get("id").and_then(|x| x.as_str()).unwrap_or_default();
    Ok((ws.to_string(), id.to_string()))
}

fn close_tab(port: u16, id: &str) {
    let _ = http().get(&format!("http://127.0.0.1:{port}/json/close/{id}")).call();
}

/// Asks the browser to quit. It works even when the process we started was only a launcher
/// that has already exited (Edge does that), which killing our child cannot reach.
fn close_browser(port: u16) {
    let Ok(res) = http().get(&format!("http://127.0.0.1:{port}/json/version")).call() else { return };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&res.into_string().unwrap_or_default()) else { return };
    let Some(ws) = v.get("webSocketDebuggerUrl").and_then(|x| x.as_str()) else { return };
    if let Ok(mut socket) = connect_devtools(ws) {
        let _ = socket.send(tungstenite::Message::Text(r#"{"id":1,"method":"Browser.close"}"#.into()));
        let _ = socket.flush();
    }
}

struct Browser {
    child: Child,
    port: u16,
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.release();
        close_browser(self.port);
        kill_pid(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Browser {
    /// Cancel reaches this browser while it is printing.
    fn claim(&self) {
        RENDER_PID.store(self.child.id(), Ordering::SeqCst);
        RENDER_PORT.store(self.port, Ordering::SeqCst);
    }

    fn release(&self) {
        if RENDER_PORT.load(Ordering::SeqCst) == self.port {
            RENDER_PID.store(0, Ordering::SeqCst);
            RENDER_PORT.store(0, Ordering::SeqCst);
        }
    }

    fn answers(&self) -> bool {
        http().get(&format!("http://127.0.0.1:{}/json/version", self.port)).call().is_ok()
    }

    /// Starts a browser; when that fails because an earlier one (from a crashed run) still
    /// holds the profile, stops it and tries once more.
    fn launch(exe: &Path) -> Result<Self> {
        match Self::launch_once(exe) {
            Ok(b) => Ok(b),
            Err(_) => {
                kill_stale(&profile_dir());
                thread::sleep(Duration::from_millis(500));
                Self::launch_once(exe)
            }
        }
    }

    fn launch_once(exe: &Path) -> Result<Self> {
        // One profile folder for every launch. Chromium gives its cache folder an ACL that only
        // its own sandbox can open, so a folder per launch could never be deleted and would pile
        // up. A browser still holding the folder is closed before a new one starts.
        let dir = profile_dir();
        fs::create_dir_all(&dir)?;
        let _ = fs::remove_file(dir.join("DevToolsActivePort"));
        let mut cmd = Command::new(exe);
        // macOS: a fresh profile would ask for the login keychain ("Chrome Safe Storage").
        #[cfg(target_os = "macos")]
        cmd.arg("--use-mock-keychain");
        cmd.args([
            "--headless=new",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--hide-scrollbars",
            // No crash reporter: Edge leaves its helper process running after the browser exits.
            "--disable-crash-reporter",
            "--disable-breakpad",
            "--force-device-scale-factor=1",
            "--remote-debugging-port=0",
        ])
        .arg(format!("--user-data-dir={}", dir.display()))
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn().with_context(|| format!("start {}", exe.display()))?;
        let port = match wait_devtools_port(&mut child, &dir) {
            Ok(port) => port,
            Err(e) => {
                kill_pid(child.id());
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        };
        let browser = Self { child, port };
        browser.claim();
        Ok(browser)
    }
}

/// Stops browsers still running on `profile`: a crash can leave one behind, and it would
/// keep every new launch from starting.
fn kill_stale(profile: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let pattern = profile.display().to_string().replace('\'', "''");
        let script = format!(
            "Get-CimInstance Win32_Process | Where-Object {{ $_.CommandLine -like '*{pattern}*' }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }}"
        );
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("/usr/bin/pkill").arg("-f").arg(format!("user-data-dir={}", profile.display())).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = profile;
}

/// Chromium writes its DevTools port to `DevToolsActivePort` in the profile folder: the port
/// on the first line, then a path. Edge never prints "DevTools listening" on stderr, and its
/// first process can be a launcher that exits while the browser runs on.
fn wait_devtools_port(child: &mut Child, dir: &Path) -> Result<u16> {
    let file = dir.join("DevToolsActivePort");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if let Some(port) = fs::read_to_string(&file).ok().as_deref().and_then(parse_active_port) {
            return Ok(port);
        }
        if start.elapsed() > Duration::from_secs(5) && matches!(child.try_wait(), Ok(Some(_))) {
            bail!("browser exited before DevTools opened");
        }
        thread::sleep(Duration::from_millis(50));
    }
    bail!("browser did not open a DevTools port");
}

fn parse_active_port(text: &str) -> Option<u16> {
    // Two lines: a file still being written has only the first.
    let (port, rest) = text.split_once('\n')?;
    (!rest.trim().is_empty()).then(|| port.trim().parse().ok()).flatten()
}

type Socket = tungstenite::WebSocket<TcpStream>;

/// A DevTools socket that can never block for good: connecting, writing and the handshake have
/// time limits, and reads return every second so `cdp` can check Cancel and its own deadline.
fn connect_devtools(url: &str) -> Result<Socket> {
    let parsed = url::Url::parse(url).context("devtools address")?;
    let addr = std::net::SocketAddr::new(parsed.host_str().unwrap_or("127.0.0.1").parse().context("devtools host")?, parsed.port().context("devtools port")?);
    let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).context("devtools connect")?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut config = tungstenite::protocol::WebSocketConfig::default();
    config.max_message_size = Some(256 * 1024 * 1024);
    config.max_frame_size = Some(256 * 1024 * 1024);
    let (socket, _) = tungstenite::client::client_with_config(url, stream, Some(config)).map_err(|e| anyhow::anyhow!("devtools handshake: {e}"))?;
    socket.get_ref().set_read_timeout(Some(Duration::from_secs(1)))?;
    Ok(socket)
}

fn cdp(
    socket: &mut Socket,
    gen: u64,
    id: u64,
    method: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value> {
    if is_cancelled(gen) {
        bail!("export cancelled");
    }
    let text = serde_json::json!({ "id": id, "method": method, "params": params }).to_string();
    socket.send(tungstenite::Message::Text(text.into())).context("devtools send")?;
    let start = Instant::now();
    loop {
        if is_cancelled(gen) {
            bail!("export cancelled");
        }
        if start.elapsed() > Duration::from_secs(60) {
            bail!("{method} timed out");
        }
        let msg = match socket.read() {
            Ok(msg) => msg,
            // Nothing arrived this second: look at Cancel and the deadline again.
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
            Err(e) => {
                if is_cancelled(gen) {
                    bail!("export cancelled");
                }
                return Err(e).context("devtools read");
            }
        };
        match msg {
            tungstenite::Message::Text(body) => {
                let v: serde_json::Value = serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
                if v.get("id").and_then(|n| n.as_u64()) != Some(id) {
                    continue;
                }
                if let Some(err) = v.get("error") {
                    bail!("{method}: {err}");
                }
                return Ok(v.get("result").cloned().unwrap_or(serde_json::Value::Null));
            }
            tungstenite::Message::Ping(payload) => {
                socket.send(tungstenite::Message::Pong(payload)).ok();
            }
            tungstenite::Message::Close(_) => {
                if is_cancelled(gen) {
                    bail!("export cancelled");
                }
                bail!("browser closed DevTools during {method}");
            }
            _ => {}
        }
    }
}

fn wait_ready(socket: &mut Socket, gen: u64) -> Result<()> {
    let start = Instant::now();
    let mut id = 10u64;
    while start.elapsed() < Duration::from_secs(45) {
        if is_cancelled(gen) {
            bail!("export cancelled");
        }
        id += 1;
        let result = cdp(
            socket,
            gen,
            id,
            "Runtime.evaluate",
            serde_json::json!({
                "expression": "document.documentElement.dataset.ready || ''",
                "returnByValue": true
            }),
        )?;
        let value = result.pointer("/result/value").and_then(|v| v.as_str()).unwrap_or("");
        if value == "1" {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(150));
    }
    bail!("print page was not ready");
}

fn spawn_server(listener: TcpListener, dist: PathBuf, job: Vec<u8>, stop: Arc<AtomicBool>) -> thread::JoinHandle<()> {
    let job = Arc::new(job);
    thread::spawn(move || {
        listener.set_nonblocking(true).ok();
        while !stop.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    // macOS (BSD) hands out accepted sockets non-blocking, like the listener above,
                    // so a large file (the 1.7 MB script chunk) stopped part way with WouldBlock and
                    // the print page never loaded. Each connection is served blocking, with timeouts.
                    #[cfg(not(windows))]
                    let _ = stream.set_nonblocking(false);
                    let dist = dist.clone();
                    let job = Arc::clone(&job);
                    thread::spawn(move || {
                        let _ = handle_client(stream, &dist, &job);
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(30)),
                Err(_) => break,
            }
        }
    })
}

fn handle_client(mut stream: TcpStream, dist: &Path, job: &[u8]) -> Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let (method, target, headers) = read_request(&mut stream)?;
    // Only the print page itself talks to this server. A web page that rebinds its own
    // host name to 127.0.0.1 would send another Host header.
    let host_ok = headers.iter().any(|(k, v)| k == "host" && v.starts_with("127.0.0.1:"));
    if !host_ok {
        return write_bytes(&mut stream, "403 Forbidden", &[], b"");
    }
    if method == "OPTIONS" {
        return write_bytes(&mut stream, "204 No Content", &[], &[]);
    }
    let path = target.split('?').next().unwrap_or("/");
    if path == "/job.json" {
        return write_bytes(
            &mut stream,
            "200 OK",
            &[("Content-Type", "application/json"), ("Cache-Control", "no-store")],
            job,
        );
    }
    if let Some(name) = path.strip_prefix("/media/") {
        let name = percent_decode(name);
        if name.is_empty() || name.contains("..") || name.contains('/') || name.contains('\\') {
            return write_bytes(&mut stream, "404 Not Found", &[], b"");
        }
        let key = format!("media/{name}");
        let info = media::info(&key);
        let size = info.as_ref().map(|i| i.size).unwrap_or(0);
        let mime = info.map(|i| i.mime).unwrap_or_else(|| "application/octet-stream".into());
        let range = headers.iter().find(|(k, _)| k == "range").map(|(_, v)| v.as_str());
        if let Some(header) = range {
            let Some((start, end)) = parse_byte_range(header, size) else {
                return write_bytes(
                    &mut stream,
                    "416 Range Not Satisfiable",
                    &[("Content-Range", &format!("bytes */{size}"))],
                    b"",
                );
            };
            let bytes = media::read_range(&key, start, end).unwrap_or_default();
            return write_bytes(
                &mut stream,
                "206 Partial Content",
                &[
                    ("Content-Type", &mime),
                    ("Accept-Ranges", "bytes"),
                    ("Content-Range", &format!("bytes {start}-{end}/{size}")),
                    ("Cache-Control", "no-store"),
                ],
                &bytes,
            );
        }
        let bytes = media::read_all(&key).unwrap_or_default();
        return write_bytes(
            &mut stream,
            "200 OK",
            &[("Content-Type", &mime), ("Accept-Ranges", "bytes"), ("Cache-Control", "no-store")],
            &bytes,
        );
    }
    let rel = if path == "/" { "print.html" } else { path.trim_start_matches('/') };
    let Some(file) = safe_dist_file(dist, rel) else {
        return write_bytes(&mut stream, "404 Not Found", &[], b"");
    };
    let mut bytes = Vec::new();
    File::open(&file)?.read_to_end(&mut bytes)?;
    let mime = mime_of_file(&file);
    write_bytes(&mut stream, "200 OK", &[("Content-Type", mime), ("Cache-Control", "no-store")], &bytes)
}

/// Method, target and lower-cased headers of one request.
type Request = (String, String, Vec<(String, String)>);

fn read_request(stream: &mut TcpStream) -> Result<Request> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        if buf.len() > 65_536 {
            bail!("request headers too large");
        }
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            bail!("client closed");
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let text = String::from_utf8_lossy(&buf);
    let head = text.split("\r\n\r\n").next().unwrap_or("");
    let mut lines = head.split("\r\n");
    let request = lines.next().unwrap_or("");
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let headers = lines
        .filter_map(|line| {
            let (k, v) = line.split_once(':')?;
            Some((k.trim().to_ascii_lowercase(), v.trim().to_string()))
        })
        .collect();
    Ok((method, target, headers))
}

fn write_bytes(stream: &mut TcpStream, status: &str, headers: &[(&str, &str)], body: &[u8]) -> Result<()> {
    let mut head = format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
    for (k, v) in headers {
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    Ok(())
}

fn parse_byte_range(header: &str, size: u64) -> Option<(u64, u64)> {
    let rest = header.trim().strip_prefix("bytes=")?;
    let (a, b) = rest.split_once('-')?;
    if size == 0 {
        return None;
    }
    let start: u64 = if a.is_empty() { 0 } else { a.parse().ok()? };
    let end: u64 = if b.is_empty() { size - 1 } else { b.parse().ok()? };
    if start >= size {
        return None;
    }
    let end = end.min(size - 1);
    (start <= end).then_some((start, end))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(n) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16) {
                out.push(n);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn safe_dist_file(dist: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains("..") {
        return None;
    }
    let dist = dist.canonicalize().ok()?;
    let path = dist.join(rel);
    let path = path.canonicalize().ok()?;
    path.starts_with(&dist).then_some(path)
}

fn mime_of_file(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devtools_port_is_the_first_line_of_the_active_port_file() {
        assert_eq!(parse_active_port("9222\n/devtools/browser/abc"), Some(9222));
        assert_eq!(parse_active_port("9222"), None, "still being written");
        assert_eq!(parse_active_port("nothing\n/x"), None);
    }

    #[test]
    fn byte_range_is_inclusive() {
        assert_eq!(parse_byte_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=10-", 50), Some((10, 49)));
        assert_eq!(parse_byte_range("bytes=50-10", 40), None);
    }

    /// Every sheet becomes exactly one PDF page: no blank pages after the last one, and not
    /// just the first (the app shell once hid everything past one window height).
    #[test]
    fn headless_export_has_one_page_per_sheet() {
        if print_dist().is_none() || find_browser().is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pl-render-pages-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let note_path = dir.join("long.note");
        let dest = dir.join("long.pdf");
        let mut note = note::NoteFile::new_empty();
        for (i, y) in [60.0, 1500.0, 3000.0].into_iter().enumerate() {
            let obj = serde_json::from_value(serde_json::json!({
                "type": "text", "id": format!("t{i}"), "x": 80.0, "y": y, "z": i + 1, "width": 520.0,
                "blocks": [{ "kind": "p", "runs": [{ "text": format!("page marker {i}") }] }]
            }))
            .unwrap();
            note.doc.canvas.objects.push(obj);
        }
        note::save_note(&note_path, &mut note).unwrap();
        let file = note::NoteFile { doc: note::load_note_document(&note_path).unwrap(), media: HashMap::new() };
        let sheets = export::layout_pages(&file, false).len();
        assert!(sheets >= 3, "the test note should span pages");
        let opts = ExportOptions { format: "pdf".into(), page_numbers: false, title_header: None, export_date: false, geometry_block: false };
        try_export(&[(note_path, "long".into(), None)], &dest, &opts).unwrap();
        let bytes = fs::read(&dest).unwrap();
        let needle = b"/Type /Page";
        let pages = bytes
            .windows(needle.len() + 1)
            .filter(|w| &w[..needle.len()] == needle && !w[needle.len()].is_ascii_alphabetic())
            .count();
        assert_eq!(pages, sheets);
        let _ = fs::remove_dir_all(&dir);
        shutdown();
    }

    /// A portrait note and a landscape note merged into one PDF keep their own paper size.
    #[test]
    fn merged_export_keeps_each_notes_paper_size() {
        if print_dist().is_none() || find_browser().is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pl-render-mixed-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut items = Vec::new();
        for (name, landscape) in [("tall", false), ("wide", true)] {
            let path = dir.join(format!("{name}.note"));
            let mut note = note::NoteFile::new_empty();
            if landscape {
                note.doc.canvas.extra.insert("page_orientation".into(), "landscape".into());
            }
            let obj = serde_json::from_value(serde_json::json!({
                "type": "text", "id": "t1", "x": 80.0, "y": 80.0, "z": 1, "width": 400.0,
                "blocks": [{ "kind": "p", "runs": [{ "text": name }] }]
            }))
            .unwrap();
            note.doc.canvas.objects.push(obj);
            note::save_note(&path, &mut note).unwrap();
            items.push((path, name.to_string(), Some(name.to_string())));
        }
        let dest = dir.join("both.pdf");
        let opts = ExportOptions { format: "pdf".into(), page_numbers: false, title_header: None, export_date: false, geometry_block: false };
        try_export(&items, &dest, &opts).unwrap();
        let doc = lopdf::Document::load(&dest).unwrap();
        let sizes: Vec<(i32, i32)> = doc
            .get_pages()
            .values()
            .map(|id| {
                let b = doc.get_dictionary(*id).unwrap().get(b"MediaBox").unwrap().as_array().unwrap().clone();
                let n = |i: usize| b[i].as_float().unwrap() as i32;
                (n(2) - n(0), n(3) - n(1))
            })
            .collect();
        assert_eq!(sizes.len(), 2);
        assert!(sizes[0].0 < sizes[0].1, "first page should be portrait: {sizes:?}");
        assert!(sizes[1].0 > sizes[1].1, "second page should be landscape: {sizes:?}");
        let _ = fs::remove_dir_all(&dir);
        shutdown();
    }

    /// A lecture PDF in a note comes out as vector graphics (a Form XObject), not as a picture.
    #[test]
    fn headless_export_places_lecture_pages_as_vector_graphics() {
        if print_dist().is_none() || find_browser().is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pl-render-vec-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let note_path = dir.join("lecture.note");
        let dest = dir.join("lecture.pdf");
        let lecture = crate::pdfstamp::tests::page_pdf(400.0, 200.0, 0);
        let (key, _) = media::put_bytes(&lecture, "pdf").unwrap();
        let mut note = note::NoteFile::new_empty();
        let obj = serde_json::from_value(serde_json::json!({
            "type": "pdf", "id": "p1", "x": 60.0, "y": 60.0, "z": 1, "media": key,
            "pages": [1], "aspects": [0.5], "layout": "stack", "pageWidth": 400.0, "gap": 14.0
        }))
        .unwrap();
        note.doc.canvas.objects.push(obj);
        note.media.insert(key, lecture);
        note::save_note(&note_path, &mut note).unwrap();
        let opts = ExportOptions { format: "pdf".into(), page_numbers: false, title_header: None, export_date: false, geometry_block: false };
        try_export(&[(note_path, "lecture".into(), None)], &dest, &opts).unwrap();
        let bytes = fs::read(&dest).unwrap();
        assert!(bytes.windows(4).any(|w| w == b"PLS0"), "the lecture page was not placed as a form");
        let _ = fs::remove_dir_all(&dir);
        shutdown();
    }

    /// A note with every kind of fold, exported by the browser and by the built-in exporter to
    /// `%TEMP%\\paperlike-perf\\folds-browser.pdf` and `folds-builtin.pdf`, to look at
    /// (e.g. `pdftoppm -png`). No media, so nothing lands in the app's media store.
    /// `cargo test --lib fold_export_sample -- --ignored --nocapture`; set `PAPERLIKE_PRINT_DIST`
    /// to a fresh `vite build` of the frontend.
    #[test]
    #[ignore]
    fn fold_export_sample() {
        let dir = std::env::temp_dir().join("paperlike-perf");
        fs::create_dir_all(&dir).unwrap();
        let note_path = dir.join("folds.note");
        let o = |v: serde_json::Value| -> note::CanvasObject { serde_json::from_value(v).unwrap() };
        let text = |id: &str, x: f64, y: f64, t: &str| {
            o(serde_json::json!({ "type": "text", "id": id, "x": x, "y": y, "z": 3, "width": 520.0,
                "blocks": [{ "kind": "p", "runs": [{ "text": t }] }] }))
        };
        let wave = |id: &str, x: f64, y: f64, color: &str| {
            let pts: Vec<[f64; 2]> = (0..60).map(|k| [k as f64 * 6.0, ((k as f64) / 4.0).sin() * 14.0 + 14.0]).collect();
            o(serde_json::json!({ "type": "drawing", "id": id, "x": x, "y": y, "z": 2,
                "item": { "kind": "stroke", "points": pts, "width": 2.5, "color": color } }))
        };
        let fold = |id: &str, collapsed: bool, mx: f64, my: f64, kids: Vec<String>| {
            o(serde_json::json!({ "type": "group", "id": id, "x": mx - 8.0, "y": my + 8.0, "z": 5, "width": 560.0,
                "collapsed": collapsed, "children": kids, "marker_x": mx, "marker_y": my }))
        };
        let mut note = note::NoteFile::new_empty();
        let objs = &mut note.doc.canvas.objects;
        objs.push(text("intro", 40.0, 40.0, "Statics: internal forces. Folded notes are marked L1, L2, ... and printed at the end."));
        objs.push(wave("main1", 40.0, 110.0, "#1f4fd8"));
        // L1: a definition with a sketch, marker in the middle of the page.
        objs.push(text("intro2", 40.0, 180.0, "Free-body diagram first, then the equilibrium equations."));
        objs.push(fold("f1", true, 600.0, 180.0, vec!["f1t".into(), "f1d".into()]));
        objs.push(text("f1t", 3000.0, 100.0, "L1 contents: a beam on two supports carries a point load F at its middle."));
        objs.push(wave("f1d", 3000.0, 160.0, "#c0392b"));
        // An open fold prints in place.
        objs.push(fold("open", false, 40.0, 260.0, vec!["openT".into()]));
        objs.push(text("openT", 60.0, 300.0, "This fold is open, so it prints right here."));
        // L2 below it, an empty fold (plain marker), and L3: a tall fold of many lines.
        objs.push(text("intro3", 40.0, 380.0, "Shear and moment diagrams."));
        objs.push(fold("f2", true, 600.0, 380.0, vec!["f2t".into()]));
        objs.push(text("f2t", 3000.0, 600.0, "L2 contents: V(x) is the integral of the load; M(x) is the integral of V(x)."));
        objs.push(fold("empty", true, 600.0, 440.0, vec![]));
        let mut tall: Vec<String> = Vec::new();
        for i in 0..45 {
            let id = format!("f3s{i}");
            objs.push(wave(&id, 3000.0, 1200.0 + i as f64 * 60.0, "#222222"));
            tall.push(id);
        }
        objs.push(text("intro4", 40.0, 500.0, "Worked example (long, folded):"));
        objs.push(fold("f3", true, 600.0, 500.0, tall));
        note::save_note(&note_path, &mut note).unwrap();
        let opts = ExportOptions { format: "pdf".into(), page_numbers: true, title_header: Some("Folds sample".into()), export_date: false, geometry_block: false };
        let browser = dir.join("folds-browser.pdf");
        match try_export(&[(note_path.clone(), "Folds sample".into(), Some("Folds sample".into()))], &browser, &opts) {
            Ok(()) => println!("browser export: {}", browser.display()),
            Err(e) => println!("browser export failed: {e:#}"),
        }
        shutdown();
        let builtin = dir.join("folds-builtin.pdf");
        let loaded = note::load_note(&note_path).unwrap();
        export::export_note(&loaded, "Folds sample", &builtin, &opts).unwrap();
        println!("built-in export: {}", builtin.display());
        let pages = export::layout_pages(&loaded, true);
        println!("pages: {} ({} fold sheets)", pages.len(), pages.iter().filter(|p| p.sections.is_some()).count());
    }

    /// Prints a one-line note when this machine has the print bundle and a browser.
    #[test]
    fn an_area_renders_as_a_png_of_the_right_size() {
        if print_dist().is_none() || find_browser().is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pl-area-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let obj: note::CanvasObject = serde_json::from_value(serde_json::json!({
            "type": "text", "id": "t1", "x": 80.0, "y": 120.0, "z": 1, "width": 520.0,
            "blocks": [{ "kind": "p", "runs": [{ "text": "PaperlikeAreaProbe", "size": 24 }] }]
        }))
        .unwrap();
        let dest = dir.join("area.png");
        // 700 x 200 note units at 192 dpi: twice as many pixels.
        try_render_area(&[obj], 0.0, 100.0, 700.0, 200.0, 192.0, &dest).unwrap();
        let png = fs::read(&dest).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        let be = |i: usize| u32::from_be_bytes([png[i], png[i + 1], png[i + 2], png[i + 3]]);
        assert_eq!((be(16), be(20)), (1400, 400));
        assert!(png.len() > 3_000, "the text was drawn");
        shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn headless_export_contains_the_note_text() {
        if print_dist().is_none() || find_browser().is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pl-render-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let note_path = dir.join("probe.note");
        let dest = dir.join("probe.pdf");
        let mut note = note::NoteFile::new_empty();
        let obj = serde_json::from_value(serde_json::json!({
            "type": "text",
            "id": "t1",
            "x": 80.0,
            "y": 120.0,
            "z": 1,
            "width": 520.0,
            "blocks": [{ "kind": "p", "runs": [{ "text": "PaperlikeRenderProbe" }] }]
        }))
        .unwrap();
        note.doc.canvas.objects.push(obj);
        note::save_note(&note_path, &mut note).unwrap();
        let opts = ExportOptions {
            format: "pdf".into(),
            page_numbers: false,
            title_header: None,
            export_date: false,
            geometry_block: false,
        };
        try_export(&[(note_path, "probe".into(), None)], &dest, &opts).unwrap();
        let bytes = fs::read(&dest).unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        // Chrome subsets the font, so the sentence is not stored as plain text.
        // A real render embeds HeadlessChrome and the note's Segoe face.
        assert!(
            bytes.windows(b"HeadlessChrome".len()).any(|w| w == b"HeadlessChrome") || bytes.windows(b"Skia/PDF".len()).any(|w| w == b"Skia/PDF"),
            "not made by a Chromium browser"
        );
        #[cfg(windows)]
        assert!(bytes.windows(b"Segoe UI".len()).any(|w| w == b"Segoe UI"), "note text was not drawn");
        // macOS has no Segoe UI: the print page sets the note in the bundled Selawik (print.css).
        #[cfg(not(windows))]
        assert!(bytes.windows(b"Selawik".len()).any(|w| w == b"Selawik"), "note text was not drawn");
        assert!(!bytes.windows(b"612 792".len()).any(|w| w == b"612 792"), "page is US Letter, not the note sheet");
        assert!(bytes.len() > 4_000);
        let _ = fs::remove_dir_all(&dir);
        shutdown();
    }
}
