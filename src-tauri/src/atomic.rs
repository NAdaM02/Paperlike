use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

/// Atomic write: write to a sibling `.tmp`, then replace the target.
/// When `keep_bak` is true, the previous file (if any) is copied to
/// `%APPDATA%\Paperlike\backups\` — never left beside notes in the notebook folder.
pub fn atomic_write(path: &Path, data: &[u8], keep_bak: bool) -> Result<()> {
    atomic_write_with(path, keep_bak, |w| Ok(w.write_all(data)?))
}

/// `atomic_write` for content written in pieces: `write` fills the sibling `.tmp`,
/// which then replaces the target. A failed `write` leaves the target untouched.
pub fn atomic_write_with(
    path: &Path,
    keep_bak: bool,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
) -> Result<()> {
    atomic_write_verified(path, keep_bak, write, |_| Ok(()))
}

/// Like `atomic_write_with`, and `verify` looks at the finished temp file before it replaces
/// the target. A failed `verify` leaves the target untouched.
pub fn atomic_write_verified(
    path: &Path,
    keep_bak: bool,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
    verify: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    clean_old_temps(path);
    let tmp = sibling_tmp(path);

    let written = (|| -> Result<()> {
        let f = File::create(&tmp).with_context(|| format!("create temp {}", tmp.display()))?;
        let mut w = BufWriter::new(f);
        write(&mut w)?;
        w.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        verify(&tmp)
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }

    if keep_bak && path.exists() {
        // The backup is a safety net, not a gate: a save is never refused because it could not be made.
        if let Err(e) = write_backup(path) {
            eprintln!("backup of {} skipped: {e:#}", path.display());
        }
        // Remove legacy beside-the-note backups from older builds.
        let legacy = path.with_file_name(format!(
            "{}.bak",
            path.file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default()
        ));
        let _ = fs::remove_file(legacy);
    }

    // `rename` replaces an existing destination on Windows; deleting first
    // leaves a crash window where the file is gone entirely. A sync tool, a virus
    // scanner or a media read can hold the file for a moment: try a few times.
    let mut tries = 0;
    loop {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) if tries < 5 && matches!(e.raw_os_error(), Some(5 | 32)) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(e).with_context(|| format!("replace {}", path.display()));
            }
        }
    }
}

pub fn atomic_write_string(path: &Path, s: &str, keep_bak: bool) -> Result<()> {
    atomic_write(path, s.as_bytes(), keep_bak)
}

/// Path of the rotating backup for `original` under AppData (may not exist yet).
pub fn bak_path_for(original: &Path) -> Result<PathBuf> {
    let dir = backups_dir()?;
    let key = path_key(original);
    let fname = original
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());
    // Sanitize path separators that shouldn't appear in a single file name.
    let safe = fname.replace(['/', '\\', ':'], "_");
    Ok(dir.join(format!("{key}_{safe}.bak")))
}

fn backups_dir() -> Result<PathBuf> {
    let dir = appdata_root().join("Paperlike").join("backups");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn appdata_root() -> PathBuf {
    if let Ok(p) = std::env::var("APPDATA") {
        return PathBuf::from(p);
    }
    PathBuf::from(".")
}

fn path_key(path: &Path) -> String {
    let canonical = path
        .canonicalize()
        .unwrap_or_else(|_| path.to_path_buf());
    // Normalize for stable keys across slash styles.
    let s = canonical.to_string_lossy().to_lowercase().replace('/', "\\");
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    hex(&h.finalize())[..16].to_string()
}

/// Lowercase hex of a digest.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// Temp files a crash left beside `path` (`<name>.<pid>-<n>.tmp`, older than an hour) are removed.
fn clean_old_temps(path: &Path) {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().map(|n| n.to_string_lossy().to_string())) else { return };
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let f = e.file_name().to_string_lossy().to_string();
        if f.starts_with(&format!("{name}.")) && f.ends_with(".tmp") {
            let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() > 3600);
            if old {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

/// Copies `path` to its backup under AppData. The copy keeps the source's attributes, so the backup
/// of a hidden file (`.notebook_data`) is hidden too, and Windows will not copy over a hidden file:
/// the old backup is removed first.
fn write_backup(path: &Path) -> Result<()> {
    let bak = bak_path_for(path)?;
    if bak.exists() {
        fs::remove_file(&bak).with_context(|| format!("replace the old backup {}", bak.display()))?;
    }
    fs::copy(path, &bak).with_context(|| format!("backup {} → {}", path.display(), bak.display()))?;
    Ok(())
}

/// A temp name no other save shares: two writers on one `<name>.tmp` overwrite each other's
/// bytes and leave a zip that looks fine and holds damaged entries.
fn sibling_tmp(path: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());
    path.with_file_name(format!("{name}.{}-{}.tmp", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)))
}

pub fn read_to_string(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut s = String::new();
    f.read_to_string(&mut s)?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `.notebook_data` is a hidden file, so its backup is hidden too, and Windows will not copy over a
    /// hidden file: the second save of a notebook used to fail with "backup … →".
    #[cfg(windows)]
    #[test]
    fn a_hidden_file_can_be_saved_again_and_its_backup_is_replaced() {
        let dir = std::env::temp_dir().join(format!("ow_hidden_bak_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(".notebook_data");
        std::fs::write(&path, b"one").unwrap();
        let hide = |p: &Path| {
            let _ = std::process::Command::new("attrib").arg("+H").arg(p).output();
        };
        hide(&path);
        atomic_write(&path, b"two", true).unwrap();
        let bak = bak_path_for(&path).unwrap();
        hide(&bak);
        // A hidden old backup is in the way, and the save still works and replaces it.
        atomic_write(&path, b"three", true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"three");
        assert_eq!(std::fs::read(&bak).unwrap(), b"two");
        let _ = std::process::Command::new("attrib").arg("-H").arg(&bak).output();
        let _ = std::fs::remove_file(&bak);
        let _ = std::process::Command::new("attrib").arg("-H").arg(&path).output();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bak_lives_under_appdata_not_beside_note() {
        let dir = std::env::temp_dir().join(format!("ow_bak_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let note = dir.join("Hello.note");
        fs::write(&note, b"v1").unwrap();
        atomic_write(&note, b"v2", true).unwrap();

        assert_eq!(fs::read(&note).unwrap(), b"v2");
        assert!(!dir.join("Hello.note.bak").exists(), "no sibling .bak");
        let bak = bak_path_for(&note).unwrap();
        assert!(bak.exists(), "appdata bak missing: {}", bak.display());
        assert!(bak.to_string_lossy().contains("backups"));
        assert_eq!(fs::read(&bak).unwrap(), b"v1");

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_file(&bak);
    }
}
