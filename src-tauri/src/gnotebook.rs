//! Drives the Gemini Notebook page (notebook.google.com) in its pane: add the course's files,
//! ask a question, read the answer back. The page knowledge is in `notebook_page.js`.

use crate::commands::{attach_by_input_with, cdp, page_eval, stage_notes, tokio_sleep};
use crate::state;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::time::{Duration, Instant};
use tauri::Manager;

const PAGE: &str = include_str!("notebook_page.js");
const LABEL: &str = "ask-notebook";

pub(crate) fn pane(app: &tauri::AppHandle) -> Result<tauri::Webview, String> {
    app.get_webview(LABEL).ok_or_else(|| "Open the Gemini Notebook pane first.".to_string())
}

/// Calls one function of the page script, e.g. `state()`.
pub(crate) async fn call(view: &tauri::Webview, expr: &str) -> Result<Value, String> {
    page_eval(view, format!("({PAGE}\n).{expr}")).await
}

fn why(v: &Value) -> String {
    v["why"].as_str().unwrap_or("the page did not answer").to_string()
}

/// A real mouse click at a point the page script returned. Script clicks do not always count.
pub(crate) async fn click(view: &tauri::Webview, at: &Value) -> Result<(), String> {
    let (Some(x), Some(y)) = (at["x"].as_f64(), at["y"].as_f64()) else {
        return Err(why(at));
    };
    for (kind, buttons) in [("mouseMoved", 0), ("mousePressed", 1), ("mouseReleased", 0)] {
        cdp(
            view,
            "Input.dispatchMouseEvent",
            json!({ "type": kind, "x": x, "y": y, "button": "left", "buttons": buttons, "clickCount": 1 }),
        )
        .await?;
    }
    Ok(())
}

pub(crate) async fn pause(ms: u64) {
    tokio_sleep(Duration::from_millis(ms)).await;
}

/// Closes what a step left on the page (a dialog, a menu, a source opened in the viewer), so the
/// Sources list and its buttons are where the next step looks for them.
pub(crate) async fn tidy(view: &tauri::Webview) -> Result<(), String> {
    for _ in 0..4 {
        let s = call(view, "strayUi()").await?;
        if s["ok"] != json!(true) {
            return Ok(());
        }
        if s["kind"] == json!("click") {
            click(view, &s).await?;
        } else {
            for kind in ["keyDown", "keyUp"] {
                cdp(view, "Input.dispatchKeyEvent", json!({ "type": kind, "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27 })).await?;
            }
        }
        pause(450).await;
    }
    Ok(())
}

/// Shows a tab of the narrow layout. The wide layout shows all three, so nothing is clicked there.
pub(crate) async fn show_tab(view: &tauri::Webview, name: &str) -> Result<(), String> {
    let t = call(view, &format!("tab('{name}')")).await?;
    if t["x"].is_number() && t["selected"] != json!(true) {
        click(view, &t).await?;
        pause(500).await;
    }
    Ok(())
}

/// Where the pane is, for the toolbar: not open, signed out, the notebook list, or a notebook.
#[tauri::command]
pub async fn gnb_state(app: tauri::AppHandle) -> Result<Value, String> {
    let Ok(view) = pane(&app) else { return Ok(json!({ "open": false })) };
    let mut s = call(&view, "state()").await.unwrap_or_else(|_| json!({}));
    settle_account(&view, &s);
    s["open"] = json!(true);
    Ok(s)
}

/// The account has been confirmed in this pane (it opened on the remembered one, or the user chose
/// another after that). Until then, a different account on screen is Google's default, not a choice.
static ACCOUNT_SETTLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ACCOUNT_TRIES: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// A new pane: its account is not confirmed yet.
pub(crate) fn account_session_reset() {
    ACCOUNT_SETTLED.store(false, std::sync::atomic::Ordering::SeqCst);
    ACCOUNT_TRIES.store(0, std::sync::atomic::Ordering::SeqCst);
}

/// `authuser=<n>` of an address, when it is a number.
pub(crate) fn slot_of(url: &str) -> Option<u32> {
    let u = url::Url::parse(url).ok()?;
    u.query_pairs().find(|(k, _)| k == "authuser").and_then(|(_, v)| v.parse().ok())
}

/// The remembered account and slot, read from the encrypted file once and kept in memory: the pane is
/// looked at every few seconds, and that must cost a string comparison, not a file read and decryption.
type Remembered = Option<(String, Option<u32>)>;
static REMEMBERED: std::sync::Mutex<Option<Remembered>> = std::sync::Mutex::new(None);

fn remembered() -> Remembered {
    let mut cache = REMEMBERED.lock().unwrap_or_else(|p| p.into_inner());
    cache
        .get_or_insert_with(|| {
            let paths = crate::state::AppPaths::resolve();
            crate::secret_store::load_gemini_account(&paths).map(|a| (a, crate::secret_store::load_gemini_slot(&paths)))
        })
        .clone()
}

fn remember_account(account: &str, slot: Option<u32>) {
    let _ = crate::secret_store::save_gemini_account(&crate::state::AppPaths::resolve(), account, slot);
    *REMEMBERED.lock().unwrap_or_else(|p| p.into_inner()) = Some(Some((account.to_string(), slot)));
}

/// Keeps the pane on the remembered Google account, and remembers the one chosen. The pane opens with
/// the address (`start_url`); if Google still shows another account, it is asked once more by slot
/// number, and if that does not work either the account on screen is accepted. Once settled, an
/// account change is the user's choice and is remembered.
fn settle_account(view: &tauri::Webview, s: &Value) {
    use std::sync::atomic::Ordering::SeqCst;
    let Some(seen) = s["account"].as_str().filter(|a| a.contains('@')) else { return };
    if s["signedOut"] == json!(true) {
        return;
    }
    let slot = s["url"].as_str().and_then(slot_of);
    let known = remembered();
    // The usual case, every few seconds: the remembered account is on screen. Nothing to do.
    if ACCOUNT_SETTLED.load(SeqCst) && known.as_ref().is_some_and(|(a, k)| a == seen && (slot.is_none() || slot == *k)) {
        return;
    }
    let remember = || remember_account(seen, slot);
    match known {
        None => {
            ACCOUNT_SETTLED.store(true, SeqCst);
            remember();
        }
        Some((r, saved)) if r == seen => {
            ACCOUNT_SETTLED.store(true, SeqCst);
            if slot.is_some() && slot != saved {
                remember();
            }
        }
        Some(_) if ACCOUNT_SETTLED.load(SeqCst) => remember(),
        Some((_, saved_slot)) => {
            if ACCOUNT_TRIES.fetch_add(1, SeqCst) == 0 {
                if let Some(n) = saved_slot {
                    if let Ok(u) = format!("https://notebook.google.com/?authuser={n}").parse() {
                        let _ = view.navigate(u);
                        return;
                    }
                }
            }
            ACCOUNT_SETTLED.store(true, SeqCst);
            remember();
        }
    }
}

/// The notebook folder that holds this note, when the note lives in one.
pub(crate) fn notebook_of_note(note: &std::path::Path) -> Option<std::path::PathBuf> {
    let dir = note.parent()?;
    crate::notebook::is_notebook(dir).then(|| dir.to_path_buf())
}

/// A Gemini Notebook page, not the list and not some other Google site.
pub(crate) fn notebook_url_ok(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    if u.scheme() != "https" || u.host_str() != Some("notebook.google.com") {
        return false;
    }
    let Some(rest) = u.path().strip_prefix("/notebook/") else { return false };
    let id = rest.split('/').next().unwrap_or("");
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// `https://notebook.google.com/notebook/<id>` with no query. `authuser` is the account's
/// slot in one browser session, so it must not be stored or reopened.
pub(crate) fn clean_notebook_url(url: &str) -> Option<String> {
    if !notebook_url_ok(url) {
        return None;
    }
    let u = url::Url::parse(url).ok()?;
    let id = u.path().strip_prefix("/notebook/")?.split('/').next().unwrap_or("");
    if id.is_empty() { None } else { Some(format!("https://notebook.google.com/notebook/{id}")) }
}

fn manifest_path(notebook: &str) -> std::path::PathBuf {
    state::cache_dir("gnb").join(format!("{notebook}.json"))
}

/// What was uploaded to a Google notebook: file name → content hash. `legacy` holds the hashes of
/// uploads from before names were kept (an old manifest was a plain list of hashes).
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Manifest {
    #[serde(default)]
    files: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    legacy: std::collections::BTreeSet<String>,
    /// Sources that came from Moodle files rather than notes; the old-name clean-up leaves them alone.
    #[serde(default)]
    files_added: std::collections::BTreeSet<String>,
}

fn read_manifest(notebook: &str) -> Manifest {
    let Ok(bytes) = std::fs::read(manifest_path(notebook)) else { return Manifest::default() };
    if let Ok(list) = serde_json::from_slice::<Vec<String>>(&bytes) {
        return Manifest { legacy: list.into_iter().collect(), ..Default::default() };
    }
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn write_manifest(notebook: &str, m: &Manifest) {
    let path = manifest_path(notebook);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, serde_json::to_vec(m).unwrap_or_default());
}

fn file_hash(path: &std::path::Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect())
}

/// One file to send: where it is, what the notebook calls it, its content hash, and whether an
/// older version under the same name is in the notebook and must go first.
#[derive(Debug, PartialEq)]
pub(crate) struct Upload {
    pub path: std::path::PathBuf,
    pub name: String,
    pub hash: String,
    pub replaces: bool,
}

/// Decides what to upload: a file whose content is already in the notebook is skipped (one copy of
/// each lecture PDF however many notes hold it); a name that is there with other content is a new
/// version of the same file and replaces it; anything else is new.
pub(crate) fn plan(files: Vec<(std::path::PathBuf, String)>, m: &Manifest) -> Vec<Upload> {
    let mut seen: HashSet<String> = m.files.values().cloned().chain(m.legacy.iter().cloned()).collect();
    let mut names: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for (path, name) in files {
        let Some(hash) = file_hash(&path) else { continue };
        if !seen.insert(hash.clone()) || !names.insert(name.to_lowercase()) {
            continue;
        }
        let replaces = m.files.contains_key(&name);
        out.push(Upload { path, name, hash, replaces });
    }
    out
}

/// A copy of `path` in a folder of its own under the name the notebook should show.
fn named_copy(path: &std::path::Path, name: &str) -> Result<std::path::PathBuf, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = state::cache_dir("gnb").join(format!("up-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let safe: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let dest = dir.join(safe);
    let bytes = std::fs::copy(path, &dest).map_err(|e| e.to_string())?;
    // A PDF this small has no pages: sending it would add a source with only a name.
    if bytes < 500 {
        return Err(format!("The exported PDF for {name} is empty."));
    }
    Ok(dest)
}

/// Deletes the source called `name` through its menu. Returns false when it is not listed.
async fn delete_source(view: &tauri::Webview, name: &str) -> Result<bool, String> {
    let arg = serde_json::to_string(name).unwrap_or_default();
    tidy(view).await?;
    let row = call(view, &format!("sourceRow({arg})")).await?;
    if row["ok"] != json!(true) {
        return Ok(false);
    }
    click(view, &row).await?;
    pause(500).await;
    let del = call(view, "menuDelete()").await?;
    click(view, &del).await.map_err(|_| "Couldn't find Delete in the source menu.".to_string())?;
    pause(500).await;
    let ok = call(view, "confirmDelete()").await?;
    if ok["ok"] == json!(true) {
        click(view, &ok).await?;
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pause(500).await;
        if !listed(view, &[name.to_string()]).await?.first().copied().unwrap_or(false) {
            return Ok(true);
        }
        if Instant::now() > deadline {
            return Err(format!("{name} was not removed from the notebook."));
        }
    }
}

/// For each name: is a source of that name in the notebook's Sources list right now?
async fn listed(view: &tauri::Webview, names: &[String]) -> Result<Vec<bool>, String> {
    let arg = serde_json::to_string(names).unwrap_or_else(|_| "[]".into());
    let v = call(view, &format!("sourcesListed({arg})")).await?;
    Ok(v.as_array().map(|a| a.iter().map(|b| b == &json!(true)).collect()).unwrap_or_default())
}

/// Forgets what the notebook no longer has: a source deleted in Google's own page is not "sent"
/// any more, so it goes up again next time. If none of the names can be found, everything is
/// forgotten only when the notebook is empty; otherwise (the page shows titles another way)
/// nothing is: guessing wrong would send everything twice.
async fn prune_manifest(view: &tauri::Webview, notebook: &str, manifest: &mut Manifest) -> Result<(), String> {
    if manifest.files.is_empty() && manifest.legacy.is_empty() {
        return Ok(());
    }
    show_tab(view, "sources").await?;
    pause(400).await;
    let names: Vec<String> = manifest.files.keys().cloned().collect();
    let here = listed(view, &names).await?;
    if here.len() != names.len() {
        return Ok(());
    }
    if !here.iter().any(|b| *b) {
        // None found: either every source was deleted, or the page shows titles another way.
        // Only an empty notebook clears the record; otherwise nothing is forgotten.
        if call(view, "sourcesEmpty()").await? != json!(true) {
            return Ok(());
        }
        manifest.files.clear();
        manifest.legacy.clear();
        manifest.files_added.clear();
        write_manifest(notebook, manifest);
        return Ok(());
    }
    let mut changed = false;
    for (name, present) in names.iter().zip(here) {
        if !present {
            manifest.files.remove(name);
            changed = true;
        }
    }
    if changed {
        write_manifest(notebook, manifest);
    }
    Ok(())
}

#[derive(serde::Serialize, Default)]
pub struct AddResult {
    pub uploaded: usize,
    pub replaced: usize,
    pub skipped: usize,
    pub notice: Option<String>,
    /// Stopped by Cancel before the last note.
    pub cancelled: bool,
}

static CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Stops an Add notes / Add source run after the file it is on.
#[tauri::command]
pub fn gnb_cancel() {
    CANCEL.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn cancelled() -> bool {
    CANCEL.load(std::sync::atomic::Ordering::SeqCst)
}

fn progress(app: &tauri::AppHandle, done: usize, total: usize, name: &str) {
    use tauri::Emitter;
    let _ = app.emit("gnb-progress", json!({ "done": done, "total": total, "name": name }));
}

/// Sends `todo` to the open notebook: old versions of a replaced name go first, then the files go
/// up in batches of 10 (20 uploads a minute is the limit). The manifest is saved after each batch.
async fn upload(
    app: &tauri::AppHandle,
    view: &tauri::Webview,
    notebook: &str,
    manifest: &mut Manifest,
    todo: &[Upload],
) -> Result<(usize, usize), String> {
    show_tab(view, "sources").await?;
    let mut replaced = 0;
    for u in todo.iter().filter(|u| u.replaces) {
        if delete_source(view, &u.name).await? {
            replaced += 1;
        }
        manifest.files.remove(&u.name);
        write_manifest(notebook, manifest);
    }
    let mut uploaded = 0;
    for batch in todo.chunks(10) {
        if cancelled() {
            break;
        }
        progress(app, uploaded, todo.len(), &format!("sending {}", batch[0].name));
        let before = call(view, "sourceCount()").await?.as_u64().unwrap_or(0);
        tidy(view).await?;
        let mut open = call(view, "addSources()").await?;
        if open["ok"] != json!(true) {
            // The page may still be settling after the last step.
            pause(1200).await;
            tidy(view).await?;
            show_tab(view, "sources").await?;
            open = call(view, "addSources()").await?;
        }
        click(view, &open).await.map_err(|e| format!("Couldn't open Add sources: {e}"))?;
        pause(700).await;
        let up = call(view, "catchUpload()").await?;
        click(view, &up).await.map_err(|e| format!("Couldn't find Upload files: {e}"))?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && page_eval(view, "!!window.__plFile".into()).await? != json!(true) {
            pause(200).await;
        }
        let mut files: Vec<String> = Vec::new();
        for u in batch {
            let copy = named_copy(&u.path, &u.name)?;
            files.push(copy.to_string_lossy().trim_start_matches(r"\\?\").to_string());
        }
        if !attach_by_input_with(view, &files, "window.__plFile").await? {
            return Err("Gemini Notebook did not take the files.".into());
        }
        // Each file shows up in the list as the page takes it. Waiting is bounded, and the files
        // count as sent either way: the page keeps reading them.
        let names: Vec<String> = batch.iter().map(|u| u.name.clone()).collect();
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            pause(1500).await;
            let all_there = listed(view, &names).await.map(|v| v.iter().all(|b| *b)).unwrap_or(false);
            let n = call(view, "sourceCount()").await?.as_u64();
            let counted = n.is_some_and(|n| n >= before + batch.len() as u64);
            if all_there || counted || Instant::now() > deadline {
                break;
            }
        }
        for u in batch {
            manifest.files.insert(u.name.clone(), u.hash.clone());
        }
        write_manifest(notebook, manifest);
        uploaded += batch.len();
    }
    Ok((uploaded, replaced))
}

async fn open_notebook(app: &tauri::AppHandle) -> Result<(tauri::Webview, String), String> {
    let view = pane(app)?;
    let s = call(&view, "state()").await?;
    let Some(id) = s["id"].as_str().map(str::to_string) else {
        return Err("Open one of your notebooks in the pane first.".into());
    };
    Ok((view, id))
}

/// Sends the notes as PDFs, one source per note. A note is only exported when its content changed
/// since it was sent (the note file's own hash decides: Chrome stamps every PDF with the time, so the
/// PDF's bytes never match), the notes that did change are exported one after another, and then
/// everything goes up in batches of 10 with one round trip each. A changed note replaces its old
/// source. Progress comes as `gnb-progress` events; everything sent before a failure or a Cancel
/// stays counted.
#[tauri::command]
pub async fn gnb_add_notes(app: tauri::AppHandle, note_paths: Vec<String>) -> Result<AddResult, String> {
    CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
    let (view, notebook) = open_notebook(&app).await?;
    let mut manifest = read_manifest(&notebook);
    prune_manifest(&view, &notebook, &mut manifest).await?;
    let total = note_paths.len();
    let mut out = AddResult::default();
    let mut todo: Vec<Upload> = Vec::new();
    // Names earlier versions used (`<title>.pdf`); they could clash between notebooks, so they go.
    let mut legacy: HashSet<String> = HashSet::new();
    for (i, path) in note_paths.into_iter().enumerate() {
        if cancelled() {
            out.cancelled = true;
            break;
        }
        let name = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        progress(&app, i, total, &format!("preparing {name}"));
        // Earlier versions also sent a Markdown copy; sources are limited, so it goes.
        let old_md = format!("{name}.md");
        if manifest.files.contains_key(&old_md) && !manifest.files_added.contains(&old_md) {
            show_tab(&view, "sources").await?;
            let _ = delete_source(&view, &old_md).await;
            manifest.files.remove(&old_md);
            write_manifest(&notebook, &manifest);
        }
        // Unchanged since it was sent (and still in the notebook, which the prune above checked): skip
        // it without exporting anything.
        let stamp = file_hash(std::path::Path::new(&path));
        if stamp.as_ref().is_some_and(|st| manifest.files.values().any(|v| v == st)) {
            out.skipped += 1;
            continue;
        }
        let one = vec![path.clone()];
        let staged = tauri::async_runtime::spawn_blocking(move || stage_notes(&one))
            .await
            .map_err(|_| "Couldn't prepare the notes.".to_string())??;
        if staged.1.is_some() {
            out.notice = staged.1.clone();
        }
        // The notebook's name is part of the source's: "Week 5" exists in Lectures and in Exercises.
        let folder = std::path::Path::new(&path).parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        for (file, staged_name) in staged.0 {
            let source_name = if folder.is_empty() { staged_name.clone() } else { format!("{folder} - {staged_name}") };
            if manifest.files.contains_key(&staged_name) && !manifest.files_added.contains(&staged_name) {
                legacy.insert(staged_name.clone());
            }
            let hash = stamp.clone().or_else(|| file_hash(&file)).unwrap_or_default();
            let replaces = manifest.files.contains_key(&source_name);
            todo.push(Upload { path: file, name: source_name, hash, replaces });
        }
    }
    if !todo.is_empty() && !cancelled() {
        if !legacy.is_empty() {
            show_tab(&view, "sources").await?;
            for old in &legacy {
                let _ = delete_source(&view, old).await;
                manifest.files.remove(old);
            }
            write_manifest(&notebook, &manifest);
        }
        let (up, replaced) = upload(&app, &view, &notebook, &mut manifest, &todo).await?;
        out.uploaded += up;
        out.replaced += replaced;
    }
    if cancelled() {
        out.cancelled = true;
    }
    progress(&app, total, total, "");
    Ok(out)
}

#[derive(serde::Deserialize)]
pub struct MediaSource {
    pub key: String,
    pub name: String,
}

/// A PDF's name as a source: its own name, ending in `.pdf`.
fn source_name(name: &str) -> String {
    let n = name.trim();
    if n.to_lowercase().ends_with(".pdf") { n.to_string() } else { format!("{n}.pdf") }
}

/// Sends files from the media store (Moodle downloads) as sources, named as downloaded. A file
/// whose content is already in the notebook, from a note or an earlier source, is skipped.
#[tauri::command]
pub async fn gnb_add_media(app: tauri::AppHandle, items: Vec<MediaSource>) -> Result<AddResult, String> {
    CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
    let (view, notebook) = open_notebook(&app).await?;
    let mut manifest = read_manifest(&notebook);
    prune_manifest(&view, &notebook, &mut manifest).await?;
    let total = items.len();
    let mut files: Vec<(std::path::PathBuf, String)> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        progress(&app, i, total, &it.name);
        let key = it.key.clone();
        let bytes = tauri::async_runtime::spawn_blocking(move || crate::media::read_all(&key))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|_| format!("{} is no longer available. Download it again.", it.name))?;
        let tmp = state::cache_dir("gnb").join(format!("src-{}-{i}.pdf", std::process::id()));
        std::fs::create_dir_all(tmp.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        files.push((tmp, source_name(&it.name)));
    }
    let count = files.len();
    let todo = plan(files, &manifest);
    let mut out = AddResult { skipped: count - todo.len(), ..Default::default() };
    if !todo.is_empty() {
        let (up, replaced) = upload(&app, &view, &notebook, &mut manifest, &todo).await?;
        out.uploaded = up;
        out.replaced = replaced;
        manifest.files_added.extend(todo.iter().map(|u| u.name.clone()));
        write_manifest(&notebook, &manifest);
    }
    progress(&app, total, total, "");
    Ok(out)
}

/// Which of these media keys are in the open notebook already (a note's lecture PDF, or an earlier source).
#[tauri::command]
pub async fn gnb_added(app: tauri::AppHandle, keys: Vec<String>) -> Result<Vec<String>, String> {
    let Ok((view, notebook)) = open_notebook(&app).await else { return Ok(Vec::new()) };
    let mut m = read_manifest(&notebook);
    // What was deleted in the page is no longer "added".
    let _ = prune_manifest(&view, &notebook, &mut m).await;
    let have: HashSet<&str> = m.files.values().map(String::as_str).chain(m.legacy.iter().map(String::as_str)).collect();
    // A media key is the first 16 hex of the content's SHA-256, the same as the manifest's hash.
    Ok(keys
        .into_iter()
        .filter(|k| k.strip_prefix("media/").and_then(|r| r.split('.').next()).is_some_and(|id| have.contains(id)))
        .collect())
}

/// Types the question into the notebook chat and sends it. The reply is read with `gnb_reply`.
#[tauri::command]
pub async fn gnb_ask(app: tauri::AppHandle, text: String) -> Result<(), String> {
    let view = pane(&app)?;
    show_tab(&view, "chat").await?;
    let typed = call(&view, &format!("type({})", serde_json::to_string(&text).unwrap_or_default())).await?;
    if typed["ok"] != json!(true) {
        return Err(why(&typed));
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        pause(250).await;
        let c = call(&view, "composer()").await?;
        if c["ok"] != json!(true) {
            return Err(why(&c));
        }
        if c["disabled"] != json!(true) {
            return click(&view, &c["send"]).await;
        }
        if Instant::now() > deadline {
            return Err("Gemini Notebook would not send the question.".into());
        }
    }
}

fn log_path() -> std::path::PathBuf {
    state::cache_dir("gnb").join("log.txt")
}

/// Appends one line about a failure: what failed, and where the pane was (address path and tab,
/// never page text or note content). The file stays small: when it passes 64 KB the older half goes.
#[tauri::command]
pub async fn gnb_log(app: tauri::AppHandle, line: String) -> Result<String, String> {
    use std::io::Write;
    let mut place = String::new();
    if let Ok(view) = pane(&app) {
        if let Ok(s) = call(&view, "state()").await {
            let path = s["url"].as_str().and_then(|u| url::Url::parse(u).ok()).map(|u| u.path().to_string()).unwrap_or_default();
            place = format!(" | {} tab={}", path, s["tab"].as_str().unwrap_or("-"));
        }
    }
    let path = log_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(&path).map(|m| m.len() > 64 * 1024).unwrap_or(false) {
        if let Ok(text) = std::fs::read_to_string(&path) {
            let mut cut = text.len() / 2;
            while !text.is_char_boundary(cut) {
                cut += 1;
            }
            let _ = std::fs::write(&path, &text[cut..]);
        }
    }
    let clean = line.replace(['\r', '\n'], " ");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{} {}{}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), clean, place);
    }
    Ok(path.to_string_lossy().to_string())
}

/// How many answers there are and whether one is still being written.
#[tauri::command]
pub async fn gnb_reply(app: tauri::AppHandle) -> Result<Value, String> {
    call(&pane(&app)?, "reply()").await
}

/// The course a notebook folder is about: its name without " - Exercise" / " – Tutorial".
pub(crate) fn course_key(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    for suffix in [" - exercise", " – exercise", " - exercises", " – exercises", " - tutorial", " – tutorial", " - tutorials", " – tutorials"] {
        if let Some(base) = lower.strip_suffix(suffix) {
            return base.trim().to_string();
        }
    }
    lower
}

/// The other notebook of the same course: `Lectures/<course>` and `Exercises/<course> - Exercise`
/// sit in sibling folders of one parent.
pub(crate) fn sibling_of(nb: &std::path::Path) -> Option<std::path::PathBuf> {
    let key = course_key(&nb.file_name()?.to_string_lossy());
    let root = nb.parent()?.parent()?;
    for group in std::fs::read_dir(root).ok()?.flatten() {
        if !group.path().is_dir() {
            continue;
        }
        for cand in std::fs::read_dir(group.path()).into_iter().flatten().flatten() {
            let p = cand.path();
            if p != nb && crate::notebook::is_notebook(&p) && course_key(&cand.file_name().to_string_lossy()) == key {
                return Some(p);
            }
        }
    }
    None
}

/// The notebook of the same course as this note's, and whether it already has the same Gemini link.
#[tauri::command]
pub fn gnb_sibling(note_path: String) -> Result<Value, String> {
    let Some(nb) = notebook_of_note(std::path::Path::new(&note_path)) else { return Ok(Value::Null) };
    let Some(sib) = sibling_of(&nb) else { return Ok(Value::Null) };
    let mine = crate::notebook::load_notebook_data(&nb).ok().and_then(|d| d.gemini_notebook_url);
    let theirs = crate::notebook::load_notebook_data(&sib).ok().and_then(|d| d.gemini_notebook_url);
    Ok(json!({
        "name": sib.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        "path": sib.to_string_lossy(),
        "linked": mine.is_some() && mine == theirs,
    }))
}

/// Saves the Gemini Notebook page that is open onto the Paperlike notebook this note belongs to,
/// and with `also` onto the other notebook of the same course.
#[tauri::command]
pub async fn gnb_remember(app: tauri::AppHandle, note_path: String, also: Option<bool>) -> Result<Value, String> {
    let nb = notebook_of_note(std::path::Path::new(&note_path)).ok_or_else(|| "Open a note that is inside a notebook.".to_string())?;
    let view = pane(&app)?;
    let s = call(&view, "state()").await?;
    let url = s["url"].as_str().and_then(clean_notebook_url).ok_or_else(|| "Open one of your notebooks in the pane first.".to_string())?;
    let mut data = crate::notebook::load_notebook_data(&nb).map_err(|e| e.to_string())?;
    data.gemini_notebook_url = Some(url.clone());
    data.gemini_view = Some(view_of(&s));
    crate::notebook::save_notebook_data(&nb, &data).map_err(|e| e.to_string())?;
    if also == Some(true) {
        if let Some(sib) = sibling_of(&nb) {
            let mut other = crate::notebook::load_notebook_data(&sib).map_err(|e| e.to_string())?;
            other.gemini_notebook_url = data.gemini_notebook_url.clone();
            other.gemini_view = data.gemini_view.clone();
            crate::notebook::save_notebook_data(&sib, &other).map_err(|e| e.to_string())?;
        }
    }
    Ok(json!({ "url": url, "title": s["title"] }))
}

fn view_of(s: &Value) -> crate::notebook::GeminiView {
    crate::notebook::GeminiView {
        tab: s["tab"].as_str().map(str::to_string),
        source: s["source"].as_str().filter(|t| !t.is_empty()).map(str::to_string),
    }
}

/// Keeps what is saved for the course in step with the page the pane shows: the notebook and the
/// tab and source open in it. Does nothing on the notebook list or a sign-in page, and never
/// writes when nothing changed. Returns whether it wrote.
#[tauri::command]
pub async fn gnb_sync(app: tauri::AppHandle, note_path: String) -> Result<bool, String> {
    let Some(nb) = notebook_of_note(std::path::Path::new(&note_path)) else { return Ok(false) };
    let Ok(view) = pane(&app) else { return Ok(false) };
    let s = call(&view, "state()").await?;
    let Some(url) = s["url"].as_str().and_then(clean_notebook_url) else { return Ok(false) };
    if s["signedOut"] == json!(true) || s["broken"] == json!(true) {
        return Ok(false);
    }
    let now = view_of(&s);
    let mut data = crate::notebook::load_notebook_data(&nb).map_err(|e| e.to_string())?;
    // Only a notebook the user linked (Link) follows the pane; browsing never links one by itself.
    if data.gemini_notebook_url.is_none() {
        return Ok(false);
    }
    if data.gemini_notebook_url.as_deref() == Some(url.as_str()) && data.gemini_view.as_ref() == Some(&now) {
        return Ok(false);
    }
    data.gemini_notebook_url = Some(url);
    data.gemini_view = Some(now);
    crate::notebook::save_notebook_data(&nb, &data).map_err(|e| e.to_string())?;
    Ok(true)
}

/// The Gemini Notebook saved for the note's course, if there is one.
#[tauri::command]
pub fn gnb_linked(note_path: String) -> Result<Value, String> {
    let Some(nb) = notebook_of_note(std::path::Path::new(&note_path)) else {
        return Ok(json!({ "url": null }));
    };
    let data = crate::notebook::load_notebook_data(&nb).map_err(|e| e.to_string())?;
    Ok(json!({ "url": data.gemini_notebook_url }))
}

/// `url` asking Google for this account (`authuser` takes an address, which stays right when the
/// order of the signed-in accounts changes). No account: the address as it is.
pub(crate) fn with_account(url: &str, account: Option<&str>) -> String {
    let Some(a) = account.map(str::trim).filter(|a| a.contains('@') && !a.contains(char::is_whitespace)) else { return url.to_string() };
    match url::Url::parse(url) {
        Ok(mut u) => {
            u.query_pairs_mut().clear().append_pair("authuser", a);
            u.to_string()
        }
        Err(_) => url.to_string(),
    }
}

/// Where the Study pane starts: Gemini Notebook's list, as the account used last (kept encrypted
/// on this PC) when there is one, so it opens on that account instead of Google's default.
pub(crate) fn start_url() -> String {
    let account = remembered().map(|(a, _)| a);
    with_account("https://notebook.google.com/", account.as_deref())
}

/// The Google account the pane is signed in with now, remembered for the next start.
#[tauri::command]
pub fn gnb_set_account(account: String) -> Result<(), String> {
    if remembered().is_some_and(|(a, _)| a == account.trim()) {
        return Ok(());
    }
    remember_account(account.trim(), None);
    Ok(())
}

/// The remembered account, if any.
#[tauri::command]
pub fn gnb_account() -> Option<String> {
    remembered().map(|(a, _)| a)
}

/// Opens the Gemini Notebook list for `account` (the one used last), so the pane starts on the
/// right Google account instead of the default one.
#[tauri::command]
pub async fn gnb_goto_list(app: tauri::AppHandle, account: String) -> Result<(), String> {
    let view = pane(&app)?;
    let target = with_account("https://notebook.google.com/", Some(&account));
    view.navigate(target.parse().map_err(|e: url::ParseError| e.to_string())?).map_err(|e| e.to_string())
}

/// Opens the saved Gemini Notebook in the pane (as `account`, when given). The pane has to be open already.
#[tauri::command]
pub async fn gnb_open_linked(app: tauri::AppHandle, note_path: String, account: Option<String>) -> Result<(), String> {
    let nb = notebook_of_note(std::path::Path::new(&note_path)).ok_or_else(|| "Open a note that is inside a notebook.".to_string())?;
    let data = crate::notebook::load_notebook_data(&nb).map_err(|e| e.to_string())?;
    let saved = data.gemini_view.clone();
    let url = data.gemini_notebook_url.as_deref().and_then(clean_notebook_url).ok_or_else(|| "This notebook is not linked to a Gemini notebook yet.".to_string())?;
    let deadline = Instant::now() + Duration::from_secs(8);
    let view = loop {
        if let Ok(v) = pane(&app) {
            break v;
        }
        if Instant::now() > deadline {
            return Err("Open the Gemini Notebook pane first.".into());
        }
        pause(200).await;
    };
    let account = account.or_else(|| remembered().map(|(a, _)| a));
    let parsed: url::Url = with_account(&url, account.as_deref()).parse().map_err(|e: url::ParseError| e.to_string())?;
    view.navigate(parsed).map_err(|e| e.to_string())?;
    // Back to the tab and source it was on. A miss is harmless: the notebook is open.
    let id = url.rsplit('/').next().unwrap_or("").to_string();
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        pause(500).await;
        let Ok(s) = call(&view, "state()").await else { continue };
        if s["id"].as_str() == Some(id.as_str()) && s["title"].as_str().is_some_and(|t| !t.is_empty()) {
            break;
        }
        if Instant::now() > deadline {
            return Ok(());
        }
    }
    let Some(v) = saved else { return Ok(()) };
    if let Some(tab) = v.tab.as_deref().filter(|t| ["sources", "chat", "studio"].contains(t)) {
        let _ = show_tab(&view, tab).await;
    }
    if let Some(src) = v.source.as_deref() {
        let arg = serde_json::to_string(src).unwrap_or_default();
        if let Ok(at) = call(&view, &format!("openSource({arg})")).await {
            if at["ok"] == json!(true) {
                let _ = click(&view, &at).await;
            }
        }
    }
    Ok(())
}

/// Opens Audio Overview, writes the focus line, and starts generation. The audio stays in the pane.
#[tauri::command]
pub async fn gnb_listen(app: tauri::AppHandle, focus: String) -> Result<(), String> {
    let view = pane(&app)?;
    let s = call(&view, "state()").await?;
    if s["id"].as_str().filter(|id| !id.is_empty()).is_none() {
        return Err("Open one of your notebooks in the pane first.".into());
    }
    show_tab(&view, "studio").await?;
    let tile = call(&view, "audioTile()").await?;
    click(&view, &tile).await.map_err(|e| format!("Couldn't open Audio Overview: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        pause(300).await;
        let opts = call(&view, "audioOptions()").await?;
        if opts["ok"] == json!(true) {
            break;
        }
        if Instant::now() > deadline {
            return Err(why(&opts));
        }
    }
    let gen = call(&view, &format!("focusAndGenerate({})", serde_json::to_string(&focus).unwrap_or_default())).await?;
    if gen["ok"] != json!(true) {
        return Err(why(&gen));
    }
    click(&view, &gen).await
}

/// Opens Audio Overview and returns the controls Google is showing. The dialog stays open.
#[tauri::command]
pub async fn gnb_audio_options(app: tauri::AppHandle) -> Result<Value, String> {
    let view = pane(&app)?;
    let s = call(&view, "state()").await?;
    if s["id"].as_str().filter(|id| !id.is_empty()).is_none() {
        return Err("Open one of your notebooks in the pane first.".into());
    }
    show_tab(&view, "studio").await?;
    let tile = call(&view, "audioTile()").await?;
    click(&view, &tile).await.map_err(|e| format!("Couldn't open Audio Overview: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        pause(300).await;
        let opts = call(&view, "audioOptions()").await?;
        if opts["ok"] == json!(true) {
            return Ok(opts);
        }
        if Instant::now() > deadline {
            return Err(why(&opts));
        }
    }
}

/// Chooses one radio or toggle in the open Audio Overview dialog.
#[tauri::command]
pub async fn gnb_audio_set(app: tauri::AppHandle, kind: String, index: u32, k: u32) -> Result<(), String> {
    let view = pane(&app)?;
    let at = call(&view, &format!("pickOption({}, {index}, {k})", serde_json::to_string(&kind).unwrap_or_default())).await?;
    if at["ok"] != json!(true) {
        return Err(why(&at));
    }
    click(&view, &at).await
}

/// Opens a dropdown and returns its choices. The menu stays open for `gnb_audio_pick`.
#[tauri::command]
pub async fn gnb_audio_menu(app: tauri::AppHandle, index: u32) -> Result<Value, String> {
    let view = pane(&app)?;
    let open = call(&view, &format!("openDropdown({index})")).await?;
    if open["ok"] != json!(true) {
        return Err(why(&open));
    }
    click(&view, &open).await?;
    pause(400).await;
    call(&view, "dropdownChoices()").await
}

/// Clicks a choice in the dropdown that is already open.
#[tauri::command]
pub async fn gnb_audio_pick(app: tauri::AppHandle, k: u32) -> Result<(), String> {
    let view = pane(&app)?;
    let choices = call(&view, "dropdownChoices()").await?;
    let item = choices
        .as_array()
        .and_then(|a| a.iter().find(|c| c["k"].as_u64() == Some(u64::from(k))))
        .cloned()
        .ok_or_else(|| "That choice is not on the page.".to_string())?;
    click(&view, &item).await
}

/// Opens a dropdown in the dialog and clicks choice `k`.
#[tauri::command]
pub async fn gnb_audio_choose(app: tauri::AppHandle, index: u32, k: u32) -> Result<(), String> {
    let view = pane(&app)?;
    let open = call(&view, &format!("openDropdown({index})")).await?;
    if open["ok"] != json!(true) {
        return Err(why(&open));
    }
    click(&view, &open).await?;
    pause(400).await;
    let choices = call(&view, "dropdownChoices()").await?;
    let item = choices
        .as_array()
        .and_then(|a| a.iter().find(|c| c["k"].as_u64() == Some(u64::from(k))))
        .cloned()
        .ok_or_else(|| "That choice is not on the page.".to_string())?;
    click(&view, &item).await
}

/// Writes the focus line and presses Generate. The Audio Overview dialog is already open.
#[tauri::command]
pub async fn gnb_audio_generate(app: tauri::AppHandle, focus: String) -> Result<(), String> {
    let view = pane(&app)?;
    let gen = call(&view, &format!("focusAndGenerate({})", serde_json::to_string(&focus).unwrap_or_default())).await?;
    if gen["ok"] != json!(true) {
        return Err(why(&gen));
    }
    click(&view, &gen).await
}

/// The last answer as Markdown (what Notebook's own Copy button puts on the clipboard).
#[tauri::command]
pub async fn gnb_last_answer(app: tauri::AppHandle) -> Result<String, String> {
    let view = pane(&app)?;
    show_tab(&view, "chat").await?;
    let at = call(&view, "copyLast()").await?;
    if at["ok"] == json!(true) {
        click(&view, &at).await?;
        pause(400).await;
        if let Ok(v) = page_eval(&view, "navigator.clipboard.readText().catch(() => '')".into()).await {
            if let Some(t) = v.as_str().filter(|t| !t.trim().is_empty()) {
                return Ok(t.to_string());
            }
        }
    }
    let plain = call(&view, "plainLast()").await?;
    plain.as_str().filter(|t| !t.is_empty()).map(str::to_string).ok_or_else(|| "There is no answer yet.".to_string())
}

/// Clicks the last citation and returns the file name Notebook's viewer shows.
#[tauri::command]
pub async fn gnb_show_source(app: tauri::AppHandle) -> Result<String, String> {
    let view = pane(&app)?;
    show_tab(&view, "chat").await?;
    let marks = call(&view, "citations()").await?;
    let last = marks.as_array().and_then(|a| a.last()).cloned().ok_or_else(|| "The last answer has no citation.".to_string())?;
    let before = call(&view, "sourceTitle()").await?.as_str().unwrap_or("").to_string();
    click(&view, &last).await.map_err(|e| format!("Couldn't open the citation: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        pause(300).await;
        let title = call(&view, "sourceTitle()").await?.as_str().unwrap_or("").to_string();
        let changed = !title.is_empty() && title != before;
        let same = !title.is_empty() && Instant::now() + Duration::from_secs(4) > deadline;
        if changed || same {
            return Ok(title);
        }
        if Instant::now() > deadline {
            return Err("Notebook didn't open the cited source.".into());
        }
    }
}

/// Opens one Gemini notebook in the pane. The pane has to be open already.
#[tauri::command]
pub async fn gnb_go(app: tauri::AppHandle, url: String) -> Result<(), String> {
    let clean = clean_notebook_url(&url).ok_or_else(|| "That is not a Gemini notebook page.".to_string())?;
    let view = pane(&app)?;
    // As the account used last, so the notebook opens on the account it belongs to.
    let clean = with_account(&clean, remembered().map(|(a, _)| a).as_deref());
    let parsed: url::Url = clean.parse().map_err(|e: url::ParseError| e.to_string())?;
    view.navigate(parsed).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slot_is_read_from_the_address() {
        assert_eq!(slot_of("https://notebook.google.com/notebook/abc?authuser=2"), Some(2));
        assert_eq!(slot_of("https://notebook.google.com/?authuser=me%40x.org"), None);
        assert_eq!(slot_of("https://notebook.google.com/"), None);
    }

    #[test]
    fn the_account_is_asked_for_by_address() {
        let id = "https://notebook.google.com/notebook/abc";
        assert_eq!(with_account(id, Some("me@mytum.de")), "https://notebook.google.com/notebook/abc?authuser=me%40mytum.de");
        assert_eq!(with_account("https://notebook.google.com/", Some("me@mytum.de")), "https://notebook.google.com/?authuser=me%40mytum.de");
        // Without an address, or with something that is not one, the page is left as it is.
        assert_eq!(with_account(id, None), id);
        assert_eq!(with_account(id, Some("2")), id);
        assert_eq!(with_account(id, Some("a b@x.org")), id);
    }

    #[test]
    fn a_course_finds_its_other_notebook() {
        assert_eq!(course_key("Engineering Mechanics 1 - Exercise"), "engineering mechanics 1");
        assert_eq!(course_key("Engineering Mechanics 1"), "engineering mechanics 1");
        assert_eq!(course_key("Advanced Math 1 – Tutorial"), "advanced math 1");
        let root = std::env::temp_dir().join(format!("pl-sib-{}", std::process::id()));
        let mk = |rel: &str| {
            let p = root.join(rel);
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join(".notebook_data"), r#"{"format":"paperlike-notebook","version":1}"#).unwrap();
            p
        };
        let lec = mk("Lectures/Engineering Mechanics 1");
        let exe = mk("Exercises/Engineering Mechanics 1 - Exercise");
        let _other = mk("Lectures/Advanced Math 1");
        assert_eq!(sibling_of(&lec), Some(exe.clone()));
        assert_eq!(sibling_of(&exe), Some(lec));
        assert_eq!(sibling_of(&_other), None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn plan_skips_known_content_and_replaces_changed_names() {
        let dir = std::env::temp_dir().join(format!("pl-gnb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, c) = (dir.join("a.pdf"), dir.join("b.pdf"), dir.join("c.pdf"));
        std::fs::write(&a, b"same").unwrap();
        std::fs::write(&b, b"same").unwrap();
        std::fs::write(&c, b"other").unwrap();
        let input = |v: &[(&std::path::PathBuf, &str)]| v.iter().map(|(p, n)| ((*p).clone(), n.to_string())).collect::<Vec<_>>();
        // The same lecture PDF under two notes is sent once.
        let out = plan(input(&[(&a, "Lecture.pdf"), (&b, "Lecture 2.pdf"), (&c, "Notes.pdf")]), &Manifest::default());
        assert_eq!(out.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), vec!["Lecture.pdf", "Notes.pdf"]);
        assert!(out.iter().all(|u| !u.replaces));
        // Unchanged: nothing. Changed under the same name: replaces. Old hash lists still count.
        let mut m = Manifest::default();
        for u in &out {
            m.files.insert(u.name.clone(), u.hash.clone());
        }
        assert!(plan(input(&[(&a, "Lecture.pdf"), (&c, "Notes.pdf")]), &m).is_empty());
        std::fs::write(&c, b"edited").unwrap();
        let again = plan(input(&[(&c, "Notes.pdf")]), &m);
        assert_eq!(again.len(), 1);
        assert!(again[0].replaces);
        let legacy = Manifest { legacy: [out[0].hash.clone()].into(), ..Default::default() };
        assert!(plan(input(&[(&a, "Anything.pdf")]), &legacy).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn notebook_url_accepts_only_a_notebook_page() {
        assert!(notebook_url_ok("https://notebook.google.com/notebook/abc-123"));
        assert!(notebook_url_ok("https://notebook.google.com/notebook/abc-123/"));
        assert!(!notebook_url_ok("https://notebook.google.com/"));
        assert!(!notebook_url_ok("https://notebook.google.com/notebook"));
        assert!(!notebook_url_ok("https://gemini.google.com/notebook/abc"));
        assert!(!notebook_url_ok("http://notebook.google.com/notebook/abc"));
    }

    #[test]
    fn clean_notebook_url_drops_the_account_slot() {
        assert_eq!(
            clean_notebook_url("https://notebook.google.com/notebook/abc-123?authuser=2"),
            Some("https://notebook.google.com/notebook/abc-123".into())
        );
        assert_eq!(clean_notebook_url("https://notebook.google.com/notebook/abc-123/"), Some("https://notebook.google.com/notebook/abc-123".into()));
        assert_eq!(clean_notebook_url("https://notebook.google.com/"), None);
    }
}
