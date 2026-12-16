//! Tauri commands exposed to the frontend.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{Manager, State};

use crate::export::{self, ExportOptions, PageRect};
use crate::media::{self, MediaInfo};
use crate::naming;
use crate::note::{self, NoteFile};
use crate::notebook::{self, DetectedItem, NoteListItem, NotebookInfo};
use crate::search::{self, SearchHit};
use crate::state::{self, AppPaths, HomeItem, HomeState, NotebookUiState, Settings, WindowState};

pub struct AppState {
    pub paths: AppPaths,
}

fn err_str(e: impl ToString) -> String {
    e.to_string()
}

#[tauri::command]
pub fn get_settings(state: State<AppState>) -> Result<Settings, String> {
    state.paths.ensure().map_err(err_str)?;
    state::load_settings(&state.paths).map_err(err_str)
}

#[tauri::command]
pub fn save_settings(
    app: tauri::AppHandle,
    state: State<AppState>,
    mut settings: Settings,
) -> Result<(), String> {
    settings.home_tile_size = state::clamp_home_tile_size(settings.home_tile_size);
    state::save_settings(&state.paths, &settings).map_err(err_str)?;
    crate::apply_tray_setting(&app, settings.tray);
    Ok(())
}

#[tauri::command]
pub fn get_home(state: State<AppState>) -> Result<HomeState, String> {
    state.paths.ensure().map_err(err_str)?;
    state::load_home(&state.paths).map_err(err_str)
}

#[tauri::command]
pub fn save_home(state: State<AppState>, home: HomeState) -> Result<(), String> {
    state::save_home(&state.paths, &home).map_err(err_str)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeTile {
    pub kind: String,
    pub path: String,
    pub name: String,
    pub description: Option<String>,
    pub cover_png_base64: Option<String>,
    pub missing: bool,
    pub group_name: Option<String>,
    pub group_items: Option<Vec<HomeTile>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gaps: Option<Vec<u32>>,
    /// Notebooks: the Gemini notebook linked to it, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gemini_url: Option<String>,
    /// Notebooks: that Gemini notebook's title, when it was saved with the link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gemini_title: Option<String>,
}

#[tauri::command]
pub fn get_home_tiles(state: State<AppState>) -> Result<Vec<HomeTile>, String> {
    state.paths.ensure().map_err(err_str)?;
    let home = state::load_home(&state.paths).map_err(err_str)?;
    Ok(home
        .items
        .iter()
        .filter(|it| !matches!(it, HomeItem::Note { path } if state::is_scratch(Path::new(path))))
        .map(item_to_tile)
        .collect())
}

fn item_to_tile(it: &HomeItem) -> HomeTile {
    match it {
        HomeItem::Notebook { path } => {
            let p = Path::new(path);
            let missing = !notebook::is_notebook(p);
            let (description, cover, gemini_url, gemini_title) = if !missing {
                notebook::load_notebook_data(p)
                    .map(|d| (d.description, d.cover.map(|c| c.png_base64), d.gemini_notebook_url, d.gemini_title))
                    .unwrap_or((None, None, None, None))
            } else {
                (None, None, None, None)
            };
            HomeTile {
                kind: "notebook".into(),
                path: path.clone(),
                name: p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
                description,
                cover_png_base64: cover,
                missing,
                group_name: None,
                group_items: None,
                group_id: None,
                zone: None,
                collapsed: false,
                pair: None,
                gaps: None,
                gemini_url,
                gemini_title,
            }
        }
        HomeItem::Note { path } => {
            let p = Path::new(path);
            HomeTile {
                kind: "note".into(),
                path: path.clone(),
                name: p
                    .file_stem()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
                description: Some(path.clone()),
                cover_png_base64: None,
                missing: !p.is_file(),
                group_name: None,
                group_items: None,
                group_id: None,
                zone: None,
                collapsed: false,
                pair: None,
                gaps: None,
                gemini_url: None,
                gemini_title: None,
            }
        }
        HomeItem::Group { name, items, id, zone, collapsed, pair, gaps } => HomeTile {
            kind: "group".into(),
            path: format!("group:{}", id.as_deref().unwrap_or(name)),
            name: name.clone(),
            description: None,
            cover_png_base64: None,
            missing: false,
            group_name: Some(name.clone()),
            group_items: Some(items.iter().map(item_to_tile).collect()),
            group_id: id.clone(),
            zone: zone.clone(),
            collapsed: *collapsed,
            pair: pair.clone(),
            gaps: gaps.clone(),
            gemini_url: None,
            gemini_title: None,
        },
    }
}

/// Add notebooks and notes to `home.json`. Paths already on Home are left in place.
pub(crate) fn add_paths_to_home(
    app_paths: &AppPaths,
    items: Vec<String>,
    make_notebook: bool,
) -> Result<HomeState, String> {
    let mut home = state::load_home(app_paths).map_err(err_str)?;
    let existing = notebook::home_paths_flat(&home.items);
    for path in items {
        if existing.contains(&path) {
            continue;
        }
        let p = PathBuf::from(&path);
        if p.is_dir() {
            if make_notebook || !notebook::is_notebook(&p) {
                notebook::ensure_notebook(&p).map_err(err_str)?;
            }
            if notebook::is_notebook(&p) {
                place_with_folder_mates(&mut home.items, HomeItem::Notebook { path });
            }
        } else if note::is_note_path(&p) && !state::is_scratch(&p) {
            place_with_folder_mates(&mut home.items, HomeItem::Note { path });
        }
    }
    state::save_home(app_paths, &home).map_err(err_str)?;
    Ok(home)
}

/// A new Home item goes into the open cluster that holds the most items from the same folder
/// (a new course from Moodle lands beside the others), or stays loose.
fn place_with_folder_mates(items: &mut Vec<HomeItem>, new: HomeItem) {
    let parent_of = |it: &HomeItem| match it {
        HomeItem::Notebook { path } | HomeItem::Note { path } => Path::new(path).parent().map(|p| p.to_string_lossy().to_lowercase()),
        HomeItem::Group { .. } => None,
    };
    let Some(parent) = parent_of(&new) else {
        items.push(new);
        return;
    };
    let mut best: Option<(usize, usize)> = None;
    for (i, it) in items.iter().enumerate() {
        if let HomeItem::Group { items: members, collapsed: false, .. } = it {
            let mates = members.iter().filter(|m| parent_of(m).as_deref() == Some(parent.as_str())).count();
            if mates > 0 && best.is_none_or(|(_, n)| mates > n) {
                best = Some((i, mates));
            }
        }
    }
    match best {
        Some((i, _)) => {
            let spot = pair_spot(items, i, &new);
            if let HomeItem::Group { items: members, gaps, .. } = &mut items[i] {
                match (spot, gaps.as_mut()) {
                    (Some(at), Some(gaps)) => put_at_place(members, gaps, new, at),
                    _ => members.push(new),
                }
            }
        }
        None => items.push(new),
    }
}

fn item_path(it: &HomeItem) -> Option<&str> {
    match it {
        HomeItem::Notebook { path } | HomeItem::Note { path } => Some(path),
        HomeItem::Group { .. } => None,
    }
}

/// A group's places: each holds the index of a member, or nothing (an empty place of a pair).
fn group_places(len: usize, gaps: &[u32]) -> Vec<Option<usize>> {
    let mut out = Vec::new();
    let (mut i, mut k) = (0usize, 0u32);
    while i < len {
        if gaps.contains(&k) {
            out.push(None);
        } else {
            out.push(Some(i));
            i += 1;
        }
        k += 1;
    }
    out
}

/// Where a new member of half of a pair goes, so the pair stays lined up: opposite its course
/// in the other half when that place is free here, else a new place after both halves.
/// None when the group is not laid out as a pair yet (Home lines it up by name then).
fn pair_spot(items: &[HomeItem], group: usize, new: &HomeItem) -> Option<usize> {
    let HomeItem::Group { items: members, gaps: Some(gaps), pair: Some(pair), .. } = &items[group] else { return None };
    let partner = items.iter().find_map(|it| match it {
        HomeItem::Group { id: Some(id), items: m, gaps: Some(g), pair: Some(back), .. } if id == pair && Some(back) == items_id(&items[group]) => Some((m, g)),
        _ => None,
    });
    let (other, other_gaps) = partner?;
    let mine = group_places(members.len(), gaps);
    let theirs = group_places(other.len(), other_gaps);
    let name_key = |p: &str| crate::gnotebook::course_key(&Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    let key = name_key(item_path(new)?);
    let free_here = |k: usize| mine.get(k).is_none_or(|x| x.is_none());
    let opposite = theirs.iter().enumerate().find_map(|(k, x)| {
        let j = (*x)?;
        (free_here(k) && item_path(&other[j]).map(name_key).as_deref() == Some(key.as_str())).then_some(k)
    });
    Some(opposite.unwrap_or(mine.len().max(theirs.len())))
}

fn items_id(it: &HomeItem) -> Option<&String> {
    match it {
        HomeItem::Group { id, .. } => id.as_ref(),
        _ => None,
    }
}

/// Puts `new` at place `at` of a paired group, keeping every other member at its place.
fn put_at_place(members: &mut Vec<HomeItem>, gaps: &mut Vec<u32>, new: HomeItem, at: usize) {
    let mut places: Vec<Option<HomeItem>> = group_places(members.len(), gaps).into_iter().map(|x| x.map(|i| members[i].clone())).collect();
    while places.len() <= at {
        places.push(None);
    }
    places[at] = Some(new);
    *gaps = places.iter().enumerate().filter(|(_, x)| x.is_none()).map(|(k, _)| k as u32).collect();
    *members = places.into_iter().flatten().collect();
}

/// Takes `path` out of a group. In a paired group its place stays empty, so the halves stay lined up.
fn remove_member(items: &mut Vec<HomeItem>, gaps: &mut Option<Vec<u32>>, path: &str) {
    let at = items.iter().position(|g| matches!(g, HomeItem::Notebook { path: p } | HomeItem::Note { path: p } if p == path));
    let Some(at) = at else { return };
    items.remove(at);
    if let Some(gaps) = gaps {
        gaps.sort_unstable();
        // The place of the `at`-th member: skip the empty places before it.
        let (mut place, mut seen) = (0u32, 0usize);
        loop {
            if gaps.binary_search(&place).is_err() {
                if seen == at {
                    break;
                }
                seen += 1;
            }
            place += 1;
        }
        gaps.push(place);
        gaps.sort_unstable();
    }
}

/// Clusters that lost their last item go, and their partner is no longer paired.
fn drop_empty_groups(items: &mut Vec<HomeItem>) {
    let gone: Vec<String> = items
        .iter()
        .filter_map(|it| match it {
            HomeItem::Group { items, id, .. } if items.is_empty() => id.clone(),
            _ => None,
        })
        .collect();
    items.retain(|it| !matches!(it, HomeItem::Group { items, .. } if items.is_empty()));
    for it in items.iter_mut() {
        if let HomeItem::Group { pair, .. } = it {
            if pair.as_ref().is_some_and(|p| gone.contains(p)) {
                *pair = None;
            }
        }
    }
}

/// The few notes changed last in each notebook (and standalone notes themselves), newest first,
/// by file time only so Home never opens a note to fill this in.
#[derive(Debug, Serialize)]
pub struct RecentNote {
    pub path: String,
    pub title: String,
    /// Milliseconds since 1970.
    pub modified: i64,
}

fn modified_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) fn recent_notes(path: &Path, max: usize) -> Vec<RecentNote> {
    if state::is_scratch(path) {
        return Vec::new();
    }
    let note = |p: &Path, meta: &std::fs::Metadata| RecentNote {
        path: p.to_string_lossy().to_string(),
        title: p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        modified: modified_ms(meta),
    };
    if path.is_file() {
        return std::fs::metadata(path).map(|m| vec![note(path, &m)]).unwrap_or_default();
    }
    let mut out: Vec<RecentNote> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| note::is_note_path(&e.path()) && !state::is_scratch(&e.path()))
        .filter_map(|e| e.metadata().ok().map(|m| note(&e.path(), &m)))
        .collect();
    out.sort_by_key(|n| std::cmp::Reverse(n.modified));
    out.truncate(max);
    out
}

#[tauri::command]
pub async fn home_recent(paths: Vec<String>) -> std::collections::HashMap<String, Vec<RecentNote>> {
    tauri::async_runtime::spawn_blocking(move || paths.into_iter().map(|p| {
        let list = recent_notes(Path::new(&p), 3);
        (p, list)
    }).collect())
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub fn add_to_home(state: State<AppState>, paths: Vec<String>, make_notebook: bool) -> Result<HomeState, String> {
    add_paths_to_home(&state.paths, paths, make_notebook)
}

#[tauri::command]
pub fn remove_from_home(state: State<AppState>, path: String) -> Result<HomeState, String> {
    let mut home = state::load_home(&state.paths).map_err(err_str)?;
    home.items.retain(|it| match it {
        HomeItem::Notebook { path: p } | HomeItem::Note { path: p } => p != &path,
        HomeItem::Group { .. } => true, // groups are pruned below
    });
    for it in home.items.iter_mut() {
        if let HomeItem::Group { items, gaps, .. } = it {
            remove_member(items, gaps, &path);
        }
    }
    drop_empty_groups(&mut home.items);
    state::save_home(&state.paths, &home).map_err(err_str)?;
    Ok(home)
}

#[derive(Debug, Serialize)]
pub struct PathInfo {
    pub path: String,
    pub kind: String,
}

/// Classify paths so the UI can ask "Make this a notebook?" before adding
/// plain folders to Home.
#[tauri::command]
pub fn classify_paths(paths: Vec<String>) -> Vec<PathInfo> {
    paths
        .into_iter()
        .map(|p| {
            let pb = PathBuf::from(&p);
            let kind = if pb.is_dir() {
                if notebook::is_notebook(&pb) {
                    "notebook"
                } else {
                    "folder"
                }
            } else if note::is_note_path(&pb) {
                "note"
            } else if pb.exists() {
                "other"
            } else {
                "missing"
            };
            PathInfo {
                path: p,
                kind: kind.into(),
            }
        })
        .collect()
}

fn env_path(key: &str) -> Option<PathBuf> {
    let raw = std::env::var(key).ok()?;
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

/// Profile-wide roots for the normal detect scan.
///
/// `%USERPROFILE%\Downloads` is pushed explicitly so it stays covered if the
/// profile root is ever dropped. It is nested under the profile, and
/// [`notebook::dedupe_roots`] collapses that duplicate.
///
/// `OneDrive`, `OneDriveCommercial`, and `OneDriveConsumer` are added only when
/// they are not already inside the profile (a typical `%USERPROFILE%\OneDrive`
/// is). Business setups sometimes keep the folder elsewhere.
fn default_detect_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(windows)]
    let profile = env_path("USERPROFILE");
    #[cfg(not(windows))]
    let profile = env_path("HOME");
    if let Some(profile) = profile {
        roots.push(profile.clone());
        roots.push(profile.join("Downloads"));
    }
    for var in ["OneDrive", "OneDriveCommercial", "OneDriveConsumer"] {
        if let Some(path) = env_path(var) {
            roots.push(path);
        }
    }
    #[cfg(target_os = "macos")]
    let mut roots = mac_detect_roots(roots);
    roots.retain(|path| path.exists());
    notebook::dedupe_roots(roots)
}

/// On a Mac the home folder holds `Library` (app data, mail, photos) and media libraries.
/// Walking it would be slow and raise privacy prompts for other apps' data, so the scan
/// covers the user's own top-level folders instead, plus iCloud Drive.
#[cfg(target_os = "macos")]
fn mac_detect_roots(roots: Vec<PathBuf>) -> Vec<PathBuf> {
    const SKIP: &[&str] = &["Library", "Applications", "Pictures", "Music", "Movies", "Public"];
    let Some(home) = crate::state::home_dir() else { return roots };
    let mut out: Vec<PathBuf> = roots.into_iter().filter(|p| p != &home).collect();
    if let Ok(entries) = std::fs::read_dir(&home) {
        for ent in entries.flatten() {
            let name = ent.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || SKIP.iter().any(|s| name.eq_ignore_ascii_case(s)) {
                continue;
            }
            if ent.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                out.push(ent.path());
            }
        }
    }
    out.push(home.join("Library").join("Mobile Documents").join("com~apple~CloudDocs"));
    out
}

/// Fixed local drives. Removable, network, CD, and RAM disks are left out.
/// `DRIVE_UNKNOWN` (and any unexpected type) is included — if the type cannot
/// be told, the drive is scanned rather than silently dropped.
///
/// Unused until `detect_notes_full_scan` is listed in `lib.rs`.
/// Other platforms have no drive letters; an empty list makes the caller fall
/// back to the profile roots.
#[cfg(not(windows))]
#[allow(dead_code)]
fn fixed_drive_roots() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(windows)]
#[allow(dead_code)]
fn fixed_drive_roots() -> Vec<PathBuf> {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};

    // These live in Win32_System_WindowsProgramming, which this crate does not enable.
    const DRIVE_UNKNOWN: u32 = 0;
    const DRIVE_NO_ROOT_DIR: u32 = 1;
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    const DRIVE_REMOTE: u32 = 4;
    const DRIVE_CDROM: u32 = 5;
    const DRIVE_RAMDISK: u32 = 6;

    let mask = unsafe { GetLogicalDrives() };
    let mut roots = Vec::new();
    for i in 0..26u32 {
        if mask != 0 && mask & (1 << i) == 0 {
            continue;
        }
        let letter = char::from(b'A' + i as u8);
        let root = format!("{letter}:\\");
        let wide: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
        let kind = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
        let include = match kind {
            DRIVE_FIXED | DRIVE_UNKNOWN => true,
            DRIVE_NO_ROOT_DIR | DRIVE_REMOVABLE | DRIVE_REMOTE | DRIVE_CDROM | DRIVE_RAMDISK => false,
            _ => true,
        };
        if include {
            roots.push(PathBuf::from(root));
        }
    }
    roots
}

#[tauri::command]
pub async fn detect_notes(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<Vec<DetectedItem>, String> {
    use tauri::Emitter;
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let home = state::load_home(&paths).map_err(err_str)?;
        let ignored = state::load_ignored(&paths).map_err(err_str)?;
        let already = notebook::home_paths_flat(&home.items);
        let roots = default_detect_roots();
        let mut emit = |p: notebook::DetectProgress| {
            let _ = app.emit("detect-progress", &p);
        };
        Ok(notebook::detect_candidates_limited(
            &roots,
            &ignored.paths,
            &already,
            notebook::DETECT_MAX_ENTRIES,
            notebook::DETECT_MAX_RESULTS,
            None,
            Some(&mut emit),
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Whole-PC scan.
#[tauri::command]
pub async fn detect_notes_full_scan(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<Vec<DetectedItem>, String> {
    use tauri::Emitter;
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let home = state::load_home(&paths).map_err(err_str)?;
        let ignored = state::load_ignored(&paths).map_err(err_str)?;
        let already = notebook::home_paths_flat(&home.items);
        let mut roots = fixed_drive_roots();
        if roots.is_empty() {
            roots = default_detect_roots();
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut emit = |p: notebook::DetectProgress| {
            let _ = app.emit("detect-progress", &p);
        };
        Ok(notebook::detect_candidates_limited(
            &roots,
            &ignored.paths,
            &already,
            1_000_000,
            2_000,
            Some(deadline),
            Some(&mut emit),
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn apply_detect(
    state: State<AppState>,
    add: Vec<DetectedItem>,
    ignore: Vec<String>,
) -> Result<HomeState, String> {
    let mut home = state::load_home(&state.paths).map_err(err_str)?;
    let mut ignored = state::load_ignored(&state.paths).map_err(err_str)?;
    for item in add {
        ignored.paths.retain(|p| p != &item.path);
        if item.kind == "notebook" {
            home.items.push(HomeItem::Notebook { path: item.path });
        } else {
            home.items.push(HomeItem::Note { path: item.path });
        }
    }
    for p in ignore {
        if !ignored.paths.contains(&p) {
            ignored.paths.push(p);
        }
    }
    state::save_ignored(&state.paths, &ignored).map_err(err_str)?;
    state::save_home(&state.paths, &home).map_err(err_str)?;
    Ok(home)
}

#[tauri::command]
pub async fn open_notebook(path: String) -> Result<NotebookInfo, String> {
    tauri::async_runtime::spawn_blocking(move || notebook::open_notebook(Path::new(&path)).map_err(err_str))
        .await
        .map_err(|e| e.to_string())?
}

fn gate_edit() -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub fn create_note(notebook_path: String, paged: Option<bool>) -> Result<NoteListItem, String> {
    gate_edit()?;
    let item = notebook::create_note_in_notebook_kind(Path::new(&notebook_path), paged.unwrap_or(false))
        .map_err(err_str)?;
    crate::gitsync::note_saved(&item.path);
    Ok(item)
}

fn rewrite_home_path(items: &mut [HomeItem], old: &str, new: &str) -> bool {
    let mut changed = false;
    for it in items {
        match it {
            HomeItem::Notebook { path } | HomeItem::Note { path } => {
                if path == old {
                    *path = new.to_string();
                    changed = true;
                }
            }
            HomeItem::Group { items, .. } => {
                changed |= rewrite_home_path(items, old, new);
            }
        }
    }
    changed
}

#[tauri::command]
pub fn rename_note(state: State<AppState>, path: String, new_title: String) -> Result<String, String> {
    gate_edit()?;
    let new_path = notebook::rename_note(Path::new(&path), &new_title).map_err(err_str)?;
    crate::gitsync::note_renamed(&path, &new_path);
    // A standalone note may be pinned to Home; keep that reference valid.
    if new_path != path {
        if let Ok(mut home) = state::load_home(&state.paths) {
            if rewrite_home_path(&mut home.items, &path, &new_path) {
                let _ = state::save_home(&state.paths, &home);
            }
        }
    }
    Ok(new_path)
}

#[tauri::command]
pub fn delete_note(path: String) -> Result<(), String> {
    // Deleting a note stays available after the trial. Every other change stays gated.
    trash::delete(&path).map_err(err_str)?;
    crate::gitsync::note_deleted(&path);
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotePayload {
    pub path: String,
    pub title: String,
    pub display_title: String,
    pub empty_named: bool,
    pub created: String,
    pub modified: String,
    pub doc: note::NoteDocument,
    /// Media the note uses, by content key. The bytes stay in Rust (media.rs); the editor
    /// loads them over the `plmedia` protocol.
    #[serde(default)]
    pub media: std::collections::HashMap<String, MediaInfo>,
    /// Written by a newer Paperlike: shown, never saved.
    #[serde(default)]
    pub read_only: bool,
    /// Objects of kinds this version cannot show; they ride along and are saved back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown_objects: Vec<serde_json::Value>,
    /// True when this note lives in the throwaway scratch folder.
    #[serde(default)]
    pub scratch: bool,
}

/// Opens a note without reading its media: only `note.json` and the ZIP's directory.
#[tauri::command]
pub async fn load_note(path: String) -> Result<NotePayload, String> {
    tauri::async_runtime::spawn_blocking(move || load_note_payload(path))
        .await
        .map_err(err_str)?
}

fn load_note_payload(path: String) -> Result<NotePayload, String> {
    let p = Path::new(&path);
    if std::fs::metadata(p).is_ok_and(|m| m.len() == 0) {
        // A renamed empty file: note::load_note turns it into a real empty note.
        note::load_note(p).map_err(err_str)?;
    }
    let indexed = media::index_note(p).map_err(|e| format!("{e:#}"))?;
    let mut doc = note::load_note_document(p).map_err(|e| format!("{e:#}"))?;
    note::rename_media(&mut doc, &indexed.renames);
    note::sync_paged_marker(p, &mut doc);
    let unknown_objects = std::mem::take(&mut doc.canvas.unknown_objects);
    let read_only = doc.version > note::NOTE_VERSION;
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    Ok(NotePayload {
        title: stem.clone(),
        display_title: naming::display_title(&stem),
        empty_named: naming::is_empty_named(&stem),
        created: note::ts_rfc3339(doc.meta.created),
        modified: note::ts_rfc3339(doc.meta.modified),
        scratch: state::is_scratch(p),
        path,
        doc,
        media: indexed.media,
        read_only,
        unknown_objects,
    })
}

fn base64_encode(b: &[u8]) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine};
    STANDARD.encode(b)
}

fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    STANDARD.decode(s).map_err(err_str)
}

/// What the editor needs back after a save.
#[derive(Debug, Clone, Serialize)]
pub struct SavedNoteInfo {
    pub path: String,
    pub title: String,
    pub empty_named: bool,
    pub created: String,
    pub modified: String,
}

/// Saves the note; its media is copied as stored bytes, never sent from the editor.
#[tauri::command]
pub async fn save_note_info(payload: NotePayload) -> Result<SavedNoteInfo, String> {
    // A write that lost a race with a rename or delete must not bring the old file back.
    if !Path::new(&payload.path).exists() {
        return Err("This note was renamed or deleted.".into());
    }
    tauri::async_runtime::spawn_blocking(move || save_note(payload))
        .await
        .map_err(err_str)?
}

fn save_note(payload: NotePayload) -> Result<SavedNoteInfo, String> {
    gate_edit()?;
    if payload.read_only {
        return Err("This note was written by a newer Paperlike; it opens read-only.".into());
    }
    let path = PathBuf::from(&payload.path);
    let expected: std::collections::HashSet<String> = payload.media.into_keys().collect();
    let mut doc = payload.doc;
    doc.canvas.unknown_objects = payload.unknown_objects;
    note::save_note_streaming(&path, &mut doc, &expected).map_err(|e| format!("{e:#}"))?;
    crate::gitsync::note_saved(&path.to_string_lossy());
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    Ok(SavedNoteInfo {
        path: payload.path,
        title: stem.clone(),
        empty_named: naming::is_empty_named(&stem),
        created: note::ts_rfc3339(doc.meta.created),
        modified: note::ts_rfc3339(doc.meta.modified),
    })
}

#[tauri::command]
pub fn add_today_title(path: String, format: Option<String>) -> Result<String, String> {
    let p = Path::new(&path);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let display = naming::display_title(&stem);
    let new_title = naming::prefix_today(&display, format.as_deref());
    notebook::rename_note(p, &new_title).map_err(err_str)
}

#[tauri::command]
pub fn set_notebook_meta(
    state: State<AppState>,
    path: String,
    name: Option<String>,
    description: Option<String>,
) -> Result<(), String> {
    gate_edit()?;
    let mut notebook_path = PathBuf::from(&path);
    if let Some(ref new_name) = name {
        let clean = naming::sanitize_title(new_name);
        let parent = notebook_path.parent().ok_or("no parent")?;
        let dest = parent.join(&clean);
        if dest != notebook_path {
            std::fs::rename(&notebook_path, &dest).map_err(err_str)?;
            let mut home = state::load_home(&state.paths).map_err(err_str)?;
            let newp = dest.to_string_lossy().to_string();
            rewrite_home_path(&mut home.items, &path, &newp);
            state::save_home(&state.paths, &home).map_err(err_str)?;
            notebook_path = dest;
        }
    }

    if description.is_some() {
        let mut data = notebook::load_notebook_data(&notebook_path).map_err(err_str)?;
        data.description = description;
        notebook::save_notebook_data(&notebook_path, &data).map_err(err_str)?;
    }
    Ok(())
}

#[tauri::command]
pub fn set_notebook_cover(
    state: State<AppState>,
    path: String,
    image_b64: String,
) -> Result<(), String> {
    gate_edit()?;
    let bytes = base64_decode(&image_b64)?;
    notebook::set_cover(Path::new(&path), &bytes, &state.paths.icons).map_err(err_str)
}

#[tauri::command]
pub fn save_separators(
    path: String,
    separators: notebook::Separators,
) -> Result<(), String> {
    let mut data = notebook::load_notebook_data(Path::new(&path)).map_err(err_str)?;
    data.separators = Some(separators);
    notebook::save_notebook_data(Path::new(&path), &data).map_err(err_str)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportArgs {
    pub note_path: String,
    pub dest: String,
    pub format: String,
    pub page_numbers: bool,
    pub title_header: Option<String>,
    pub export_date: bool,
    pub geometry_block: bool,
}

enum PdfPath {
    Written,
    Fallback,
    Cancelled,
}

fn try_headless_pdf(notes: &[(PathBuf, String, Option<String>)], dest: &Path, opts: &ExportOptions) -> PdfPath {
    match crate::render_export::try_export(notes, dest, opts) {
        Ok(()) => PdfPath::Written,
        Err(e) if e.to_string().contains("export cancelled") => PdfPath::Cancelled,
        Err(e) => {
            eprintln!("paperlike-render: {e:#}; using the built-in exporter");
            PdfPath::Fallback
        }
    }
}

#[tauri::command]
pub fn cancel_export() {
    crate::render_export::request_cancel();
}

/// Which of these paths already name a file. Used before a batch export overwrites anything.
#[tauri::command]
pub fn paths_exist(paths: Vec<String>) -> Vec<String> {
    paths.into_iter().filter(|p| Path::new(p).is_file()).collect()
}

#[tauri::command]
pub async fn export_note(args: ExportArgs) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let title = Path::new(&args.note_path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let opts = ExportOptions {
            format: args.format.clone(),
            page_numbers: args.page_numbers,
            title_header: args.title_header.clone(),
            export_date: args.export_date,
            geometry_block: args.geometry_block,
        };
        if args.format == "pdf" {
            let item = (PathBuf::from(&args.note_path), title.clone(), args.title_header.clone());
            match try_headless_pdf(&[item], Path::new(&args.dest), &opts) {
                PdfPath::Written => return Ok(()),
                PdfPath::Cancelled => return Err("Export cancelled".into()),
                PdfPath::Fallback if crate::render_export::cancelled() => return Err("Export cancelled".into()),
                PdfPath::Fallback => {}
            }
        }
        let note = note::load_note(Path::new(&args.note_path)).map_err(err_str)?;
        export::export_note(&note, &title, Path::new(&args.dest), &opts).map_err(err_str)?;
        drop_if_cancelled(&args.format, Path::new(&args.dest))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportMergedArgs {
    pub note_paths: Vec<String>,
    pub dest: String,
    pub format: String,
    pub page_numbers: bool,
    pub title_headers: Option<std::collections::HashMap<String, String>>,
    pub export_date: bool,
    pub geometry_block: bool,
}

#[tauri::command]
pub async fn export_notes_merged(args: ExportMergedArgs) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || export_notes_merged_sync(args))
        .await
        .map_err(|e| e.to_string())?
}

fn export_notes_merged_sync(args: ExportMergedArgs) -> Result<(), String> {
    if args.format == "pdf" {
        let multi = args.note_paths.len() > 1;
        let items: Vec<(PathBuf, String, Option<String>)> = args
            .note_paths
            .iter()
            .map(|path| {
                let title = Path::new(path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let header = args.title_headers.as_ref().and_then(|m| m.get(path).cloned());
                let header = if multi { Some(header.unwrap_or_else(|| title.clone())) } else { header };
                (PathBuf::from(path), title, header)
            })
            .collect();
        let opts = ExportOptions {
            format: "pdf".into(),
            page_numbers: args.page_numbers,
            title_header: None,
            export_date: args.export_date,
            geometry_block: args.geometry_block,
        };
        match try_headless_pdf(&items, Path::new(&args.dest), &opts) {
            PdfPath::Written => return Ok(()),
            PdfPath::Cancelled => return Err("Export cancelled".into()),
            PdfPath::Fallback if crate::render_export::cancelled() => return Err("Export cancelled".into()),
            PdfPath::Fallback => {}
        }
    }
    let mut notes = Vec::with_capacity(args.note_paths.len());
    for path in &args.note_paths {
        let note = note::load_note(Path::new(path)).map_err(err_str)?;
        let title = Path::new(path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let header = args
            .title_headers
            .as_ref()
            .and_then(|m| m.get(path).cloned());
        notes.push((note, title, header));
    }
    let opts = ExportOptions {
        format: args.format,
        page_numbers: args.page_numbers,
        title_header: None,
        export_date: args.export_date,
        geometry_block: args.geometry_block,
    };
    export::export_notes_merged(&notes, Path::new(&args.dest), &opts).map_err(err_str)?;
    drop_if_cancelled(&opts.format, Path::new(&args.dest))
}

/// The built-in PDF exporter cannot be stopped midway. If Cancel came in meanwhile,
/// the finished file is removed so a cancelled export leaves nothing behind.
fn drop_if_cancelled(format: &str, dest: &Path) -> Result<(), String> {
    if format == "pdf" && crate::render_export::cancelled() {
        let _ = std::fs::remove_file(dest);
        return Err("Export cancelled".into());
    }
    Ok(())
}

/// PDF Preview's pages, plus the labels of collapsed folds (their contents follow on
/// appendix pages, see `export::fold_appendix`).
#[derive(serde::Serialize)]
pub struct PdfPagesLayout {
    pages: Vec<PageRect>,
    fold_labels: std::collections::HashMap<String, String>,
}

#[tauri::command]
pub fn compute_pdf_pages(note_path: String) -> Result<PdfPagesLayout, String> {
    let note = note::load_note(Path::new(&note_path)).map_err(err_str)?;
    Ok(PdfPagesLayout { pages: export::compute_pages(&note), fold_labels: export::fold_label_map(&note) })
}

#[tauri::command]
pub async fn search_global(app: tauri::AppHandle, state: State<'_, AppState>, query: String) -> Result<Vec<SearchHit>, String> {
    let paths = state.paths.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let home = state::load_home(&paths).map_err(err_str)?;
        let hits = search::global_search(&paths, &home.items, &query).map_err(err_str)?;
        // New PDFs since the last run are read in the background; the next search sees them.
        search::index_pdfs_in_background(app, home.items);
        Ok(hits)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn create_notebook(state: State<AppState>, parent: String, name: String) -> Result<String, String> {
    gate_edit()?;
    let dir = PathBuf::from(&parent).join(naming::sanitize_title(&name));
    std::fs::create_dir_all(&dir).map_err(err_str)?;
    notebook::ensure_notebook(&dir).map_err(err_str)?;
    let path = dir.to_string_lossy().to_string();
    let mut home = state::load_home(&state.paths).map_err(err_str)?;
    home.items.push(HomeItem::Notebook {
        path: path.clone(),
    });
    state::save_home(&state.paths, &home).map_err(err_str)?;
    Ok(path)
}

#[tauri::command]
pub fn get_notebook_ui(state: State<AppState>, path: String) -> Result<NotebookUiState, String> {
    let ui = state::load_ui_state(&state.paths).map_err(err_str)?;
    let mut nb = ui
        .notebooks
        .get(&path)
        .cloned()
        .unwrap_or_default();
    // Sort travels with the notebook folder; ui-state is only a fallback for older notebooks.
    if let Ok(data) = notebook::load_notebook_data(Path::new(&path)) {
        if let Some(sort) = data.sort.filter(|s| !s.is_empty()) {
            nb.sort = sort;
        }
    }
    Ok(nb)
}

/// Remembers which note was open in a notebook and where it was being looked at, so the notebook
/// opens there next time, also after a restart. Only `ui-state.json` is written (this runs every few
/// seconds while a view moves; `.notebook_data` is synced and is left alone).
#[tauri::command]
pub fn set_notebook_view(state: State<AppState>, path: String, note: String, cam: [f64; 3]) -> Result<(), String> {
    if !cam.iter().all(|v| v.is_finite()) || note.is_empty() {
        return Ok(());
    }
    let mut ui = state::load_ui_state(&state.paths).map_err(err_str)?;
    let nb = ui.notebooks.entry(path).or_default();
    nb.last_note = Some(note.clone());
    nb.cams.insert(note, cam);
    // A notebook with hundreds of notes keeps its newest views; the oldest names go.
    while nb.cams.len() > 300 {
        let Some(first) = nb.cams.keys().next().cloned() else { break };
        nb.cams.remove(&first);
    }
    state::save_ui_state(&state.paths, &ui).map_err(err_str)
}

#[tauri::command]
pub fn set_notebook_ui(
    state: State<AppState>,
    path: String,
    nb_ui: NotebookUiState,
) -> Result<(), String> {
    let mut ui = state::load_ui_state(&state.paths).map_err(err_str)?;
    ui.notebooks.insert(path.clone(), nb_ui.clone());
    state::save_ui_state(&state.paths, &ui).map_err(err_str)?;
    // Persist sort in `.notebook_data` so it follows the folder across machines.
    if let Ok(mut data) = notebook::load_notebook_data(Path::new(&path)) {
        let sort = nb_ui.sort.trim();
        data.sort = if sort.is_empty() || sort == "name" {
            // Keep default explicit so a shared notebook still reads the same order.
            Some(if sort.is_empty() { "name".into() } else { sort.into() })
        } else {
            Some(sort.into())
        };
        let _ = notebook::save_notebook_data(Path::new(&path), &data);
    }
    Ok(())
}

#[tauri::command]
pub fn get_window_state(state: State<AppState>) -> Result<WindowState, String> {
    let ui = state::load_ui_state(&state.paths).map_err(err_str)?;
    Ok(ui.window)
}

#[tauri::command]
pub fn save_window_state(state: State<AppState>, window: WindowState) -> Result<(), String> {
    let mut ui = state::load_ui_state(&state.paths).map_err(err_str)?;
    ui.window = window;
    state::save_ui_state(&state.paths, &ui).map_err(err_str)
}

fn recovery_path_for(paths: &AppPaths, note_path: &str) -> PathBuf {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(note_path.as_bytes());
    let key = crate::atomic::hex(&h.finalize())[..16].to_string();
    paths.recovery.join(format!("{key}.json"))
}

fn recovery_file(state: &AppState, note_path: &str) -> PathBuf {
    recovery_path_for(&state.paths, note_path)
}

/// The unsaved note, with its media by key (staged files stay until it is saved or dropped).
#[tauri::command]
pub fn write_recovery(state: State<AppState>, note_path: String, payload: NotePayload) -> Result<(), String> {
    state.paths.ensure().map_err(err_str)?;
    let json = serde_json::to_string(&payload).map_err(err_str)?;
    crate::atomic::atomic_write_string(&recovery_file(&state, &note_path), &json, false).map_err(err_str)
}

#[tauri::command]
pub fn clear_recovery(state: State<AppState>, note_path: String) -> Result<(), String> {
    let _ = std::fs::remove_file(recovery_file(&state, &note_path));
    Ok(())
}

/// An unsaved note left behind by a crash or a failed save.
#[derive(Serialize)]
pub struct RecoveryItem {
    pub key: String,
    pub path: String,
    pub title: String,
    /// When the recovery copy was written (RFC 3339).
    pub written: String,
    /// The note file is still there (Recover then replaces it, keeping a backup).
    pub exists: bool,
    /// Its folder is still there; otherwise Recover writes to Documents\Paperlike\Recovered.
    pub folder: bool,
}

#[tauri::command]
pub fn list_recovery(state: State<AppState>) -> Result<Vec<RecoveryItem>, String> {
    let Ok(dir) = std::fs::read_dir(&state.paths.recovery) else { return Ok(Vec::new()) };
    let mut items = Vec::new();
    for entry in dir.flatten() {
        let file = entry.path();
        if file.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(key) = file.file_stem().map(|s| s.to_string_lossy().to_string()) else { continue };
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let Ok(payload) = serde_json::from_str::<NotePayload>(&text) else {
            let _ = std::fs::remove_file(&file);
            continue;
        };
        let Ok(written_at) = entry.metadata().and_then(|m| m.modified()) else { continue };
        let note_saved = std::fs::metadata(&payload.path).and_then(|m| m.modified()).ok();
        // Saved after the copy was written, or gone for a month (renamed, moved or deleted
        // since): nothing left to recover. A recent copy of a missing note may be an
        // unplugged drive or an unsynced folder, so it is still offered.
        let stale = match note_saved {
            Some(saved) => saved > written_at,
            None => written_at.elapsed().is_ok_and(|age| age > std::time::Duration::from_secs(30 * 86_400)),
        };
        if stale {
            let _ = std::fs::remove_file(&file);
            continue;
        }
        let written = note::ts_rfc3339(written_at.into());
        items.push(RecoveryItem {
            key,
            exists: note_saved.is_some(),
            folder: Path::new(&payload.path).parent().is_some_and(|d| d.is_dir()),
            title: payload.display_title.clone(),
            path: payload.path,
            written,
        });
    }
    items.sort_by(|a, b| b.written.cmp(&a.written));
    Ok(items)
}

fn recovery_by_key(state: &AppState, key: &str) -> Result<PathBuf, String> {
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("bad recovery key".into());
    }
    Ok(state.paths.recovery.join(format!("{key}.json")))
}

/// Where a recovered note went, and the notebook to open it in.
#[derive(Serialize)]
pub struct Recovered {
    pub path: String,
    pub notebook: Option<String>,
}

/// Writes the unsaved version over the note (the replaced file goes to `backups\`), or to
/// Documents\Paperlike\Recovered when the note's folder is gone.
#[tauri::command]
pub fn recover_note(state: State<AppState>, key: String) -> Result<Recovered, String> {
    let file = recovery_by_key(&state, &key)?;
    let text = std::fs::read_to_string(&file).map_err(err_str)?;
    let mut raw: serde_json::Value = serde_json::from_str(&text).map_err(err_str)?;
    // Copies written before media moved to the store carry their files as base64:
    // stage them, and point the objects at their keys.
    let old = raw.get_mut("media_b64").map(serde_json::Value::take);
    let mut payload: NotePayload = serde_json::from_value(raw).map_err(err_str)?;
    let mut renames = std::collections::HashMap::new();
    for (name, b64) in old.as_ref().and_then(|o| o.as_object()).into_iter().flatten() {
        let Some(bytes) = b64.as_str().and_then(|b| base64_decode(b).ok()) else { continue };
        let ext = Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("bin");
        if let Ok((key, _)) = media::put_bytes(&bytes, ext) {
            renames.insert(name.clone(), key);
        }
    }
    note::rename_media(&mut payload.doc, &renames);
    let original = PathBuf::from(&payload.path);
    let dest = if original.parent().is_some_and(|d| d.is_dir()) {
        original
    } else {
        let dir = notes_folder().join("Recovered");
        std::fs::create_dir_all(&dir).map_err(err_str)?;
        recovery_dest_in(&original, &dir)
    };
    payload.path = dest.to_string_lossy().to_string();
    payload.read_only = false;
    save_note(payload)?;
    let _ = std::fs::remove_file(&file);
    let notebook = dest
        .parent()
        .filter(|d| d.join(crate::notebook::NOTEBOOK_DATA).exists())
        .map(|d| d.to_string_lossy().to_string());
    Ok(Recovered { path: dest.to_string_lossy().to_string(), notebook })
}

#[tauri::command]
pub fn discard_recovery(state: State<AppState>, key: String) -> Result<(), String> {
    let _ = std::fs::remove_file(recovery_by_key(&state, &key)?);
    Ok(())
}

fn recovery_dest_in(original: &Path, dir: &Path) -> PathBuf {
    let name = original.file_name().map(|n| n.to_owned()).unwrap_or_else(|| "Recovered.note".into());
    let ext = note::note_ext(original);
    let mut dest = dir.join(&name);
    let mut i = 2;
    while dest.exists() {
        let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        dest = dir.join(format!("{stem} ({i}).{ext}"));
        i += 1;
    }
    dest
}

fn notes_folder() -> PathBuf {
    #[cfg(windows)]
    if let Ok(home) = std::env::var("USERPROFILE") {
        return PathBuf::from(home).join("Documents").join("Paperlike");
    }
    #[cfg(not(windows))]
    if let Some(home) = crate::state::home_dir() {
        return home.join("Documents").join("Paperlike");
    }
    PathBuf::from("Paperlike")
}

/// A standalone empty note in Documents\\Paperlike, pinned on Home.
#[tauri::command]
pub fn create_blank_note(state: State<AppState>, paged: Option<bool>) -> Result<String, String> {
    gate_edit()?;
    let paged = paged.unwrap_or(false);
    let dir = notes_folder();
    std::fs::create_dir_all(&dir).map_err(err_str)?;
    let path = naming::next_untitled_path_ext(&dir, if paged { "notp" } else { "note" });
    let mut note = NoteFile::new_empty();
    if paged {
        note.doc.canvas.extra.insert("paged".into(), note::default_paged_marker(1));
    }
    note::save_note(&path, &mut note).map_err(err_str)?;
    let path_str = path.to_string_lossy().to_string();
    let mut home = state::load_home(&state.paths).map_err(err_str)?;
    if !notebook::home_paths_flat(&home.items).contains(&path_str) {
        home.items.push(HomeItem::Note {
            path: path_str.clone(),
        });
        state::save_home(&state.paths, &home).map_err(err_str)?;
    }
    Ok(path_str)
}

/// Convert a note between free (`.note`) and paged (`.notp`).
#[tauri::command]
pub fn convert_note_kind(state: State<AppState>, path: String, paged: bool) -> Result<String, String> {
    gate_edit()?;
    let src = PathBuf::from(&path);
    if !src.is_file() {
        return Err("Note file not found.".into());
    }
    if note::is_paged_path(&src) == paged {
        return Ok(path);
    }
    let dir = src.parent().ok_or_else(|| "no parent".to_string())?;
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Untitled".into());
    let ext = if paged { "notp" } else { "note" };
    let dest = if naming::is_empty_named(&stem) {
        naming::next_untitled_path_ext(dir, ext)
    } else {
        naming::unique_note_path_ext(dir, &stem, ext)
    };
    let indexed = media::index_note(&src).map_err(|e| format!("{e:#}"))?;
    let mut doc = note::load_note_document(&src).map_err(|e| format!("{e:#}"))?;
    note::rename_media(&mut doc, &indexed.renames);
    note::sync_paged_marker(&dest, &mut doc);
    let expected: std::collections::HashSet<String> = indexed.media.into_keys().collect();
    note::save_note_streaming(&dest, &mut doc, &expected).map_err(|e| format!("{e:#}"))?;
    std::fs::remove_file(&src).map_err(err_str)?;
    media::reindex(&dest);
    let _ = std::fs::remove_file(recovery_path_for(&state.paths, &path));
    let dest_str = dest.to_string_lossy().to_string();
    if let Ok(mut home) = state::load_home(&state.paths) {
        if rewrite_home_path(&mut home.items, &path, &dest_str) {
            let _ = state::save_home(&state.paths, &home);
        }
    }
    crate::gitsync::note_renamed(&path, &dest_str);
    Ok(dest_str)
}

fn create_scratch_in(dir: &Path) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(err_str)?;
    let path = naming::next_untitled_path(dir);
    let mut note = NoteFile::new_empty();
    note::save_note(&path, &mut note).map_err(err_str)?;
    Ok(path.to_string_lossy().to_string())
}

/// A throwaway note in `%LOCALAPPDATA%\Paperlike\cache\scratch`; wiped on exit.
#[tauri::command]
pub fn create_scratch_note() -> Result<String, String> {
    gate_edit()?;
    create_scratch_in(&state::scratch_dir())
}

fn move_scratch_to(
    app_paths: &AppPaths,
    path: &str,
    dest_dir: Option<&str>,
    default_dir: &Path,
) -> Result<String, String> {
    let src = Path::new(path);
    if !src.is_file() {
        return Err("That quick note is no longer there.".into());
    }
    let dir = dest_dir
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| default_dir.to_path_buf());
    std::fs::create_dir_all(&dir).map_err(err_str)?;
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Untitled".into());
    let ext = note::note_ext(src);
    let dest = if naming::is_empty_named(&stem) {
        naming::next_untitled_path_ext(&dir, ext)
    } else {
        naming::unique_note_path_ext(&dir, &stem, ext)
    };
    if std::fs::rename(src, &dest).is_err() {
        std::fs::copy(src, &dest).map_err(err_str)?;
        let _ = std::fs::remove_file(src);
    }
    media::reindex(&dest);
    let _ = std::fs::remove_file(recovery_path_for(app_paths, path));
    let dest_str = dest.to_string_lossy().to_string();
    if dest_dir.filter(|s| !s.trim().is_empty()).is_none() {
        let mut home = state::load_home(app_paths).map_err(err_str)?;
        if !notebook::home_paths_flat(&home.items).contains(&dest_str) {
            home.items.push(HomeItem::Note { path: dest_str.clone() });
            state::save_home(app_paths, &home).map_err(err_str)?;
        }
    }
    crate::gitsync::note_saved(&dest_str);
    Ok(dest_str)
}

/// Move a scratch note into Notes (and pin to Home) or into a chosen notebook folder.
#[tauri::command]
pub fn keep_scratch_note(state: State<AppState>, path: String, dest_dir: Option<String>) -> Result<String, String> {
    gate_edit()?;
    move_scratch_to(&state.paths, &path, dest_dir.as_deref(), &notes_folder())
}

/// Silently remove a scratch note (only acts on files inside `scratch_dir`).
#[tauri::command]
pub fn discard_scratch_note(state: State<AppState>, path: String) -> Result<(), String> {
    let p = Path::new(&path);
    if state::is_scratch(p) {
        let _ = std::fs::remove_file(p);
        let _ = std::fs::remove_file(recovery_file(&state, &path));
    }
    Ok(())
}

/// Chat files from the last week stay; older ones, and the folder older builds used
/// in Documents\Paperlike\briefs, are removed.
pub fn clean_chat_cache() {
    std::thread::spawn(|| {
        state::prune_old_files(&state::cache_dir("chat"), 7);
        state::prune_old_files(&state::cache_dir("downloads"), 7);
        // Upload copies for Gemini Notebook; the manifests and the log beside them stay.
        for e in std::fs::read_dir(state::cache_dir("gnb")).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with("up-") && e.path().is_dir() {
                state::prune_old_files(&e.path(), 7);
            }
            // Files written for Moodle sources (`src-…pdf`) are copied again when they are sent.
            let old_file = e.file_name().to_string_lossy().starts_with("src-")
                && e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() > 7 * 86_400);
            if old_file {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let legacy = notes_folder().join("briefs");
        state::prune_old_files(&legacy.join("attachments"), 7);
        let _ = std::fs::remove_dir(&legacy);
        // Staged media nobody saved: kept as long as a recovery copy may still need it.
        let mut keep = std::collections::HashSet::new();
        for e in std::fs::read_dir(AppPaths::resolve().recovery).into_iter().flatten().flatten() {
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            for (i, _) in text.match_indices("media/") {
                let tail: String = text[i..].chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.')).collect();
                if media::is_key(&tail) {
                    keep.insert(tail);
                }
            }
        }
        media::prune_staged(30, &keep);
    });
}

#[tauri::command]
pub fn path_is_dir(path: String) -> bool {
    Path::new(&path).is_dir()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateNote {
    pub version: String,
    pub notes: String,
    pub date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct UpdateLog {
    #[serde(default)]
    pending: Option<UpdateNote>,
    #[serde(default)]
    history: Vec<UpdateNote>,
}

fn update_log_path(paths: &AppPaths) -> PathBuf {
    paths.root.join("updates.json")
}

fn read_update_log(paths: &AppPaths) -> UpdateLog {
    let path = update_log_path(paths);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return UpdateLog::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// 1.2.0 is the customer opening. Notes from earlier releases are not part of it.
fn is_before_opening(version: &str) -> bool {
    cmp_release(version, "1.2.0") == std::cmp::Ordering::Less
}

fn forget_notes_before_opening(log: &mut UpdateLog) -> bool {
    let before = log.history.len();
    log.history.retain(|item| !is_before_opening(&item.version));
    let drop_pending = log.pending.as_ref().is_some_and(|item| is_before_opening(&item.version));
    if drop_pending {
        log.pending = None;
    }
    log.history.len() != before || drop_pending
}

fn load_update_log(paths: &AppPaths) -> UpdateLog {
    let mut log = read_update_log(paths);
    if forget_notes_before_opening(&mut log) {
        let _ = write_update_log(paths, &log);
    }
    log
}

fn write_update_log(paths: &AppPaths, log: &UpdateLog) -> Result<(), String> {
    paths.ensure().map_err(err_str)?;
    let text = serde_json::to_string_pretty(log).map_err(err_str)?;
    std::fs::write(update_log_path(paths), text).map_err(err_str)
}

/// Remember this release for About, and for the launch that is actually running it.
/// The welcome card waits until then: the launch that only finds the update has not
/// downloaded it yet.
#[tauri::command]
pub fn record_update_note(
    state: State<AppState>,
    version: String,
    notes: String,
    date: String,
) -> Result<(), String> {
    let version = version.trim().to_string();
    if version.is_empty() {
        return Ok(());
    }
    let note = UpdateNote {
        version: version.clone(),
        notes: notes.trim().to_string(),
        date,
    };
    let mut log = load_update_log(&state.paths);
    // 1.1.0 and 1.2.0 each replace every note from before that release.
    if version == "1.1.0" || version == "1.2.0" {
        log.history.clear();
    }
    // A release with no notes must not leave a card or a blank row.
    if note.notes.is_empty() {
        if log.pending.as_ref().is_some_and(|item| item.version == version) {
            log.pending = None;
        }
        return write_update_log(&state.paths, &log);
    }
    log.history.retain(|item| item.version != version);
    log.history.insert(0, note.clone());
    log.history.truncate(40);
    log.pending = Some(note);
    write_update_log(&state.paths, &log)
}

/// The note for the launch that is already running the installed version.
/// A newer pending note stays put while this process is still the old build.
/// Once shown, it is cleared, so closing without dismissing the card hides it next time.
#[tauri::command]
pub fn take_update_announcement(
    app: tauri::AppHandle,
    state: State<AppState>,
) -> Result<Option<UpdateNote>, String> {
    let mut log = load_update_log(&state.paths);
    let Some(pending) = log.pending.clone() else {
        return Ok(None);
    };
    let current = app.package_info().version.to_string();
    match pending_note_action(&current, &pending.version) {
        PendingNote::Wait => Ok(None),
        PendingNote::Show => {
            log.pending = None;
            write_update_log(&state.paths, &log)?;
            Ok(Some(pending))
        }
        PendingNote::Drop => {
            log.pending = None;
            write_update_log(&state.paths, &log)?;
            Ok(None)
        }
    }
}

enum PendingNote {
    Show,
    Wait,
    Drop,
}

/// Show only when this process is the release the note describes.
/// An older process still has the download ahead of it, so the note waits.
/// A newer process missed that launch; drop the stale note.
fn pending_note_action(current: &str, pending_version: &str) -> PendingNote {
    match cmp_release(current, pending_version) {
        std::cmp::Ordering::Equal => PendingNote::Show,
        std::cmp::Ordering::Less => PendingNote::Wait,
        std::cmp::Ordering::Greater => PendingNote::Drop,
    }
}

fn cmp_release(current: &str, pending: &str) -> std::cmp::Ordering {
    let parts = |text: &str| -> Vec<u64> {
        text.trim()
            .trim_start_matches(['v', 'V'])
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect()
    };
    let a = parts(current);
    let b = parts(pending);
    let n = a.len().max(b.len());
    for i in 0..n {
        let av = a.get(i).copied().unwrap_or(0);
        let bv = b.get(i).copied().unwrap_or(0);
        if av != bv {
            return av.cmp(&bv);
        }
    }
    std::cmp::Ordering::Equal
}

#[tauri::command]
pub fn update_note_history(state: State<AppState>) -> Result<Vec<UpdateNote>, String> {
    Ok(load_update_log(&state.paths).history)
}

#[tauri::command]
pub fn open_exported(path: String) -> Result<(), String> {
    // Only what an export writes: a PDF or Markdown file that is there.
    let p = Path::new(&path);
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if !matches!(ext.as_str(), "pdf" | "md") || !p.is_file() {
        return Err("Not an exported file.".into());
    }
    #[cfg(windows)]
    std::process::Command::new("explorer").arg(p).spawn().map_err(err_str)?;
    #[cfg(not(windows))]
    finder_open(p, false).map_err(err_str)?;
    Ok(())
}

#[tauri::command]
pub fn reveal_path(path: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(format!("/select,{path}"))
            .spawn()
            .map_err(err_str)?;
    }
    #[cfg(not(windows))]
    {
        finder_open(Path::new(&path), true).map_err(err_str)?;
    }
    Ok(())
}

/// `open` (macOS) or `xdg-open`: show `path` in its default app, or select it in the
/// file manager when `reveal` is set. The child is reaped on a thread so it never
/// lingers as a zombie, and the command returns at once.
#[cfg(not(windows))]
pub(crate) fn finder_open(path: &Path, reveal: bool) -> std::io::Result<()> {
    // A leading "-" would read as an option; absolute paths never start with one.
    let path = if path.is_absolute() { path.to_path_buf() } else { Path::new(".").join(path) };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("/usr/bin/open");
        if reveal {
            c.arg("-R");
        }
        c.arg(&path);
        c
    };
    #[cfg(not(target_os = "macos"))]
    let mut cmd = {
        let target = if reveal { path.parent().map(Path::to_path_buf).unwrap_or(path) } else { path };
        let mut c = std::process::Command::new("xdg-open");
        c.arg(target);
        c
    };
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[tauri::command]
pub fn write_summary_pdf(title: String, body: String, dest: String) -> Result<(), String> {
    export::write_summary_pdf(&title, &body, Path::new(&dest)).map_err(err_str)
}

fn assistant_label(host: &str) -> String {
    match host {
        "chatgpt" => "ask-chatgpt".into(),
        "gemini" => "ask-gemini".into(),
        "calendar" => "ask-calendar".into(),
        "notebook" => "ask-notebook".into(),
        _ => "ask-claude".into(),
    }
}

fn assistant_url(host: &str) -> &'static str {
    match host {
        "chatgpt" => "https://chatgpt.com/",
        "gemini" => "https://gemini.google.com/app",
        "calendar" => "https://calendar.google.com/calendar/r",
        "notebook" => "https://notebook.google.com/",
        _ => "https://claude.ai/new",
    }
}

/// The pane pages that are on screen right now, with where they are, while a popup covers them.
type CoveredViews = (usize, Vec<(String, tauri::PhysicalPosition<i32>, tauri::PhysicalSize<u32>)>);
static COVERED: std::sync::Mutex<CoveredViews> = std::sync::Mutex::new((0, Vec::new()));

/// A popup, menu or dialog drawn by the app lies under the panes' native pages (Ask, Calendar, Study,
/// Moodle), which draw over anything beneath them. While one is open (`on`), the pages it lies over
/// (all of them without `rect`) step aside; when the last one closes they come back where they were.
/// Calls nest.
#[tauri::command]
pub fn native_views_cover(app: tauri::AppHandle, on: bool, rect: Option<[f64; 4]>) {
    use tauri::Manager;
    let mut labels: Vec<String> = ["claude", "gemini", "chatgpt", "calendar", "notebook"].iter().map(|h| assistant_label(h)).collect();
    labels.push("moodle".into());
    let mut guard = COVERED.lock().unwrap_or_else(|p| p.into_inner());
    if on {
        guard.0 += 1;
        if guard.0 != 1 {
            return;
        }
        guard.1.clear();
        for label in labels {
            let Some(view) = app.get_webview(&label) else { continue };
            let (Ok(pos), Ok(size)) = (view.position(), view.size()) else { continue };
            // Parked or hidden pages sit far off screen at 1 x 1: they stay as they are.
            if pos.x < -1000 || size.width < 10 {
                continue;
            }
            // With the popup's rectangle (x, y, w, h in window points), only the pages it lies over move.
            if let Some([rx, ry, rw, rh]) = rect {
                let k = view.window().scale_factor().unwrap_or(1.0);
                let (vx, vy) = (pos.x as f64 / k, pos.y as f64 / k);
                let (vw, vh) = (size.width as f64 / k, size.height as f64 / k);
                if rx >= vx + vw || vx >= rx + rw || ry >= vy + vh || vy >= ry + rh {
                    continue;
                }
            }
            guard.1.push((label, pos, size));
            // Only moved out of the way: its size and visibility stay, so the page keeps its layout and
            // keeps running (a step the app is driving in it, such as an upload, must not notice).
            let _ = view.set_position(tauri::LogicalPosition::new(-8000.0, -8000.0));
        }
    } else {
        guard.0 = guard.0.saturating_sub(1);
        if guard.0 != 0 {
            return;
        }
        for (label, pos, size) in std::mem::take(&mut guard.1) {
            let Some(view) = app.get_webview(&label) else { continue };
            let _ = view.set_position(pos);
            let _ = view.set_size(size);
        }
    }
}

fn hide_assistant(app: &tauri::AppHandle, except: &str) {
    use tauri::{LogicalPosition, LogicalSize};
    let mut hid = false;
    for host in ["claude", "gemini", "chatgpt", "calendar", "notebook"] {
        let label = assistant_label(host);
        if label == except {
            continue;
        }
        if let Some(view) = app.get_webview(&label) {
            // Park off-screen so a failed hide cannot leave an invisible click shield.
            let _ = view.set_position(LogicalPosition::new(-8000.0, -8000.0));
            let _ = view.set_size(LogicalSize::new(1.0, 1.0));
            let _ = view.hide();
            hid = true;
        }
    }
    // macOS: AppKit hands a hidden pane's keyboard focus to the window itself, where key
    // presses reach nothing until the page is clicked. Give it back to the page.
    #[cfg(target_os = "macos")]
    if hid {
        if let Some(main) = app.get_webview("main") {
            let _ = main.set_focus();
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = hid;
}

#[derive(Clone, Serialize)]
struct AssistantEvent {
    host: String,
    /// `loading` / `loaded`; detail is the url
    kind: String,
    detail: String,
}

fn emit_assistant(app: &tauri::AppHandle, host: &str, kind: &str, detail: String) {
    use tauri::Emitter;
    let _ = app.emit_to(
        "main",
        "assistant",
        AssistantEvent { host: host.into(), kind: kind.into(), detail },
    );
}

/// A browser view on a chat site. Each host keeps its own profile, so a login
/// in Ask and in quick questions is the same one for that site only.
fn chat_profile(state: &State<'_, AppState>, host: &str) -> std::path::PathBuf {
    state.paths.root.join("browser").join(match host {
        "chatgpt" => "chatgpt",
        // Gemini Notebook is a Google page: one Google login serves both.
        "gemini" | "notebook" => "gemini",
        "calendar" => "calendar",
        _ => "claude",
    })
}

fn chat_builder(
    state: &State<'_, AppState>,
    host: &str,
    label: &str,
    url: &str,
) -> Result<tauri::WebviewBuilder<tauri::Wry>, String> {
    let profile = chat_profile(state, host);
    std::fs::create_dir_all(&profile).map_err(err_str)?;
    let parsed: url::Url = url.parse().map_err(|e: url::ParseError| e.to_string())?;
    let builder = tauri::WebviewBuilder::new(label, tauri::WebviewUrl::External(parsed))
        .data_directory(profile)
        .enable_clipboard_access()
        .disable_drag_drop_handler()
    .on_new_window(|_url, _features| tauri::webview::NewWindowResponse::Allow);
    // On a Mac the page runs in WebKit. claude.ai's Cloudflare check holds a WebKit page that
    // calls itself Chrome (or Safari) at "Verify you are human", which a hidden quick-question
    // view can't get past; under WebKit's own name it goes straight on to the chat.
    let builder = if cfg!(target_os = "macos") && host == "claude" {
        builder
    } else {
        builder.user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
    };
    // Dev builds open a DevTools port on the Gemini browser (the Gemini and Study panes share it) so its
    // pages can be inspected. Not on Claude's or ChatGPT's: their sites watch for automation, and every
    // webview on one profile must share its browser arguments, which they do, one profile per host.
    #[cfg(debug_assertions)]
    let builder = if matches!(host, "gemini" | "notebook") {
        builder.additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --remote-debugging-port=0")
    } else {
        builder
    };
    Ok(builder)
}

/// A browser pane inside the main window. Each host keeps its own profile, so a login survives.
/// Returns true when the pane was created now and is still loading.
#[tauri::command]
pub async fn assistant_show(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    host: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Result<bool, String> {
    use tauri::webview::PageLoadEvent;
    use tauri::{LogicalPosition, LogicalSize, Manager};
    let label = assistant_label(&host);
    let url = if host == "notebook" { crate::gnotebook::start_url() } else { assistant_url(&host).to_string() };
    hide_assistant(&app, &label);
    if let Some(view) = app.get_webview(&label) {
        view.set_position(LogicalPosition::new(x, y)).map_err(err_str)?;
        view.set_size(LogicalSize::new(w.max(200.0), h.max(120.0))).map_err(err_str)?;
        view.show().map_err(err_str)?;
        return Ok(false);
    }
    if host == "notebook" {
        crate::gnotebook::account_session_reset();
    }
    let (load_app, load_host) = (app.clone(), host.clone());
    // Once a pane is attached the window holds several webviews, so it is no longer a WebviewWindow.
    let window = app.get_window("main").ok_or("main window is missing")?;
    // Links that ask for a new window (Google's account chooser) load in this pane instead of
    // a separate browser window, so switching account stays inside the app.
    let (nw_app, nw_label) = (app.clone(), label.clone());
    let builder = chat_builder(&state, &host, &label, &url)?
        .on_new_window(move |target, _features| {
            if matches!(target.scheme(), "http" | "https") {
                if let Some(view) = nw_app.get_webview(&nw_label) {
                    let _ = view.navigate(target);
                }
            }
            tauri::webview::NewWindowResponse::Deny
        })
        .on_page_load(move |_view, payload| {
            let kind = match payload.event() {
                PageLoadEvent::Started => "loading",
                PageLoadEvent::Finished => "loaded",
            };
            emit_assistant(&load_app, &load_host, kind, payload.url().to_string());
        });
    window
        .add_child(builder, LogicalPosition::new(x, y), LogicalSize::new(w.max(200.0), h.max(120.0)))
        .map_err(err_str)?;
    Ok(true)
}

/// Back, forward, reload, or a fresh chat in the pane's browser.
#[tauri::command]
pub fn assistant_nav(app: tauri::AppHandle, host: String, action: String) -> Result<(), String> {
    use tauri::Manager;
    let Some(view) = app.get_webview(&assistant_label(&host)) else { return Ok(()) };
    match action.as_str() {
        "back" => view.eval("history.back()"),
        "forward" => view.eval("history.forward()"),
        "reload" => view.reload(),
        _ if host == "notebook" => view.navigate(crate::gnotebook::start_url().parse().map_err(|e: url::ParseError| e.to_string())?),
        _ => view.navigate(assistant_url(&host).parse().map_err(|e: url::ParseError| e.to_string())?),
    }
    .map_err(err_str)
}

#[tauri::command]
pub fn assistant_bounds(app: tauri::AppHandle, host: String, x: f64, y: f64, w: f64, h: f64) -> Result<(), String> {
    use tauri::{LogicalPosition, LogicalSize, Manager};
    let Some(view) = app.get_webview(&assistant_label(&host)) else { return Ok(()) };
    view.set_position(LogicalPosition::new(x, y)).map_err(err_str)?;
    view.set_size(LogicalSize::new(w.max(200.0), h.max(120.0))).map_err(err_str)?;
    Ok(())
}

#[tauri::command]
pub fn assistant_hide(app: tauri::AppHandle) -> Result<(), String> {
    hide_assistant(&app, "");
    Ok(())
}

#[tauri::command]
pub fn assistant_focus(app: tauri::AppHandle, host: String) -> Result<(), String> {
    use tauri::Manager;
    if let Some(view) = app.get_webview(&assistant_label(&host)) {
        view.set_focus().map_err(err_str)?;
    }
    Ok(())
}

/// Files a chat can read, for each note: the page as a PDF (drawings included), its text as
/// Markdown with layout and colour, and every PDF that sits on the canvas.
struct StagedFiles {
    paths: Vec<PathBuf>,
    /// What each file is called to the reader, parallel to `paths`: the same for a note and its
    /// lecture PDFs on every send (the `paths` names carry a counter).
    names: Vec<String>,
    /// A PDF on the page was left out. The note's own export is still in `paths` when it worked.
    notice: Option<String>,
}

const NOT_SAVED: &str = "This note isn't saved yet, so it can't be attached.";
/// Originals bigger than this are not given to the chat page. WebView2 loads them in-process.
const MAX_MEDIA_PDF: usize = 20 * 1024 * 1024;
/// Above this size, or with too many pages, the original is still attached but not redrawn
/// into the note PDF. Rasterizing a long deck on top of many pen strokes can abort the process.
const MAX_RASTER_PDF: usize = 8 * 1024 * 1024;
const MAX_RASTER_PAGES: usize = 24;

fn saved_note_path(raw: &str) -> Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.contains('\0') {
        return Err(NOT_SAVED.into());
    }
    let path = PathBuf::from(raw);
    if !note::is_note_path(&path) || !path.is_file() {
        return Err(NOT_SAVED.into());
    }
    Ok(path)
}

fn load_saved_note(path: &Path) -> Result<NoteFile, String> {
    note::load_note(path).map_err(|err| {
        let msg = err.to_string().to_ascii_lowercase();
        if msg.contains("too large") || msg.contains("too many") {
            "This note is too large to attach.".into()
        } else {
            "Couldn't read this note.".into()
        }
    })
}

pub(crate) fn note_title(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    match naming::display_title(&stem) {
        title if title.is_empty() => "Untitled note".into(),
        title => title,
    }
}

fn next_attach_base(title: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{} {n}", naming::sanitize_title(title))
}

fn embedded_pdf_pages(note: &NoteFile, media: &str) -> usize {
    let mut pages = 0usize;
    for obj in &note.doc.canvas.objects {
        if let note::CanvasObject::Pdf(pdf) = obj {
            if pdf.media == media {
                pages = pages.max(pdf.pages.len());
            }
        }
    }
    pages
}

fn safe_pdf_name(stored: &str) -> String {
    let raw = Path::new(stored)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let cleaned = naming::sanitize_title(&raw);
    if cleaned.to_ascii_lowercase().ends_with(".pdf") {
        cleaned
    } else if cleaned.is_empty() {
        "slides.pdf".into()
    } else {
        format!("{cleaned}.pdf")
    }
}

/// Export one file. A panic inside export becomes an error, and a half-written file is removed.
fn export_caught(note: &NoteFile, title: &str, dest: &Path, format: &str) -> Result<(), String> {
    let opts = ExportOptions {
        format: format.to_string(),
        page_numbers: true,
        title_header: Some(title.to_string()),
        export_date: false,
        geometry_block: false,
    };
    let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        export::export_note(note, title, dest, &opts)
    }));
    match written {
        Ok(Ok(())) => Ok(()),
        _ => {
            let _ = std::fs::remove_file(dest);
            Err("Couldn't export this note.".into())
        }
    }
}

/// The files a note set stages for a chat, plus a notice when a PDF was left out.
/// The staged files (path and the name a reader sees) and a notice when something was left out.
pub(crate) type StagedNotes = (Vec<(PathBuf, String)>, Option<String>);

pub(crate) fn stage_notes(note_paths: &[String]) -> Result<StagedNotes, String> {
    stage_attachments_with(note_paths, false).map(|s| (s.paths.into_iter().zip(s.names).collect(), s.notice))
}

fn stage_attachments(note_paths: &[String]) -> Result<StagedFiles, String> {
    stage_attachments_with(note_paths, true)
}

/// `chat` is for the chat panes: each note's Markdown and a copy of every lecture PDF on its page
/// come along. A Gemini notebook counts every file as a source and the note's own PDF already has
/// those pages in it, so it gets that one PDF per note (`chat` false).
fn stage_attachments_with(note_paths: &[String], chat: bool) -> Result<StagedFiles, String> {
    let owned = note_paths.to_vec();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| stage_attachments_work(&owned, chat))) {
        Ok(result) => result,
        Err(_) => Err("Couldn't export this note.".into()),
    }
}

fn stage_attachments_work(note_paths: &[String], chat: bool) -> Result<StagedFiles, String> {
    // Each send writes new names. The previous send's files stay: the chat pane still has
    // them open, and deleting them crashes WebView2.
    let dir = state::cache_dir("chat");
    std::fs::create_dir_all(&dir).map_err(|_| "Couldn't prepare the attachment folder.".to_string())?;
    let mut out = Vec::new();
    let mut names = Vec::new();
    let mut notice = None;
    for raw in note_paths {
        let path = saved_note_path(raw)?;
        let mut note = load_saved_note(&path)?;
        let title = note_title(&path);
        let base = next_attach_base(&title);
        let mut copies: Vec<(String, Vec<u8>)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        // Lecture PDFs the built-in exporter would leave out (too big to draw as pictures).
        let mut left_out = false;
        let pdfs: Vec<String> = note
            .media
            .keys()
            .filter(|name| name.to_ascii_lowercase().ends_with(".pdf"))
            .cloned()
            .collect();
        for name in pdfs {
            let len = note.media.get(&name).map(|bytes| bytes.len()).unwrap_or(0);
            let pages = embedded_pdf_pages(&note, &name);
            if len > MAX_MEDIA_PDF {
                note.media.remove(&name);
                notice = Some("A PDF on the page is too large, so it was left out.".to_string());
                continue;
            }
            let raster = len <= MAX_RASTER_PDF && pages <= MAX_RASTER_PAGES;
            let Some(bytes) = note.media.get(&name).cloned() else { continue };
            if !raster {
                note.media.remove(&name);
                left_out = true;
            }
            let mut file_name = safe_pdf_name(&name);
            if !seen.insert(file_name.to_ascii_lowercase()) {
                file_name = format!("{base} {file_name}");
                seen.insert(file_name.to_ascii_lowercase());
            }
            copies.push((file_name, bytes));
        }
        let pdf = dir.join(format!("{base}.pdf"));
        // Study sources get the same PDF as a manual export (lecture pages, math, ink). The built-in
        // exporter leaves out lecture PDFs it cannot place, which gave pages that looked empty.
        let opts = ExportOptions { format: "pdf".into(), page_numbers: true, title_header: Some(title.clone()), export_date: false, geometry_block: false };
        let browser_made = !chat && crate::render_export::try_export(&[(path.clone(), title.clone(), Some(title.clone()))], &pdf, &opts).is_ok();
        if !browser_made {
            // A Study source without its lecture pages would look empty in Gemini: better not send it.
            if !chat && left_out {
                #[cfg(target_os = "macos")]
                return Err(format!("{title}: its lecture PDFs need Google Chrome or Microsoft Edge to print them. Install one, then try again."));
                #[cfg(not(target_os = "macos"))]
                return Err(format!(
                    "{title}: its lecture PDFs need the PDF renderer, which is not ready yet (it downloads once). Try again in a minute."
                ));
            }
            export_caught(&note, &title, &pdf, "pdf")?;
        }
        out.push(pdf);
        names.push(format!("{title}.pdf"));
        if chat {
            let md = dir.join(format!("{base}.md"));
            export_caught(&note, &title, &md, "md")?;
            out.push(md);
            names.push(format!("{title}.md"));
        }
        for (file_name, bytes) in copies.into_iter().filter(|_| chat) {
            if bytes.len() > MAX_MEDIA_PDF {
                notice = Some("A PDF on the page is too large, so it was left out.".to_string());
                continue;
            }
            let dest = dir.join(format!("{base} - {file_name}"));
            if std::fs::write(&dest, bytes).is_err() {
                let _ = std::fs::remove_file(&dest);
                notice = Some("A PDF on the page couldn't be copied, so it was left out.".to_string());
                continue;
            }
            out.push(dest);
            names.push(file_name);
        }
    }
    Ok(StagedFiles { paths: out, names, notice })
}

/// One Chrome DevTools Protocol call in a pane. Unlike page script, input sent this way
/// counts as the user's own, so the chat accepts the files.
/// The DevTools Protocol is a WebView2 feature. macOS does the same steps with WebKit's own
/// calls (src/mac_webview.rs); other systems have neither.
#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) async fn cdp(_view: &tauri::Webview, _method: &str, _params: serde_json::Value) -> Result<serde_json::Value, String> {
    Err("The chat pane isn't available on this system.".into())
}

/// macOS: the few DevTools calls the chat code makes, done with WebKit and AppKit (mac_webview::cdp).
#[cfg(target_os = "macos")]
pub(crate) async fn cdp(view: &tauri::Webview, method: &str, params: serde_json::Value) -> Result<serde_json::Value, String> {
    crate::mac_webview::cdp(view, method, params).await
}

#[cfg(windows)]
pub(crate) async fn cdp(view: &tauri::Webview, method: &str, params: serde_json::Value) -> Result<serde_json::Value, String> {
    let (tx, rx) = std::sync::mpsc::channel::<Result<serde_json::Value, String>>();
    let (method, params) = (method.to_string(), params.to_string());
    view.with_webview(move |pw| {
        use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
        use windows::core::{HSTRING, PCWSTR};
        let failed = tx.clone();
        let (method, params) = (HSTRING::from(method), HSTRING::from(params));
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, json| {
            let out = hr
                .map_err(|e| e.message())
                .and_then(|()| serde_json::from_str(&json).map_err(err_str));
            let _ = tx.send(out);
            Ok(())
        }));
        let sent = unsafe {
            pw.controller().CoreWebView2().and_then(|core| {
                core.CallDevToolsProtocolMethod(PCWSTR(method.as_ptr()), PCWSTR(params.as_ptr()), &handler)
            })
        };
        if let Err(e) = sent {
            let _ = failed.send(Err(e.message()));
        }
    })
    .map_err(err_str)?;
    tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(std::time::Duration::from_secs(25)))
        .await
        .map_err(err_str)?
        .map_err(|_| "The chat page did not answer.".to_string())?
}

/// Runs an async page expression and returns its JSON value.
#[cfg(target_os = "macos")]
pub(crate) async fn page_eval(view: &tauri::Webview, expression: String) -> Result<serde_json::Value, String> {
    crate::mac_webview::eval(view, &expression).await
}

/// Runs an async page expression and returns its JSON value.
#[cfg(not(target_os = "macos"))]
pub(crate) async fn page_eval(view: &tauri::Webview, expression: String) -> Result<serde_json::Value, String> {
    let res = cdp(
        view,
        "Runtime.evaluate",
        serde_json::json!({ "expression": expression, "awaitPromise": true, "returnByValue": true }),
    )
    .await?;
    if res.get("exceptionDetails").is_some_and(|ex| !ex.is_null()) {
        return Err("The chat page couldn't take that step.".into());
    }
    Ok(res.get("result").and_then(|r| r.get("value")).cloned().unwrap_or(serde_json::Value::Null))
}

/// Message boxes of the supported chat sites, then generic fallbacks.
const LOGIN_WALL_JS: &str = include_str!("chat/scripts/login_wall.js");

const COMPOSER_JS: &str = include_str!("chat/scripts/composer.js");

/// Waits for the message box, focuses it, and returns its centre plus how often each
/// file name already shows on the page.
fn find_box_js(marks: &serde_json::Value) -> String {
    format!(
        r#"(async () => {{ {LOGIN_WALL_JS} {COMPOSER_JS}
  const started = Date.now();
  let box = null;
  while (Date.now() - started < 15000) {{
    if (owLoginWall()) return {{ found: false, signin: true, url: location.href }};
    box = owBox();
    if (box) break;
    await owSleep(400);
  }}
  if (owLoginWall()) return {{ found: false, signin: true, url: location.href }};
  if (!box) return {{ found: false, signin: false, url: location.href }};
  box.scrollIntoView({{ block: "nearest" }});
  box.focus();
  const r = box.getBoundingClientRect();
  return {{ found: true, x: r.left + r.width / 2, y: r.top + r.height / 2, before: owCount({marks}), chips: owChips() }};
}})()"#
    )
}

/// True once any file name shows up more often than before: the chat drew its attachment chip.
#[cfg(not(target_os = "macos"))]
fn verify_js(marks: &serde_json::Value, before: &serde_json::Value, chips: &serde_json::Value) -> String {
    format!(
        r#"(async () => {{ {COMPOSER_JS}
  const before = {before};
  const chips0 = {chips};
  for (let i = 0; i < 8; i++) {{
    if (owCount({marks}).some((n, j) => n > (before[j] ?? 0))) return true;
    if (owChips() > chips0) return true;
    if (owHeld({marks}) > 0) return true;
    await owSleep(300);
  }}
  return false;
}})()"#
    )
}

/// Types into the message box, after what is there or (`replace`) instead of it.
fn type_text_js(text: &str, replace: bool) -> String {
    format!(
        r#"(async () => {{ {COMPOSER_JS}
  const text = {text};
  const replace = {replace};
  const box = owBox();
  if (!box) return false;
  box.focus();
  if (box instanceof HTMLTextAreaElement) {{
    const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set;
    set.call(box, (box.value && !replace ? box.value + "\n" : "") + text);
    box.dispatchEvent(new Event("input", {{ bubbles: true }}));
    return true;
  }}
  const sel = getSelection();
  sel.selectAllChildren(box);
  if (!replace) sel.collapseToEnd();
  return document.execCommand("insertText", false, text);
}})()"#,
        text = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into()),
    )
}

/// A visible file input that takes PDFs, preferring one that takes several files.
const FILE_INPUT_JS: &str = include_str!("chat/scripts/file_input.js");

/// The file input for pictures: one that takes images, else the general one.
const IMAGE_INPUT_JS: &str = include_str!("chat/scripts/image_input.js");

/// True when every file is a picture (Analyze captures).
fn all_images(files: &[String]) -> bool {
    !files.is_empty()
        && files.iter().all(|f| {
            let l = f.to_ascii_lowercase();
            [".png", ".jpg", ".jpeg", ".webp", ".gif"].iter().any(|e| l.ends_with(e))
        })
}

/// True only once the chat itself shows the files: a name, a chip, or a picture preview.
/// (A file input holding them is not enough; the site may not have taken them.)
fn shown_js(marks: &serde_json::Value, before: &serde_json::Value, chips: &serde_json::Value) -> String {
    format!(
        r#"(async () => {{ {COMPOSER_JS}
  const before = {before};
  const chips0 = {chips};
  for (let i = 0; i < 16; i++) {{
    if (owCount({marks}).some((n, j) => n > (before[j] ?? 0))) return true;
    if (owChips() > chips0) return true;
    await owSleep(300);
  }}
  return false;
}})()"#
    )
}

/// The send button can be pressed: the chat has finished taking the attachments.
fn send_ready_js() -> String {
    format!("(() => {{ {REPLY_JS} const b = owSendButton(); return !!b && !b.disabled && b.getAttribute('aria-disabled') !== 'true'; }})()")
}

/// The files as the page's own `File` objects, then pasted (`paste`) or dropped (`drop`) on the
/// message box from inside the page. Chat sites read both from the event's data, which works
/// even where their file input only appears after a menu is opened.
fn synth_attach_js(files: &serde_json::Value, mode: &str) -> String {
    format!(
        r#"(() => {{ {COMPOSER_JS}
  const box = owBox();
  if (!box) return "nobox";
  const dt = new DataTransfer();
  for (const f of {files}) {{
    const bin = atob(f.b64);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    dt.items.add(new File([bytes], f.name, {{ type: f.mime, lastModified: Date.now() }}));
  }}
  box.focus();
  if ({mode:?} === "paste") {{
    box.dispatchEvent(new ClipboardEvent("paste", {{ clipboardData: dt, bubbles: true, cancelable: true }}));
    return "pasted";
  }}
  const r = box.getBoundingClientRect();
  const at = {{ clientX: r.left + r.width / 2, clientY: r.top + r.height / 2, bubbles: true, cancelable: true, dataTransfer: dt }};
  for (const type of ["dragenter", "dragover", "drop"]) box.dispatchEvent(new DragEvent(type, at));
  return "dropped";
}})()"#
    )
}

/// What file inputs the page has (for the log when an attachment does not show).
const FILE_INPUTS_DIAG_JS: &str = include_str!("chat/scripts/file_inputs_diag.js");

#[cfg(not(target_os = "macos"))]
/// Pastes the clipboard (which holds the files) into the focused message box.
async fn attach_by_paste(view: &tauri::Webview) -> Result<(), String> {
    for kind in ["keyDown", "keyUp"] {
        cdp(
            view,
            "Input.dispatchKeyEvent",
            serde_json::json!({ "type": kind, "modifiers": 2, "key": "v", "code": "KeyV", "windowsVirtualKeyCode": 86, "commands": if kind == "keyDown" { serde_json::json!(["paste"]) } else { serde_json::json!([]) } }),
        )
        .await?;
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
/// Hands the files to the page's own file input, as if picked in its file dialog.
async fn attach_by_input(view: &tauri::Webview, files: &[String]) -> Result<bool, String> {
    attach_by_input_with(view, files, FILE_INPUT_JS).await
}

#[cfg(not(target_os = "macos"))]
pub(crate) async fn attach_by_input_with(view: &tauri::Webview, files: &[String], pick: &str) -> Result<bool, String> {
    let res = cdp(view, "Runtime.evaluate", serde_json::json!({ "expression": pick })).await?;
    let Some(object_id) = res["result"]["objectId"].as_str() else { return Ok(false) };
    cdp(view, "DOM.setFileInputFiles", serde_json::json!({ "files": files, "objectId": object_id })).await?;
    Ok(true)
}

/// macOS: the files become the page's own `File` objects in the input `pick` finds (input_attach_js),
/// as if picked in its file dialog. WebKit has no DevTools call that sets a file input.
#[cfg(target_os = "macos")]
pub(crate) async fn attach_by_input_with(view: &tauri::Webview, files: &[String], pick: &str) -> Result<bool, String> {
    let payload = file_payload(files);
    Ok(page_eval(view, input_attach_js(&payload, pick)).await? == serde_json::Value::Bool(true))
}

#[cfg(not(target_os = "macos"))]
/// Drops the files on the message box, as if dragged in from Explorer.
async fn attach_by_drop(view: &tauri::Webview, files: &[String], x: f64, y: f64) -> Result<(), String> {
    let data = serde_json::json!({ "items": [], "files": files, "dragOperationsMask": 1 });
    for kind in ["dragEnter", "dragOver", "drop"] {
        cdp(view, "Input.dispatchDragEvent", serde_json::json!({ "type": kind, "x": x, "y": y, "data": data })).await?;
    }
    Ok(())
}

/// macOS: the files' names, types and bytes (base64) for `synth_attach_js` and `input_attach_js`.
#[cfg(target_os = "macos")]
fn file_payload(paths: &[String]) -> serde_json::Value {
    let payload: Vec<serde_json::Value> = paths
        .iter()
        .filter_map(|p| {
            let bytes = std::fs::read(p).ok()?;
            let name = Path::new(p).file_name()?.to_string_lossy().to_string();
            let l = name.to_ascii_lowercase();
            let mime = if l.ends_with(".png") { "image/png" } else if l.ends_with(".jpg") || l.ends_with(".jpeg") { "image/jpeg" } else if l.ends_with(".webp") { "image/webp" } else if l.ends_with(".pdf") { "application/pdf" } else if l.ends_with(".md") { "text/markdown" } else { "application/octet-stream" };
            Some(serde_json::json!({ "name": name, "mime": mime, "b64": base64_encode(&bytes) }))
        })
        .collect();
    serde_json::json!(payload)
}

/// macOS: the files as the page's own `File` objects in its file input (`pick`), then the
/// input and change events its scripts listen for. WebKit has no DevTools call that sets a
/// file input; to the page this looks like files picked in its file dialog.
#[cfg(target_os = "macos")]
fn input_attach_js(files: &serde_json::Value, pick: &str) -> String {
    format!(
        r#"(() => {{
  const input = {pick};
  if (!input) return false;
  const dt = new DataTransfer();
  for (const f of {files}) {{
    let bytes;
    if (typeof Uint8Array.fromBase64 === "function") bytes = Uint8Array.fromBase64(f.b64);
    else {{
      const bin = atob(f.b64);
      bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    }}
    dt.items.add(new File([bytes], f.name, {{ type: f.mime, lastModified: Date.now() }}));
  }}
  input.files = dt.files;
  input.dispatchEvent(new Event("input", {{ bubbles: true }}));
  input.dispatchEvent(new Event("change", {{ bubbles: true }}));
  return input.files.length === dt.files.length;
}})()"#
    )
}

/// macOS: attaches the files (already on the pasteboard) to the chat's message box. Each way
/// is tried only while the chat shows nothing yet, so a file is never attached twice:
/// the page's file input, then ⌘V (WebKit's own paste, which the page takes as the user's),
/// then a paste and a drop built inside the page. Returns whether the chat shows them, and how.
#[cfg(target_os = "macos")]
async fn mac_attach(
    view: &tauri::Webview,
    paths: &[String],
    marks: &serde_json::Value,
    before: &serde_json::Value,
    chips: &serde_json::Value,
    pick: &str,
) -> (bool, &'static str) {
    let yes = serde_json::Value::Bool(true);
    let shown = |v: Result<serde_json::Value, String>| v.is_ok_and(|v| v == serde_json::Value::Bool(true));
    let payload = file_payload(paths);
    if page_eval(view, input_attach_js(&payload, pick)).await.as_ref() == Ok(&yes)
        && shown(page_eval(view, shown_js(marks, before, chips)).await)
    {
        return (true, "input");
    }
    let focus = format!("(() => {{ {COMPOSER_JS} const b = owBox(); if (b) b.focus(); return !!b; }})()");
    if page_eval(view, focus).await.as_ref() == Ok(&yes)
        && crate::mac_webview::paste(view).await.is_ok()
        && shown(page_eval(view, shown_js(marks, before, chips)).await)
    {
        return (true, "paste");
    }
    for mode in ["paste", "drop"] {
        let _ = page_eval(view, synth_attach_js(&payload, mode)).await;
        if shown(page_eval(view, shown_js(marks, before, chips)).await) {
            return (true, if mode == "paste" { "page paste" } else { "page drop" });
        }
    }
    (false, "none")
}

#[derive(Serialize)]
pub struct AttachResult {
    /// File names, in the order they were attached.
    pub files: Vec<String>,
    /// The chat's message box was found and the question typed into it.
    pub found_box: bool,
    /// The chat shows the files as attachments.
    pub attached: bool,
    /// The message went out (asked for, and every file attached).
    pub sent: bool,
    /// Set when a file on the page was left out. The note itself is still in `files` when it exported.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

/// Put the notes and the question into the chat's message box and, with `send`, send it.
/// The files also go on the clipboard, so Ctrl+V in the message box attaches them if the
/// chat refuses them; then nothing is sent, so a question never goes out without its files.
#[tauri::command]
pub async fn assistant_attach(
    app: tauri::AppHandle,
    host: String,
    note_paths: Vec<String>,
    text: String,
    send: Option<bool>,
) -> Result<AttachResult, String> {
    use tauri::Manager;
    let staged = tauri::async_runtime::spawn_blocking(move || stage_attachments(&note_paths))
        .await
        .map_err(|_| "Couldn't prepare this note.".to_string())??;
    let notice = staged.notice;
    let paths: Vec<String> = staged.paths.iter().map(|p| plain_path(p)).collect();
    let names: Vec<String> = staged
        .paths
        .iter()
        .filter_map(|p| p.file_name().map(|s| s.to_string_lossy().to_string()))
        .collect();
    if !paths.is_empty() {
        copy_files_to_clipboard(&paths).map_err(|_| "Couldn't copy the files to the clipboard.".to_string())?;
    }
    let view = app.get_webview(&assistant_label(&host)).ok_or("The chat pane is not open.")?;
    let _ = view.set_focus();

    let marks = serde_json::json!(staged
        .paths
        .iter()
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()))
        .collect::<Vec<_>>());
    let found = page_eval(&view, find_box_js(&marks)).await?;
    if found["found"] != serde_json::Value::Bool(true) {
        return Ok(AttachResult { files: names, found_box: false, attached: false, sent: false, notice });
    }
    let before = found["before"].clone();
    let chips = found.get("chips").cloned().unwrap_or(serde_json::json!(0));
    #[cfg(target_os = "macos")]
    let attached = paths.is_empty() || mac_attach(&view, &paths, &marks, &before, &chips, FILE_INPUT_JS).await.0;
    #[cfg(not(target_os = "macos"))]
    let mut attached = paths.is_empty();
    #[cfg(not(target_os = "macos"))]
    if !attached && attach_by_input(&view, &paths).await.unwrap_or(false) {
        // The page's own file input has the files. Gemini shows the chip inside a
        // shadow root, so the name check often misses an upload that did succeed.
        // A second drop would attach them again.
        let _ = page_eval(&view, verify_js(&marks, &before, &chips)).await;
        attached = true;
    } else if !attached {
        let (x, y) = (found["x"].as_f64().unwrap_or(0.0), found["y"].as_f64().unwrap_or(0.0));
        if attach_by_drop(&view, &paths, x, y).await.is_ok() {
            attached = page_eval(&view, verify_js(&marks, &before, &chips)).await.unwrap_or(serde_json::Value::Bool(false))
                == serde_json::Value::Bool(true);
        }
    }
    let text = text.trim();
    if !text.is_empty() {
        page_eval(&view, type_text_js(text, false)).await?;
    }
    let sent = send.unwrap_or(false) && attached && (!text.is_empty() || !paths.is_empty());
    if sent {
        press_send(&view, !paths.is_empty()).await;
    }
    let _ = view.set_focus();
    Ok(AttachResult { files: names, found_box: true, attached, sent, notice })
}


fn is_chat_url(url: &url::Url, host: &str) -> bool {
    let valid_host = match host {
        "chatgpt" => matches!(url.host_str(), Some("chatgpt.com" | "chat.openai.com")),
        "gemini" => url.host_str() == Some("gemini.google.com"),
        _ => url.host_str() == Some("claude.ai"),
    };
    url.scheme() == "https" && valid_host
}

/// A saved conversation that can be opened again (private chats have no such address).
fn is_conversation_url(url: &str, host: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else { return false };
    let prefix = match host {
        "chatgpt" => "/c/",
        "gemini" => "/app/",
        _ => "/chat/",
    };
    is_chat_url(&parsed, host) && parsed.path().strip_prefix(prefix).is_some_and(|id| !id.is_empty())
}

/// The text selected on the pane's page (an answer to pin to the note). Empty when nothing is.
#[tauri::command]
pub async fn assistant_selection(app: tauri::AppHandle, host: String) -> Result<String, String> {
    use tauri::Manager;
    let Some(view) = app.get_webview(&assistant_label(&host)) else { return Ok(String::new()) };
    let v = page_eval(&view, "String(window.getSelection ? window.getSelection().toString() : '')".into()).await?;
    Ok(v.as_str().unwrap_or("").trim().to_string())
}

/// Open a conversation in the Ask pane, e.g. one started from a quick question.
#[tauri::command]
pub fn assistant_open(app: tauri::AppHandle, host: String, url: String) -> Result<(), String> {
    use tauri::Manager;
    let parsed: url::Url = url.parse().map_err(|e: url::ParseError| e.to_string())?;
    if !is_chat_url(&parsed, &host) {
        return Err("not a chat address".into());
    }
    let Some(view) = app.get_webview(&assistant_label(&host)) else { return Ok(()) };
    view.navigate(parsed).map_err(err_str)
}

/* ── Quick questions: a chat site in a background view, its reply read back as Markdown ── */

/// Bumped by every new quick question and by Stop; a running read loop ends when it changes.
static QUICK_RUN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Serializes creating the offscreen quick webviews (avoids "label already exists" races).
static QUICK_VIEW_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn quick_label(host: &str) -> String {
    match host {
        "chatgpt" => "quick-chatgpt".into(),
        "gemini" => "quick-gemini".into(),
        _ => "quick-claude".into(),
    }
}

fn new_chat_url(host: &str) -> &'static str {
    match host {
        "chatgpt" => "https://chatgpt.com/",
        "gemini" => "https://gemini.google.com/app",
        _ => "https://claude.ai/new",
    }
}

#[derive(Clone, Serialize)]
struct QuickEvent {
    id: u64,
    /// Reply so far, as Markdown.
    text: String,
    done: bool,
    /// `signin`, `nobox`, `noreply`, or another message.
    error: Option<String>,
    /// Address of the conversation, so the Ask pane can continue it.
    url: Option<String>,
    /// The model's visible reasoning so far, when the site shows it.
    thinking: Option<String>,
}

/// Chat-site status with no answer in it ("Claude is responding…", "Just now").
fn status_line(line: &str) -> bool {
    let l = line.trim().trim_matches(|c: char| {
        matches!(c, '.' | '…' | '·' | ' ' | '*' | '_' | '[' | ']' | '(' | ')')
    });
    if l.is_empty() {
        return true;
    }
    let lower = l.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "responding"
            | "thinking"
            | "typing"
            | "writing"
            | "working"
            | "just now"
            | "edited"
            | "copied"
    ) {
        return true;
    }
    // "3 seconds ago", "Just now" glued on, or a short "X is responding" line.
    if lower.chars().count() <= 48
        && (lower.ends_with(" ago") || lower == "now" || lower.starts_with("just now"))
    {
        return true;
    }
    lower.ends_with("is responding")
        || lower.ends_with("is thinking")
        || lower.ends_with("is typing")
        || lower.ends_with("is writing")
        || lower.ends_with("is working")
}

fn status_only(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    // Only a short chip ("Claude is responding", optionally with "Just now").
    // A normal sentence that happens to contain those words is left alone.
    t.chars().count() <= 120 && t.lines().all(status_line)
}

fn emit_quick(app: &tauri::AppHandle, ev: QuickEvent) {
    use tauri::Emitter;
    let _ = app.emit_to("main", "quick", ev);
}

/// Page helpers for the reply: where replies sit on each site, whether one is still being
/// written, and a converter from the rendered reply back to Markdown with LaTeX.
const REPLY_JS: &str = include_str!("chat/scripts/reply.js");

/// What the background page looks like, for `quick-log.txt`.
fn quick_diag_js() -> String {
    format!(
        r#"(() => {{ {COMPOSER_JS} {REPLY_JS}
  const box = owBox();
  return {{
    url: location.href, title: document.title, ready: document.readyState, focus: document.hasFocus(),
    visibility: document.visibilityState,
    box: box ? (box.innerText || box.value || '').slice(0, 160) : null,
    replies: Object.fromEntries(plReplySel.map((s, i) => [s, plReplyCounts()[i]])),
    stop: owStopVisible(),
    turnBusy: plTurnBusy(),
    thinking: (plThinking() || '').slice(0, 120),
    turn: (() => {{
      const t = plLastTurn() || [...document.querySelectorAll('model-response, .font-claude-response, [data-message-author-role="assistant"]')].pop();
      if (!t) return null;
      const shape = (el, d) => [...el.children].slice(0, 12).map((c) => '  '.repeat(d) + c.tagName.toLowerCase() + (c.className && typeof c.className === 'string' ? '.' + c.className.trim().split(/\s+/).slice(0, 4).join('.') : '') + [...c.attributes].filter((a) => /^(data-|aria-)/.test(a.name)).map((a) => `[${{a.name}}=${{a.value.slice(0, 30)}}]`).join('') + ' :: ' + (c.innerText || '').slice(0, 40).replace(/\n/g, ' ') + (d < 4 ? '\n' + shape(c, d + 1) : '')).join('\n');
      return t.tagName.toLowerCase() + '\n' + shape(t, 1);
    }})(),
    pageError: plPageError(),
    send: !!owSendButton(),
    reply: (() => {{
      const k = plReplySel.findIndex((s) => document.querySelector(s));
      if (k < 0) return null;
      const all = document.querySelectorAll(plReplySel[k]);
      const shape = (el, d) => [...el.children].map((c) => '  '.repeat(d) + c.tagName.toLowerCase() + (c.className && typeof c.className === 'string' ? '.' + c.className.trim().split(/\s+/).slice(0, 4).join('.') : '') + [...c.attributes].filter((a) => /^(data-|aria-)/.test(a.name)).map((a) => `[${{a.name}}=${{a.value.slice(0, 30)}}]`).join('') + ' :: ' + (c.innerText || '').slice(0, 50).replace(/\n/g, ' ') + (d < 3 ? '\n' + shape(c, d + 1) : '')).join('\n');
      return {{ selector: plReplySel[k], shape: shape(plReplyEl(all[all.length - 1]), 0) }};
    }})(),
    buttons: [...document.querySelectorAll('button[aria-label]')].map((b) => b.getAttribute('aria-label') + (b.disabled ? ' (disabled)' : '')).filter((l) => !/^more options for /i.test(l)).slice(0, 40),
    tail: document.body ? document.body.innerText.slice(-400) : '',
  }};
}})()"#
    )
}

/// Debug-only trace of the background page. Release builds do not write chat text.
/// One timestamped line in the quick log, without touching the page.
fn quick_note(path: &Path, step: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{}] {step}", chrono::Local::now().format("%H:%M:%S%.3f"));
    }
}

async fn quick_log(path: &Path, view: &tauri::Webview, step: &str) {
    use std::io::Write;
    let diag = page_eval(view, quick_diag_js()).await.unwrap_or_else(|e| serde_json::json!({ "error": e }));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{}] {step}\n{}\n", chrono::Local::now().format("%H:%M:%S%.3f"), serde_json::to_string_pretty(&diag).unwrap_or_default());
    }
}

/// Remembers how many replies the page shows before the question goes out.
fn quick_mark_js() -> String {
    format!("(() => {{ {REPLY_JS} window.__plQuick = {{ before: plReplyCounts() }}; return true; }})()")
}

/// The newest reply since the mark, as Markdown, and whether the site is still writing it.
fn quick_read_js() -> String {
    format!(
        r#"(() => {{ {LOGIN_WALL_JS} {REPLY_JS}
  const before = (window.__plQuick && window.__plQuick.before) || [];
  const now = plReplyCounts();
  const k = now.findIndex((n, i) => n > (before[i] ?? 0));
  const writing = owStopVisible() || plTurnBusy() || !!document.querySelector('[data-is-streaming="true"], [data-is-streaming="1"], .result-streaming, [data-testid="stop-button"]');
  const signin = owLoginWall();
  plOpenThinking();
  const thinking = plThinking();
  if (k < 0) return {{ found: false, writing, signin, error: plPageError(), limit: plLimitNotice(), url: location.href, thinking }};
  const all = document.querySelectorAll(plReplySel[k]);
  const el = plReplyEl(all[all.length - 1]);
  return {{ found: true, writing, signin, text: el ? owMd(el) : '', url: location.href, thinking }};
}})()"#
    )
}

/// Clicks the site's send button; returns false when there is none to click.
/// Synchronous on purpose: the click navigates the page, and an awaited script then
/// dies with a Windows error instead of returning.
fn quick_send_js() -> String {
    format!(
        r#"(() => {{ {REPLY_JS}
  const btn = owSendButton();
  if (!btn || btn.disabled) return false;
  btn.click();
  return true;
}})()"#
    )
}

/// Sends what is in the message box: waits while attachments upload (the site keeps its
/// send button off until then, and sending early drops the file), then clicks send, or
/// presses Enter when there is no button. Returns how long it waited and the click result
/// (a click that sends also leaves the page, so the script may fail although it worked).
async fn press_send(view: &tauri::Webview, wait_upload: bool) -> (std::time::Duration, serde_json::Value) {
    use std::time::{Duration, Instant};
    let wait = Instant::now();
    if wait_upload {
        while wait.elapsed() < Duration::from_secs(30) {
            if page_eval(view, send_ready_js()).await.map(|v| v == serde_json::Value::Bool(true)).unwrap_or(false) {
                break;
            }
            tokio_sleep(Duration::from_millis(400)).await;
        }
    }
    let waited = wait.elapsed();
    let clicked = page_eval(view, quick_send_js()).await.unwrap_or_else(|e| serde_json::json!(e));
    if clicked == serde_json::Value::Bool(false) {
        #[cfg(target_os = "macos")]
        let _ = crate::mac_webview::press_return(view).await;
        #[cfg(not(target_os = "macos"))]
        for kind in ["keyDown", "keyUp"] {
            let _ = cdp(
                view,
                "Input.dispatchKeyEvent",
                serde_json::json!({ "type": kind, "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": if kind == "keyDown" { "\r" } else { "" } }),
            )
            .await;
        }
    }
    (waited, clicked)
}

fn quick_stop_js() -> String {
    format!("(() => {{ {REPLY_JS} const btn = owStopButton(); if (btn) btn.click(); return !!btn; }})()")
}

/// The background view for quick questions: same profile as the Ask pane, placed outside the
/// window so it never covers the app while the page still runs at full speed.
pub(crate) async fn quick_view(app: &tauri::AppHandle, state: &State<'_, AppState>, host: &str) -> Result<(tauri::Webview, bool), String> {
    use tauri::{LogicalPosition, LogicalSize, Manager};
    let label = quick_label(host);
    // Serialize create so Strict Mode / double Analyze cannot both race past get_webview
    // and hit "label already exists". Never hold the mutex across an await.
    let create_result = {
        let _guard = QUICK_VIEW_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(view) = app.get_webview(&label) {
            return Ok((view, false));
        }
        let window = app.get_window("main").ok_or("main window is missing")?;
        // Nothing the page opens may become a window of its own: this view is never shown.
        let builder = chat_builder(state, host, &label, new_chat_url(host))?
            .on_new_window(|_url, _features| tauri::webview::NewWindowResponse::Deny);
        match window.add_child(
            builder,
            LogicalPosition::new(-6000.0, -6000.0),
            LogicalSize::new(900.0, 1000.0),
        ) {
            Ok(view) => return Ok((view, true)),
            Err(e) => {
                if let Some(view) = app.get_webview(&label) {
                    return Ok((view, false));
                }
                e.to_string()
            }
        }
    };
    // WebView2 sometimes registers the label before Manager exposes get_webview.
    if create_result.to_ascii_lowercase().contains("already exists") {
        for _ in 0..20 {
            tokio_sleep(std::time::Duration::from_millis(50)).await;
            if let Some(view) = app.get_webview(&label) {
                return Ok((view, false));
            }
        }
    }
    Err(create_result)
}

/// Write a PNG from base64 into the attachments folder. Used by Analyze.
#[tauri::command]
pub fn stage_analyze_png(png_b64: String) -> Result<String, String> {
    let bytes = base64_decode(&png_b64)?;
    let dir = state::cache_dir("chat");
    std::fs::create_dir_all(&dir).map_err(err_str)?;
    static ATTACH_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = ATTACH_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("analyze-{}-{seq}.png", chrono::Utc::now().timestamp_millis());
    let path = dir.join(&name);
    std::fs::write(&path, &bytes).map_err(err_str)?;
    Ok(plain_path(&path))
}

/// Paint a CSS-pixel rectangle of the main window at `scale` (1 = one pixel per CSS pixel).
/// The picture is the page as shown, including folds. PNG base64, no data-URL prefix.
#[tauri::command]
pub async fn capture_view_region(
    app: tauri::AppHandle,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    scale: f64,
) -> Result<String, String> {
    if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() || width < 1.0 || height < 1.0 {
        return Err("Capture area is empty.".into());
    }
    let mut scale = if scale.is_finite() { scale.clamp(0.5, 8.0) } else { 1.0 };
    let long = width.max(height);
    if long * scale > 4096.0 {
        scale = (4096.0 / long).clamp(0.5, 8.0);
    }
    let view = app.get_webview("main").ok_or("The window isn't open.")?;
    // WebKit paints the rectangle again at the asked width, as Page.captureScreenshot does.
    #[cfg(target_os = "macos")]
    {
        let png = crate::mac_webview::snapshot_png(&view, x, y, width, height, (width * scale).round().max(1.0)).await?;
        if png.is_empty() {
            return Err("Couldn't capture this area.".into());
        }
        Ok(base64_encode(&png))
    }
    #[cfg(not(target_os = "macos"))]
    {
    let clip = serde_json::json!({ "x": x, "y": y, "width": width, "height": height, "scale": scale });
    // Paint again at `scale` so type and ink stay sharp. If that isn't available,
    // copy the same rectangle from the window surface. The rectangle is always on
    // screen: capturing beyond the viewport would resize the page for a moment,
    // which makes the layout jump and can leave stale paint behind.
    let painted = cdp(
        &view,
        "Page.captureScreenshot",
        serde_json::json!({
            "format": "png",
            "fromSurface": false,
            "captureBeyondViewport": false,
            "clip": clip,
        }),
    )
    .await;
    let res = match painted {
        Ok(v) => v,
        Err(_) => {
            cdp(
                &view,
                "Page.captureScreenshot",
                serde_json::json!({
                    "format": "png",
                    "fromSurface": true,
                    "captureBeyondViewport": false,
                    "clip": { "x": x, "y": y, "width": width, "height": height, "scale": scale },
                }),
            )
            .await?
        }
    };
    res.get("data")
        .and_then(|v| v.as_str())
        .map(|s| s.chars().filter(|c| !c.is_whitespace()).collect::<String>())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Couldn't capture this area.".into())
    }
}

/// Capture a rectangle of the desktop (physical pixels: `screenX`/`screenY` style) as PNG base64.
#[tauri::command]
pub fn capture_screen_region(x: i32, y: i32, width: u32, height: u32) -> Result<String, String> {
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err("Capture area is empty or too large.".into());
    }
    #[cfg(not(windows))]
    {
        let _ = (x, y, width, height);
        Err("Screen capture is only available on Windows.".into())
    }
    #[cfg(windows)]
    {
        capture_desktop_region(x, y, width, height)
    }
}

#[cfg(windows)]
fn capture_desktop_region(x: i32, y: i32, width: u32, height: u32) -> Result<String, String> {
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        HGDIOBJ, SRCCOPY,
    };

    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return Err("Couldn't open the screen.".into());
        }
        let mem = CreateCompatibleDC(Some(screen));
        if mem.is_invalid() {
            ReleaseDC(None, screen);
            return Err("Couldn't create a capture buffer.".into());
        }
        let bmp = CreateCompatibleBitmap(screen, width as i32, height as i32);
        if bmp.is_invalid() {
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            return Err("Couldn't create a capture bitmap.".into());
        }
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let ok = BitBlt(mem, 0, 0, width as i32, height as i32, Some(screen), x, y, SRCCOPY);
        if ok.is_err() {
            SelectObject(mem, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            return Err("Couldn't copy the screen region.".into());
        }

        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [Default::default()],
        };
        let stride = (width as usize) * 4;
        let mut pixels = vec![0u8; stride * height as usize];
        let got = GetDIBits(
            mem,
            bmp,
            0,
            height,
            Some(pixels.as_mut_ptr() as *mut _),
            &mut info,
            DIB_RGB_COLORS,
        );
        SelectObject(mem, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if got == 0 {
            return Err("Couldn't read the capture pixels.".into());
        }

        // BGRA → RGBA for the image crate
        for px in pixels.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        let img = image::RgbaImage::from_raw(width, height, pixels)
            .ok_or_else(|| "Couldn't build the capture image.".to_string())?;
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        Ok(base64_encode(&png))
    }
}

/// Ask a chat site a question in the background and stream its reply as `quick` events.
/// `fresh` starts a new conversation; otherwise the question follows up in the current one.
/// `file_paths` are extra files (e.g. Analyze PNGs) attached alongside any notes.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn quick_ask(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: u64,
    host: String,
    text: String,
    fresh: bool,
    private: Option<bool>,
    note_paths: Option<Vec<String>>,
    file_paths: Option<Vec<String>>,
    resume: Option<String>,
    prefs: Option<String>,
) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};
    let run = QUICK_RUN.fetch_add(1, Ordering::SeqCst) + 1;
    let live = || QUICK_RUN.load(Ordering::SeqCst) == run;
    let fail = |error: &str, url: Option<String>| {
        emit_quick(&app, QuickEvent { id, text: String::new(), done: true, error: Some(error.into()), url, thinking: None });
    };
    let log = state.paths.root.join("quick-log.txt");
    let _ = std::fs::write(&log, format!("{host} fresh={fresh}\n\n"));
    quick_note(&log, "opening the chat view");
    let (view, created) = quick_view(&app, &state, &host).await?;
    quick_note(&log, &format!("chat view ready (new={created})"));
    if fresh && !created {
        view.navigate(new_chat_url(&host).parse().map_err(|e: url::ParseError| e.to_string())?)
            .map_err(err_str)?;
    }
    if fresh || created {
        tokio_sleep(Duration::from_millis(1200)).await;
    }
    // Several answer cards share this view: go back to the asking card's chat when the
    // view shows another one now, or was closed and opened again on a new chat.
    if let Some(u) = resume.filter(|u| !fresh && u.starts_with("https://")) {
        let here = view.url().map(|x| x.to_string()).unwrap_or_default();
        if created || here.trim_end_matches('/') != u.trim_end_matches('/') {
            quick_note(&log, "reopening the card's chat");
            view.navigate(u.parse().map_err(|e: url::ParseError| e.to_string())?)
                .map_err(err_str)?;
            tokio_sleep(Duration::from_millis(1800)).await;
        }
    }
    // A freshly opened view can still be loading or redirecting, and WebView2 then
    // rejects the script call ("The parameter is incorrect"). Looking for the box
    // changes nothing on the page, so it is safe to try again.
    let mut found = serde_json::Value::Null;
    for attempt in 1..=6 {
        match page_eval(&view, find_box_js(&serde_json::json!([]))).await {
            Ok(v) => {
                found = v;
                break;
            }
            Err(e) if attempt < 6 => {
                quick_note(&log, &format!("page not ready ({e}), retrying"));
                tokio_sleep(Duration::from_millis(900)).await;
            }
            Err(e) => return Err(e),
        }
    }
    quick_log(&log, &view, &format!("message box: {found}")).await;
    if found["signin"] == serde_json::Value::Bool(true) {
        let url = found["url"].as_str().map(str::to_string);
        fail("signin", url);
        return Ok(());
    }
    let private = private.unwrap_or(false);
    if fresh && private && found["found"] == serde_json::Value::Bool(true) {
        let toggled = page_eval(&view, quick_private_js()).await.unwrap_or_default();
        if toggled == serde_json::Value::Bool(true) {
            tokio_sleep(Duration::from_millis(900)).await;
            found = page_eval(&view, find_box_js(&serde_json::json!([]))).await?;
        }
        quick_log(&log, &view, &format!("private chat: {toggled}")).await;
    }
    // What the user chose on this site (its model, a Think switch): a new chat may start from the
    // site's default. Best effort: a failed step is only logged, and the question goes out as is.
    if fresh && found["found"] == serde_json::Value::Bool(true) {
        if let Some(prefs) = prefs.as_deref().and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok()) {
            let changed = crate::chat_model::apply(&view, &prefs).await;
            quick_note(&log, &format!("model choices {prefs}: changed={changed}"));
            if changed {
                tokio_sleep(Duration::from_millis(700)).await;
                if let Ok(v) = page_eval(&view, find_box_js(&serde_json::json!([]))).await {
                    found = v;
                }
            }
        }
    }
    if found["found"] != serde_json::Value::Bool(true) {
        let url = found["url"].as_str().map(str::to_string);
        let signin = found["signin"] == serde_json::Value::Bool(true)
            || url.as_deref().is_some_and(|u| {
                ["login", "signin", "sign-in", "accounts.google.", "ServiceLogin"]
                    .iter()
                    .any(|k| u.contains(k))
            });
        fail(if signin { "signin" } else { "nobox" }, url);
        return Ok(());
    }
    let mut attach_paths: Vec<String> = Vec::new();
    let mut attach_marks: Vec<String> = Vec::new();
    if let Some(note_paths) = note_paths.filter(|p| !p.is_empty()) {
        let staged = tauri::async_runtime::spawn_blocking(move || stage_attachments(&note_paths)).await;
        if let Ok(Ok(staged)) = staged {
            for p in &staged.paths {
                attach_paths.push(plain_path(p));
                if let Some(stem) = p.file_stem() {
                    attach_marks.push(stem.to_string_lossy().to_string());
                }
            }
        }
    }
    if let Some(extra) = file_paths.filter(|p| !p.is_empty()) {
        for raw in extra {
            let p = PathBuf::from(raw.trim());
            if !p.is_file() {
                continue;
            }
            attach_paths.push(plain_path(&p));
            if let Some(stem) = p.file_stem() {
                attach_marks.push(stem.to_string_lossy().to_string());
            }
        }
    }
    if !attach_paths.is_empty() {
        let marks = serde_json::json!(attach_marks);
        let before = found["before"].clone();
        let chips = found.get("chips").cloned().unwrap_or(serde_json::json!(0));
        let _ = copy_files_to_clipboard(&attach_paths);
        let pick = if all_images(&attach_paths) { IMAGE_INPUT_JS } else { FILE_INPUT_JS };
        #[cfg(target_os = "macos")]
        let (ok, via, inputs) = {
            let inputs = page_eval(&view, FILE_INPUTS_DIAG_JS.to_string()).await.unwrap_or_default();
            quick_log(&log, &view, &format!("file inputs: {inputs}")).await;
            let (ok, via) = mac_attach(&view, &attach_paths, &marks, &before, &chips, pick).await;
            (ok, via, inputs)
        };
        #[cfg(not(target_os = "macos"))]
        let (ok, via, inputs) = {
            let shown = |v: Result<serde_json::Value, String>| v.map(|v| v == serde_json::Value::Bool(true)).unwrap_or(false);
            // Each way is tried only when the chat shows nothing yet, so a file is never attached twice.
            let mut via = "input";
            let mut ok = false;
            if attach_by_input_with(&view, &attach_paths, pick).await.unwrap_or(false) {
                ok = shown(page_eval(&view, shown_js(&marks, &before, &chips)).await);
            }
            let inputs = page_eval(&view, FILE_INPUTS_DIAG_JS.to_string()).await.unwrap_or_default();
            quick_log(&log, &view, &format!("file inputs: {inputs}; input shown={ok}")).await;
            if !ok {
                let payload: Vec<serde_json::Value> = attach_paths
                    .iter()
                    .filter_map(|p| {
                        let bytes = std::fs::read(p).ok()?;
                        let name = Path::new(p).file_name()?.to_string_lossy().to_string();
                        let l = name.to_ascii_lowercase();
                        let mime = if l.ends_with(".png") { "image/png" } else if l.ends_with(".jpg") || l.ends_with(".jpeg") { "image/jpeg" } else if l.ends_with(".webp") { "image/webp" } else if l.ends_with(".pdf") { "application/pdf" } else { "application/octet-stream" };
                        Some(serde_json::json!({ "name": name, "mime": mime, "b64": base64_encode(&bytes) }))
                    })
                    .collect();
                let payload = serde_json::json!(payload);
                for mode in ["paste", "drop"] {
                    via = if mode == "paste" { "page paste" } else { "page drop" };
                    let _ = page_eval(&view, synth_attach_js(&payload, mode)).await;
                    ok = shown(page_eval(&view, shown_js(&marks, &before, &chips)).await);
                    if ok {
                        break;
                    }
                }
            }
            if !ok {
                via = "drop";
                let (x, y) = (found["x"].as_f64().unwrap_or(0.0), found["y"].as_f64().unwrap_or(0.0));
                if attach_by_drop(&view, &attach_paths, x, y).await.is_ok() {
                    ok = shown(page_eval(&view, shown_js(&marks, &before, &chips)).await);
                }
            }
            if !ok {
                via = "paste";
                let _ = page_eval(&view, format!("(() => {{ {COMPOSER_JS} const b = owBox(); if (b) b.focus(); return !!b; }})()")).await;
                if attach_by_paste(&view).await.is_ok() {
                    ok = shown(page_eval(&view, shown_js(&marks, &before, &chips)).await);
                }
            }
            (ok, via, inputs)
        };
        quick_log(&log, &view, &format!("attach {} file(s): shown={ok} via={via}", attach_paths.len())).await;
        // The question is about the picture; without it the answer is only "please upload it".
        if !ok && inputs.as_str().is_some_and(|s| !s.is_empty() && s != "none" && s.split(" | ").all(|i| i.ends_with("disabled"))) {
            fail("noupload", found["url"].as_str().map(str::to_string));
            return Ok(());
        }
        tokio_sleep(Duration::from_millis(400)).await;
    }
    page_eval(&view, quick_mark_js()).await?;
    let typed = page_eval(&view, type_text_js(text.trim(), true)).await?;
    quick_log(&log, &view, &format!("typed: {typed}")).await;
    tokio_sleep(Duration::from_millis(250)).await;
    // Poll for the reply whatever the click reported (see press_send).
    let (waited, clicked) = press_send(&view, !attach_paths.is_empty()).await;
    quick_log(&log, &view, &format!("upload wait: {} ms; send button clicked: {clicked}", waited.as_millis())).await;

    let started = Instant::now();
    let mut last = String::new();
    let mut steady = 0u32;
    let mut url = None;
    let mut polls = 0u32;
    let mut think: Option<String> = None;
    while live() {
        tokio_sleep(Duration::from_millis(350)).await;
        polls += 1;
        let read = page_eval(&view, quick_read_js()).await.unwrap_or_default();
        if polls == 3 || polls.is_multiple_of(20) {
            quick_log(&log, &view, &format!("poll {polls}: {}", serde_json::to_string(&read).unwrap_or_default().chars().take(300).collect::<String>())).await;
        }
        url = read["url"].as_str().filter(|u| is_conversation_url(u, &host)).map(String::from).or(url);
        let found = read["found"] == serde_json::Value::Bool(true);
        let raw = read["text"].as_str().unwrap_or_default().to_string();
        // "Claude is responding…" is page chrome, not the answer. Treating it as
        // the reply makes that line vanish again as soon as the real text starts,
        // and a quiet stretch looks like the card gave up.
        let placeholder = status_only(&raw);
        let writing = read["writing"] == serde_json::Value::Bool(true) || placeholder;
        let text = if placeholder { String::new() } else { raw };
        // Reasoning the site shows while it works: passed on as it changes, before and during the answer.
        let now_think = read["thinking"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(String::from);
        if now_think.is_some() && now_think != think {
            think = now_think;
            emit_quick(&app, QuickEvent { id, text: last.clone(), done: false, error: None, url: url.clone(), thinking: think.clone() });
        }
        let signed_out = read["signin"] == serde_json::Value::Bool(true);
        if signed_out && text.is_empty() && started.elapsed() > Duration::from_secs(5) {
            fail("signin", url.clone().or_else(|| read["url"].as_str().map(str::to_string)));
            return Ok(());
        }
        // A status line, a blank scrape, or a still-writing page is not a finished
        // answer. Counting those toward "steady" is what cleared the "is responding"
        // line and then sat there while the model was still going.
        if !found || writing || text.is_empty() {
            steady = 0;
        } else if text != last {
            last = text.clone();
            steady = 0;
            emit_quick(&app, QuickEvent { id, text, done: false, error: None, url: url.clone(), thinking: think.clone() });
        } else {
            steady += 1;
        }
        // About 2.5 s of unchanged text with no stop button: models often pause
        // mid-answer (thinking, tool use), and ending early hides the waiting row.
        if found && !writing && !last.is_empty() && steady >= 7 {
            break;
        }
        // Out of messages: the site says so in a banner and answers nothing. Waiting longer
        // would only end in "didn't answer", so say what the site said.
        if !found && !writing && started.elapsed() > Duration::from_secs(2) {
            if let Some(limit) = read["limit"].as_str().filter(|l| !l.trim().is_empty()) {
                quick_log(&log, &view, &format!("limit notice: {limit}")).await;
                fail(&format!("limit:{}", limit.trim()), url);
                return Ok(());
            }
        }
        // The site answered with an error banner instead of a reply: say so now
        // rather than sitting on "responding" until the timeout.
        if let Some(err) = read["error"].as_str().filter(|e| !e.trim().is_empty()) {
            if !found && !writing && started.elapsed() > Duration::from_secs(3) {
                quick_log(&log, &view, &format!("page error: {err}")).await;
                fail(&format!("pageerror:{}", err.trim()), url);
                return Ok(());
            }
        }
        if !found && !writing && started.elapsed() > Duration::from_secs(90) {
            fail("noreply", url);
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(300) {
            break;
        }
    }
    quick_log(&log, &view, &format!("done after {polls} polls")).await;
    emit_quick(&app, QuickEvent { id, text: last, done: true, error: None, url, thinking: think });
    Ok(())
}

/// Stop the reply being written for a quick question.
#[tauri::command]
pub async fn quick_stop(app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    QUICK_RUN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    for host in ["claude", "gemini", "chatgpt"] {
        if let Some(view) = app.get_webview(&quick_label(host)) {
            let _ = page_eval(&view, quick_stop_js()).await;
        }
    }
    Ok(())
}

/// Switches a new chat to the site's private mode; false when the page has no such switch
/// or it is already on.
fn quick_private_js() -> String {
    format!(
        r#"(() => {{ {REPLY_JS}
  const re = /^(use incognito|incognito|temporary chat|ideiglenes csevegés|inkognitó mód)$/i;
  const btn = [...document.querySelectorAll('button[aria-label], a[aria-label]')].find((b) =>
    owShown(b) && re.test((b.getAttribute('aria-label') || '').trim()));
  if (!btn || btn.getAttribute('aria-pressed') === 'true' || btn.getAttribute('aria-checked') === 'true') return false;
  btn.click();
  return true;
}})()"#
    )
}

/// The card or Brief is done with the background chat: close its views after a while unless
/// another question comes first, so two idle browsers don't stay in memory.
#[tauri::command]
pub async fn quick_release(app: tauri::AppHandle) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    use tauri::Manager;
    let run = QUICK_RUN.load(Ordering::SeqCst);
    tokio_sleep(std::time::Duration::from_secs(120)).await;
    if QUICK_RUN.load(Ordering::SeqCst) != run {
        return Ok(());
    }
    for host in ["claude", "gemini", "chatgpt"] {
        if let Some(view) = app.get_webview(&quick_label(host)) {
            let _ = view.close();
        }
    }
    Ok(())
}

/// Whether the chat site is signed in: "in" (message box, no login wall), "out" (login wall) or
/// "unknown". Reads the Ask pane's page when it is open, else the hidden quick view (opened if
/// needed; `quick_release` closes it again). Only looks at the page; it types and clicks nothing.
#[tauri::command]
pub async fn chat_status(app: tauri::AppHandle, state: State<'_, AppState>, host: String) -> Result<String, String> {
    if !matches!(host.as_str(), "claude" | "gemini" | "chatgpt") {
        return Err("unknown chat".into());
    }
    use tauri::Manager;
    let view = match app.get_webview(&assistant_label(&host)) {
        Some(v) => v,
        None => {
            let (v, created) = quick_view(&app, &state, &host).await?;
            if created {
                tokio_sleep(std::time::Duration::from_millis(1500)).await;
            }
            v
        }
    };
    let js = format!(
        r#"(() => {{ {LOGIN_WALL_JS} {COMPOSER_JS}
  if (owLoginWall()) return "out";
  if (document.readyState !== "complete") return "wait";
  return owBox() ? "in" : "wait";
}})()"#
    );
    for _ in 0..12 {
        if let Ok(v) = page_eval(&view, js.clone()).await {
            match v.as_str() {
                Some("in") => return Ok("in".into()),
                Some("out") => return Ok("out".into()),
                _ => {}
            }
        }
        tokio_sleep(std::time::Duration::from_millis(800)).await;
    }
    Ok("unknown".into())
}

pub(crate) async fn tokio_sleep(d: std::time::Duration) {
    let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(d)).await;
}

fn plain_path(path: &std::path::Path) -> String {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    #[cfg(windows)]
    return abs.to_string_lossy().trim_start_matches(r"\\?\").replace('/', "\\");
    #[cfg(not(windows))]
    return abs.to_string_lossy().into_owned();
}

/// Puts file URLs on the general pasteboard, as Finder's Copy does.
#[cfg(target_os = "macos")]
pub(crate) fn copy_files_to_clipboard(paths: &[String]) -> anyhow::Result<()> {
    write_file_urls(&objc2_app_kit::NSPasteboard::generalPasteboard(), paths)
}

#[cfg(target_os = "macos")]
fn write_file_urls(board: &objc2_app_kit::NSPasteboard, paths: &[String]) -> anyhow::Result<()> {
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::NSPasteboardWriting;
    use objc2_foundation::{NSArray, NSString, NSURL};

    let urls: Vec<_> = paths.iter().map(|p| NSURL::fileURLWithPath(&NSString::from_str(p))).collect();
    let items: Vec<&ProtocolObject<dyn NSPasteboardWriting>> =
        urls.iter().map(|u| ProtocolObject::from_ref(&**u)).collect();
    let array = NSArray::from_slice(&items);
    board.clearContents();
    if !board.writeObjects(&array) {
        anyhow::bail!("pasteboard refused the files");
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn copy_files_to_clipboard(_paths: &[String]) -> anyhow::Result<()> {
    anyhow::bail!("copying files is not supported on this platform")
}

#[cfg(windows)]
fn copy_files_to_clipboard(paths: &[String]) -> anyhow::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::UI::Shell::DROPFILES;
    use windows::core::BOOL;

    let mut wide: Vec<u16> = Vec::new();
    for p in paths {
        wide.extend(std::ffi::OsStr::new(p).encode_wide());
        wide.push(0);
    }
    wide.push(0);
    let header = std::mem::size_of::<DROPFILES>();
    let bytes = header + wide.len() * 2;
    unsafe {
        let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes).map_err(|e| anyhow::anyhow!(e.to_string()))?;
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            anyhow::bail!("clipboard lock failed");
        }
        let drop = ptr as *mut DROPFILES;
        (*drop).pFiles = header as u32;
        (*drop).pt = windows::Win32::Foundation::POINT { x: 0, y: 0 };
        (*drop).fNC = BOOL(0);
        (*drop).fWide = BOOL(1);
        std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, (ptr as *mut u8).add(header), wide.len() * 2);
        GlobalUnlock(hglobal).ok();
        OpenClipboard(None).map_err(|e| anyhow::anyhow!(e.to_string()))?;
        if let Err(e) = EmptyClipboard() {
            let _ = CloseClipboard();
            anyhow::bail!(e.to_string());
        }
        if let Err(e) = SetClipboardData(15, Some(HANDLE(hglobal.0))) {
            let _ = CloseClipboard();
            anyhow::bail!(e.to_string());
        }
        CloseClipboard().map_err(|e| anyhow::anyhow!(e.to_string()))?;
    }
    Ok(())
}

#[tauri::command]
pub fn license_price() -> Result<String, String> {
    Ok(String::new())
}

#[tauri::command]
pub fn license_status(state: State<AppState>) -> Result<serde_json::Value, String> {
    let _ = state;
    Err("unavailable".into())
}

#[tauri::command]
pub fn license_refresh(state: State<AppState>, key: Option<String>) -> Result<serde_json::Value, String> {
    let _ = (state, key);
    Err("unavailable".into())
}

#[tauri::command]
pub fn license_transfer(state: State<AppState>, key: String) -> Result<serde_json::Value, String> {
    let _ = (state, key);
    Err("unavailable".into())
}

#[tauri::command]
pub fn feedback_send(state: State<AppState>, body: String) -> Result<serde_json::Value, String> {
    crate::feedback::send(&state.paths, &body)
}

/// The technical details the feedback form can attach (shown before anything is sent).
#[tauri::command]
pub fn feedback_details(app: tauri::AppHandle, state: State<AppState>) -> String {
    let webview = tauri::webview_version().unwrap_or_else(|_| "unknown".into());
    crate::feedback::details(&state.paths, &app.package_info().version.to_string(), &webview)
}

#[tauri::command]
pub fn feedback_list(state: State<AppState>) -> Result<serde_json::Value, String> {
    crate::feedback::list(&state.paths)
}

#[tauri::command]
pub fn feedback_seen(state: State<AppState>, thread_id: String) -> Result<(), String> {
    crate::feedback::seen(&state.paths, &thread_id)
}

#[tauri::command]
pub fn feedback_reply(state: State<AppState>, thread_id: String, body: String) -> Result<serde_json::Value, String> {
    crate::feedback::reply(&state.paths, &thread_id, &body)
}

#[tauri::command]
pub fn uninstall_app(app: tauri::AppHandle, state: State<AppState>, wipe: bool) -> Result<String, String> {
    #[cfg(not(target_os = "macos"))]
    let _ = &app;
    if wipe {
        if let Ok(home) = state::load_home(&state.paths) {
            fn walk(items: &[crate::state::HomeItem]) {
                for it in items {
                    match it {
                        crate::state::HomeItem::Notebook { path } | crate::state::HomeItem::Note { path } => {
                            let p = std::path::Path::new(path);
                            if p.is_dir() {
                                let _ = std::fs::remove_dir_all(p);
                            } else {
                                let _ = std::fs::remove_file(p);
                            }
                        }
                        crate::state::HomeItem::Group { items, .. } => walk(items),
                    }
                }
            }
            walk(&home.items);
        }
        #[cfg(windows)]
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let docs = std::path::PathBuf::from(profile).join("Documents").join("Paperlike");
            let _ = std::fs::remove_dir_all(docs);
        }
        #[cfg(not(windows))]
        if let Some(home) = crate::state::home_dir() {
            let _ = std::fs::remove_dir_all(home.join("Documents").join("Paperlike"));
        }
        let _ = std::fs::remove_dir_all(&state.paths.root);
        #[cfg(target_os = "macos")]
        if let Some(home) = crate::state::home_dir() {
            let _ = std::fs::remove_dir_all(home.join("Library/Caches/Paperlike"));
        }
    }
    // macOS has no uninstaller: the app is its bundle. Drop the login item, then move
    // Paperlike.app to the Trash, where it can still be put back.
    #[cfg(target_os = "macos")]
    {
        use tauri_plugin_autostart::ManagerExt;
        let _ = app.autolaunch().disable();
        let exe = std::env::current_exe().map_err(err_str)?;
        if let Some(bundle) = exe
            .ancestors()
            .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")))
        {
            trash::delete(bundle).map_err(|e| format!("Couldn't move Paperlike to the Trash: {e}"))?;
            return Ok("trashed".into());
        }
        Ok("portable".into())
    }
    #[cfg(not(target_os = "macos"))]
    {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let un = dir.join("uninstall.exe");
                if un.exists() {
                    let _ = std::process::Command::new(un).spawn();
                    return Ok("uninstaller".into());
                }
            }
        }
        Ok("portable".into())
    }
}

#[derive(Serialize)]
pub struct ImportedMarkdown {
    pub path: String,
    pub warnings: Vec<String>,
}

#[tauri::command]
pub fn import_markdown(src: String, dest_dir: String) -> Result<ImportedMarkdown, String> {
    gate_edit()?;
    let md = std::fs::read_to_string(&src).map_err(err_str)?;
    let mut imported = crate::md_import::parse_markdown(&md)?;
    let raw_stem = Path::new(&src)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Imported".into());
    let stem = crate::md_import::import_stem(imported.title.as_deref(), &raw_stem);
    let dest = naming::unique_note_path(Path::new(&dest_dir), &stem);
    note::normalize_media(&mut imported.note);
    note::save_note(&dest, &mut imported.note).map_err(err_str)?;
    Ok(ImportedMarkdown {
        path: dest.to_string_lossy().to_string(),
        warnings: imported.warnings,
    })
}

const GOOGLE_EMAIL_JS: &str = include_str!("chat/scripts/google_email.js");

#[tauri::command]
pub fn google_status(state: State<'_, AppState>) -> crate::google_account::GoogleStatus {
    crate::google_account::status(&state.paths)
}

const GOOGLE_PAGE: &str = "google-page";
const GOOGLE_LOGIN_URL: &str =
    "https://accounts.google.com/ServiceLogin?continue=https://myaccount.google.com/personal-info";

fn close_google_window(app: &tauri::AppHandle) {
    if let Some(view) = app.get_webview(GOOGLE_PAGE) {
        let _ = view.close();
    }
}

static GOOGLE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static GOOGLE_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct GoogleBusy;
impl Drop for GoogleBusy {
    fn drop(&mut self) {
        GOOGLE_BUSY.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// Move a half-broken profile aside. Deleting it in place never returns, so the
/// sign-in page stays on "Opening Google…".
fn fresh_google_profile(root: &std::path::Path, linked: bool) -> Result<std::path::PathBuf, String> {
    let profile = root.join("browser").join("google");
    if !linked && profile.exists() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let aside = root.join("browser").join(format!("google-old-{stamp}"));
        // A locked folder is left in place. Signing in still has to open.
        let _ = std::fs::rename(&profile, &aside);
    }
    std::fs::create_dir_all(&profile).map_err(err_str)?;
    Ok(profile)
}

/// The Google page is its own pane on the main window, same kind of view as Ask.
/// A separate OS window stayed a blank white page.
#[tauri::command]
pub async fn google_show(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    use tauri::{LogicalPosition, LogicalSize, Manager};
    let paths = state.paths.clone();
    crate::google_account::prepare(&paths)?;
    let width = w.max(200.0);
    let height = h.max(200.0);
    if let Some(view) = app.get_webview(GOOGLE_PAGE) {
        view.set_position(LogicalPosition::new(x, y)).map_err(err_str)?;
        view.set_size(LogicalSize::new(width, height)).map_err(err_str)?;
        view.show().map_err(err_str)?;
        return Ok(());
    }
    if GOOGLE_BUSY.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    let _busy = GoogleBusy;
    let gen = GOOGLE_GEN.load(Ordering::Acquire);
    let linked = crate::google_account::status(&paths).linked;
    let root = paths.root.clone();
    let profile = tauri::async_runtime::spawn_blocking(move || fresh_google_profile(&root, linked))
        .await
        .map_err(err_str)??;
    if GOOGLE_GEN.load(Ordering::Acquire) != gen {
        return Ok(());
    }
    let start: url::Url = GOOGLE_LOGIN_URL.parse().map_err(|e: url::ParseError| e.to_string())?;
    let window = app.get_window("main").ok_or("main window is missing")?;
    let builder = tauri::webview::WebviewBuilder::new(GOOGLE_PAGE, tauri::WebviewUrl::External(start))
        .data_directory(profile)
        .background_color(tauri::webview::Color(255, 255, 255, 255))
        .enable_clipboard_access()
        .disable_drag_drop_handler()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .on_new_window(|_url, _features| tauri::webview::NewWindowResponse::Allow);
    window
        .add_child(builder, LogicalPosition::new(x, y), LogicalSize::new(width, height))
        .map_err(err_str)?;
    if GOOGLE_GEN.load(Ordering::Acquire) != gen {
        close_google_window(&app);
    }
    Ok(())
}

#[tauri::command]
pub fn google_hide(app: tauri::AppHandle) {
    GOOGLE_GEN.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    close_google_window(&app);
}

#[tauri::command]
pub async fn google_capture(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<String, String> {
    let view = app
        .get_webview(GOOGLE_PAGE)
        .ok_or("The Google window is closed. Sign in with Google again.")?;
    #[cfg(target_os = "macos")]
    let value = serde_json::json!({ "result": { "value": page_eval(&view, GOOGLE_EMAIL_JS.to_string()).await? } });
    #[cfg(not(target_os = "macos"))]
    let value = cdp(
        &view,
        "Runtime.evaluate",
        serde_json::json!({ "expression": GOOGLE_EMAIL_JS, "returnByValue": true }),
    )
    .await?;
    let email = value
        .pointer("/result/value")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if email.is_empty() {
        let url = "https://myaccount.google.com/personal-info"
            .parse()
            .map_err(|e: url::ParseError| e.to_string())?;
        view.navigate(url).map_err(err_str)?;
        return Err("Sign in on the Google page, then click Use this Google account again.".into());
    }
    let paths = state.paths.clone();
    let email = tauri::async_runtime::spawn_blocking(move || crate::google_account::finish(&paths, &email))
        .await
        .map_err(err_str)??;
    close_google_window(&app);
    Ok(email)
}

#[tauri::command]
pub fn google_forget(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<String, String> {
    let message = crate::google_account::forget(&state.paths)?;
    close_google_window(&app);
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::pending_note_action;
    use crate::state::HomeItem;

    fn group(name: &str, id: &str, collapsed: bool, paths: &[&str]) -> HomeItem {
        HomeItem::Group {
            name: name.into(),
            items: paths.iter().map(|p| HomeItem::Notebook { path: (*p).into() }).collect(),
            id: Some(id.into()),
            zone: None,
            collapsed,
            pair: None,
            gaps: None,
        }
    }

    #[cfg(windows)]
    fn members(it: &HomeItem) -> usize {
        match it {
            HomeItem::Group { items, .. } => items.len(),
            _ => 0,
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_new_notebook_joins_the_open_cluster_of_its_folder() {
        let mut items = vec![
            group("Old", "a", true, &[r"C:\TUM\Lectures\Old 1", r"C:\TUM\Lectures\Old 2"]),
            group("Lectures", "b", false, &[r"C:\TUM\Lectures\EM 1"]),
            group("Exercises", "c", false, &[r"C:\TUM\Exercises\EM 1 – Exercise"]),
        ];
        super::place_with_folder_mates(&mut items, HomeItem::Notebook { path: r"C:\TUM\Lectures\Mechanics".into() });
        super::place_with_folder_mates(&mut items, HomeItem::Notebook { path: r"C:\TUM\Exercises\Mechanics – Exercise".into() });
        super::place_with_folder_mates(&mut items, HomeItem::Notebook { path: r"D:\Other\Thing".into() });
        // The collapsed cluster has more folder-mates but is left alone.
        assert_eq!((members(&items[0]), members(&items[1]), members(&items[2])), (2, 2, 2));
        assert!(matches!(&items[3], HomeItem::Notebook { path } if path.ends_with("Thing")));
    }

    #[cfg(windows)]
    #[test]
    fn a_new_course_lands_opposite_its_partner_in_a_pair() {
        let nb = |p: &str| HomeItem::Notebook { path: p.into() };
        let pairs = |left_gaps: Vec<u32>, right_gaps: Vec<u32>| {
            vec![
                HomeItem::Group {
                    name: "Lectures".into(),
                    items: vec![nb(r"C:\TUM\Lectures\Statics"), nb(r"C:\TUM\Lectures\Lab"), nb(r"C:\TUM\Lectures\Mechanics")],
                    id: Some("L".into()),
                    zone: Some("left".into()),
                    collapsed: false,
                    pair: Some("E".into()),
                    gaps: Some(left_gaps),
                },
                HomeItem::Group {
                    name: "Exercises".into(),
                    items: vec![nb(r"C:\TUM\Exercises\Statics – Exercise")],
                    id: Some("E".into()),
                    zone: Some("right".into()),
                    collapsed: false,
                    pair: Some("L".into()),
                    gaps: Some(right_gaps),
                },
            ]
        };
        // Lectures: Statics, Lab, Mechanics. Exercises: Statics – Exercise only.
        let mut items = pairs(vec![], vec![]);
        super::place_with_folder_mates(&mut items, nb(r"C:\TUM\Exercises\Mechanics – Exercise"));
        let HomeItem::Group { items: right, gaps, .. } = &items[1] else { panic!() };
        // Opposite Mechanics (place 2), with place 1 left empty.
        assert_eq!(right.len(), 2);
        assert_eq!(gaps.as_deref(), Some(&[1u32][..]));
        // A course with no partner goes after both halves.
        super::place_with_folder_mates(&mut items, nb(r"C:\TUM\Exercises\Tutorial Only"));
        let HomeItem::Group { items: right, gaps, .. } = &items[1] else { panic!() };
        assert_eq!(right.len(), 3);
        assert_eq!(gaps.as_deref(), Some(&[1u32][..]));
        let HomeItem::Group { items: left, .. } = &items[0] else { panic!() };
        assert_eq!(left.len(), 3);
    }

    #[test]
    fn an_emptied_cluster_goes_and_its_partner_is_unpaired() {
        let mut a = group("Lectures", "a", false, &[]);
        let mut b = group("Exercises", "b", false, &[r"C:\x"]);
        if let (HomeItem::Group { pair: pa, .. }, HomeItem::Group { pair: pb, .. }) = (&mut a, &mut b) {
            *pa = Some("b".into());
            *pb = Some("a".into());
        }
        let mut items = vec![a, b];
        super::drop_empty_groups(&mut items);
        assert_eq!(items.len(), 1);
        assert!(matches!(&items[0], HomeItem::Group { pair: None, .. }));
    }

    #[test]
    fn removing_from_a_paired_group_leaves_its_place_empty() {
        let mut items: Vec<HomeItem> = ["a", "b", "c"].iter().map(|p| HomeItem::Notebook { path: (*p).into() }).collect();
        // Places: a, (empty), b, c.
        let mut gaps = Some(vec![1]);
        super::remove_member(&mut items, &mut gaps, "b");
        assert_eq!(items.len(), 2);
        assert_eq!(gaps, Some(vec![1, 2]));
        // An unpaired group just closes up.
        let mut none = None;
        super::remove_member(&mut items, &mut none, "a");
        assert_eq!((items.len(), none), (1, None));
    }

    #[test]
    fn recent_notes_are_newest_first_by_file_time() {
        let dir = std::env::temp_dir().join(format!("pl-recent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (i, name) in ["Week 1", "Week 2", "Week 3", "Week 4"].iter().enumerate() {
            let p = dir.join(format!("{name}.note"));
            std::fs::write(&p, b"x").unwrap();
            let t = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + i as u64 * 60);
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(t).unwrap();
        }
        std::fs::write(dir.join("other.txt"), b"x").unwrap();
        let list = super::recent_notes(&dir, 3);
        let titles: Vec<&str> = list.iter().map(|n| n.title.as_str()).collect();
        assert_eq!(titles, ["Week 4", "Week 3", "Week 2"]);
        // A standalone note is its own recent note.
        assert_eq!(super::recent_notes(&dir.join("Week 1.note"), 3)[0].title, "Week 1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn notes_before_1_2_0_are_not_part_of_the_opening() {
        assert!(super::is_before_opening("1.1.9"));
        assert!(super::is_before_opening("0.1.32"));
        assert!(!super::is_before_opening("1.2.0"));
        assert!(!super::is_before_opening("1.2.1"));
    }

    #[test]
    fn welcome_note_waits_until_that_version_is_running() {
        assert!(matches!(pending_note_action("0.1.19", "0.1.20"), super::PendingNote::Wait));
        assert!(matches!(pending_note_action("0.1.20", "0.1.20"), super::PendingNote::Show));
        assert!(matches!(pending_note_action("v0.1.20", "0.1.20"), super::PendingNote::Show));
        assert!(matches!(pending_note_action("0.1.21", "0.1.20"), super::PendingNote::Drop));
    }

    #[test]
    fn scratch_notes_stay_out_of_home_and_recent_until_kept() {
        use std::path::Path;
        let base = std::env::temp_dir().join(format!("pl-scratch-test-{}", uuid::Uuid::new_v4()));
        let paths = crate::state::AppPaths::from_root(base.join("app"));
        paths.ensure().unwrap();
        let notes = base.join("Notes");

        // Keep test files inside temp dir (never write to the live user scratch dir).
        let sdir = base.join("scratch");
        let spath = super::create_scratch_in(&sdir).unwrap();
        assert!(Path::new(&spath).is_file());
        assert!(crate::state::is_scratch(&crate::state::scratch_dir().join("probe.note")));
        assert!(!crate::state::is_scratch(Path::new(&spath)));
        assert!(crate::state::load_home(&paths).unwrap().items.is_empty());

        let kept = super::move_scratch_to(&paths, &spath, None, &notes).unwrap();
        assert!(!Path::new(&spath).exists());
        assert!(Path::new(&kept).is_file());
        assert!(crate::notebook::home_paths_flat(&crate::state::load_home(&paths).unwrap().items).contains(&kept));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn recovery_keeps_notp_extension() {
        use std::path::Path;
        let dir = std::env::temp_dir().join(format!("pl-rec-notp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let orig = Path::new("Z:\\Missing\\Lecture 1.notp");
        let first = super::recovery_dest_in(orig, &dir);
        assert!(first.to_string_lossy().ends_with("Lecture 1.notp"));
        std::fs::write(&first, b"busy").unwrap();
        let second = super::recovery_dest_in(orig, &dir);
        assert!(second.to_string_lossy().ends_with("Lecture 1 (2).notp"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}


/* ── Analyze: render an area from note data ───────────────────────────── */

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderAreaArgs {
    /// Canvas objects in the area, as the editor holds them.
    pub objects: Vec<serde_json::Value>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Target resolution; 96 = one pixel per note unit. Default 175.
    pub dpi: Option<f64>,
    /// The note the area is in (stored in the map for later use).
    pub note_key: Option<String>,
    /// Draw with the browser engine only; fail instead of using the built-in renderer.
    pub engine_only: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AreaShotOut {
    pub path: String,
    /// Only for the first shot (the preview); empty for the rest.
    pub png_b64: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub px_w: u32,
    pub px_h: u32,
    pub overview: bool,
}

#[derive(Debug, Serialize)]
pub struct RenderAreaOut {
    pub shots: Vec<AreaShotOut>,
    /// JSON beside the PNGs: note area and, per image, pixel ↔ note mapping.
    pub map_path: Option<String>,
}

/// Width and height from a PNG's header.
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || !png.starts_with(b"\x89PNG") {
        return None;
    }
    let be = |i: usize| u32::from_be_bytes([png[i], png[i + 1], png[i + 2], png[i + 3]]);
    Some((be(16), be(20)))
}

fn render_area_sync(args: RenderAreaArgs) -> Result<RenderAreaOut, String> {
    let objects: Vec<note::CanvasObject> = args
        .objects
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect();
    let mut media = std::collections::HashMap::new();
    for obj in &objects {
        let key = match obj {
            note::CanvasObject::Image(o) => &o.media,
            note::CanvasObject::Pdf(o) => &o.media,
            _ => continue,
        };
        if !media.contains_key(key) {
            if let Ok(bytes) = media::read_all(key) {
                media.insert(key.clone(), bytes);
            }
        }
    }
    let k = args.dpi.unwrap_or(175.0).clamp(72.0, 400.0) / 96.0;
    let plan = export::plan_area_shots(args.x, args.y, args.w, args.h, k);
    let dir = state::cache_dir("chat");
    std::fs::create_dir_all(&dir).map_err(err_str)?;
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let stem = format!(
        "analyze-{}-{}",
        chrono::Utc::now().timestamp_millis(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let mut shots = Vec::new();
    // The page the PDF export prints draws each shot (math, ink and blending as on screen); the
    // built-in renderer takes over when there is no browser to do it.
    let mut headless = true;
    for (i, s) in plan.iter().enumerate() {
        let name = if plan.len() == 1 {
            format!("{stem}.png")
        } else if s.overview {
            format!("{stem}-overview.png")
        } else {
            format!("{stem}-tile{i}.png")
        };
        let path = dir.join(name);
        let drawn = if headless {
            match crate::render_export::try_render_area(&objects, s.x, s.y, s.w, s.h, s.k * 96.0, &path) {
                Ok(()) => std::fs::read(&path).ok().and_then(|png| png_size(&png).map(|(w, h)| (png, w, h))),
                Err(e) => {
                    eprintln!("area render: {e:#}; using the built-in renderer");
                    None
                }
            }
        } else {
            None
        };
        let (png, px_w, px_h) = match drawn {
            Some(d) => d,
            None => {
                if args.engine_only == Some(true) {
                    return Err("The page renderer is not available.".into());
                }
                headless = false;
                export::render_area_png(&objects, &media, s.x, s.y, s.w, s.h, s.k).map_err(err_str)?
            }
        };
        std::fs::write(&path, &png).map_err(err_str)?;
        shots.push(AreaShotOut {
            path: plain_path(&path),
            png_b64: if i == 0 { base64_encode(&png) } else { String::new() },
            x: s.x,
            y: s.y,
            w: s.w,
            h: s.h,
            px_w,
            px_h,
            overview: s.overview,
        });
    }
    let map = serde_json::json!({
        "version": 1,
        "note": args.note_key,
        "area": { "x": args.x, "y": args.y, "w": args.w, "h": args.h },
        "about": "Pixel (px, py) of a shot is note point (x + px * w / px_w, y + py * h / px_h).",
        "shots": shots.iter().map(|s| serde_json::json!({
            "file": Path::new(&s.path).file_name().map(|n| n.to_string_lossy().into_owned()),
            "x": s.x, "y": s.y, "w": s.w, "h": s.h,
            "px_w": s.px_w, "px_h": s.px_h, "overview": s.overview,
        })).collect::<Vec<_>>(),
    });
    let map_path = dir.join(format!("{stem}.map.json"));
    std::fs::write(&map_path, serde_json::to_vec_pretty(&map).map_err(err_str)?).map_err(err_str)?;
    Ok(RenderAreaOut { shots, map_path: Some(plain_path(&map_path)) })
}

/// Render a note area to PNG(s) from the note's objects instead of the screen.
#[tauri::command]
pub async fn render_note_area(args: RenderAreaArgs) -> Result<RenderAreaOut, String> {
    tauri::async_runtime::spawn_blocking(move || {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render_area_sync(args))) {
            Ok(r) => r,
            Err(_) => Err("Couldn't render this area.".into()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(all(test, target_os = "macos"))]
mod mac_tests {
    /// The detect scan covers the user's folders and iCloud Drive, never ~/Library itself.
    #[test]
    fn detect_roots_skip_library() {
        let home = crate::state::home_dir().unwrap();
        let roots = super::default_detect_roots();
        assert!(!roots.contains(&home), "the whole home folder would include ~/Library");
        assert!(roots.iter().all(|r| !r.starts_with(home.join("Library")) || r.ends_with("com~apple~CloudDocs")));
        for name in ["Desktop", "Documents", "Downloads"] {
            let dir = home.join(name);
            if dir.is_dir() {
                assert!(roots.contains(&dir), "{name} is scanned");
            }
        }
    }

    /// What Finder's Paste reads: one file URL per copied file, in order.
    #[test]
    fn copied_files_are_file_urls_finder_can_paste() {
        use objc2_app_kit::NSPasteboard;
        use objc2_foundation::NSString;
        let dir = std::env::temp_dir().join(format!("pl-pasteboard-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("Week 1.pdf");
        let b = dir.join("Übung ü.png");
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        let paths = vec![a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned()];
        // A private pasteboard: the user's clipboard is left alone.
        let board = NSPasteboard::pasteboardWithUniqueName();
        super::write_file_urls(&board, &paths).unwrap();
        let items = board.pasteboardItems().unwrap();
        assert_eq!(items.count(), 2);
        let kind = NSString::from_str("public.file-url");
        let got: Vec<String> = (0..items.count())
            .map(|i| items.objectAtIndex(i).stringForType(&kind).unwrap().to_string())
            .map(|u| url::Url::parse(&u).unwrap().to_file_path().unwrap().to_string_lossy().into_owned())
            .collect();
        // File URLs carry the decomposed Unicode form (Ü as U + ¨) that APFS hands back;
        // both spellings name the same file, so compare the files, not the strings.
        use std::os::unix::fs::MetadataExt;
        let ino = |p: &str| std::fs::metadata(p).map(|m| (m.dev(), m.ino())).unwrap();
        assert_eq!(got.len(), paths.len());
        for (g, p) in got.iter().zip(&paths) {
            assert_eq!(ino(g), ino(p), "{g} is not {p}");
        }
        board.clearContents();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_notes_go_to_documents() {
        let home = crate::state::home_dir().unwrap();
        assert_eq!(super::notes_folder(), home.join("Documents/Paperlike"));
    }
}
