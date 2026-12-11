//! Search — specs/search.md

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::atomic;
use crate::note;
use crate::state::{AppPaths, HomeItem};

/// One page of a lecture PDF shown in a note.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfPageText {
    pub key: String,
    pub page: u32,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NoteIndexEntry {
    pub mtime: u64,
    pub title: String,
    pub text: String,
    /// Text of the PDF pages the note shows. Filled from the PDF text cache.
    #[serde(default)]
    pub pdf: Vec<PdfPageText>,
    /// Every PDF of the note was read. When false, search looks again once the cache has grown.
    #[serde(default)]
    pub pdf_done: bool,
    #[serde(default)]
    pub pdf_gen: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NotebookIndex {
    pub notes: HashMap<String, NoteIndexEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub note_path: String,
    pub note_title: String,
    pub notebook_name: String,
    pub notebook_path: Option<String>,
    pub snippet: String,
    pub score: u32,
    /// The hit is on a lecture PDF page: which PDF (media key) and page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_page: Option<u32>,
}

fn path_key(path: &str) -> String {
    let mut h = Sha256::new();
    h.update(path.as_bytes());
    crate::atomic::hex(&h.finalize())[..16].to_string()
}

fn file_mtime(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The text of the PDF pages a note shows. `extract` reads PDFs that are not in the text cache yet
/// (skipping notes that show more than `max_pages` of one PDF); without it only the cache is used.
fn pdf_pages_for(path: &Path, extract: bool, max_pages: usize) -> (Vec<PdfPageText>, bool) {
    use crate::note::CanvasObject;
    let Ok(doc) = note::load_note_document(path) else { return (Vec::new(), true) };
    let mut want: Vec<(String, Vec<u32>)> = Vec::new();
    for o in &doc.canvas.objects {
        if let CanvasObject::Pdf(p) = o {
            match want.iter_mut().find(|(k, _)| *k == p.media) {
                Some((_, pages)) => pages.extend(p.pages.iter().copied()),
                None => want.push((p.media.clone(), p.pages.clone())),
            }
        }
    }
    if want.is_empty() {
        return (Vec::new(), true);
    }
    let _ = crate::media::index_note(path);
    let mut out = Vec::new();
    let mut complete = true;
    for (key, mut pages) in want {
        pages.sort_unstable();
        pages.dedup();
        let texts = if extract && pages.len() <= max_pages {
            match crate::media::read_all(&key) {
                Ok(bytes) => crate::pdftext::page_texts(&key, &bytes),
                Err(_) => continue,
            }
        } else {
            match crate::pdftext::cached(&key) {
                Some(t) => t,
                None => {
                    complete = false;
                    continue;
                }
            }
        };
        for n in pages {
            if let Some(t) = texts.get(&n).filter(|t| !t.is_empty()) {
                out.push(PdfPageText { key: key.clone(), page: n, text: t.clone() });
            }
        }
    }
    (out, complete)
}

pub fn ensure_index_for_notebook(paths: &AppPaths, notebook_path: &Path) -> Result<NotebookIndex> {
    ensure_index(paths, notebook_path, false, 0)
}

/// Brings a notebook's index up to date. With `extract`, lecture PDFs are read too.
pub fn ensure_index(paths: &AppPaths, notebook_path: &Path, extract: bool, max_pages: usize) -> Result<NotebookIndex> {
    let gen = crate::pdftext::GENERATION.load(std::sync::atomic::Ordering::Relaxed);
    let key = path_key(&notebook_path.to_string_lossy());
    let index_path = paths.index.join(format!("{key}.json"));
    let mut idx: NotebookIndex = if index_path.exists() {
        atomic::read_to_string(&index_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    } else {
        NotebookIndex::default()
    };

    let mut seen = std::collections::HashSet::new();
    // Written back only when something changed: a search runs this on every keystroke.
    let mut changed = !index_path.exists();
    if notebook_path.is_dir() {
        for entry in fs::read_dir(notebook_path)? {
            let entry = entry?;
            let p = entry.path();
            if !note::is_note_path(&p) || crate::state::is_scratch(&p) {
                continue;
            }
            let fname = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            seen.insert(fname.clone());
            let mt = file_mtime(&p);
            let stale = idx
                .notes
                .get(&fname)
                .map(|e| e.mtime != mt || (!e.pdf_done && (extract || e.pdf_gen != gen)))
                .unwrap_or(true);
            if stale {
                changed = true;
                let (pdf, pdf_done) = pdf_pages_for(&p, extract, max_pages);
                let title = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let text = note::load_note_document(&p)
                    .map(|doc| {
                        note::NoteFile {
                            doc,
                            media: Default::default(),
                        }
                        .plain_text()
                    })
                    .unwrap_or_default();
                idx.notes.insert(
                    fname,
                    NoteIndexEntry {
                        mtime: mt,
                        title,
                        text,
                        pdf,
                        pdf_done,
                        pdf_gen: gen,
                    },
                );
            }
        }
    } else if note::is_note_path(notebook_path) {
        if crate::state::is_scratch(notebook_path) {
            return Ok(idx);
        }
        // standalone
        let fname = notebook_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        seen.insert(fname.clone());
        let mt = file_mtime(notebook_path);
        let fresh = idx
            .notes
            .get(&fname)
            .is_some_and(|e| e.mtime == mt && (e.pdf_done || (!extract && e.pdf_gen == gen)));
        if fresh {
            idx.notes.retain(|k, _| seen.contains(k));
            return Ok(idx);
        }
        changed = true;
        let title = notebook_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let text = note::load_note_document(notebook_path)
            .map(|doc| {
                note::NoteFile {
                    doc,
                    media: Default::default(),
                }
                .plain_text()
            })
            .unwrap_or_default();
        let (pdf, pdf_done) = pdf_pages_for(notebook_path, extract, max_pages);
        idx.notes.insert(
            fname,
            NoteIndexEntry {
                mtime: mt,
                title,
                text,
                pdf,
                pdf_done,
                pdf_gen: gen,
            },
        );
    }

    let before = idx.notes.len();
    idx.notes.retain(|k, _| seen.contains(k));
    if changed || idx.notes.len() != before {
        let json = serde_json::to_string(&idx)?;
        atomic::atomic_write_string(&index_path, &json, false)?;
    }
    Ok(idx)
}

/// Case-insensitive search that returns byte offsets into `text` (not a lowercased copy).
fn find_ignore_case(text: &str, term: &str) -> Option<(usize, usize)> {
    let term_lower = term.to_lowercase();
    let n = term_lower.chars().count();
    if n == 0 {
        return None;
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for i in 0..chars.len() {
        let slice: String = chars[i..].iter().take(n).map(|(_, c)| *c).collect();
        if slice.to_lowercase() == term_lower {
            let start = chars[i].0;
            let end = chars.get(i + n).map(|(b, _)| *b).unwrap_or(text.len());
            return Some((start, end));
        }
    }
    None
}

fn snippet_around(text: &str, term: &str) -> String {
    match find_ignore_case(text, term) {
        None => text.chars().take(80).collect(),
        Some((m0, m1)) => {
            let chars: Vec<(usize, char)> = text.char_indices().collect();
            let i0 = chars.iter().position(|(b, _)| *b == m0).unwrap_or(0);
            let i1 = chars
                .iter()
                .position(|(b, _)| *b == m1)
                .unwrap_or(chars.len());
            let from = i0.saturating_sub(40);
            let to = (i1 + 40).min(chars.len());
            let start = chars.get(from).map(|(b, _)| *b).unwrap_or(0);
            let end = chars.get(to).map(|(b, _)| *b).unwrap_or(text.len());
            let mut s = String::new();
            if from > 0 {
                s.push('…');
            }
            s.push_str(&text[start..end]);
            if to < chars.len() {
                s.push('…');
            }
            s
        }
    }
}

pub fn global_search(paths: &AppPaths, home: &[HomeItem], query: &str) -> Result<Vec<SearchHit>> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    let mut hits = Vec::new();

    let mut targets: Vec<(String, Option<String>, String)> = Vec::new(); // path, notebook_path?, name
    for it in home {
        match it {
            HomeItem::Notebook { path } => {
                let name = Path::new(path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                targets.push((path.clone(), Some(path.clone()), name));
            }
            HomeItem::Note { path } => {
                let name = Path::new(path)
                    .file_stem()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                targets.push((path.clone(), None, name));
            }
            HomeItem::Group { items, .. } => {
                for g in items {
                    match g {
                        HomeItem::Notebook { path } => {
                            let name = Path::new(path)
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default();
                            targets.push((path.clone(), Some(path.clone()), name));
                        }
                        HomeItem::Note { path } => {
                            let name = Path::new(path)
                                .file_stem()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default();
                            targets.push((path.clone(), None, name));
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    for (path, nb_path, nb_name) in targets {
        let p = Path::new(&path);
        let idx = ensure_index_for_notebook(paths, p)?;
        for (fname, entry) in idx.notes {
            let pdf_all: String = entry.pdf.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ");
            let hay = format!("{} {} {}", entry.title, entry.text, pdf_all).to_lowercase();
            if terms.iter().all(|t| hay.contains(t)) {
                // A page of a lecture PDF that holds every word, when the note's own text does not.
                let own = format!("{} {}", entry.title, entry.text).to_lowercase();
                let on_pdf = if terms.iter().all(|t| own.contains(t)) {
                    None
                } else {
                    entry.pdf.iter().find(|p| {
                        let t = p.text.to_lowercase();
                        terms.iter().all(|w| own.contains(w) || t.contains(w))
                    })
                };
                let mut score = 0u32;
                for t in &terms {
                    if entry.title.to_lowercase().contains(t) {
                        score += 10;
                    }
                    score += entry.text.to_lowercase().matches(t).count() as u32;
                    score += (pdf_all.to_lowercase().matches(t).count() as u32).min(20);
                }
                let note_path = if p.is_dir() {
                    p.join(&fname).to_string_lossy().to_string()
                } else {
                    path.clone()
                };
                hits.push(SearchHit {
                    note_path,
                    note_title: entry.title,
                    notebook_name: nb_name.clone(),
                    notebook_path: nb_path.clone(),
                    snippet: match on_pdf {
                        Some(p) => format!("Lecture PDF, page {}: {}", p.page, snippet_around(&p.text, terms[0])),
                        None => snippet_around(&entry.text, terms[0]),
                    },
                    score,
                    pdf_key: on_pdf.map(|p| p.key.clone()),
                    pdf_page: on_pdf.map(|p| p.page),
                });
            }
        }
    }

    hits.sort_by_key(|h| std::cmp::Reverse(h.score));
    Ok(hits)
}

static INDEXING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Reads the lecture PDFs of every notebook on Home into the text cache and the search index, in
/// the background: smaller PDFs first, the big ones after. One run at a time.
pub fn index_pdfs_in_background(app: tauri::AppHandle, home: Vec<HomeItem>) {
    use std::sync::atomic::Ordering;
    use tauri::Emitter;
    // At most one run in five minutes: a search can ask for one on every keystroke.
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|p| p.into_inner());
        if last.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(300)) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }
    if INDEXING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        // Clears the flag even if the run panics, so a later search can start another.
        struct Done;
        impl Drop for Done {
            fn drop(&mut self) {
                INDEXING.store(false, Ordering::Release);
            }
        }
        let _done = Done;
        let paths = AppPaths::resolve();
        let mut targets: Vec<String> = Vec::new();
        fn collect(items: &[HomeItem], out: &mut Vec<String>) {
            for it in items {
                match it {
                    HomeItem::Notebook { path } | HomeItem::Note { path } => out.push(path.clone()),
                    HomeItem::Group { items, .. } => collect(items, out),
                }
            }
        }
        collect(&home, &mut targets);
        let total = targets.len() * 2;
        let mut done = 0;
        let _ = app.emit("pdf-index", serde_json::json!({ "state": "running", "done": 0, "total": total }));
        for max_pages in [100usize, usize::MAX] {
            for t in &targets {
                let _ = ensure_index(&paths, Path::new(t), true, max_pages);
                done += 1;
                let _ = app.emit("pdf-index", serde_json::json!({ "state": "running", "done": done, "total": total }));
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        let _ = app.emit("pdf-index", serde_json::json!({ "state": "done", "done": total, "total": total }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unchanged_notebook_leaves_its_index_alone() {
        let root = std::env::temp_dir().join(format!("pl-search-quiet-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let nb = root.join("Notes");
        fs::create_dir_all(&nb).unwrap();
        let mut file = note::NoteFile::new_empty();
        note::save_note(&nb.join("A.note"), &mut file).unwrap();
        let paths = AppPaths {
            root: root.clone(),
            settings: root.join("s.json"),
            home: root.join("h.json"),
            ignored: root.join("i.json"),
            ui_state: root.join("u.json"),
            icons: root.join("icons"),
            recovery: root.join("rec"),
            backups: root.join("bak"),
            index: root.join("index"),
        };
        fs::create_dir_all(&paths.index).unwrap();
        ensure_index_for_notebook(&paths, &nb).unwrap();
        let file_of = |p: &Path| fs::read_dir(p).unwrap().flatten().next().unwrap().path();
        let index_file = file_of(&paths.index);
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        fs::File::options().write(true).open(&index_file).unwrap().set_modified(old).unwrap();
        ensure_index_for_notebook(&paths, &nb).unwrap();
        assert_eq!(fs::metadata(&index_file).unwrap().modified().unwrap(), old, "rewritten although nothing changed");
        // A new note is picked up and written.
        note::save_note(&nb.join("B.note"), &mut note::NoteFile::new_empty()).unwrap();
        assert_eq!(ensure_index_for_notebook(&paths, &nb).unwrap().notes.len(), 2);
        assert_ne!(fs::metadata(&index_file).unwrap().modified().unwrap(), old);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_word_only_on_a_lecture_slide_finds_the_note() {
        let root = std::env::temp_dir().join(format!("pl-search-{}", std::process::id()));
        let nb = root.join("Statics");
        fs::create_dir_all(&nb).unwrap();
        fs::write(nb.join(".notebook_data"), r#"{"format":"paperlike-notebook","version":1}"#).unwrap();
        let bytes = crate::pdftext::tests::pdf_with_pages(&["Introduction", "Ritter cut through bars", "Summary"]);
        let key = crate::media::key_for(&bytes, "pdf");
        let mut file = note::NoteFile::new_empty();
        let pdf: note::PdfObject = serde_json::from_value(serde_json::json!({
            "id": "p1", "x": 0.0, "y": 0.0, "z": 1, "media": key, "pages": [2, 3],
            "aspects": [1.4, 1.4], "layout": "stack", "pageWidth": 600.0, "gap": 14.0
        }))
        .unwrap();
        file.doc.canvas.objects.push(note::CanvasObject::Pdf(pdf));
        file.media.insert(key.clone(), bytes);
        let path = nb.join("Week 5.note");
        note::save_note(&path, &mut file).unwrap();

        let paths = AppPaths {
            root: root.clone(),
            settings: root.join("s.json"),
            home: root.join("h.json"),
            ignored: root.join("i.json"),
            ui_state: root.join("u.json"),
            icons: root.join("icons"),
            recovery: root.join("rec"),
            backups: root.join("bak"),
            index: root.join("index"),
        };
        fs::create_dir_all(&paths.index).unwrap();
        let home = vec![HomeItem::Notebook { path: nb.to_string_lossy().to_string() }];
        // Before the PDFs are read nothing is found; after the background pass the page is.
        assert!(global_search(&paths, &home, "ritter").unwrap().is_empty());
        ensure_index(&paths, &nb, true, 100).unwrap();
        let hits = global_search(&paths, &home, "ritter").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].pdf_page, Some(2));
        assert_eq!(hits[0].pdf_key.as_deref(), Some(key.as_str()));
        assert!(hits[0].snippet.contains("page 2"));
        // A page the note does not show is not searched ("Introduction" is page 1).
        assert!(global_search(&paths, &home, "introduction").unwrap().is_empty());
        let _ = fs::remove_file(crate::state::cache_dir("pdftext").join(format!("{}.json", &key[6..22])));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn snippet_around_em_space_does_not_panic() {
        let em = "\u{2003}";
        let text = format!("hello{em}world{em}and{em}more{em}text");
        for i in 0..text.len() {
            if !text.is_char_boundary(i) {
                continue;
            }
            let _ = snippet_around(&text, "world");
            let _ = snippet_around(&text[i..], "hello");
        }
        let s = snippet_around(&text, "world");
        assert!(s.contains("world"), "{s}");
        assert!(!s.contains('\u{FFFD}'));
    }

    #[test]
    fn snippet_around_hungarian_and_tab_em_space() {
        let text = "Első\u{2003}bekezdés — második";
        let s = snippet_around(text, "bekezdés");
        assert!(s.to_lowercase().contains("bekezd"));
    }
}
