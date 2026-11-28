//! The text of an embedded lecture PDF, page by page, cached by content key. It is what the
//! Markdown export (and so Gemini Notebook and Claude) reads in place of the slides, and what
//! search looks through.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// More than this on one page is cut: a page of slide text is short, a scanned book is not.
const PAGE_CHARS: usize = 4000;

fn cache_file(key: &str) -> Option<PathBuf> {
    // `media/<16 hex>.pdf`: the key is the content hash, so a cached file is never stale.
    let id = key.strip_prefix("media/")?.split('.').next()?;
    if id.len() != 16 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(crate::state::cache_dir("pdftext").join(format!("{id}.json")))
}

fn tidy(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&line);
        if out.chars().count() >= PAGE_CHARS {
            return out.chars().take(PAGE_CHARS).collect();
        }
    }
    out
}

fn extract(bytes: &[u8]) -> BTreeMap<u32, String> {
    let work = || -> BTreeMap<u32, String> {
        let Ok(doc) = lopdf::Document::load_mem(bytes) else { return BTreeMap::new() };
        let mut pages = BTreeMap::new();
        for n in doc.get_pages().keys() {
            let text = doc.extract_text(&[*n]).map(|t| tidy(&t)).unwrap_or_default();
            pages.insert(*n, text);
        }
        pages
    };
    // A damaged font table must cost one PDF's text, not the export.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_default()
}

/// Bumped whenever a PDF's text is added to the cache, so search knows to look again.
pub static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The cached text of `key`, if it was read before. Never parses a PDF.
pub fn cached(key: &str) -> Option<BTreeMap<u32, String>> {
    let f = cache_file(key)?;
    serde_json::from_slice(&std::fs::read(f).ok()?).ok()
}

/// Page number (from 1) → text. A PDF with no text layer (a scan) gives empty strings, and that
/// is cached too, so it is not parsed again.
pub fn page_texts(key: &str, bytes: &[u8]) -> BTreeMap<u32, String> {
    let file = cache_file(key);
    if let Some(f) = &file {
        if let Some(hit) = std::fs::read(f).ok().and_then(|b| serde_json::from_slice::<BTreeMap<u32, String>>(&b).ok()) {
            return hit;
        }
    }
    let pages = extract(bytes);
    if let Some(f) = file {
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if std::fs::write(f, serde_json::to_vec(&pages).unwrap_or_default()).is_ok() {
            GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    pages
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use lopdf::{dictionary, Document, Object, Stream};

    /// A PDF with one page per string, each drawn in Helvetica.
    pub(crate) fn pdf_with_pages(texts: &[&str]) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
        let resources = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
        let mut kids = Vec::new();
        for t in texts {
            let content = format!("BT /F1 18 Tf 40 700 Td ({t}) Tj ET");
            let c = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
            let page = doc.add_object(dictionary! {
                "Type" => "Page", "Parent" => pages_id, "Contents" => c,
                "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            });
            kids.push(Object::Reference(page));
        }
        let count = kids.len() as i64;
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count, "Resources" => resources }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn reads_the_text_of_each_page_and_tidies_it() {
        let pdf = pdf_with_pages(&["Free body diagram", "Method of sections"]);
        let got = extract(&pdf);
        assert_eq!(got.len(), 2);
        assert!(got[&1].contains("Free body diagram"), "{:?}", got);
        assert!(got[&2].contains("Method of sections"));
        assert_eq!(tidy("  a   b \n\n  c \r\n"), "a b\nc");
    }

    #[test]
    fn a_file_that_is_not_a_pdf_gives_no_text_and_no_crash() {
        assert!(extract(b"not a pdf at all").is_empty());
    }

    #[test]
    fn the_second_read_comes_from_the_cache() {
        let pdf = pdf_with_pages(&["Cached page"]);
        let key = format!("media/{:016x}.pdf", std::process::id() as u64 * 7919 + 13);
        let first = page_texts(&key, &pdf);
        assert!(first[&1].contains("Cached page"));
        // The cache answers without looking at the bytes.
        let second = page_texts(&key, b"");
        assert_eq!(first, second);
        if let Some(f) = cache_file(&key) {
            let _ = std::fs::remove_file(f);
        }
    }
}
