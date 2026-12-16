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
    let (key, info) = media::import_path(p).map_err(|_| "file-unreadable".to_string())?;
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
    let ext = request.headers().get("x-ext").and_then(|v| v.to_str().ok()).unwrap_or("bin").to_string();
    let bytes = bytes.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (key, info) = media::put_bytes(&bytes, &ext).map_err(|e| e.to_string())?;
        Ok(Imported { key, mime: info.mime, size: info.size, name: String::new() })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A picture on the Windows clipboard, stored as PNG. For pastes the webview misses:
/// focus on a button (no paste event) or an app that only offers PNG/DIB formats.
#[tauri::command]
pub async fn clipboard_image() -> Result<Option<Imported>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let Some(png) = read_clipboard_png() else { return Ok(None) };
        let (key, info) = media::put_bytes(&png, "png").map_err(|e| e.to_string())?;
        Ok(Some(Imported { key, mime: info.mime, size: info.size, name: String::new() }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(windows)]
fn read_clipboard_png() -> Option<Vec<u8>> {
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::Foundation::HGLOBAL;
    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    unsafe {
        let png_fmt = RegisterClipboardFormatW(windows::core::w!("PNG"));
        let fmt = [png_fmt, CF_DIBV5, CF_DIB].into_iter().find(|&f| f != 0 && IsClipboardFormatAvailable(f).is_ok())?;
        let mut opened = false;
        for _ in 0..10 {
            if OpenClipboard(None).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !opened {
            return None;
        }
        let bytes = (|| {
            let h = GetClipboardData(fmt).ok()?;
            let g = HGLOBAL(h.0);
            let ptr = GlobalLock(g) as *const u8;
            if ptr.is_null() {
                return None;
            }
            let data = std::slice::from_raw_parts(ptr, GlobalSize(g)).to_vec();
            let _ = GlobalUnlock(g);
            Some(data)
        })();
        let _ = CloseClipboard();
        let bytes = bytes?;
        if fmt == png_fmt {
            return Some(bytes);
        }
        dib_to_png(&bytes)
    }
}

/// macOS: the webview's own paste data covers pictures, so there is no system clipboard read here.
#[cfg(not(windows))]
fn read_clipboard_png() -> Option<Vec<u8>> {
    None
}

/// A clipboard DIB (BITMAPINFOHEADER or V5, then pixels) as a PNG file.
#[cfg(any(windows, test))]
fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let u32_at = |i: usize| u32::from_le_bytes(dib[i..i + 4].try_into().unwrap());
    let header = u32_at(0) as usize;
    let bit_count = u16::from_le_bytes([dib[14], dib[15]]);
    let compression = u32_at(16);
    let mut colors = u32_at(32) as usize;
    if colors == 0 && bit_count <= 8 {
        colors = 1 << bit_count;
    }
    // BI_BITFIELDS with a plain 40-byte header keeps its three masks after it.
    let masks = if compression == 3 && header == 40 { 12 } else { 0 };
    let offset = 14 + header + masks + colors * 4;
    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&((14 + dib.len()) as u32).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&(offset as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    let img = image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp).ok()?;
    // 32-bit DIBs from most apps leave alpha at zero: treat that as opaque.
    let img = match img {
        image::DynamicImage::ImageRgba8(mut rgba) if rgba.pixels().all(|p| p[3] == 0) => {
            rgba.pixels_mut().for_each(|p| p[3] = 255);
            image::DynamicImage::ImageRgba8(rgba)
        }
        other => other,
    };
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// Writes the embedded copy to disk (once per content) and returns its path.
#[cfg(test)]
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

/// Streams an embedded file to a temp copy (once per content key) and returns its path.
fn write_media_copy(root: &Path, name: &str, key: &str) -> Result<PathBuf, String> {
    let info = media::info(key).ok_or_else(|| "file-open-failed".to_string())?;
    let tag = if media::is_key(key) {
        key.trim_start_matches("media/").split('.').next().unwrap_or("file").to_string()
    } else {
        let hash = crate::atomic::hex(&Sha256::digest(key.as_bytes()));
        hash[..16].to_string()
    };
    let dir = root.join(tag);
    std::fs::create_dir_all(&dir).map_err(|_| "file-open-failed".to_string())?;
    let file = dir.join(safe_name(name));
    let same = std::fs::metadata(&file).map(|m| m.is_file() && m.len() == info.size).unwrap_or(false);
    if !same {
        let written = crate::atomic::atomic_write_with(&file, false, |w| media::copy_to_writer(key, w));
        if written.is_err() && !file.exists() {
            return Err("file-open-failed".into());
        }
    }
    Ok(file)
}

fn open(name: &str, key: &str) -> Result<Opened, String> {
    let file = write_media_copy(&open_root(), name, key)?;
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
        crate::atomic::atomic_write_with(Path::new(&dest), false, |w| media::copy_to_writer(&key, w))
            .map_err(|_| "file-save-failed".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// `name` in `dir`, or `name (2)`, `name (3)`, … when that is taken: nothing is overwritten.
fn free_name(dir: &Path, name: &str) -> std::path::PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let p = Path::new(name);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| name.to_string());
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..10_000).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|c| !c.exists()).unwrap_or(first)
}

/// Saves a stored file (a Moodle download) into the user's Downloads folder under its own name,
/// and returns where it went.
#[tauri::command]
pub async fn media_save_to_downloads(app: tauri::AppHandle, key: String, name: String) -> Result<String, String> {
    use tauri::Manager;
    let dir = app.path().download_dir().map_err(|_| "Couldn't find your Downloads folder.".to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        std::fs::create_dir_all(&dir).map_err(|_| "Couldn't open your Downloads folder.".to_string())?;
        let dest = free_name(&dir, &safe_name(&name));
        crate::atomic::atomic_write_with(&dest, false, |w| media::copy_to_writer(&key, w))
            .map_err(|_| format!("Couldn't save {name} to Downloads."))?;
        Ok(dest.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_name_gets_a_number() {
        let dir = std::env::temp_dir().join(format!("pl-free-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(free_name(&dir, "Week 5.pdf"), dir.join("Week 5.pdf"));
        std::fs::write(dir.join("Week 5.pdf"), b"x").unwrap();
        std::fs::write(dir.join("Week 5 (2).pdf"), b"x").unwrap();
        assert_eq!(free_name(&dir, "Week 5.pdf"), dir.join("Week 5 (3).pdf"));
        std::fs::write(dir.join("README"), b"x").unwrap();
        assert_eq!(free_name(&dir, "README"), dir.join("README (2)"));
        let _ = std::fs::remove_dir_all(dir);
    }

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

    #[test]
    fn streams_media_copy_and_reuses_existing() {
        let root = std::env::temp_dir().join(format!("pl-stream-copy-{}", uuid::Uuid::new_v4()));
        let bytes = format!("streamed attachment {}", uuid::Uuid::new_v4()).into_bytes();
        let (key, _) = media::put_bytes(&bytes, "bin").unwrap();
        let a = write_media_copy(&root, "big.bin", &key).unwrap();
        let b = write_media_copy(&root, "big.bin", &key).unwrap();
        assert_eq!(a, b);
        assert_eq!(std::fs::read(&a).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod clipboard_tests {
    #[test]
    fn dib_becomes_png() {
        let img = image::RgbImage::from_fn(3, 2, |x, y| image::Rgb([x as u8 * 80, y as u8 * 120, 7]));
        let mut bmp = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img).write_to(&mut bmp, image::ImageFormat::Bmp).unwrap();
        let png = super::dib_to_png(&bmp.into_inner()[14..]).unwrap();
        let back = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap().to_rgb8();
        assert_eq!((back.width(), back.height()), (3, 2));
        assert_eq!(back.get_pixel(2, 1).0, [160, 120, 7]);
    }
}
