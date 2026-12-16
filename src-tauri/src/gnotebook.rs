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

/// Starts every busy-message, so the front end can tell "try again later" from a real failure.
pub(crate) const BUSY: &str = "Gemini Notebook is busy";

static PANE_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PANE_WHAT: std::sync::Mutex<&'static str> = std::sync::Mutex::new("");

/// Held while a command clicks or navigates in the pane. Only one at a time: an upload must not
/// have the pane navigated or its tab switched under it (by the course watcher or a podcast poll).
/// Dropping it (also on an early `?` return or a panic) frees the pane.
pub(crate) struct Driving(());

impl Drop for Driving {
    fn drop(&mut self) {
        PANE_BUSY.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// Takes the pane for `what` ("sending notes"), or says what it is busy with. Never waits.
pub(crate) fn drive(what: &'static str) -> Result<Driving, String> {
    use std::sync::atomic::Ordering;
    if PANE_BUSY.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_ok() {
        *PANE_WHAT.lock().unwrap_or_else(|p| p.into_inner()) = what;
        return Ok(Driving(()));
    }
    let now = *PANE_WHAT.lock().unwrap_or_else(|p| p.into_inner());
    Err(if now.is_empty() { format!("{BUSY}. Try again in a moment.") } else { format!("{BUSY} {now}. Wait, or press Cancel.") })
}

/// A short fingerprint of the page script, so a page that holds an older copy (a dev rebuild) gets the new one.
fn page_version() -> &'static str {
    static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    V.get_or_init(|| Sha256::digest(PAGE.as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect())
}

/// Calls one function of the page script, e.g. `state()`. The script is installed on the page once
/// (`window.__plNb`) and called by name afterwards, so the pane's 3-second look sends a few bytes,
/// not the whole script. A navigation clears the page, and the next call installs it again.
pub(crate) async fn call(view: &tauri::Webview, expr: &str) -> Result<Value, String> {
    let v = page_version();
    let quick = page_eval(view, format!("window.__plNbV === '{v}' ? [window.__plNb.{expr}] : null")).await?;
    if let Some(mut one) = quick.as_array().filter(|a| a.len() == 1).cloned() {
        return Ok(one.remove(0));
    }
    page_eval(view, format!("(window.__plNb = ({PAGE}\n), window.__plNbV = '{v}', window.__plNb.{expr})")).await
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

/// The Sources list's titles in the order shown, or None when the page's rows cannot be found.
async fn titles(view: &tauri::Webview) -> Result<Option<Vec<String>>, String> {
    let v = call(view, "sourceTitles()").await?;
    Ok(v.as_array().map(|a| a.iter().map(|t| t.as_str().unwrap_or("").to_string()).collect()))
}

fn count_of(titles: &[String], name: &str) -> usize {
    let want = name.trim().to_lowercase();
    titles.iter().filter(|t| t.trim().to_lowercase() == want).count()
}

/// Removes one source through its row's menu (`more` is that row's menu button) and waits until the
/// list is one shorter. `before` is the list's length before.
async fn delete_at(view: &tauri::Webview, more: &Value, before: usize, name: &str) -> Result<(), String> {
    click(view, more).await?;
    pause(500).await;
    let del = call(view, "menuDelete()").await?;
    click(view, &del).await.map_err(|_| "Couldn't find Remove in the source menu.".to_string())?;
    pause(500).await;
    let ok = call(view, "confirmDelete()").await?;
    if ok["ok"] == json!(true) {
        click(view, &ok).await?;
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pause(400).await;
        if titles(view).await?.is_some_and(|t| t.len() < before) {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(format!("{name} was not removed from the notebook."));
        }
    }
}

/// Deletes every source called `name` (a replaced note can have left more than one). Returns false
/// when none is listed.
async fn delete_source(view: &tauri::Webview, name: &str) -> Result<bool, String> {
    let arg = serde_json::to_string(name).unwrap_or_default();
    let mut any = false;
    for _ in 0..20 {
        tidy(view).await?;
        let Some(now) = titles(view).await? else { return delete_source_by_text(view, name).await };
        if count_of(&now, name) == 0 {
            return Ok(any);
        }
        let more = call(view, &format!("sourceMoreAt({arg}, -1)")).await?;
        if more["ok"] != json!(true) {
            return Ok(any);
        }
        delete_at(view, &more, now.len(), name).await?;
        any = true;
    }
    Ok(any)
}

/// The older way, for a page whose rows are not found by `sourceTitles`: the first row whose text is
/// `name`, done when no row has that text any more.
async fn delete_source_by_text(view: &tauri::Webview, name: &str) -> Result<bool, String> {
    let arg = serde_json::to_string(name).unwrap_or_default();
    let row = call(view, &format!("sourceRow({arg})")).await?;
    if row["ok"] != json!(true) {
        return Ok(false);
    }
    click(view, &row).await?;
    pause(500).await;
    let del = call(view, "menuDelete()").await?;
    click(view, &del).await.map_err(|_| "Couldn't find Remove in the source menu.".to_string())?;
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

/// Sets the Sources list to "Recent" (newest first) and returns which sort was in use, so
/// `restore_sort` can put it back. The choices are found by position (Recent, Title, Type), not by
/// label, which is in the account's language.
async fn sort_recent(view: &tauri::Webview) -> Result<Option<u64>, String> {
    tidy(view).await?;
    let b = call(view, "sortButton()").await?;
    click(view, &b).await.map_err(|e| format!("Couldn't open the sort menu: {e}"))?;
    pause(500).await;
    let choices = call(view, "sortChoices()").await?;
    let list = choices.as_array().cloned().unwrap_or_default();
    let was = list.iter().find(|c| c["checked"] == json!(true)).and_then(|c| c["k"].as_u64());
    match list.first() {
        Some(recent) if was != Some(0) => {
            click(view, recent).await?;
            pause(900).await;
        }
        Some(_) => tidy(view).await?,
        None => {
            tidy(view).await?;
            return Err("The sort menu did not open.".into());
        }
    }
    Ok(was)
}

async fn restore_sort(view: &tauri::Webview, was: Option<u64>) {
    let Some(k) = was.filter(|k| *k != 0) else { return };
    let _ = tidy(view).await;
    let Ok(b) = call(view, "sortButton()").await else { return };
    if click(view, &b).await.is_err() {
        return;
    }
    pause(500).await;
    if let Ok(choices) = call(view, "sortChoices()").await {
        if let Some(c) = choices.as_array().and_then(|a| a.iter().find(|c| c["k"].as_u64() == Some(k))).cloned() {
            let _ = click(view, &c).await;
            pause(600).await;
            return;
        }
    }
    let _ = tidy(view).await;
}

/// How many extra copies each duplicated title has (any source, not only Paperlike's), sorted by name.
fn duplicates(titles: &[String]) -> Vec<(String, usize)> {
    let mut seen: std::collections::BTreeMap<String, (String, usize)> = std::collections::BTreeMap::new();
    for t in titles.iter().filter(|t| !t.trim().is_empty()) {
        seen.entry(t.trim().to_lowercase()).or_insert_with(|| (t.trim().to_string(), 0)).1 += 1;
    }
    seen.into_values().filter(|(_, n)| *n > 1).map(|(t, n)| (t, n - 1)).collect()
}

/// Deletes the older copies of every duplicated title, newest kept. The list is sorted by Recent
/// (newest first) for this, so the last row with a title is its oldest copy; the sort in use is put
/// back afterwards, also after a failure.
async fn remove_duplicates(app: &tauri::AppHandle, view: &tauri::Webview, done: usize, total: usize) -> Result<usize, String> {
    let was = sort_recent(view).await?;
    let result = async {
        let mut removed = 0;
        for _ in 0..200 {
            if cancelled() {
                break;
            }
            let Some(now) = titles(view).await? else { return Err("Couldn't read the Sources list.".to_string()) };
            let Some((name, _)) = duplicates(&now).into_iter().next() else { break };
            progress(app, done + removed, total, &format!("older copy of {name}"));
            let arg = serde_json::to_string(&name).unwrap_or_default();
            let more = call(view, &format!("sourceMoreAt({arg}, -1)")).await?;
            if more["ok"] != json!(true) {
                return Err(format!("Couldn't find the older copy of {name}."));
            }
            delete_at(view, &more, now.len(), &name).await?;
            removed += 1;
            tidy(view).await?;
        }
        Ok(removed)
    }
    .await;
    restore_sort(view, was).await;
    result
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

static PRUNED: std::sync::Mutex<Option<(String, Instant)>> = std::sync::Mutex::new(None);

/// Whether the Sources list of `notebook` should be looked at again for Add source's marks: not
/// when it was looked at less than a minute ago (opening the sheet must not keep switching tabs).
fn prune_due(notebook: &str) -> bool {
    let mut last = PRUNED.lock().unwrap_or_else(|p| p.into_inner());
    let recent = last.as_ref().is_some_and(|(id, at)| id == notebook && at.elapsed() < Duration::from_secs(60));
    if !recent {
        *last = Some((notebook.to_string(), Instant::now()));
    }
    !recent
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

/// Stops an Add note / Add course / Add source / Tidy run after the file it is on.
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
        // Someone may have opened another notebook inside Google's page: the rest must not go there.
        if call(view, "state()").await?["id"].as_str() != Some(notebook) {
            return Err(format!("Another notebook opened in the pane, so sending stopped. {uploaded} sent before that."));
        }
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
        let sent_at = Instant::now();
        let deadline = Instant::now() + Duration::from_secs(45);
        let (listed_all, counted) = loop {
            pause(1500).await;
            let all = listed(view, &names).await.map(|v| v.iter().all(|b| *b)).unwrap_or(false);
            if all {
                break (true, false);
            }
            // The count reads the whole page's text: only when the names did not settle it.
            let n = call(view, "sourceCount()").await?.as_u64();
            let counted = n.is_some_and(|n| n >= before + batch.len() as u64);
            if counted || Instant::now() > deadline {
                break (false, counted);
            }
        };
        // A file that never showed up is still counted as sent (the page may keep reading it), but
        // the log says so, so a source that "did not work" can be told apart from one that did.
        write_log(
            &format!(
                "upload: {} file(s) {}; listed={} counted={} after {} ms; first={}",
                batch.len(),
                batch.iter().map(|u| format!("{} bytes", std::fs::metadata(&u.path).map(|m| m.len()).unwrap_or(0))).collect::<Vec<_>>().join(", "),
                listed_all,
                counted,
                sent_at.elapsed().as_millis(),
                names.first().cloned().unwrap_or_default()
            ),
            "",
        );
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
    let _pane = drive("sending notes")?;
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

/// The name each note of these notebook folders is sent under (`<folder> - <note title>.pdf`, as
/// `gnb_add_notes` builds it), per folder name.
fn expected_names(notebooks: &[std::path::PathBuf]) -> Vec<(String, HashSet<String>)> {
    notebooks
        .iter()
        .filter_map(|dir| {
            let folder = dir.file_name()?.to_string_lossy().to_string();
            let notes = crate::notebook::list_notes(dir).ok()?;
            let names = notes
                .iter()
                .map(|n| format!("{folder} - {}.pdf", crate::commands::note_title(std::path::Path::new(&n.path))).to_lowercase())
                .collect();
            Some((folder, names))
        })
        .collect()
}

/// Sources Paperlike sent from notes that are gone (deleted, or renamed: the new name went up as a
/// new source). Only names in the manifest are considered, never sources added in Google or from
/// Moodle, and a name counts as a folder's only when that folder is the longest prefix that fits
/// ("EM 1 - Exercise - Week 5.pdf" belongs to "EM 1 - Exercise", not to "EM 1").
fn orphans(m: &Manifest, folders: &[(String, HashSet<String>)]) -> Vec<String> {
    m.files
        .keys()
        .filter(|name| !m.files_added.contains(*name) && name.to_lowercase().ends_with(".pdf"))
        .filter(|name| {
            folders
                .iter()
                .filter(|(f, _)| name.starts_with(&format!("{f} - ")))
                .max_by_key(|(f, _)| f.len())
                .is_some_and(|(_, expected)| !expected.contains(&name.to_lowercase()))
        })
        .cloned()
        .collect()
}

/// What Tidy sources would do in the open Gemini notebook: sources sent from notes of this course
/// (or its twin) that no longer exist under that name, and titles that are in the notebook more
/// than once (the older copies go). Looks at the Sources list; clicks only to show that tab.
#[tauri::command]
pub async fn gnb_tidy_scan(app: tauri::AppHandle, note_path: String) -> Result<Value, String> {
    let nb = notebook_of_note(std::path::Path::new(&note_path)).ok_or_else(|| "Open a note that is inside a notebook.".to_string())?;
    let _pane = drive("looking at the sources")?;
    let (view, notebook) = open_notebook(&app).await?;
    show_tab(&view, "sources").await?;
    tidy(&view).await?;
    let now = titles(&view).await?;
    let m = read_manifest(&notebook);
    let dirs: Vec<std::path::PathBuf> = std::iter::once(nb.clone()).chain(sibling_of(&nb)).collect();
    let folders = tauri::async_runtime::spawn_blocking(move || expected_names(&dirs)).await.map_err(|e| e.to_string())?;
    let mut gone = orphans(&m, &folders);
    // Only what is still in the notebook: one deleted in Google already needs nothing.
    if let Some(t) = &now {
        gone.retain(|n| count_of(t, n) > 0);
    }
    let dups: Vec<Value> = now
        .as_deref()
        .map(duplicates)
        .unwrap_or_default()
        .into_iter()
        .filter(|(n, _)| !gone.iter().any(|g| g.eq_ignore_ascii_case(n)))
        .map(|(name, extra)| json!({ "name": name, "extra": extra }))
        .collect();
    Ok(json!({ "orphans": gone, "duplicates": dups, "total": now.map(|t| t.len()) }))
}

/// Removes these sources (every copy) from the open Gemini notebook, then with `dedupe` the older
/// copies of every title that is there more than once. Only names Paperlike sent from notes are
/// taken from `names`. Progress comes as `gnb-progress`; Cancel stops after the one it is on.
#[tauri::command]
pub async fn gnb_tidy(app: tauri::AppHandle, names: Vec<String>, dedupe: Option<bool>) -> Result<Value, String> {
    let _pane = drive("removing sources")?;
    CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
    let (view, notebook) = open_notebook(&app).await?;
    let mut m = read_manifest(&notebook);
    let names: Vec<String> = names.into_iter().filter(|n| m.files.contains_key(n) && !m.files_added.contains(n)).collect();
    show_tab(&view, "sources").await?;
    let extra = if dedupe == Some(true) {
        titles(&view).await?.map(|t| duplicates(&t).iter().map(|(_, n)| n).sum::<usize>()).unwrap_or(0)
    } else {
        0
    };
    let total = names.len() + extra;
    let mut removed = 0;
    for name in &names {
        if cancelled() {
            break;
        }
        progress(&app, removed, total, name);
        if delete_source(&view, name).await? {
            removed += 1;
        }
        // Deleted now, or already gone in Google: either way it is no longer in the notebook.
        m.files.remove(name);
        write_manifest(&notebook, &m);
    }
    if extra > 0 && !cancelled() {
        removed += remove_duplicates(&app, &view, removed, total).await?;
    }
    progress(&app, total, total, "");
    Ok(json!({ "removed": removed, "cancelled": cancelled() }))
}

/// Removes every source from the open Gemini notebook, one by one through its menu, and forgets
/// what was sent to it. The notes themselves are not touched.
#[tauri::command]
pub async fn gnb_clear_sources(app: tauri::AppHandle) -> Result<Value, String> {
    let _pane = drive("removing all sources")?;
    CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
    let (view, notebook) = open_notebook(&app).await?;
    show_tab(&view, "sources").await?;
    tidy(&view).await?;
    let Some(first) = titles(&view).await? else { return Err("Couldn't read the Sources list.".into()) };
    let total = first.len();
    let mut removed = 0;
    for _ in 0..total + 5 {
        if cancelled() {
            break;
        }
        let Some(now) = titles(&view).await? else { break };
        let Some(name) = now.first().cloned() else { break };
        progress(&app, removed, total, &name);
        let more = call(&view, "sourceMoreAt(null, 0)").await?;
        if more["ok"] != json!(true) {
            return Err(format!("Couldn't open the menu of {name}."));
        }
        delete_at(&view, &more, now.len(), &name).await?;
        removed += 1;
        tidy(&view).await?;
    }
    // What is gone is no longer "sent"; after a Cancel the rest is checked against the list.
    let mut m = read_manifest(&notebook);
    if titles(&view).await?.is_some_and(|t| t.is_empty()) {
        m = Manifest::default();
        write_manifest(&notebook, &m);
    } else {
        let _ = prune_manifest(&view, &notebook, &mut m).await;
    }
    progress(&app, total, total, "");
    Ok(json!({ "removed": removed, "cancelled": cancelled() }))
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
    let _pane = drive("sending sources")?;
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
    // What was deleted in the page is no longer "added". Looking needs the Sources tab, so it is
    // skipped while another step drives the pane, and done at most once a minute per notebook.
    if let Ok(_pane) = drive("checking sources") {
        if prune_due(&notebook) {
            let _ = prune_manifest(&view, &notebook, &mut m).await;
        }
    }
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
    let _pane = drive("asking")?;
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
    write_log(&line, &place);
    Ok(log_path().to_string_lossy().to_string())
}

/// Appends one line to the Gemini log (rotated at 64 KB). Never page text or note content.
fn write_log(line: &str, place: &str) {
    use std::io::Write;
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

/// The notebook of the same course as this note's (or as this notebook folder's), and whether it
/// already has the same Gemini link.
#[tauri::command]
pub fn gnb_sibling(note_path: String) -> Result<Value, String> {
    let p = std::path::Path::new(&note_path);
    let nb = if crate::notebook::is_notebook(p) { Some(p.to_path_buf()) } else { notebook_of_note(p) };
    let Some(nb) = nb else { return Ok(Value::Null) };
    let Some(sib) = sibling_of(&nb) else { return Ok(Value::Null) };
    let mine = crate::notebook::load_notebook_data(&nb).ok().and_then(|d| d.gemini_notebook_url);
    let theirs = crate::notebook::load_notebook_data(&sib).ok().and_then(|d| d.gemini_notebook_url);
    Ok(json!({
        "name": sib.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        "path": sib.to_string_lossy(),
        "linked": mine.is_some() && mine == theirs,
    }))
}

/// Loads a notebook's data, lets `f` change it, and saves only when `f` says it changed something.
fn edit_link(dir: &std::path::Path, f: impl FnOnce(&mut crate::notebook::NotebookData) -> bool) -> Result<bool, String> {
    let mut data = crate::notebook::load_notebook_data(dir).map_err(|e| e.to_string())?;
    if !f(&mut data) {
        return Ok(false);
    }
    crate::notebook::save_notebook_data(dir, &data).map_err(|e| e.to_string())?;
    Ok(true)
}

fn link_to(data: &mut crate::notebook::NotebookData, url: &str, view: crate::notebook::GeminiView, title: Option<String>) {
    data.gemini_notebook_url = Some(url.to_string());
    data.gemini_view = Some(view);
    if title.is_some() {
        data.gemini_title = title;
    }
}

fn title_of(s: &Value) -> Option<String> {
    s["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
}

/// Saves the Gemini Notebook page that is open onto the Paperlike notebook this note belongs to,
/// and with `also` onto the other notebook of the same course, unless that one is linked to a
/// different Gemini notebook already (that link is the user's and is not replaced silently).
#[tauri::command]
pub async fn gnb_remember(app: tauri::AppHandle, note_path: String, also: Option<bool>) -> Result<Value, String> {
    let nb = notebook_of_note(std::path::Path::new(&note_path)).ok_or_else(|| "Open a note that is inside a notebook.".to_string())?;
    let view = pane(&app)?;
    let s = call(&view, "state()").await?;
    let url = s["url"].as_str().and_then(clean_notebook_url).ok_or_else(|| "Open one of your notebooks in the pane first.".to_string())?;
    let title = title_of(&s);
    let previous = crate::notebook::load_notebook_data(&nb).ok().and_then(|d| d.gemini_notebook_url);
    edit_link(&nb, |d| {
        link_to(d, &url, view_of(&s), title.clone());
        true
    })?;
    let mut twin = false;
    if also == Some(true) {
        if let Some(sib) = sibling_of(&nb) {
            twin = edit_link(&sib, |d| {
                let free = d.gemini_notebook_url.is_none() || d.gemini_notebook_url == previous || d.gemini_notebook_url.as_deref() == Some(url.as_str());
                if free {
                    link_to(d, &url, view_of(&s), title.clone());
                }
                free
            })?;
        }
    }
    Ok(json!({ "url": url, "title": title, "twin": twin }))
}

/// Forgets the Gemini notebook saved on this Paperlike notebook folder and, with `also`, on its
/// Lectures/Exercises twin when that one points at the same Gemini notebook. Google is not touched,
/// and neither is the upload record (it belongs to the Gemini notebook and is right again on a re-link).
#[tauri::command]
pub fn gnb_unlink(notebook: String, also: Option<bool>) -> Result<Value, String> {
    let dir = std::path::Path::new(&notebook);
    if !crate::notebook::is_notebook(dir) {
        return Err("That folder is not a notebook.".into());
    }
    let (names, old) = unlink_dirs(dir, also == Some(true))?;
    Ok(json!({ "unlinked": names, "url": old }))
}

fn clear_link(d: &mut crate::notebook::NotebookData) {
    d.gemini_notebook_url = None;
    d.gemini_view = None;
    d.gemini_title = None;
}

fn unlink_dirs(dir: &std::path::Path, also: bool) -> Result<(Vec<String>, Option<String>), String> {
    let name = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let old = crate::notebook::load_notebook_data(dir).map_err(|e| e.to_string())?.gemini_notebook_url;
    let Some(url) = old.clone() else { return Ok((Vec::new(), None)) };
    let mut names = Vec::new();
    edit_link(dir, |d| {
        clear_link(d);
        true
    })?;
    names.push(name(dir));
    if also {
        if let Some(sib) = sibling_of(dir) {
            let done = edit_link(&sib, |d| {
                let same = d.gemini_notebook_url.as_deref() == Some(url.as_str());
                if same {
                    clear_link(d);
                }
                same
            })?;
            if done {
                names.push(name(&sib));
            }
        }
    }
    Ok((names, old))
}

fn view_of(s: &Value) -> crate::notebook::GeminiView {
    crate::notebook::GeminiView {
        tab: s["tab"].as_str().map(str::to_string),
        source: s["source"].as_str().filter(|t| !t.is_empty()).map(str::to_string),
    }
}

/// Whether the saved place in the linked notebook should be rewritten. Only the place (tab, source,
/// title) follows the pane, and only inside the linked notebook: browsing another Gemini notebook
/// never changes the link. Changing it is Link's job.
fn sync_needed(
    data: &crate::notebook::NotebookData,
    url: &str,
    now: &crate::notebook::GeminiView,
    title: Option<&str>,
) -> bool {
    if data.gemini_notebook_url.as_deref() != Some(url) {
        return false;
    }
    data.gemini_view.as_ref() != Some(now) || title.is_some_and(|t| data.gemini_title.as_deref() != Some(t))
}

/// Keeps the saved place in the linked notebook (tab, source open, its title) in step with the
/// pane. Does nothing on the notebook list, a sign-in page, or another notebook than the linked
/// one, and never writes when nothing changed. Returns whether it wrote.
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
    let title = title_of(&s);
    edit_link(&nb, |d| {
        if !sync_needed(d, &url, &now, title.as_deref()) {
            return false;
        }
        d.gemini_view = Some(now.clone());
        if title.is_some() {
            d.gemini_title = title.clone();
        }
        true
    })
}

/// The Gemini Notebook saved for the note's course, if there is one, with its title.
#[tauri::command]
pub fn gnb_linked(note_path: String) -> Result<Value, String> {
    let Some(nb) = notebook_of_note(std::path::Path::new(&note_path)) else {
        return Ok(json!({ "url": null }));
    };
    let data = crate::notebook::load_notebook_data(&nb).map_err(|e| e.to_string())?;
    Ok(json!({ "url": data.gemini_notebook_url, "title": data.gemini_title, "notebook": nb.to_string_lossy() }))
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
    let _pane = drive("opening the list")?;
    let view = pane(&app)?;
    let target = with_account("https://notebook.google.com/", Some(&account));
    view.navigate(target.parse().map_err(|e: url::ParseError| e.to_string())?).map_err(|e| e.to_string())
}

/// Opens the saved Gemini Notebook in the pane (as `account`, when given). The pane has to be open already.
#[tauri::command]
pub async fn gnb_open_linked(app: tauri::AppHandle, note_path: String, account: Option<String>) -> Result<(), String> {
    let _pane = drive("opening the notebook")?;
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
    let _pane = drive("starting an Audio Overview")?;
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
    let _pane = drive("with Audio Overview")?;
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
    let _pane = drive("with Audio Overview")?;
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
    let _pane = drive("with Audio Overview")?;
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
    let _pane = drive("with Audio Overview")?;
    let view = pane(&app)?;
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
    let _pane = drive("with Audio Overview")?;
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
    let _pane = drive("reading the answer")?;
    let view = pane(&app)?;
    show_tab(&view, "chat").await?;
    let at = call(&view, "copyLast()").await?;
    if at["ok"] == json!(true) {
        // Google's Copy gives the best Markdown, but goes through the clipboard: what the user had
        // copied is put back afterwards.
        let kept = tauri::async_runtime::spawn_blocking(crate::clip_keep::save).await.ok().flatten();
        let copied: Result<Option<String>, String> = async {
            click(&view, &at).await?;
            pause(400).await;
            let v = page_eval(&view, "navigator.clipboard.readText().catch(() => '')".into()).await.unwrap_or_default();
            Ok(v.as_str().filter(|t| !t.trim().is_empty()).map(str::to_string))
        }
        .await;
        if let Some(k) = kept {
            let _ = tauri::async_runtime::spawn_blocking(move || crate::clip_keep::restore(k)).await;
        }
        if let Some(t) = copied? {
            return Ok(t);
        }
    }
    let plain = call(&view, "plainLast()").await?;
    plain.as_str().filter(|t| !t.is_empty()).map(str::to_string).ok_or_else(|| "There is no answer yet.".to_string())
}

/// Clicks the last citation and returns the file name Notebook's viewer shows.
#[tauri::command]
pub async fn gnb_show_source(app: tauri::AppHandle) -> Result<String, String> {
    let _pane = drive("opening a source")?;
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
    let _pane = drive("opening a notebook")?;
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

    fn course_pair(tag: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("pl-unlink-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mk = |rel: &str| {
            let p = root.join(rel);
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join(".notebook_data"), r#"{"format":"paperlike-notebook","version":1}"#).unwrap();
            p
        };
        let lec = mk("Lectures/Engineering Mechanics 1");
        let exe = mk("Exercises/Engineering Mechanics 1 - Exercise");
        (root, lec, exe)
    }

    fn link(dir: &std::path::Path, url: &str) {
        let mut d = crate::notebook::load_notebook_data(dir).unwrap();
        d.gemini_notebook_url = Some(url.into());
        d.gemini_view = Some(crate::notebook::GeminiView { tab: Some("chat".into()), source: None });
        d.gemini_title = Some("Mechanics".into());
        crate::notebook::save_notebook_data(dir, &d).unwrap();
    }

    fn url_of(dir: &std::path::Path) -> Option<String> {
        crate::notebook::load_notebook_data(dir).unwrap().gemini_notebook_url
    }

    const A: &str = "https://notebook.google.com/notebook/aaa";
    const B: &str = "https://notebook.google.com/notebook/bbb";

    #[test]
    fn unlink_clears_the_link_and_leaves_no_keys() {
        let (root, lec, exe) = course_pair("one");
        link(&lec, A);
        link(&exe, A);
        let (names, old) = unlink_dirs(&lec, false).unwrap();
        assert_eq!(names, vec!["Engineering Mechanics 1".to_string()]);
        assert_eq!(old.as_deref(), Some(A));
        let text = std::fs::read_to_string(lec.join(".notebook_data")).unwrap();
        assert!(!text.contains("gemini"), "{text}");
        // Without `also` the twin keeps its link.
        assert_eq!(url_of(&exe).as_deref(), Some(A));
        // A second unlink changes nothing and does not write.
        let before = std::fs::metadata(lec.join(".notebook_data")).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(unlink_dirs(&lec, true).unwrap(), (Vec::new(), None));
        assert_eq!(std::fs::metadata(lec.join(".notebook_data")).unwrap().modified().unwrap(), before);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unlink_also_clears_only_a_twin_on_the_same_notebook() {
        let (root, lec, exe) = course_pair("two");
        link(&lec, A);
        link(&exe, A);
        let (names, _) = unlink_dirs(&lec, true).unwrap();
        assert_eq!(names.len(), 2);
        assert_eq!(url_of(&exe), None);
        link(&lec, A);
        link(&exe, B);
        let (names, _) = unlink_dirs(&lec, true).unwrap();
        assert_eq!(names.len(), 1);
        assert_eq!(url_of(&exe).as_deref(), Some(B));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unlink_refuses_a_plain_folder() {
        let dir = std::env::temp_dir().join(format!("pl-unlink-plain-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(gnb_unlink(dir.to_string_lossy().to_string(), None).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sync_follows_the_place_but_never_changes_the_link() {
        use crate::notebook::{GeminiView, NotebookData};
        let chat = GeminiView { tab: Some("chat".into()), source: None };
        let studio = GeminiView { tab: Some("studio".into()), source: None };
        let unlinked = NotebookData::default();
        assert!(!sync_needed(&unlinked, A, &chat, None));
        let linked = NotebookData { gemini_notebook_url: Some(A.into()), gemini_view: Some(chat.clone()), gemini_title: Some("M".into()), ..Default::default() };
        // Another notebook in the pane: nothing is written, however long it stays.
        assert!(!sync_needed(&linked, B, &studio, Some("Other")));
        assert!(!sync_needed(&linked, A, &chat, Some("M")));
        assert!(!sync_needed(&linked, A, &chat, None));
        assert!(sync_needed(&linked, A, &studio, Some("M")));
        assert!(sync_needed(&linked, A, &chat, Some("Renamed")));
    }

    #[test]
    fn duplicates_count_the_extra_copies_of_each_title() {
        let t = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let list = t(&["EM 1 - 11.17  Beam.pdf", "EM 1 - Week 3.pdf", "em 1 - 11.17  beam.pdf", "T4.pdf", "EM 1 - Week 3.pdf", "EM 1 - Week 3.pdf", ""]);
        // Double spaces are part of the name (they come from the note's file name); case is not.
        assert_eq!(duplicates(&list), vec![("EM 1 - 11.17  Beam.pdf".to_string(), 1), ("EM 1 - Week 3.pdf".to_string(), 2)]);
        assert!(duplicates(&t(&["a.pdf", "b.pdf"])).is_empty());
        assert_eq!(count_of(&list, " EM 1 - week 3.pdf "), 3);
        assert_eq!(count_of(&list, "EM 1 - 11.17 Beam.pdf"), 0);
    }

    #[test]
    fn orphans_are_only_sent_notes_that_are_gone() {
        let set = |v: &[&str]| v.iter().map(|s| s.to_lowercase()).collect::<HashSet<String>>();
        let folders = vec![
            ("EM 1".to_string(), set(&["EM 1 - Week 1.pdf", "EM 1 - Week 2.pdf"])),
            ("EM 1 - Exercise".to_string(), set(&["EM 1 - Exercise - Sheet 1.pdf"])),
        ];
        let mut m = Manifest::default();
        for n in [
            "EM 1 - Week 1.pdf",           // still a note
            "EM 1 - Week 3.pdf",           // deleted or renamed: orphan
            "EM 1 - Exercise - Sheet 1.pdf", // the twin's, still there (longest prefix wins)
            "EM 1 - Exercise - Sheet 9.pdf", // the twin's, gone
            "Lecture 4.pdf",               // a Moodle file
            "Other course - Week 1.pdf",   // not one of these notebooks: left alone
            "Week 2.md",                   // old Markdown copy: left alone
        ] {
            m.files.insert(n.to_string(), "h".into());
        }
        m.files_added.insert("Lecture 4.pdf".into());
        let mut got = orphans(&m, &folders);
        got.sort();
        assert_eq!(got, vec!["EM 1 - Exercise - Sheet 9.pdf".to_string(), "EM 1 - Week 3.pdf".to_string()]);
        // Without the twin in the list its sources would look like EM 1's: the caller always passes it.
        assert!(orphans(&m, &folders[..1]).contains(&"EM 1 - Exercise - Sheet 1.pdf".to_string()));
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
