//! Files entering and leaving notes: pictures, PDFs and file chips (specs/editor.md §2.6).
//!
//! They enter the media store (media.rs) by path or as raw bytes and are named by
//! content key. Opening a file chip writes a copy to a temp folder and hands it to the
//! system; that folder is emptied the next time the app starts.

use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::media;

/// Largest file a note embeds.
pub const MAX_FILE: u64 = 100 * 1024 * 1024;

/// File types that would run code when opened. These are shown in Explorer instead.
#[cfg(windows)]
const RUNNABLE: &[&str] = &[
    "exe", "msi", "msix", "appx", "bat", "cmd", "com", "scr", "pif", "ps1", "psm1", "vbs", "vbe", "js",
    "jse", "wsf", "wsh", "hta", "lnk", "url", "reg", "cpl", "msc", "jar", "inf", "application", "gadget",
];

/// File types that would run code when opened. These are shown in Finder instead.
/// The second group is macOS: Terminal runs `.command`/`.tool`/`.terminal` on open, Script
/// Editor and Automator run their documents, Python Launcher runs `.py`, and the location
/// files open whatever they point at.
#[cfg(not(windows))]
const RUNNABLE: &[&str] = &[
    "exe", "msi", "msix", "appx", "bat", "cmd", "com", "scr", "pif", "ps1", "psm1", "vbs", "vbe", "js",
    "jse", "wsf", "wsh", "hta", "lnk", "url", "reg", "cpl", "msc", "jar", "inf", "application", "gadget",
    "command", "tool", "terminal", "sh", "bash", "zsh", "csh", "tcsh", "ksh", "py", "pyw", "pl", "rb",
    "app", "pkg", "mpkg", "scpt", "scptd", "applescript", "workflow", "action", "prefpane", "saver",
    "webloc", "inetloc", "fileloc",
];

#[derive(Debug, Serialize)]
pub struct Opened {
    /// "opened" in its default app, or "shown" in Explorer (a program or script).
    pub how: String,
}

fn open_root() -> PathBuf {
    std::env::temp_dir().join("Paperlike open files")
}

/// Removes the copies earlier sessions opened. Files still open elsewhere stay.
pub fn clean_open_copies() {
    std::thread::spawn(|| {
        let root = open_root();
        if root.is_dir() {
            let _ = std::fs::remove_dir_all(&root);
        }
    });
}

/// A file name Windows accepts, kept close to the original.
fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut out: String = base
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
        .collect();
    out = out.trim().trim_end_matches(['.', ' ']).to_string();
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4);
    if out.is_empty() || reserved {
        out = format!("file {out}").trim().to_string();
    }
    if out.chars().count() > 120 {
        let ext = Path::new(&out).extension().map(|e| e.to_string_lossy().into_owned());
        let keep: String = out.chars().take(100).collect();
        out = match ext {
            Some(e) if e.len() <= 12 => format!("{}.{e}", keep.trim_end()),
            _ => keep,
        };
    }
    out
}

fn ext_of(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// A file brought into the media store: its key, and what the editor shows for it.
#[derive(Debug, Serialize)]
pub struct Imported {
    pub key: String,
    pub mime: String,
    pub size: u64,
    pub name: String,
}

fn import(path: &str) -> Result<Imported, String> {
    let p = Path::new(path);
    let meta = std::fs::metadata(p).map_err(|_| "file-missing".to_string())?;
    if meta.is_dir() {
        return Err("file-folder".into());
    }
    if meta.len() > MAX_FILE {
        return Err("file-too-large".into());
    }
    let (key, info) = media::import_path(p, MAX_FILE).map_err(|_| "file-unreadable".to_string())?;
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    Ok(Imported { key, mime: info.mime, size: info.size, name })
}

/// A file the user dropped or picked, for embedding: staged by content key, never read
/// into the editor.
#[tauri::command]
pub async fn media_import(path: String) -> Result<Imported, String> {
    tauri::async_runtime::spawn_blocking(move || import(&path))
        .await
        .map_err(|e| e.to_string())?
}

/// Bytes the editor made (a pasted picture, joined PDF pages), sent raw with their
/// extension in the `x-ext` header.
#[tauri::command]
pub async fn media_put(request: tauri::ipc::Request<'_>) -> Result<Imported, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("expected bytes".into());
    };
    if bytes.len() as u64 > MAX_FILE {
        return Err("file-too-large".into());
    }
    let ext = request.headers().get("x-ext").and_then(|v| v.to_str().ok()).unwrap_or("bin").to_string();
    let bytes = bytes.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (key, info) = media::put_bytes(&bytes, &ext).map_err(|e| e.to_string())?;
        Ok(Imported { key, mime: info.mime, size: info.size, name: String::new() })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Writes the embedded copy to disk (once per content) and returns its path.
fn write_copy(root: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let hash = crate::atomic::hex(&Sha256::digest(bytes));
    let dir = root.join(&hash[..16]);
    std::fs::create_dir_all(&dir).map_err(|_| "file-open-failed".to_string())?;
    let file = dir.join(safe_name(name));
    let same = std::fs::read(&file).map(|b| b == bytes).unwrap_or(false);
    if !same && std::fs::write(&file, bytes).is_err() && !file.exists() {
        return Err("file-open-failed".into());
    }
    Ok(file)
}

fn open(name: &str, key: &str) -> Result<Opened, String> {
    let bytes = media::read_all(key).map_err(|_| "file-open-failed".to_string())?;
    let file = write_copy(&open_root(), name, &bytes)?;
    let runnable = RUNNABLE.contains(&ext_of(name).as_str());
    #[cfg(windows)]
    {
        let mut cmd = Command::new("explorer");
        if runnable {
            cmd.arg(format!("/select,{}", file.display()));
        } else {
            cmd.arg(&file);
        }
        cmd.spawn().map_err(|_| "file-open-failed".to_string())?;
    }
    #[cfg(not(windows))]
    crate::commands::finder_open(&file, runnable).map_err(|_| "file-open-failed".to_string())?;
    Ok(Opened { how: if runnable { "shown".into() } else { "opened".into() } })
}

/// Opens an embedded file in its default app.
#[tauri::command]
pub async fn media_open(key: String, name: String) -> Result<Opened, String> {
    tauri::async_runtime::spawn_blocking(move || open(&name, &key))
        .await
        .map_err(|e| e.to_string())?
}

/// Save as: writes an embedded file where the user chose.
#[tauri::command]
pub async fn media_save_as(key: String, dest: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = media::read_all(&key).map_err(|_| "file-save-failed".to_string())?;
        crate::atomic::atomic_write(Path::new(&dest), &bytes, false).map_err(|_| "file-save-failed".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_windows_accepts() {
        assert_eq!(safe_name("Lab report.docx"), "Lab report.docx");
        assert_eq!(safe_name("a:b?.txt"), "a_b_.txt");
        assert_eq!(safe_name("con.txt"), "file con.txt");
        assert_eq!(safe_name("..\\..\\evil.bat"), "evil.bat");
        assert_eq!(safe_name("trail. "), "trail");
        let long = format!("{}.xlsx", "x".repeat(200));
        assert!(safe_name(&long).ends_with(".xlsx") && safe_name(&long).chars().count() <= 106);
    }

    #[test]
    fn copies_once_per_content() {
        let root = std::env::temp_dir().join(format!("pl-attach-test-{}", std::process::id()));
        let a = write_copy(&root, "notes.txt", b"hello").unwrap();
        let b = write_copy(&root, "notes.txt", b"hello").unwrap();
        let c = write_copy(&root, "notes.txt", b"other").unwrap();
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(std::fs::read(&c).unwrap(), b"other");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn runnable_types_are_not_run() {
        assert!(RUNNABLE.contains(&ext_of("setup.EXE").as_str()));
        assert!(!RUNNABLE.contains(&ext_of("thesis.docx").as_str()));
    }
}
