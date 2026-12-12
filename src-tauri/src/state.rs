//! App state under %APPDATA%\Paperlike — specs/app-state.md

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::atomic;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum HomeItem {
    Notebook { path: String },
    Note { path: String },
    /// A cluster on Home (specs/ui-flows.md §1.2). `id` is stable across renames (pairs use it);
    /// `zone` is "left" | "center" | "right"; `pair` is the partner cluster's id.
    Group {
        name: String,
        items: Vec<HomeItem>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        collapsed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pair: Option<String>,
        /// Paired groups only: the places left empty (indices into the group's places), so the
        /// two halves stay lined up. None until the pair has been laid out once.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gaps: Option<Vec<u32>>,
    },
}

/// A new cluster id: short, unique enough for one person's Home.
pub fn new_group_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("g{:x}", (nanos as u64) ^ (SEQ.fetch_add(1, Ordering::Relaxed) << 48))
}

/// Gives every cluster an id. Returns whether one was missing.
pub fn fill_group_ids(items: &mut [HomeItem]) -> bool {
    let mut changed = false;
    for it in items {
        if let HomeItem::Group { id, .. } = it {
            if id.as_deref().is_none_or(str::is_empty) {
                *id = Some(new_group_id());
                changed = true;
            }
        }
    }
    changed
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeState {
    pub version: u32,
    pub items: Vec<HomeItem>,
}

impl Default for HomeState {
    fn default() -> Self {
        Self {
            version: 1,
            items: vec![],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportDefaults {
    pub page_numbers: bool,
    pub title_headers: bool,
    pub export_date: bool,
    pub geometry_block: bool,
}

impl Default for ExportDefaults {
    fn default() -> Self {
        Self {
            page_numbers: true,
            title_headers: true,
            export_date: false,
            geometry_block: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub version: u32,
    pub theme: String,
    pub autosave: bool,
    pub export_defaults: ExportDefaults,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_export_dir: Option<String>,
    /// Prefetch updates and install them when the window closes. On by default.
    #[serde(default = "default_true")]
    pub update_on_exit: bool,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default)]
    pub tray: bool,
    #[serde(default)]
    pub welcome_dismissed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub today_format: Option<String>,
    /// First-run study card has been answered. Missing on old files, so it stays false.
    #[serde(default)]
    pub study_prompted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub study_preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub study_root: Option<String>,
    /// Moodle course browser. The browser itself is separate; this only stores the choice.
    #[serde(default)]
    pub moodle_enabled: bool,
    /// Sync github: commit, pull and push the notes folder (gitsync.rs). Off by default.
    #[serde(default)]
    pub git_sync: bool,
    /// The folder Sync github keeps in step with its remote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_sync_dir: Option<String>,
    /// Keep a PDF of each changed note in the synced folder (`_PDF`, pdf_copies.rs). Off by default.
    #[serde(default)]
    pub pdf_copies: bool,
    /// Those PDFs include the lecture slides. Off: only the note's own writing and drawing.
    #[serde(default)]
    pub pdf_copies_slides: bool,
    /// Absolute path of the checklist Markdown file. None → %APPDATA%\\Paperlike\\checklist.md.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checklist_path: Option<String>,
    /// Windows Ink. Off treats the pen like a mouse (no pressure, coalescing, or palm rejection).
    #[serde(default = "default_true")]
    pub pen_enabled: bool,
    /// A pen press draws with the last pen or marker even when Select (or another tool) is active.
    #[serde(default = "default_true")]
    pub pen_always_draws: bool,
    /// Stroke width follows pen pressure.
    #[serde(default = "default_true")]
    pub pen_pressure: bool,
    /// Ignore touch pointer-downs while a pen is down, hovering, or was just used.
    #[serde(default = "default_true")]
    pub palm_rejection: bool,
    /// Sideways scroll and Shift+scroll move the note the other way. Off by default.
    #[serde(default)]
    pub invert_horizontal_scroll: bool,
    /// Calendar button in the top-right tools. Missing means on.
    #[serde(default = "default_true")]
    pub calendar_enabled: bool,
    /// Hide the note title once the canvas is scrolled below the top. Missing means on.
    #[serde(default = "default_true")]
    pub title_auto_hide: bool,
    /// Note title row auto-collapse mode: "none" | "dynamic" | "hover"
    #[serde(default)]
    pub title_autohide_mode: Option<String>,
    /// Note title row manually collapsed.
    #[serde(default)]
    pub title_collapsed: bool,
    /// Note list slides away to a thin rail and back out on hover.
    #[serde(default)]
    pub sidebar_auto_hide: bool,
    /// Note list auto-collapse mode: "none" | "dynamic" | "hover"
    #[serde(default)]
    pub sidebar_autohide_mode: Option<String>,
    /// Hide the ribbon tool row under the tabs.
    #[serde(default)]
    pub ribbon_actions_collapsed: bool,
    /// Home grid tile min width in px (CSS `minmax` column size).
    #[serde(default = "default_home_tile_size")]
    pub home_tile_size: u32,
}

fn default_true() -> bool {
    true
}

fn default_home_tile_size() -> u32 {
    168
}

/// Clamp Home tile size to the UI range.
pub fn clamp_home_tile_size(n: u32) -> u32 {
    n.clamp(112, 240)
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 2,
            theme: "mix".into(),
            autosave: true,
            export_defaults: ExportDefaults::default(),
            last_export_dir: None,
            update_on_exit: true,
            autostart: false,
            tray: false,
            welcome_dismissed: false,
            today_format: None,
            study_prompted: false,
            study_preset: None,
            study_root: None,
            moodle_enabled: false,
            git_sync: false,
            git_sync_dir: None,
            pdf_copies: false,
            pdf_copies_slides: false,
            checklist_path: None,
            pen_enabled: true,
            pen_always_draws: true,
            pen_pressure: true,
            palm_rejection: true,
            invert_horizontal_scroll: false,
            calendar_enabled: true,
            title_auto_hide: true,
            title_autohide_mode: None,
            title_collapsed: false,
            sidebar_auto_hide: false,
            sidebar_autohide_mode: None,
            ribbon_actions_collapsed: false,
            home_tile_size: default_home_tile_size(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Ignored {
    pub version: u32,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NotebookUiState {
    #[serde(default = "default_sort")]
    pub sort: String,
    #[serde(default = "default_sidebar_w")]
    pub sidebar_width: u32,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_note: Option<String>,
    /// Where each note was last looked at: note name (no `.note`) -> pan x, pan y, zoom.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub cams: std::collections::BTreeMap<String, [f64; 3]>,
    /// Folder the export dialog opened in last time, for this notebook.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_export_dir: Option<String>,
}

fn default_sort() -> String {
    "name".into()
}
fn default_sidebar_w() -> u32 {
    220
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub maximized: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UiState {
    pub version: u32,
    #[serde(default)]
    pub window: WindowState,
    #[serde(default)]
    pub notebooks: HashMap<String, NotebookUiState>,
}

#[derive(Clone)]
pub struct AppPaths {
    pub root: PathBuf,
    pub settings: PathBuf,
    pub home: PathBuf,
    pub ignored: PathBuf,
    pub ui_state: PathBuf,
    pub icons: PathBuf,
    pub recovery: PathBuf,
    pub backups: PathBuf,
    pub index: PathBuf,
}

impl AppPaths {
    pub fn resolve() -> Self {
        Self::from_root(dirs_appdata().join("Paperlike"))
    }

    pub fn from_root(root: PathBuf) -> Self {
        Self {
            settings: root.join("settings.json"),
            home: root.join("home.json"),
            ignored: root.join("ignored.json"),
            ui_state: root.join("ui-state.json"),
            icons: root.join("icons"),
            recovery: root.join("recovery"),
            backups: root.join("backups"),
            index: root.join("index"),
            root,
        }
    }

    pub fn ensure(&self) -> Result<()> {
        fs::create_dir_all(&self.root)?;
        fs::create_dir_all(&self.icons)?;
        fs::create_dir_all(&self.recovery)?;
        fs::create_dir_all(&self.backups)?;
        fs::create_dir_all(&self.index)?;
        Ok(())
    }
}

/// App-made working files, such as chat attachments and Analyze shots:
/// `%LOCALAPPDATA%\Paperlike\cache\<sub>`. Not synced, never inside a notebook.
/// On macOS: `~/Library/Caches/Paperlike/cache/<sub>`, except `media`, which stays in Application
/// Support (see below).
pub fn cache_dir(sub: &str) -> PathBuf {
    // macOS: ~/Library/Caches/Paperlike/cache/<sub>; `media` (files of notes not saved yet, which a
    // recovery copy may still need) stays in Application Support, which macOS never empties.
    #[cfg(target_os = "macos")]
    let base = match (sub, home_dir()) {
        ("media", _) | (_, None) => dirs_appdata(),
        (_, Some(home)) => home.join("Library").join("Caches"),
    };
    #[cfg(not(target_os = "macos"))]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Paperlike").join("cache").join(sub)
}

/// Throwaway quick notes: `%LOCALAPPDATA%\Paperlike\cache\scratch`.
pub fn scratch_dir() -> PathBuf {
    cache_dir("scratch")
}

fn norm_path(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\");
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    stripped.trim_end_matches('\\').to_ascii_lowercase()
}

/// True when `path` lives inside `scratch_dir()`.
pub fn is_scratch(path: &Path) -> bool {
    let p = norm_path(path);
    let d = norm_path(&scratch_dir());
    !d.is_empty() && (p == d || p.starts_with(&format!("{d}\\")))
}

/// Removes everything in `scratch_dir()` on exit.
pub fn clear_scratch_dir() {
    let dir = scratch_dir();
    if dir.exists() {
        let _ = fs::remove_dir_all(&dir);
    }
}

/// Removes scratch note files written before `before` (left behind by a crash or force-quit).
pub fn clean_scratch_before(before: std::time::SystemTime) {
    let dir = scratch_dir();
    let Ok(entries) = fs::read_dir(&dir) else { return };
    for entry in entries.flatten() {
        let p = entry.path();
        let is_note = p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("note") || e.eq_ignore_ascii_case("notp"));
        if !is_note {
            continue;
        }
        let stale = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .is_none_or(|t| t < before);
        if stale {
            let _ = fs::remove_file(p);
        }
    }
    let _ = fs::remove_dir(&dir);
}

/// Deletes files in `dir` older than `days`, then `dir` itself when it is left empty.
/// Newer files stay: a chat pane may still have them open.
pub fn prune_old_files(dir: &Path, days: u64) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let limit = std::time::Duration::from_secs(days * 86_400);
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > limit);
        if old {
            let _ = fs::remove_file(entry.path());
        }
    }
    let _ = fs::remove_dir(dir); // only succeeds when empty
}

/// Per-user app data: `%APPDATA%` on Windows, `~/Library/Application Support` on macOS.
/// A Mac app starts with `/` as its working folder, so "." is never a usable fallback there.
pub fn dirs_appdata() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = home_dir() {
            return home.join("Library").join("Application Support");
        }
    }
    if let Ok(p) = std::env::var("APPDATA") {
        return PathBuf::from(p);
    }
    PathBuf::from(".")
}

/// The user's home folder: `%USERPROFILE%` on Windows, `$HOME` elsewhere.
pub fn home_dir() -> Option<PathBuf> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let raw = std::env::var(key).ok()?;
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

fn load_or_default<T: for<'de> Deserialize<'de> + Default + Serialize>(
    path: &Path,
) -> Result<T> {
    if !path.exists() {
        return Ok(T::default());
    }
    match atomic::read_to_string(path).and_then(|s| {
        serde_json::from_str(&s).map_err(|e| anyhow::anyhow!(e))
    }) {
        Ok(v) => Ok(v),
        Err(_) => {
            // Keep the unreadable file around for the user, start fresh.
            let ts = chrono::Local::now().format("%Y%m%d%H%M%S");
            let name = path.file_name().unwrap().to_string_lossy();
            let corrupt = path.with_file_name(format!("{name}.corrupt-{ts}"));
            let _ = fs::rename(path, &corrupt);
            Ok(T::default())
        }
    }
}

fn save_json<T: Serialize>(path: &Path, v: &T) -> Result<()> {
    let json = serde_json::to_string_pretty(v)?;
    atomic::atomic_write_string(path, &json, false)
}

pub fn load_settings(paths: &AppPaths) -> Result<Settings> {
    let mut s: Settings = load_or_default(&paths.settings)?;
    // v1 always wrote update_on_exit: false with no settings toggle. Enable it once.
    if s.version < 2 {
        s.update_on_exit = true;
        s.version = 2;
        let _ = save_settings(paths, &s);
    }
    Ok(s)
}
pub fn save_settings(paths: &AppPaths, s: &Settings) -> Result<()> {
    save_json(&paths.settings, s)
}
pub fn load_home(paths: &AppPaths) -> Result<HomeState> {
    let mut home: HomeState = load_or_default(&paths.home)?;
    // Ids are written at once, so two loads never hand out different ones.
    if fill_group_ids(&mut home.items) {
        let _ = save_json(&paths.home, &home);
    }
    Ok(home)
}
pub fn save_home(paths: &AppPaths, h: &HomeState) -> Result<()> {
    save_json(&paths.home, h)
}
pub fn load_ignored(paths: &AppPaths) -> Result<Ignored> {
    let mut i: Ignored = load_or_default(&paths.ignored)?;
    if i.version == 0 {
        i.version = 1;
    }
    Ok(i)
}
pub fn save_ignored(paths: &AppPaths, i: &Ignored) -> Result<()> {
    save_json(&paths.ignored, i)
}
pub fn load_ui_state(paths: &AppPaths) -> Result<UiState> {
    let mut u: UiState = load_or_default(&paths.ui_state)?;
    if u.version == 0 {
        u.version = 1;
    }
    Ok(u)
}
pub fn save_ui_state(paths: &AppPaths, u: &UiState) -> Result<()> {
    save_json(&paths.ui_state, u)
}

#[cfg(all(test, target_os = "macos"))]
mod mac_tests {
    use super::*;

    /// A Mac app starts in `/`; app data must land in Application Support, never there.
    #[test]
    fn app_data_lives_in_application_support() {
        let home = home_dir().expect("HOME");
        let paths = AppPaths::resolve();
        assert_eq!(paths.root, home.join("Library/Application Support/Paperlike"));
        assert!(paths.settings.starts_with(&home));
    }

    /// Working files go to Library/Caches; staged media stays in Application Support.
    #[test]
    fn cache_dir_is_library_caches_except_staged_media() {
        let home = home_dir().expect("HOME");
        assert_eq!(cache_dir("chat"), home.join("Library/Caches/Paperlike/cache/chat"));
        assert_eq!(cache_dir("media"), home.join("Library/Application Support/Paperlike/cache/media"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_home_file_loads_and_clusters_get_ids() {
        let old = r#"{"version":1,"items":[{"kind":"group","name":"Lectures","items":[{"kind":"notebook","path":"C:\\a"}]},{"kind":"note","path":"C:\\n.note"}]}"#;
        let mut home: HomeState = serde_json::from_str(old).unwrap();
        assert!(fill_group_ids(&mut home.items));
        assert!(!fill_group_ids(&mut home.items));
        let json = serde_json::to_string(&home).unwrap();
        // Defaults stay out of the file; the id is kept.
        assert!(!json.contains("collapsed") && !json.contains("zone") && json.contains("\"id\""));
        let back: HomeState = serde_json::from_str(&json).unwrap();
        let HomeItem::Group { id, .. } = &back.items[0] else { panic!() };
        let HomeItem::Group { id: first, .. } = &home.items[0] else { panic!() };
        assert_eq!(id, first);
    }

    #[test]
    fn prune_keeps_recent_files() {
        let dir = std::env::temp_dir().join(format!("pl-prune-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let old = dir.join("old.png");
        let new = dir.join("new.png");
        fs::write(&old, b"x").unwrap();
        fs::write(&new, b"x").unwrap();
        let week_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(8 * 86_400);
        fs::File::options().write(true).open(&old).unwrap().set_modified(week_ago).unwrap();

        prune_old_files(&dir, 7);
        assert!(!old.exists() && new.exists());

        fs::remove_file(&new).unwrap();
        prune_old_files(&dir, 7);
        assert!(!dir.exists(), "an empty folder is removed");
    }
}

#[cfg(test)]
mod notebook_view_tests {
    use super::*;

    #[test]
    fn saved_views_round_trip_and_older_state_still_loads() {
        let old: NotebookUiState = serde_json::from_str(r#"{"sort":"name","sidebar_width":224,"sidebar_collapsed":false,"last_note":"Week 5"}"#).unwrap();
        assert!(old.cams.is_empty());
        let mut ui = old;
        ui.cams.insert("Week 5".into(), [-120.0, 40.0, 0.75]);
        let back: NotebookUiState = serde_json::from_str(&serde_json::to_string(&ui).unwrap()).unwrap();
        assert_eq!(back.cams.get("Week 5"), Some(&[-120.0, 40.0, 0.75]));
        assert_eq!(back.last_note.as_deref(), Some("Week 5"));
        // No views: the key is left out of the file.
        assert!(!serde_json::to_string(&NotebookUiState::default()).unwrap().contains("cams"));
    }
}
