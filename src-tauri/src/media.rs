//! Media store: every picture, PDF and file the open notes use, by content key.
//!
//! A key is `media/<16 hex of sha256>.<ext>`, the name the file has inside a `.note`.
//! Bytes stay on disk: in a note (read straight from the ZIP, where media is stored
//! uncompressed) or, until the next save, staged in `%LOCALAPPDATA%\Paperlike\cache\media`.
//! The editor holds keys and loads bytes over the `plmedia` protocol (`serve`).

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::{CompressionMethod, ZipArchive};

/// What the editor needs to know about a file without its bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaInfo {
    pub mime: String,
    pub size: u64,
}

/// Where one entry's bytes sit inside a note file.
#[derive(Debug, Clone)]
struct Entry {
    /// Name inside the ZIP (equals the key, except in notes from before keys were hashes).
    name: String,
    /// Start of the raw data, when the entry is stored uncompressed.
    offset: Option<u64>,
    size: u64,
}

struct NoteIndex {
    stamp: Stamp,
    /// By key.
    entries: HashMap<String, Entry>,
}

/// Length and modified time: when either changes, the note was rewritten and offsets moved.
type Stamp = (u64, Option<SystemTime>);

#[derive(Default)]
struct Store {
    notes: HashMap<PathBuf, NoteIndex>,
    infos: HashMap<String, MediaInfo>,
}

static STORE: LazyLock<Mutex<Store>> = LazyLock::new(Default::default);

fn store() -> std::sync::MutexGuard<'static, Store> {
    STORE.lock().unwrap_or_else(|p| p.into_inner())
}

/// Where the bytes of a key are right now.
enum Located {
    Zip { note: PathBuf, entry: Entry },
    Staged(PathBuf),
}

/// `media/<16 hex>.<ext>`: a name this store can trust as a content key.
pub fn is_key(name: &str) -> bool {
    let Some(file) = name.strip_prefix("media/") else { return false };
    let Some((hash, ext)) = file.split_once('.') else { return false };
    hash.len() == 16
        && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && (1..=8).contains(&ext.len())
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The key for `bytes` with extension `ext` (no dot).
pub fn key_for(bytes: &[u8], ext: &str) -> String {
    crate::note::media_hash_name(bytes, &clean_ext(ext))
}

fn clean_ext(ext: &str) -> String {
    let e: String = ext.trim_start_matches('.').chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
    if e.is_empty() { "bin".into() } else { e.to_ascii_lowercase() }
}

fn ext_of(key: &str) -> &str {
    key.rsplit_once('.').map(|(_, e)| e).unwrap_or("")
}

fn staged_path(key: &str) -> PathBuf {
    crate::state::cache_dir("media").join(key.trim_start_matches("media/"))
}

fn stamp_of(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

/// The content type, from the first bytes for pictures (a pasted ".png" can be a WebP).
fn mime_of(ext: &str, head: &[u8]) -> String {
    let sniffed = if head.starts_with(b"GIF8") {
        Some("image/gif")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("image/webp")
    } else if head.starts_with(b"\x89PNG") {
        Some("image/png")
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if head.starts_with(b"BM") && matches!(ext, "bmp" | "png" | "jpg" | "jpeg") {
        Some("image/bmp")
    } else {
        None
    };
    if let Some(m) = sniffed {
        return m.into();
    }
    match ext {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" | "opus" => "audio/ogg",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "mp4" => "video/mp4",
        "txt" | "md" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
    .into()
}

/// Reads the media entries of a note: where each one's bytes start, its size and type.
/// Names from before keys were content hashes are hashed once; `renames` maps them to keys.
pub struct Indexed {
    pub media: HashMap<String, MediaInfo>,
    pub renames: HashMap<String, String>,
}

pub fn index_note(path: &Path) -> Result<Indexed> {
    let stamp = stamp_of(path).with_context(|| format!("read {}", path.display()))?;
    let file = File::open(path).with_context(|| format!("read {}", path.display()))?;
    let mut zip = ZipArchive::new(BufReader::new(file)).context("not a valid .note ZIP")?;
    let mut entries = HashMap::new();
    let mut media = HashMap::new();
    let mut renames = HashMap::new();
    for i in 0..zip.len() {
        let (name, offset, size) = {
            let e = zip.by_index_raw(i)?;
            let name = e.name()?.into_owned();
            if !name.starts_with("media/") || name.ends_with('/') || name.contains("..") {
                continue;
            }
            let plain = e.compression() == CompressionMethod::Stored && e.compressed_size() == e.size();
            (name, e.data_start().filter(|_| plain), e.size())
        };
        let entry = Entry { name: name.clone(), offset, size };
        let ext = ext_of(&name).to_ascii_lowercase();
        let (key, head) = if is_key(&name) {
            (name.clone(), read_entry_head(path, &mut zip, &entry)?)
        } else {
            let mut bytes = Vec::new();
            zip.by_name(&name)?.read_to_end(&mut bytes)?;
            let key = key_for(&bytes, &ext);
            renames.insert(name.clone(), key.clone());
            let head = bytes[..bytes.len().min(16)].to_vec();
            (key, head)
        };
        media.insert(key.clone(), MediaInfo { mime: mime_of(&ext, &head), size });
        entries.insert(key, entry);
    }
    let mut s = store();
    for (k, info) in &media {
        s.infos.insert(k.clone(), info.clone());
    }
    s.notes.insert(path.to_path_buf(), NoteIndex { stamp, entries });
    Ok(Indexed { media, renames })
}

/// First 16 bytes of an entry, for the type sniff (pictures only; other files go by extension).
fn read_entry_head<R: Read + Seek>(path: &Path, zip: &mut ZipArchive<R>, e: &Entry) -> Result<Vec<u8>> {
    if !matches!(ext_of(&e.name), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp") {
        return Ok(Vec::new());
    }
    let mut head = vec![0u8; e.size.min(16) as usize];
    match e.offset {
        Some(off) => {
            let mut f = File::open(path)?;
            f.seek(SeekFrom::Start(off))?;
            f.read_exact(&mut head)?;
        }
        None => zip.by_name(&e.name)?.read_exact(&mut head)?,
    }
    Ok(head)
}

/// After a note was saved: its offsets changed.
pub fn reindex(path: &Path) {
    let _ = index_note(path);
}

/// Where `key`'s bytes are: a note that has it (re-read when it changed since), or staging.
fn resolve(key: &str) -> Option<Located> {
    if !is_key(key) {
        return None;
    }
    // Notes that list the key; one rewritten since it was read is read again first.
    let candidates: Vec<(PathBuf, bool)> = {
        let s = store();
        s.notes
            .iter()
            .filter(|(_, n)| n.entries.contains_key(key))
            .map(|(p, n)| (p.clone(), stamp_of(p) == Some(n.stamp)))
            .collect()
    };
    for (note, fresh) in candidates {
        if !fresh && index_note(&note).is_err() {
            store().notes.remove(&note);
            continue;
        }
        if let Some(entry) = store().notes.get(&note).and_then(|n| n.entries.get(key).cloned()) {
            return Some(Located::Zip { note, entry });
        }
    }
    let staged = staged_path(key);
    staged.is_file().then_some(Located::Staged(staged))
}

/// True when `key`'s bytes can be read.
pub fn exists(key: &str) -> bool {
    resolve(key).is_some()
}

/// Type and size of `key`, or None when its bytes are gone.
pub fn info(key: &str) -> Option<MediaInfo> {
    if let Some(i) = store().infos.get(key).cloned() {
        return Some(i);
    }
    let size = match resolve(key)? {
        Located::Zip { entry, .. } => entry.size,
        Located::Staged(p) => fs::metadata(p).ok()?.len(),
    };
    let head = read_range(key, 0, size.min(16).saturating_sub(1)).unwrap_or_default();
    let info = MediaInfo { mime: mime_of(ext_of(key), &head), size };
    store().infos.insert(key.to_string(), info.clone());
    Some(info)
}

/// Bytes `start..=end` of `key` (clamped to its size).
pub fn read_range(key: &str, start: u64, end: u64) -> Result<Vec<u8>> {
    let loc = resolve(key).with_context(|| format!("media-missing: {key}"))?;
    let (path, base, size) = match &loc {
        Located::Zip { note, entry } => match entry.offset {
            Some(off) => (note.clone(), off, entry.size),
            None => {
                // A compressed entry (older notes): inflate, then slice.
                let all = inflate(note, &entry.name)?;
                let end = end.min(all.len() as u64 - 1);
                return Ok(if start > end { Vec::new() } else { all[start as usize..=end as usize].to_vec() });
            }
        },
        Located::Staged(p) => (p.clone(), 0, fs::metadata(p)?.len()),
    };
    if size == 0 || start >= size {
        return Ok(Vec::new());
    }
    let end = end.min(size - 1);
    let mut f = File::open(&path)?;
    f.seek(SeekFrom::Start(base + start))?;
    let mut buf = vec![0u8; (end - start + 1) as usize];
    f.read_exact(&mut buf)?;
    Ok(buf)
}

fn inflate(note: &Path, name: &str) -> Result<Vec<u8>> {
    let mut zip = ZipArchive::new(BufReader::new(File::open(note)?))?;
    let mut out = Vec::new();
    zip.by_name(name)?.read_to_end(&mut out)?;
    Ok(out)
}

/// Copies `key`'s bytes to `out` without holding the whole file in memory.
pub fn copy_to_writer<W: std::io::Write>(key: &str, out: &mut W) -> Result<()> {
    let loc = resolve(key).with_context(|| format!("media-missing: {key}"))?;
    match loc {
        Located::Zip { note, entry } => match entry.offset {
            Some(off) => {
                let mut f = File::open(&note)?;
                f.seek(SeekFrom::Start(off))?;
                std::io::copy(&mut f.take(entry.size), out)?;
            }
            None => {
                let mut zip = ZipArchive::new(BufReader::new(File::open(&note)?))?;
                let mut entry = zip.by_name(&entry.name)?;
                std::io::copy(&mut entry, out)?;
            }
        },
        Located::Staged(p) => {
            let mut f = File::open(&p)?;
            std::io::copy(&mut f, out)?;
        }
    }
    Ok(())
}

/// All of `key`'s bytes.
pub fn read_all(key: &str) -> Result<Vec<u8>> {
    read_range(key, 0, u64::MAX)
}

/// Where a save copies `key` from.
pub enum CopyFrom {
    /// Raw-copy this entry (by its name inside the ZIP) from that note.
    Zip { note: PathBuf, name: String },
    /// Stream this file, stored uncompressed.
    File(PathBuf),
}

pub fn copy_source(key: &str) -> Option<CopyFrom> {
    match resolve(key)? {
        Located::Zip { note, entry } => Some(CopyFrom::Zip { note, name: entry.name }),
        Located::Staged(p) => Some(CopyFrom::File(p)),
    }
}

/// Keeps `bytes` under their key until a note saves them. Already known: nothing is written.
pub fn put_bytes(bytes: &[u8], ext: &str) -> Result<(String, MediaInfo)> {
    let ext = clean_ext(ext);
    let key = key_for(bytes, &ext);
    if !exists(&key) {
        let dest = staged_path(&key);
        fs::create_dir_all(dest.parent().unwrap_or(Path::new(".")))?;
        crate::atomic::atomic_write(&dest, bytes, false)?;
    }
    let info = MediaInfo { mime: mime_of(&ext, &bytes[..bytes.len().min(16)]), size: bytes.len() as u64 };
    store().infos.insert(key.clone(), info.clone());
    Ok((key, info))
}

/// Brings a file from disk into the store (read in pieces, never whole in memory).
pub fn import_path(path: &Path) -> Result<(String, MediaInfo)> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    import_path_as(path, ext)
}

/// Brings a file from disk into the store under `ext` (read in pieces, never whole in memory).
pub fn import_path_as(path: &Path, ext: &str) -> Result<(String, MediaInfo)> {
    let meta = fs::metadata(path).with_context(|| format!("read {}", path.display()))?;
    if !meta.is_file() {
        bail!("not a file");
    }
    let ext = clean_ext(ext);
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut head = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if head.len() < 16 {
            head.extend_from_slice(&buf[..n.min(16 - head.len())]);
        }
        hasher.update(&buf[..n]);
    }
    let hex = crate::atomic::hex(&hasher.finalize());
    let key = format!("media/{}.{ext}", &hex[..16]);
    if !exists(&key) {
        let dest = staged_path(&key);
        fs::create_dir_all(dest.parent().unwrap_or(Path::new(".")))?;
        let tmp = dest.with_extension(format!("{ext}.tmp"));
        fs::copy(path, &tmp)?;
        fs::rename(&tmp, &dest)?;
    }
    let info = MediaInfo { mime: mime_of(&ext, &head), size: meta.len() };
    store().infos.insert(key.clone(), info.clone());
    Ok((key, info))
}

/// Removes staged files older than `days`, except the keys in `keep` (unsaved recovery copies).
pub fn prune_staged(days: u64, keep: &std::collections::HashSet<String>) {
    let dir = crate::state::cache_dir("media");
    let Ok(entries) = fs::read_dir(&dir) else { return };
    let limit = std::time::Duration::from_secs(days * 86_400);
    for e in entries.flatten() {
        let key = format!("media/{}", e.file_name().to_string_lossy());
        let old = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|a| a > limit);
        if old && !keep.contains(&key) {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// A protocol answer: status, headers and body.
pub struct Served {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

/// Answers `plmedia` requests: `/<16 hex>.<ext>`, whole or one byte range.
pub fn serve(path: &str, preflight: bool, range: Option<&str>) -> Served {
    let mut headers: Vec<(&'static str, String)> = vec![
        ("Access-Control-Allow-Origin", "*".into()),
        ("Access-Control-Expose-Headers", "Content-Range, Accept-Ranges, Content-Length".into()),
    ];
    if preflight {
        headers.push(("Access-Control-Allow-Headers", "Range".into()));
        headers.push(("Access-Control-Allow-Methods", "GET, OPTIONS".into()));
        return Served { status: 204, headers, body: Vec::new() };
    }
    let key = format!("media/{}", path.trim_start_matches('/'));
    let Some(info) = info(&key) else {
        return Served { status: 404, headers, body: Vec::new() };
    };
    headers.push(("Content-Type", info.mime.clone()));
    headers.push(("Accept-Ranges", "bytes".into()));
    headers.push(("Cache-Control", "public, max-age=31536000, immutable".into()));
    let size = info.size;
    let (status, start, end) = match range.map(|r| parse_range(r, size)) {
        None => (200, 0, size.saturating_sub(1)),
        Some(Some((s, e))) => (206, s, e),
        Some(None) => {
            headers.push(("Content-Range", format!("bytes */{size}")));
            return Served { status: 416, headers, body: Vec::new() };
        }
    };
    let body = if size == 0 { Ok(Vec::new()) } else { read_range(&key, start, end) };
    match body {
        Ok(body) => {
            if status == 206 {
                headers.push(("Content-Range", format!("bytes {start}-{end}/{size}")));
            }
            headers.push(("Content-Length", body.len().to_string()));
            Served { status, headers, body }
        }
        Err(_) => Served { status: 404, headers, body: Vec::new() },
    }
}

/// One `bytes=` range, as inclusive offsets inside `size`; None when it can't be satisfied.
fn parse_range(header: &str, size: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || size == 0 {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        if n == 0 {
            return None;
        }
        (size.saturating_sub(n), size - 1)
    } else {
        let s: u64 = a.parse().ok()?;
        let e = if b.is_empty() { size - 1 } else { b.parse::<u64>().ok()?.min(size - 1) };
        (s, e)
    };
    (start <= end && start < size).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::{CanvasObject, NoteFile};

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pl-media-{tag}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn image(id: &str, media: &str) -> CanvasObject {
        serde_json::from_value(serde_json::json!({
            "id": id, "type": "image", "x": 0, "y": 0, "z": 1, "media": media, "width": 10, "height": 10
        }))
        .unwrap()
    }

    /// A note with one PNG-looking picture and one PDF-ish file, saved the usual way.
    fn note_with(dir: &Path, names: &[(&str, &[u8])]) -> PathBuf {
        let path = dir.join("n.note");
        let mut note = NoteFile::new_empty();
        for (i, (name, bytes)) in names.iter().enumerate() {
            note.doc.canvas.objects.push(image(&format!("i_{i:08}"), name));
            note.media.insert(name.to_string(), bytes.to_vec());
        }
        crate::note::save_note(&path, &mut note).unwrap();
        path
    }

    #[test]
    fn keys_are_recognised() {
        assert!(is_key("media/0123456789abcdef.png"));
        assert!(!is_key("media/0123456789ABCDEF.png"));
        assert!(!is_key("media/m_1234.png"));
        assert!(!is_key("media/0123456789abcdef"));
        assert!(!is_key("other/0123456789abcdef.png"));
    }

    #[test]
    fn indexes_a_note_and_reads_ranges() {
        let dir = temp_dir("index");
        let png = b"\x89PNG\r\n\x1a\n-picture-bytes".to_vec();
        let pdf = b"%PDF-1.7 some pdf bytes here".to_vec();
        let (kp, kd) = (key_for(&png, "png"), key_for(&pdf, "pdf"));
        let path = note_with(&dir, &[(&kp, &png), (&kd, &pdf)]);

        let idx = index_note(&path).unwrap();
        assert!(idx.renames.is_empty());
        assert_eq!(idx.media[&kp], MediaInfo { mime: "image/png".into(), size: png.len() as u64 });
        assert_eq!(idx.media[&kd].mime, "application/pdf");
        assert_eq!(read_all(&kd).unwrap(), pdf);
        assert_eq!(read_range(&kd, 5, 7).unwrap(), b"1.7");
        assert_eq!(read_range(&kd, 20, 999).unwrap(), &pdf[20..]);
        assert!(read_range(&kd, 999, 1000).unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn older_names_become_keys() {
        let dir = temp_dir("legacy");
        let gif = b"GIF89a-animated".to_vec();
        let path = note_with(&dir, &[("media/m_1a2b3c4d.png", &gif)]);
        let idx = index_note(&path).unwrap();
        let key = key_for(&gif, "png");
        assert_eq!(idx.renames.get("media/m_1a2b3c4d.png"), Some(&key));
        // Sniffed, not trusted from the extension.
        assert_eq!(idx.media[&key].mime, "image/gif");
        assert_eq!(read_all(&key).unwrap(), gif);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_rewritten_note_is_read_again() {
        let dir = temp_dir("rewrite");
        let a = b"first-bytes".to_vec();
        let ka = key_for(&a, "bin");
        let path = note_with(&dir, &[(&ka, &a)]);
        index_note(&path).unwrap();
        // Same note, more media in front: the old offset would now be wrong.
        let b = b"a-longer-second-file-that-moves-things".to_vec();
        let kb = key_for(&b, "aaa");
        std::thread::sleep(std::time::Duration::from_millis(20));
        let mut note = NoteFile::new_empty();
        note.doc.canvas.objects.push(image("i_00000001", &kb));
        note.doc.canvas.objects.push(image("i_00000002", &ka));
        note.media.insert(kb.clone(), b.clone());
        note.media.insert(ka.clone(), a.clone());
        crate::note::save_note(&path, &mut note).unwrap();
        assert_eq!(read_all(&ka).unwrap(), a);
        assert_eq!(read_all(&kb).unwrap(), b);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn put_stages_once_and_serves() {
        let bytes = format!("staged {}", uuid::Uuid::new_v4()).into_bytes();
        let (key, info) = put_bytes(&bytes, "TXT").unwrap();
        assert!(key.ends_with(".txt") && info.size == bytes.len() as u64);
        let (again, _) = put_bytes(&bytes, "txt").unwrap();
        assert_eq!(key, again);
        assert_eq!(read_all(&key).unwrap(), bytes);

        let path = key.trim_start_matches("media");
        let whole = serve(path, false, None);
        assert_eq!((whole.status, whole.body.clone()), (200, bytes.clone()));
        let part = serve(path, false, Some("bytes=0-5"));
        assert_eq!((part.status, part.body.as_slice()), (206, &bytes[..6]));
        assert!(part.headers.iter().any(|(k, v)| *k == "Content-Range" && v == &format!("bytes 0-5/{}", bytes.len())));
        let tail = serve(path, false, Some("bytes=-3"));
        assert_eq!(tail.body, &bytes[bytes.len() - 3..]);
        assert_eq!(serve(path, false, Some("bytes=9999-")).status, 416);
        assert_eq!(serve("/0000000000000000.txt", false, None).status, 404);
        assert_eq!(serve(path, true, None).status, 204);
        let _ = fs::remove_file(staged_path(&key));
    }

    #[test]
    fn ranges_parse() {
        assert_eq!(parse_range("bytes=0-9", 100), Some((0, 9)));
        assert_eq!(parse_range("bytes=90-", 100), Some((90, 99)));
        assert_eq!(parse_range("bytes=-10", 100), Some((90, 99)));
        assert_eq!(parse_range("bytes=50-500", 100), Some((50, 99)));
        assert_eq!(parse_range("bytes=100-", 100), None);
        assert_eq!(parse_range("bytes=0-1,4-5", 100), None);
        assert_eq!(parse_range("items=0-1", 100), None);
    }

    #[test]
    fn import_path_as_uses_given_ext_and_streams_copy() {
        let dir = temp_dir("import-as");
        let src = dir.join("chunk-0.bin");
        let bytes = b"%PDF-1.7\nhello-stream".to_vec();
        fs::write(&src, &bytes).unwrap();
        let (key, info) = import_path_as(&src, "pdf").unwrap();
        assert!(key.ends_with(".pdf"));
        assert_eq!(info.size, bytes.len() as u64);
        assert_eq!(info.mime, "application/pdf");
        let mut out = Vec::new();
        copy_to_writer(&key, &mut out).unwrap();
        assert_eq!(out, bytes);
        let _ = fs::remove_file(staged_path(&key));
        let _ = fs::remove_dir_all(&dir);
    }
}
