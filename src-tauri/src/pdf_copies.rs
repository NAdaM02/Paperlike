//! PDF copies of notes inside the synced repository (`_PDF/<same path as the note>.pdf`), so a note
//! can be read on a phone or on GitHub with nothing installed. Written when a changed note closes,
//! with the same renderer as Export; off unless Settings → Files turns it on.

use crate::export::{self, ExportOptions};
use crate::note;
use crate::state;
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FOLDER: &str = "_PDF";
const STATE_FILE: &str = ".paperlike-pdf.json";

/// `_PDF/<note path inside the repo>` with a `.pdf` ending. None for a note outside the repo.
pub(crate) fn copy_path(repo: &Path, note: &Path) -> Option<(PathBuf, String)> {
    let rel = note.strip_prefix(repo).ok()?;
    let key = rel.to_string_lossy().replace('\\', "/");
    Some((repo.join(FOLDER).join(rel).with_extension("pdf"), key))
}

fn read_state(repo: &Path) -> BTreeMap<String, String> {
    std::fs::read(repo.join(FOLDER).join(STATE_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write_state(repo: &Path, m: &BTreeMap<String, String>) {
    let dir = repo.join(FOLDER);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(STATE_FILE), serde_json::to_vec_pretty(m).unwrap_or_default());
}

fn file_hash(path: &Path) -> Option<String> {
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

/// The note without its PDF objects: the page's own writing and drawing, a few hundred KB.
fn without_slides(note: &Path) -> Result<PathBuf> {
    let mut doc = note::load_note_document(note)?;
    doc.canvas.objects.retain(|o| !matches!(o, note::CanvasObject::Pdf(_)));
    let mut file = note::NoteFile { doc, media: Default::default() };
    let dir = state::cache_dir("pdfcopy");
    std::fs::create_dir_all(&dir)?;
    let name = note.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "note.note".into());
    let tmp = dir.join(format!("{}-{name}", std::process::id()));
    note::save_note(&tmp, &mut file)?;
    Ok(tmp)
}

/// Brings the PDF copy of `note` up to date, or removes it when the note is gone. A copy whose
/// source note is unchanged (same content hash and same slides setting) is left alone.
pub fn update(repo: &Path, note: &Path, with_slides: bool) -> Result<()> {
    let Some((out, key)) = copy_path(repo, note) else { return Ok(()) };
    let mut st = read_state(repo);
    if !note.exists() {
        if out.exists() {
            let _ = std::fs::remove_file(&out);
        }
        if st.remove(&key).is_some() {
            write_state(repo, &st);
        }
        return Ok(());
    }
    let stamp = format!("{}{}", file_hash(note).context("read note")?, if with_slides { "+slides" } else { "" });
    if st.get(&key) == Some(&stamp) && out.exists() {
        return Ok(());
    }
    let source = if with_slides { note.to_path_buf() } else { without_slides(note)? };
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = out.with_extension("pdf.part");
    let title = note.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let opts = ExportOptions { format: "pdf".into(), page_numbers: true, title_header: None, export_date: false, geometry_block: false };
    let made = crate::render_export::try_export(&[(source.clone(), title.clone(), None)], &part, &opts).or_else(|_| {
        let f = note::load_note(&source)?;
        export::export_note(&f, &title, &part, &opts)
    });
    if source != note {
        let _ = std::fs::remove_file(&source);
    }
    if let Err(e) = made {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, &out)?;
    st.insert(key, stamp);
    write_state(repo, &st);
    Ok(())
}

/// A note was renamed or deleted: its old copy goes. (The renamed note gets a new one when it next closes.)
pub fn forget(repo: &Path, note: &Path) {
    let _ = update(repo, note, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn the_copy_sits_under_pdf_with_the_notes_own_path() {
        let repo = Path::new(r"C:\Users\me\TUM");
        let note = Path::new(r"C:\Users\me\TUM\Exercises\Mechanics\Week 5.note");
        let (out, key) = copy_path(repo, note).unwrap();
        assert_eq!(out, Path::new(r"C:\Users\me\TUM\_PDF\Exercises\Mechanics\Week 5.pdf"));
        assert_eq!(key, "Exercises/Mechanics/Week 5.note");
        assert!(copy_path(repo, Path::new(r"C:\Elsewhere\x.note")).is_none());
    }

    #[test]
    fn a_note_without_its_slides_is_small_and_a_removed_note_removes_its_copy() {
        let repo = std::env::temp_dir().join(format!("pl-pdfcopy-{}", std::process::id()));
        let nb = repo.join("Statics");
        std::fs::create_dir_all(&nb).unwrap();
        let bytes = vec![7u8; 2_000_000];
        let key = crate::media::key_for(&bytes, "pdf");
        let mut file = note::NoteFile::new_empty();
        let pdf: note::PdfObject = serde_json::from_value(serde_json::json!({
            "id": "p1", "x": 0.0, "y": 0.0, "z": 1, "media": key, "pages": [1],
            "aspects": [1.4], "layout": "stack", "pageWidth": 600.0, "gap": 14.0
        }))
        .unwrap();
        file.doc.canvas.objects.push(note::CanvasObject::Pdf(pdf));
        file.media.insert(key, bytes);
        let path = nb.join("Week 5.note");
        note::save_note(&path, &mut file).unwrap();
        let slim = without_slides(&path).unwrap();
        assert!(std::fs::metadata(&slim).unwrap().len() < 100_000, "the slides are left out");
        assert!(note::load_note_document(&slim).unwrap().canvas.objects.is_empty());
        let _ = std::fs::remove_file(slim);

        // A stale state entry and copy go when the note is gone.
        let (out, k) = copy_path(&repo, &path).unwrap();
        std::fs::create_dir_all(out.parent().unwrap()).unwrap();
        std::fs::write(&out, b"%PDF-old").unwrap();
        write_state(&repo, &BTreeMap::from([(k.clone(), "abc".to_string())]));
        std::fs::remove_file(&path).unwrap();
        update(&repo, &path, false).unwrap();
        assert!(!out.exists());
        assert!(read_state(&repo).get(&k).is_none());
        let _ = std::fs::remove_dir_all(repo);
    }
}
