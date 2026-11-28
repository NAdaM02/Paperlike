//! Vector lecture pages for headless export (render_export.rs).
//!
//! Chrome prints the note with the PDF pages left transparent. This puts each source page
//! under that printed page as a Form XObject, so slides stay sharp, small and selectable
//! instead of being a bitmap. Anything printed on top (ink, text, masks) covers the slide as
//! it does on screen. Pages cannot be placed under other objects: PDFs go below everything
//! in a note, which is where the editor puts them.

use std::collections::{BTreeMap, HashMap};

use anyhow::{bail, Context, Result};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use serde::Deserialize;

/// CSS px (96 per inch) to PDF points (72 per inch).
const PT: f64 = 0.75;

/// One source page to place on one printed page. Positions are CSS px from the sheet's top left.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stamp {
    pub sheet: usize,
    pub key: String,
    pub page: u32,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// The sheet's content area; a page is cut off at its edge, like the editor's frame.
    pub clip: [f64; 4],
}

/// `chrome_pdf` with every stamp placed under its sheet's content. `read` gives a source file's bytes.
pub fn apply(chrome_pdf: &[u8], stamps: &[Stamp], read: impl Fn(&str) -> Result<Vec<u8>>) -> Result<Vec<u8>> {
    let mut doc = Document::load_mem(chrome_pdf).context("read the printed PDF")?;
    let sheets = doc.get_pages();
    let mut sources: HashMap<String, BTreeMap<u32, ObjectId>> = HashMap::new();
    let mut forms: HashMap<(String, u32), (ObjectId, f64, f64)> = HashMap::new();

    let mut by_sheet: BTreeMap<usize, Vec<&Stamp>> = BTreeMap::new();
    for s in stamps {
        by_sheet.entry(s.sheet).or_default().push(s);
    }
    for (sheet, list) in by_sheet {
        let page_id = *sheets.get(&(sheet as u32 + 1)).with_context(|| format!("no printed page {}", sheet + 1))?;
        let page_h = box_of(&doc, page_id)?.3;
        let mut ops = String::new();
        for (n, s) in list.iter().enumerate() {
            let key = (s.key.clone(), s.page);
            let (form, dw, dh) = match forms.get(&key) {
                Some(f) => *f,
                None => {
                    if !sources.contains_key(&s.key) {
                        let pages = merge_source(&mut doc, &read(&s.key)?)?;
                        sources.insert(s.key.clone(), pages);
                    }
                    let src_page = *sources[&s.key].get(&s.page).with_context(|| format!("{} has no page {}", s.key, s.page))?;
                    let built = build_form(&mut doc, src_page)?;
                    forms.insert(key, built);
                    built
                }
            };
            let (x, w, h) = (s.x * PT, s.w * PT, s.h * PT);
            let y = page_h - s.y * PT - h;
            let [cx, cy, cw, ch] = s.clip;
            let name = format!("PLS{n}");
            ops.push_str(&format!(
                "q\n{:.3} {:.3} {:.3} {:.3} re W n\n{:.5} 0 0 {:.5} {:.3} {:.3} cm\n/{name} Do\nQ\n",
                cx * PT,
                page_h - (cy + ch) * PT,
                cw * PT,
                ch * PT,
                w / dw,
                h / dh,
                x,
                y,
            ));
            doc.add_xobject(page_id, name, form).map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        // Prepended, so the printed page draws over it.
        let stamp_stream = doc.add_object(Stream::new(Dictionary::new(), ops.into_bytes()));
        let page = doc.get_dictionary_mut(page_id).map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut contents = vec![Object::Reference(stamp_stream)];
        match page.get(b"Contents") {
            Ok(Object::Array(a)) => contents.extend(a.iter().cloned()),
            Ok(other) => contents.push(other.clone()),
            Err(_) => {}
        }
        page.set("Contents", Object::Array(contents));
    }
    doc.prune_objects();
    let mut out = Vec::new();
    doc.save_to(&mut out).context("write the PDF")?;
    Ok(out)
}

/// Adds the source file's objects to `doc` and returns its pages (1-based) by their new ids.
fn merge_source(doc: &mut Document, bytes: &[u8]) -> Result<BTreeMap<u32, ObjectId>> {
    let mut src = Document::load_mem(bytes).context("read a lecture PDF")?;
    if src.is_encrypted() {
        bail!("a lecture PDF is encrypted");
    }
    let pages = src.get_pages();
    if pages.is_empty() {
        bail!("a lecture PDF has no pages");
    }
    // Every object moves up by the same amount, so ids never clash and a page keeps its place.
    // (lopdf's own renumbering reorders page objects and put a deck's last page in the wrong spot.)
    let top = doc.objects.keys().map(|k| k.0).max().unwrap_or(0).max(doc.max_id);
    for obj in src.objects.values_mut() {
        shift_refs(obj, top);
    }
    let moved: BTreeMap<ObjectId, Object> = std::mem::take(&mut src.objects).into_iter().map(|((n, g), o)| ((n + top, g), o)).collect();
    doc.max_id = moved.keys().map(|k| k.0).max().unwrap_or(top).max(top);
    doc.objects.extend(moved);
    Ok(pages.into_iter().map(|(n, (id, g))| (n, (id + top, g))).collect())
}

fn shift_refs(obj: &mut Object, by: u32) {
    match obj {
        Object::Reference((n, _)) => *n += by,
        Object::Array(items) => items.iter_mut().for_each(|o| shift_refs(o, by)),
        Object::Dictionary(d) => d.iter_mut().for_each(|(_, o)| shift_refs(o, by)),
        Object::Stream(s) => s.dict.iter_mut().for_each(|(_, o)| shift_refs(o, by)),
        _ => {}
    }
}

/// A Form XObject that draws `page_id` upright with its lower left at the origin;
/// returns it with the width and height of the drawn page (PDF points).
fn build_form(doc: &mut Document, page_id: ObjectId) -> Result<(ObjectId, f64, f64)> {
    let (x0, y0, x1, y1) = box_of(doc, page_id)?;
    let (w, h) = (x1 - x0, y1 - y0);
    // The page's own rotation, folded into the form's matrix.
    let rotate = inherited(doc, page_id, b"Rotate").and_then(|o| o.as_i64().ok()).unwrap_or(0).rem_euclid(360);
    let (matrix, dw, dh) = match rotate {
        90 => ([0.0, -1.0, 1.0, 0.0, -y0, x1], h, w),
        180 => ([-1.0, 0.0, 0.0, -1.0, x1, y1], w, h),
        270 => ([0.0, 1.0, -1.0, 0.0, y1, -x0], h, w),
        _ => ([1.0, 0.0, 0.0, 1.0, -x0, -y0], w, h),
    };
    if !(dw > 0.0 && dh > 0.0) {
        bail!("a lecture page has no size");
    }
    let resources = doc
        .get_page_resources(page_id)
        .ok()
        .and_then(|(dict, ids)| dict.cloned().map(Object::Dictionary).or_else(|| ids.first().map(|id| Object::Reference(*id))))
        .unwrap_or_else(|| Object::Dictionary(Dictionary::new()));
    let content = doc.get_page_content(page_id);
    let mut dict = Dictionary::new();
    dict.set("Type", "XObject");
    dict.set("Subtype", "Form");
    dict.set("BBox", Object::Array([x0, y0, x1, y1].iter().map(|v| Object::Real(*v as f32)).collect()));
    dict.set("Matrix", Object::Array(matrix.iter().map(|v| Object::Real(*v as f32)).collect()));
    dict.set("Resources", resources);
    let mut stream = Stream::new(dict, content);
    let _ = stream.compress();
    Ok((doc.add_object(stream), dw, dh))
}

/// A page's visible box (CropBox, else MediaBox) as x0, y0, x1, y1, possibly inherited.
fn box_of(doc: &Document, page_id: ObjectId) -> Result<(f64, f64, f64, f64)> {
    let obj = inherited(doc, page_id, b"CropBox").or_else(|| inherited(doc, page_id, b"MediaBox")).context("page has no MediaBox")?;
    let arr = obj.as_array().map_err(|e| anyhow::anyhow!("{e}"))?;
    let n: Vec<f64> = arr
        .iter()
        .filter_map(|v| doc.dereference(v).ok().and_then(|(_, o)| o.as_float().ok().map(f64::from)))
        .collect();
    if n.len() != 4 {
        bail!("page box is not four numbers");
    }
    Ok((n[0].min(n[2]), n[1].min(n[3]), n[0].max(n[2]), n[1].max(n[3])))
}

/// An entry of the page or the nearest ancestor that has it (resolved when it is a reference).
fn inherited<'a>(doc: &'a Document, page_id: ObjectId, key: &[u8]) -> Option<&'a Object> {
    let mut id = page_id;
    for _ in 0..32 {
        let dict = doc.get_dictionary(id).ok()?;
        if let Ok(v) = dict.get(key) {
            return doc.dereference(v).ok().map(|(_, o)| o);
        }
        id = dict.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use lopdf::dictionary;

    /// A one-page PDF with a visible rectangle, optionally rotated.
    pub(crate) fn page_pdf(w: f32, h: f32, rotate: i64) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages = doc.new_object_id();
        let content = doc.add_object(Stream::new(Dictionary::new(), b"1 0 0 rg 0 0 50 20 re f".to_vec()));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "Contents" => content,
            "MediaBox" => vec![0.into(), 0.into(), w.into(), h.into()], "Rotate" => rotate,
            "Resources" => Dictionary::new(),
        });
        doc.objects.insert(
            pages,
            Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn a_stamp_lands_under_the_printed_page_as_a_form() {
        let printed = page_pdf(595.0, 842.0, 0);
        let source = page_pdf(200.0, 100.0, 0);
        let stamp = Stamp { sheet: 0, key: "media/s.pdf".into(), page: 1, x: 40.0, y: 60.0, w: 400.0, h: 200.0, clip: [0.0, 0.0, 794.0, 1123.0] };
        let out = apply(&printed, &[stamp], |_| Ok(source.clone())).unwrap();
        let doc = Document::load_mem(&out).unwrap();
        let page = *doc.get_pages().get(&1).unwrap();
        // Stamp first, then the page's own content.
        let contents = doc.get_dictionary(page).unwrap().get(b"Contents").unwrap().as_array().unwrap().len();
        assert_eq!(contents, 2);
        let first = doc.get_page_contents(page)[0];
        let ops = String::from_utf8(doc.get_object(first).unwrap().as_stream().unwrap().content.clone()).unwrap();
        // 400 px wide = 300 pt for a 200 pt page: scale 1.5; top at 60 px = 45 pt from the top.
        assert!(ops.contains("1.50000 0 0 1.50000 30.000"), "{ops}");
        assert!(ops.contains("/PLS0 Do"));
        let res = doc.get_page_resources(page).unwrap();
        assert!(res.0.is_some() || !res.1.is_empty());
    }

    #[test]
    fn rotated_pages_are_turned_upright() {
        let printed = page_pdf(595.0, 842.0, 0);
        let source = page_pdf(200.0, 100.0, 90);
        let stamp = Stamp { sheet: 0, key: "media/r.pdf".into(), page: 1, x: 0.0, y: 0.0, w: 100.0, h: 200.0, clip: [0.0, 0.0, 794.0, 1123.0] };
        let out = apply(&printed, &[stamp], |_| Ok(source.clone())).unwrap();
        let doc = Document::load_mem(&out).unwrap();
        let text = String::from_utf8_lossy(&out).to_string();
        // A 200x100 page turned 90 degrees is 100 wide and 200 tall: scale 0.75 on both axes.
        let page = *doc.get_pages().get(&1).unwrap();
        let first = doc.get_page_contents(page)[0];
        let ops = String::from_utf8(doc.get_object(first).unwrap().as_stream().unwrap().content.clone()).unwrap();
        assert!(ops.contains("0.75000 0 0 0.75000"), "{ops}");
        assert!(text.contains("/Matrix"));
    }
}
