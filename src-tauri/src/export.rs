//! Export to .md and .pdf — specs/export.md + md.md

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use printpdf::{
    BlendMode, BuiltinFont, Color, ExtendedGraphicsState, ExtendedGraphicsStateId, Line,
    LineCapStyle, LineJoinStyle, LinePoint, Mm, Op, PaintMode, PdfDocument, PdfFontHandle, PdfPage,
    PdfSaveOptions, Point, Polygon, PolygonRing, Pt, RawImage, RawImageData, RawImageFormat, Rgb,
    SeperableBlendMode, TextItem, WindingOrder, XObjectTransform,
};
use serde::Serialize;

use crate::atomic;
use crate::note::{Block, CanvasObject, DrawingItem, GroupObject, NoteFile, Paragraph, Run};

#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub format: String, // pdf | md
    pub page_numbers: bool,
    pub title_header: Option<String>,
    pub export_date: bool,
    pub geometry_block: bool,
}

pub fn export_note(note: &NoteFile, title: &str, dest: &Path, opts: &ExportOptions) -> Result<()> {
    match opts.format.as_str() {
        "md" | "ai" | "md-ai" | "ai.md" => export_md(note, title, dest, opts),
        "pdf" => {
            export_pdf(&[(note, title, opts.title_header.as_deref())], dest, opts)
        }
        other => anyhow::bail!("unknown format {other}"),
    }
}

/// Export several notes into one destination file (sidebar / selection order).
pub fn export_notes_merged(
    notes: &[(NoteFile, String, Option<String>)],
    dest: &Path,
    opts: &ExportOptions,
) -> Result<()> {
    if notes.is_empty() {
        anyhow::bail!("no notes to export");
    }
    if notes.len() == 1 {
        let (n, t, h) = &notes[0];
        let mut single = opts.clone();
        single.title_header = h.clone();
        return export_note(n, t, dest, &single);
    }
    match opts.format.as_str() {
        "md" | "ai" | "md-ai" | "ai.md" => export_md_merged(notes, dest, opts),
        "pdf" => {
            let refs: Vec<(&NoteFile, &str, Option<&str>)> = notes
                .iter()
                .map(|(n, t, h)| (n, t.as_str(), h.as_deref().or(Some(t.as_str()))))
                .collect();
            export_pdf(&refs, dest, opts)
        }
        other => anyhow::bail!("unknown format {other}"),
    }
}

/// Top-to-bottom, then left-to-right within a row. Items join a row when they
/// overlap it vertically by at least half their height. Rows are built first and
/// each sort uses a total order: a pairwise "same row?" comparison isn't
/// transitive and makes `sort_by` panic on some pages.
fn sort_by_reading_order<T>(items: &mut Vec<T>, bbox: impl Fn(&T) -> (f64, f64, f64, f64)) {
    let key = |v: f64| if v.is_finite() { v } else { 0.0 };
    let mut tagged: Vec<(f64, f64, f64, T)> = items
        .drain(..)
        .map(|it| {
            let (x, y, _, h) = bbox(&it);
            (key(x), key(y), key(h).max(0.0), it)
        })
        .collect();
    tagged.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));

    let mut rows: Vec<Vec<(f64, f64, f64, T)>> = Vec::new();
    let (mut top, mut bottom) = (0.0f64, 0.0f64);
    for t in tagged {
        let (y, h) = (t.1, t.2);
        let joins = rows.last().is_some_and(|_| {
            let overlap = (y + h).min(bottom) - y.max(top);
            let min_h = h.min(bottom - top);
            min_h > 0.0 && overlap / min_h >= 0.5
        });
        if joins {
            bottom = bottom.max(y + h);
            rows.last_mut().unwrap().push(t);
        } else {
            top = y;
            bottom = y + h;
            rows.push(vec![t]);
        }
    }
    for mut row in rows {
        row.sort_by(|a, b| a.0.total_cmp(&b.0));
        items.extend(row.into_iter().map(|t| t.3));
    }
}

fn color_token(hex: &str, palette: &HashMap<String, &'static str>) -> String {
    let key = normalize_hex(hex).unwrap_or_else(|| hex.to_string());
    if let Some(name) = palette.get(&key) {
        (*name).to_string()
    } else {
        key
    }
}

fn runs_to_md(runs: &[Run], palette: &HashMap<String, &'static str>) -> String {
    let mut s = String::new();
    for r in runs {
        if r.math {
            s.push_str(&format!("${}$", r.text));
            continue;
        }
        let mut t = r.text.clone();
        if r.bold {
            t = format!("**{t}**");
        }
        if r.italic {
            t = format!("*{t}*");
        }
        if r.strike {
            t = format!("~~{t}~~");
        }
        if r.underline {
            t = format!("<u>{t}</u>");
        }
        if r.sub {
            t = format!("<sub>{t}</sub>");
        }
        if r.sup {
            t = format!("<sup>{t}</sup>");
        }
        if r.hl.is_some() {
            t = format!("<mark>{t}</mark>");
        }
        let mut attrs = Vec::new();
        if let Some(f) = &r.font {
            attrs.push(format!("f:{f}"));
        }
        if let Some(sz) = r.size {
            attrs.push(format!("s:{sz}"));
        }
        if let Some(c) = &r.color {
            if c != "auto" {
                attrs.push(format!("c:{}", color_token(c, palette)));
            }
        }
        if let Some(h) = &r.hl {
            attrs.push(format!("h:{}", color_token(h, palette)));
        }
        if !attrs.is_empty() {
            t = format!("<span ow=\"{}\">{t}</span>", attrs.join(";"));
        }
        s.push_str(&t);
    }
    s
}

fn paragraph_to_md(p: &Paragraph, palette: &HashMap<String, &'static str>) -> String {
    let indent = "  ".repeat(p.indent as usize);
    let body = runs_to_md(&p.runs, palette);
    if p.bullet.is_some() {
        format!("{indent}- {body}")
    } else {
        format!("{indent}{body}")
    }
}

fn export_md(note: &NoteFile, title: &str, dest: &Path, opts: &ExportOptions) -> Result<()> {
    let out = note_to_md(note, title, opts)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    atomic::atomic_write_string(dest, &out, false)?;
    Ok(())
}

fn export_md_merged(
    notes: &[(NoteFile, String, Option<String>)],
    dest: &Path,
    opts: &ExportOptions,
) -> Result<()> {
    let mut parts = Vec::with_capacity(notes.len());
    for (note, title, header) in notes.iter() {
        let mut nopts = opts.clone();
        nopts.title_header = header.clone();
        parts.push(note_to_md(note, title, &nopts)?);
    }
    let out = parts.join("\n\n---\n\n");
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    atomic::atomic_write_string(dest, &out, false)?;
    Ok(())
}

enum MdBody<'a> {
    Obj(&'a CanvasObject),
    Sketch {
        id: String,
        n: usize,
        color: String,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
}

impl MdBody<'_> {
    fn bbox(&self) -> (f64, f64, f64, f64) {
        match self {
            MdBody::Obj(o) => md_bbox(o),
            MdBody::Sketch { x, y, w, h, .. } => (*x, *y, *w, *h),
        }
    }

    fn id(&self) -> &str {
        match self {
            MdBody::Obj(o) => o.id(),
            MdBody::Sketch { id, .. } => id,
        }
    }
}

fn note_to_md(note: &NoteFile, title: &str, opts: &ExportOptions) -> Result<String> {
    let mut out = String::new();
    if let Some(h) = opts.title_header.as_deref().filter(|h| !h.trim().is_empty()) {
        out.push_str(&format!("# {h}\n\n"));
    }

    out.push_str(&format!(
        "<!--pl:doc v=1 note=\"{}\" created={}-->\n\n",
        title.replace('"', ""),
        note.doc.meta.created.format("%Y-%m-%d")
    ));

    let palette = build_palette(note);
    if !palette.is_empty() {
        out.push_str(&format_palette_line(note, &palette));
        out.push('\n');
    }

    let order = md_body_order(note);
    let median_w = {
        let mut widths: Vec<f64> = note
            .doc
            .canvas
            .objects
            .iter()
            .filter_map(|o| match o {
                CanvasObject::Text(t) => Some(t.width),
                _ => None,
            })
            .collect();
        widths.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        if widths.is_empty() {
            340.0
        } else {
            widths[widths.len() / 2]
        }
    };
    let modal_size = modal_run_size(note);

    let mut prev: Vec<RelTarget> = Vec::new();
    let mut edges: Vec<(String, String)> = Vec::new();

    let link_targets: Vec<(String, f64, f64, f64, f64)> = note
        .doc
        .canvas
        .objects
        .iter()
        .filter_map(|o| match o {
            CanvasObject::Text(_) | CanvasObject::Image(_) | CanvasObject::File(_) => {
                let (x, y, w, h) = md_bbox(o);
                Some((o.id().to_string(), x, y, w, h))
            }
            _ => None,
        })
        .collect();

    let labels = object_labels(note);

    for item in order {
        let (x, y, w, h) = item.bbox();
        let id = item.id().to_string();
        let rel = rel_desc(x, y, w, h, &prev);

        match item {
            MdBody::Obj(CanvasObject::Text(t)) => {
                let empty = text_content_empty(t);
                let size = if t.width < median_w * 0.6 {
                    "narrow"
                } else if t.width > median_w * 1.5 {
                    "wide"
                } else {
                    "medium"
                };
                let label = plain_label_text(t);
                let role = text_role(t, modal_size);
                let mut attrs = format!("id={}", t.id);
                if let Some(l) = &label {
                    attrs.push_str(&format!(" label=\"{}\"", html_attr(l)));
                }
                if let Some(r) = role {
                    attrs.push_str(&format!(" role={r}"));
                }
                attrs.push_str(&format!(" rel=\"{rel}\" size={size}"));
                if empty {
                    attrs.push_str(" empty=1");
                    out.push_str(&format!("<!--pl:text {attrs}-->\n\n"));
                } else {
                    out.push_str(&format!("<!--pl:text {attrs}-->\n"));
                    let mut last_bullet: Option<String> = None;
                    for block in &t.blocks {
                        match block {
                            Block::P(p) => {
                                if let Some(b) = &p.bullet {
                                    if last_bullet.as_ref() != Some(b) && b != "disc" {
                                        out.push_str(&format!("<!--pl:bullets {b}-->\n"));
                                    }
                                    last_bullet = Some(b.clone());
                                }
                                if p.align != "left" && !p.align.is_empty() {
                                    out.push_str(&format!("<!--pl:align {}-->\n", p.align));
                                }
                                out.push_str(&paragraph_to_md(p, &palette));
                                out.push_str("\n\n");
                            }
                            Block::Table(tb) => {
                                if tb.rows.is_empty() {
                                    continue;
                                }
                                let cols = tb.col_widths.len();
                                let mut lines = Vec::new();
                                for (ri, row) in tb.rows.iter().enumerate() {
                                    let cells: Vec<String> = row
                                        .cells
                                        .iter()
                                        .map(|c| {
                                            c.blocks
                                                .iter()
                                                .map(|p| runs_to_md(&p.runs, &palette))
                                                .collect::<Vec<_>>()
                                                .join("<br>")
                                        })
                                        .collect();
                                    lines.push(format!("| {} |", cells.join(" | ")));
                                    if ri == 0 {
                                        let sep =
                                            (0..cols).map(|_| "---").collect::<Vec<_>>().join(" | ");
                                        lines.push(format!("| {sep} |"));
                                    }
                                }
                                out.push_str(&lines.join("\n"));
                                out.push_str("\n\n");
                            }
                        }
                    }
                }
                prev.push(RelTarget {
                    id,
                    label: label.unwrap_or_default(),
                    x,
                    y,
                    w,
                    h,
                });
            }
            MdBody::Obj(CanvasObject::Image(img)) => {
                let fname = image_filename(&img.media);
                let image_ocr: Option<String> = None; // reserved: local OCR of pasted screenshots
                let mut attrs = format!("id={} rel=\"{rel}\"", img.id);
                if let Some(ocr) = &image_ocr {
                    attrs.push_str(&format!(" ocr=\"{}\"", html_attr(ocr)));
                }
                out.push_str(&format!("<!--pl:image {attrs}-->\n"));
                out.push_str(&format!("![{fname}](media ref: {})\n\n", img.id));
                prev.push(RelTarget {
                    id,
                    label: fname,
                    x,
                    y,
                    w,
                    h,
                });
            }
            MdBody::Obj(CanvasObject::Drawing(d)) => match &d.item {
                DrawingItem::Arrow {
                    tail, head, color, ..
                } => {
                    let abs_tail = [d.x + tail[0], d.y + tail[1]];
                    let abs_head = [d.x + head[0], d.y + head[1]];
                    let from_id = nearest_object(abs_tail[0], abs_tail[1], &link_targets, 40.0);
                    let to_id = nearest_object(abs_head[0], abs_head[1], &link_targets, 40.0);
                    if let (Some(f), Some(t)) = (&from_id, &to_id) {
                        if f != t {
                            edges.push((f.clone(), t.clone()));
                        }
                    }
                    let mut attrs = format!("id={} rel=\"{rel}\"", d.id);
                    if let Some(f) = &from_id {
                        attrs.push_str(&format!(" from={}", fmt_ref(f, labels.get(f).map(|s| s.as_str()).unwrap_or(""))));
                    }
                    if let Some(t) = &to_id {
                        attrs.push_str(&format!(" to={}", fmt_ref(t, labels.get(t).map(|s| s.as_str()).unwrap_or(""))));
                    }
                    attrs.push_str(&format!(
                        " tail=\"{:.0},{:.0}\" head=\"{:.0},{:.0}\"",
                        abs_tail[0], abs_tail[1], abs_head[0], abs_head[1]
                    ));
                    attrs.push_str(&format!(" color={}", color_token(color, &palette)));
                    out.push_str(&format!("<!--pl:connector {attrs}-->\n\n"));
                    prev.push(RelTarget {
                        id,
                        label: "arrow".into(),
                        x,
                        y,
                        w,
                        h,
                    });
                }
                other => {
                    let kind = match other {
                        DrawingItem::Stroke { .. } => "stroke",
                        DrawingItem::Shape { shape, .. } => shape.as_str(),
                        DrawingItem::Arrow { .. } => "arrow",
                    };
                    let color = drawing_item_color(other);
                    let mut attrs = format!(
                        "id={} label=\"{}\" rel=\"{rel}\" kind={kind} color={}",
                        d.id,
                        html_attr(kind),
                        color_token(color, &palette)
                    );
                    if let DrawingItem::Shape { .. } = other {
                        if let Some(enc) = encloses_list(x, y, w, h, &prev) {
                            attrs.push_str(&format!(" encloses=\"{enc}\""));
                        }
                    }
                    out.push_str(&format!("<!--pl:drawing {attrs}-->\n\n"));
                    prev.push(RelTarget {
                        id,
                        label: kind.to_string(),
                        x,
                        y,
                        w,
                        h,
                    });
                }
            },
            MdBody::Obj(CanvasObject::Group(_)) => {}
            MdBody::Obj(CanvasObject::File(f)) => {
                out.push_str(&format!(
                    "<!--pl:file id={} rel=\"{rel}\" name=\"{}\"-->\n",
                    f.id,
                    html_attr(&f.name)
                ));
                out.push_str(&format!("Attached file: {} ({}).\n\n", f.name, size_label(f.size)));
                prev.push(RelTarget {
                    id,
                    label: f.name.clone(),
                    x,
                    y,
                    w,
                    h,
                });
            }
            MdBody::Obj(CanvasObject::Pdf(pdf)) => {
                let pages = pdf
                    .pages
                    .iter()
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push_str(&format!(
                    "<!--pl:pdf id={} rel=\"{rel}\" pages=\"{pages}\"-->\n\n",
                    pdf.id
                ));
                out.push_str(&format!("PDF, pages {pages}.\n\n"));
                // The slides' own text, so the file reads without the PDF beside it.
                if let Some(bytes) = note.media.get(&pdf.media) {
                    let texts = crate::pdftext::page_texts(&pdf.media, bytes);
                    for n in &pdf.pages {
                        if let Some(t) = texts.get(n).filter(|t| !t.is_empty()) {
                            out.push_str(&format!("#### PDF page {n}\n\n{t}\n\n"));
                        }
                    }
                }
                let (w, h) = pdf.size();
                prev.push(RelTarget {
                    id,
                    label: "pdf".into(),
                    x,
                    y,
                    w,
                    h,
                });
            }
            MdBody::Sketch {
                id: sid,
                n,
                color,
                x: sx,
                y: sy,
                w: sw,
                h: sh,
            } => {
                let col = color_token(&color, &palette);
                out.push_str(&format!(
                    "<!--pl:drawing id={sid} label=\"sketch\" rel=\"{rel}\" kind=sketch n={n} color={col}-->\n\n"
                ));
                prev.push(RelTarget {
                    id: sid,
                    label: "sketch".into(),
                    x: sx,
                    y: sy,
                    w: sw,
                    h: sh,
                });
            }
        }
    }

    if !edges.is_empty() {
        out.push_str("<!--pl:edges-->\n");
        for (a, b) in &edges {
            out.push_str(&format!("{a} -> {b}\n"));
        }
        out.push('\n');
    }

    if opts.geometry_block {
        out.push_str("<!--pl:geometry-->\n```pl-geo\n");
        let geo = build_geometry(note);
        out.push_str(&serde_json::to_string(&geo)?);
        out.push_str("\n```\n");
    }

    Ok(out)
}

fn text_content_empty(t: &crate::note::TextObject) -> bool {
    for block in &t.blocks {
        match block {
            Block::P(p) => {
                if p.runs.iter().any(|r| !r.text.trim().is_empty()) {
                    return false;
                }
            }
            Block::Table(tb) => {
                for row in &tb.rows {
                    for cell in &row.cells {
                        for p in &cell.blocks {
                            if p.runs.iter().any(|r| !r.text.trim().is_empty()) {
                                return false;
                            }
                        }
                    }
                }
            }
        }
    }
    true
}

pub(crate) fn text_object_height(t: &crate::note::TextObject) -> f64 {
    let mut dummy = Vec::new();
    let origin_x = t.x + TEXT_PAD_X;
    let mut y = t.y + TEXT_PAD_Y;
    let max_w = (t.width - 2.0 * TEXT_PAD_X).max(1.0);
    for block in &t.blocks {
        match block {
            Block::P(p) => {
                y = layout_paragraph(p, origin_x, y, max_w, &mut dummy);
            }
            Block::Table(tb) => {
                let row_h = 26.0;
                y += tb.rows.len() as f64 * row_h + 6.0;
            }
        }
    }
    let h = (y - t.y) + TEXT_PAD_Y;
    h.max(t.min_height.unwrap_or(0.0)).max(24.0)
}

fn md_bbox(obj: &CanvasObject) -> (f64, f64, f64, f64) {
    match obj {
        CanvasObject::Text(t) => (t.x, t.y, t.width, text_object_height(t)),
        _ => obj.bbox(),
    }
}

/// File size the way Explorer shows it.
fn size_label(bytes: u64) -> String {
    let b = bytes as f64;
    if b < 1024.0 {
        format!("{bytes} B")
    } else if b < 1024.0 * 1024.0 {
        format!("{:.0} KB", (b / 1024.0).max(1.0))
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", b / 1024.0 / 1024.0)
    } else {
        format!("{:.1} GB", b / 1024.0 / 1024.0 / 1024.0)
    }
}

fn image_filename(media: &str) -> String {
    Path::new(media)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| media.to_string())
}

fn sanitize_label(s: &str) -> String {
    let joined = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = joined
        .chars()
        .map(|c| match c {
            '"' | '(' | ')' => '\'',
            _ => c,
        })
        .collect();
    if chars.len() > 40 {
        let mut t: String = chars.into_iter().take(40).collect();
        t.push('…');
        t
    } else {
        chars.into_iter().collect()
    }
}

fn html_attr(s: &str) -> String {
    s.replace('"', "'")
}

fn fmt_ref(id: &str, label: &str) -> String {
    if label.is_empty() {
        id.to_string()
    } else {
        format!("{id}({label})")
    }
}

fn plain_label_text(t: &crate::note::TextObject) -> Option<String> {
    for block in &t.blocks {
        if let Block::P(p) = block {
            let s: String = p.runs.iter().map(|r| r.text.as_str()).collect();
            let s = s.trim();
            if !s.is_empty() {
                return Some(sanitize_label(s));
            }
        }
    }
    None
}

fn drawing_item_color(item: &DrawingItem) -> &str {
    match item {
        DrawingItem::Stroke { color, .. }
        | DrawingItem::Shape { color, .. }
        | DrawingItem::Arrow { color, .. } => color,
    }
}

fn drawing_kind(item: &DrawingItem) -> &str {
    match item {
        DrawingItem::Stroke { highlighter: true, .. } => "highlight",
        DrawingItem::Stroke { .. } => "stroke",
        DrawingItem::Shape { shape, .. } => shape.as_str(),
        DrawingItem::Arrow { .. } => "arrow",
    }
}

fn object_labels(note: &NoteFile) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for o in &note.doc.canvas.objects {
        match o {
            CanvasObject::Text(t) => {
                if let Some(l) = plain_label_text(t) {
                    m.insert(t.id.clone(), l);
                }
            }
            CanvasObject::Image(i) => {
                m.insert(i.id.clone(), image_filename(&i.media));
            }
            CanvasObject::Drawing(d) => {
                m.insert(d.id.clone(), drawing_kind(&d.item).to_string());
            }
            CanvasObject::Group(_) => {}
            CanvasObject::Pdf(p) => {
                m.insert(p.id.clone(), format!("pdf ({} pages)", p.pages.len()));
            }
            CanvasObject::File(f) => {
                m.insert(f.id.clone(), f.name.clone());
            }
        }
    }
    m
}

fn modal_run_size(note: &NoteFile) -> f64 {
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for o in &note.doc.canvas.objects {
        if let CanvasObject::Text(t) = o {
            for block in &t.blocks {
                let runs: Vec<&Run> = match block {
                    Block::P(p) => p.runs.iter().collect(),
                    Block::Table(tb) => tb
                        .rows
                        .iter()
                        .flat_map(|r| r.cells.iter().flat_map(|c| c.blocks.iter().flat_map(|p| p.runs.iter())))
                        .collect(),
                };
                for r in runs {
                    let s = r.size.unwrap_or(DEFAULT_PT);
                    *counts.entry((s * 10.0).round() as i64).or_insert(0) += 1;
                }
            }
        }
    }
    counts
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .map(|(k, _)| k as f64 / 10.0)
        .unwrap_or(DEFAULT_PT)
}

fn text_role(t: &crate::note::TextObject, modal_size: f64) -> Option<&'static str> {
    if text_content_empty(t) {
        return None;
    }
    let mut all_runs: Vec<&Run> = Vec::new();
    for block in &t.blocks {
        match block {
            Block::P(p) => all_runs.extend(p.runs.iter()),
            Block::Table(tb) => {
                for row in &tb.rows {
                    for cell in &row.cells {
                        for p in &cell.blocks {
                            all_runs.extend(p.runs.iter());
                        }
                    }
                }
            }
        }
    }
    if !all_runs.is_empty()
        && all_runs.iter().all(|r| matches!(family_for(r.font.as_ref()), FontFamily::Mono))
    {
        return Some("code");
    }
    if let Some(Block::P(p)) = t.blocks.iter().find(|b| matches!(b, Block::P(_))) {
        if let Some(dom) = p
            .runs
            .iter()
            .filter(|r| !r.text.trim().is_empty())
            .max_by_key(|r| r.text.len())
        {
            let sz = dom.size.unwrap_or(DEFAULT_PT);
            if dom.bold && sz >= modal_size * 1.3 {
                return Some("heading");
            }
        }
    }
    None
}

fn box_sep(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> f64 {
    let (x, y, w, h) = a;
    let (x2, y2, w2, h2) = b;
    let ox = (x + w).min(x2 + w2) - x.max(x2);
    let oy = (y + h).min(y2 + h2) - y.max(y2);
    if ox > 0.0 && oy > 0.0 {
        0.0
    } else if ox > 0.0 {
        (-oy).max(0.0)
    } else if oy > 0.0 {
        (-ox).max(0.0)
    } else {
        ((-ox).max(0.0).powi(2) + (-oy).max(0.0).powi(2)).sqrt()
    }
}

const STROKE_GROUP_DIP: f64 = 24.0;

fn md_body_order(note: &NoteFile) -> Vec<MdBody<'_>> {
    let strokes: Vec<&crate::note::DrawingObject> = note
        .doc
        .canvas
        .objects
        .iter()
        .filter_map(|o| match o {
            CanvasObject::Drawing(d) if matches!(d.item, DrawingItem::Stroke { .. }) => Some(d),
            _ => None,
        })
        .collect();

    let n = strokes.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], i: usize) -> usize {
        let mut i = i;
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for i in 0..n {
        let bi = {
            let (x, y, w, h) = CanvasObject::Drawing(strokes[i].clone()).bbox();
            (x, y, w, h)
        };
        let ci = match &strokes[i].item {
            DrawingItem::Stroke { color, .. } => normalize_hex(color).unwrap_or_else(|| color.clone()),
            _ => continue,
        };
        for (j, sj) in strokes.iter().enumerate().skip(i + 1) {
            let cj = match &sj.item {
                DrawingItem::Stroke { color, .. } => {
                    normalize_hex(color).unwrap_or_else(|| color.clone())
                }
                _ => continue,
            };
            if ci != cj {
                continue;
            }
            let bj = {
                let (x, y, w, h) = CanvasObject::Drawing((*sj).clone()).bbox();
                (x, y, w, h)
            };
            if box_sep(bi, bj) <= STROKE_GROUP_DIP {
                let a = find(&mut parent, i);
                let b = find(&mut parent, j);
                parent[b] = a;
            }
        }
    }

    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..n {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }

    let mut grouped_ids: HashSet<&str> = HashSet::new();
    let mut items: Vec<MdBody<'_>> = Vec::new();
    for members in groups.values() {
        if members.len() < 2 {
            continue;
        }
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for &i in members {
            grouped_ids.insert(strokes[i].id.as_str());
            let (x, y, w, h) = CanvasObject::Drawing(strokes[i].clone()).bbox();
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x + w);
            max_y = max_y.max(y + h);
        }
        let color = match &strokes[members[0]].item {
            DrawingItem::Stroke { color, .. } => color.clone(),
            _ => "#000000".into(),
        };
        items.push(MdBody::Sketch {
            id: strokes[members[0]].id.clone(),
            n: members.len(),
            color,
            x: min_x,
            y: min_y,
            w: (max_x - min_x).max(1.0),
            h: (max_y - min_y).max(1.0),
        });
    }

    for o in &note.doc.canvas.objects {
        if grouped_ids.contains(o.id()) {
            continue;
        }
        items.push(MdBody::Obj(o));
    }
    if let Some(pg) = parse_paged(note) {
        items.sort_by(|a, b| {
            let (ax, ay, _, ah) = a.bbox();
            let (bx, by, _, bh) = b.bbox();
            let ai = pg.nearest_page(ay + ah / 2.0);
            let bi = pg.nearest_page(by + bh / 2.0);
            ai.cmp(&bi)
                .then_with(|| ay.total_cmp(&by))
                .then_with(|| ax.total_cmp(&bx))
        });
    } else {
        sort_by_reading_order(&mut items, |it| it.bbox());
    }
    items
}

fn encloses_list(x: f64, y: f64, w: f64, h: f64, prev: &[RelTarget]) -> Option<String> {
    let mut hits = Vec::new();
    for p in prev {
        let inner_area = p.w.max(1.0) * p.h.max(1.0);
        let ox = (x + w).min(p.x + p.w) - x.max(p.x);
        let oy = (y + h).min(p.y + p.h) - y.max(p.y);
        if ox <= 0.0 || oy <= 0.0 {
            continue;
        }
        if ox * oy / inner_area >= 0.9 {
            hits.push(fmt_ref(&p.id, &p.label));
        }
    }
    if hits.is_empty() {
        None
    } else {
        Some(hits.join(", "))
    }
}

/// Nearest object whose bbox is within `max_dist` DIP of the point (0 if inside).
fn nearest_object(
    px: f64,
    py: f64,
    targets: &[(String, f64, f64, f64, f64)],
    max_dist: f64,
) -> Option<String> {
    let mut best: Option<(f64, &str)> = None;
    for (id, x, y, w, h) in targets {
        let cx = px.clamp(*x, *x + *w);
        let cy = py.clamp(*y, *y + *h);
        let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
        if d <= max_dist && best.map(|(bd, _)| d < bd).unwrap_or(true) {
            best = Some((d, id.as_str()));
        }
    }
    best.map(|(_, id)| id.to_string())
}

struct RelTarget {
    id: String,
    label: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

fn rel_desc(x: f64, y: f64, w: f64, h: f64, prev: &[RelTarget]) -> String {
    if prev.is_empty() {
        return "top-left".into();
    }
    let cx = x + w / 2.0;
    let cy = y + h / 2.0;
    let mut best_overlap: Option<(f64, &RelTarget)> = None;
    // (same_axis, gap, clause)
    let mut best_v: Option<(bool, f64, String)> = None;
    let mut best_h: Option<(bool, f64, String)> = None;

    for p in prev {
        let overlap_x = (x + w).min(p.x + p.w) - x.max(p.x);
        let overlap_y = (y + h).min(p.y + p.h) - y.max(p.y);
        if overlap_x > 0.0 && overlap_y > 0.0 {
            let area = overlap_x * overlap_y;
            if best_overlap.map(|(a, _)| area > a).unwrap_or(true) {
                best_overlap = Some((area, p));
            }
            continue;
        }

        let pcx = p.x + p.w / 2.0;
        let pcy = p.y + p.h / 2.0;
        let same_col = overlap_x > 0.0;
        let same_row = overlap_y > 0.0;

        let gap_v = if cy >= pcy {
            (y - (p.y + p.h)).max(0.0)
        } else {
            (p.y - (y + h)).max(0.0)
        };
        let gap_h = if cx >= pcx {
            (x - (p.x + p.w)).max(0.0)
        } else {
            (p.x - (x + w)).max(0.0)
        };

        let r = fmt_ref(&p.id, &p.label);
        let v_clause = if cy >= pcy {
            if gap_v >= 300.0 {
                format!("far-below {r}")
            } else {
                format!("below {r}")
            }
        } else if gap_v >= 300.0 {
            format!("far-above {r}")
        } else {
            format!("above {r}")
        };
        let h_clause = if cx >= pcx {
            if gap_h >= 300.0 {
                format!("far-right-of {r}")
            } else {
                format!("right-of {r}")
            }
        } else if gap_h >= 300.0 {
            format!("far-left-of {r}")
        } else {
            format!("left-of {r}")
        };

        let v_better = match &best_v {
            None => true,
            Some((sc, g, _)) => match (same_col, *sc) {
                (true, false) => true,
                (false, true) => false,
                _ => gap_v < *g,
            },
        };
        if v_better {
            best_v = Some((same_col, gap_v, v_clause));
        }
        let h_better = match &best_h {
            None => true,
            Some((sr, g, _)) => match (same_row, *sr) {
                (true, false) => true,
                (false, true) => false,
                _ => gap_h < *g,
            },
        };
        if h_better {
            best_h = Some((same_row, gap_h, h_clause));
        }
    }

    if let Some((_, p)) = best_overlap {
        return format!("overlaps {}", fmt_ref(&p.id, &p.label));
    }
    let mut parts = Vec::new();
    if let Some((_, _, v)) = best_v {
        parts.push(v);
    }
    if let Some((_, _, h)) = best_h {
        if parts.len() < 2 {
            parts.push(h);
        }
    }
    if parts.is_empty() {
        "top-left".into()
    } else {
        parts.join(", ")
    }
}

const NAMED_COLORS: &[(&str, u8, u8, u8)] = &[
    ("red", 255, 0, 0),
    ("red", 192, 57, 43),
    ("orange", 255, 165, 0),
    ("yellow", 255, 255, 0),
    ("yellow", 255, 245, 157),
    ("green", 0, 128, 0),
    ("green", 39, 174, 96),
    ("teal", 0, 128, 128),
    ("blue", 0, 0, 255),
    ("blue", 52, 152, 219),
    ("indigo", 75, 0, 130),
    ("purple", 128, 0, 128),
    ("pink", 255, 192, 203),
    ("brown", 165, 42, 42),
    ("gray", 128, 128, 128),
    ("black", 0, 0, 0),
    ("white", 255, 255, 255),
    ("cyan", 0, 255, 255),
    ("magenta", 255, 0, 255),
    ("lime", 0, 255, 0),
    ("navy", 0, 0, 128),
    ("maroon", 128, 0, 0),
    ("olive", 128, 128, 0),
    ("gold", 255, 215, 0),
];

const COLOR_MATCH_MAX_DIST: f64 = 85.0;

fn parse_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let h = hex.trim().trim_start_matches('#');
    let h = if h.len() == 3 {
        format!(
            "{0}{0}{1}{1}{2}{2}",
            h.as_bytes()[0] as char,
            h.as_bytes()[1] as char,
            h.as_bytes()[2] as char
        )
    } else {
        h.to_string()
    };
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some((r, g, b))
}

fn normalize_hex(hex: &str) -> Option<String> {
    let (r, g, b) = parse_rgb(hex)?;
    Some(format!("#{r:02x}{g:02x}{b:02x}"))
}

pub(crate) fn named_color_hex(name: &str) -> Option<String> {
    let name = name.trim();
    for (n, r, g, b) in NAMED_COLORS {
        if n.eq_ignore_ascii_case(name) {
            return Some(format!("#{r:02x}{g:02x}{b:02x}"));
        }
    }
    None
}

fn nearest_named_color(hex: &str) -> Option<&'static str> {
    let (r, g, b) = parse_rgb(hex)?;
    let mut best: Option<(f64, &'static str)> = None;
    for (name, nr, ng, nb) in NAMED_COLORS {
        let d = ((r as f64 - *nr as f64).powi(2)
            + (g as f64 - *ng as f64).powi(2)
            + (b as f64 - *nb as f64).powi(2))
        .sqrt();
        if d <= COLOR_MATCH_MAX_DIST && best.map(|(bd, _)| d < bd).unwrap_or(true) {
            best = Some((d, *name));
        }
    }
    best.map(|(_, n)| n)
}

fn collect_hexes(note: &NoteFile) -> (Vec<String>, Vec<String>) {
    let mut colors = Vec::new();
    let mut highlights = Vec::new();
    let mut push_c = |s: &str| {
        if s != "auto" {
            if let Some(n) = normalize_hex(s) {
                if !colors.contains(&n) {
                    colors.push(n);
                }
            }
        }
    };
    let mut push_h = |s: &str| {
        if let Some(n) = normalize_hex(s) {
            if !highlights.contains(&n) {
                highlights.push(n);
            }
        }
    };
    for o in &note.doc.canvas.objects {
        match o {
            CanvasObject::Text(t) => {
                for block in &t.blocks {
                    match block {
                        Block::P(p) => {
                            for r in &p.runs {
                                if let Some(c) = &r.color {
                                    push_c(c);
                                }
                                if let Some(h) = &r.hl {
                                    push_h(h);
                                }
                            }
                        }
                        Block::Table(tb) => {
                            for row in &tb.rows {
                                for cell in &row.cells {
                                    for p in &cell.blocks {
                                        for r in &p.runs {
                                            if let Some(c) = &r.color {
                                                push_c(c);
                                            }
                                            if let Some(h) = &r.hl {
                                                push_h(h);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            CanvasObject::Drawing(d) => {
                push_c(drawing_item_color(&d.item));
                if let DrawingItem::Shape { fill: Some(f), .. } = &d.item {
                    push_c(f);
                }
            }
            _ => {}
        }
    }
    (colors, highlights)
}

fn build_palette(note: &NoteFile) -> HashMap<String, &'static str> {
    let (colors, highlights) = collect_hexes(note);
    let mut map = HashMap::new();
    for hex in colors.iter().chain(highlights.iter()) {
        if let Some(name) = nearest_named_color(hex) {
            map.insert(hex.clone(), name);
        }
    }
    map
}

fn format_palette_line(note: &NoteFile, palette: &HashMap<String, &'static str>) -> String {
    let (colors, highlights) = collect_hexes(note);
    let mut parts = Vec::new();
    let mut ci = 1;
    for hex in &colors {
        if let Some(name) = palette.get(hex) {
            parts.push(format!("c{ci}=\"{hex}:{name}\""));
            ci += 1;
        }
    }
    let mut hi = 1;
    for hex in &highlights {
        if let Some(name) = palette.get(hex) {
            parts.push(format!("h{hi}=\"{hex}:{name}\""));
            hi += 1;
        }
    }
    format!("<!--pl:palette {}-->\n", parts.join(" "))
}

#[derive(Serialize)]
struct GeometryDoc {
    v: u32,
    defaults: GeometryDefaults,
    objects: Vec<serde_json::Value>,
}

#[derive(Serialize)]
struct GeometryDefaults {
    font: String,
    size: f64,
}

fn build_geometry(note: &NoteFile) -> GeometryDoc {
    let link_targets: Vec<(String, f64, f64, f64, f64)> = note
        .doc
        .canvas
        .objects
        .iter()
        .filter_map(|o| match o {
            CanvasObject::Text(_) | CanvasObject::Image(_) | CanvasObject::File(_) => {
                let (x, y, w, h) = md_bbox(o);
                Some((o.id().to_string(), x, y, w, h))
            }
            _ => None,
        })
        .collect();

    let mut objects = Vec::new();
    for obj in &note.doc.canvas.objects {
        match obj {
            CanvasObject::Text(t) => {
                let mut v = serde_json::json!({
                    "id": t.id, "x": t.x, "y": t.y, "z": t.z, "w": t.width
                });
                if text_content_empty(t) {
                    v["empty"] = serde_json::json!(true);
                }
                objects.push(v);
            }
            CanvasObject::Image(img) => {
                let png = note
                    .media
                    .get(&img.media)
                    .map(|b| B64.encode(b))
                    .unwrap_or_default();
                objects.push(serde_json::json!({
                    "id": img.id, "x": img.x, "y": img.y, "z": img.z,
                    "w": img.width, "h": img.height, "png": png
                }));
            }
            CanvasObject::Drawing(d) => {
                let mut v = serde_json::json!({
                    "id": d.id, "x": d.x, "y": d.y, "z": d.z,
                    "item": d.item
                });
                if let DrawingItem::Arrow { tail, head, .. } = &d.item {
                    let abs_tail = [d.x + tail[0], d.y + tail[1]];
                    let abs_head = [d.x + head[0], d.y + head[1]];
                    v["abs_tail"] = serde_json::json!(abs_tail);
                    v["abs_head"] = serde_json::json!(abs_head);
                    if let Some(f) = nearest_object(abs_tail[0], abs_tail[1], &link_targets, 40.0) {
                        v["from"] = serde_json::json!(f);
                    }
                    if let Some(t) = nearest_object(abs_head[0], abs_head[1], &link_targets, 40.0) {
                        v["to"] = serde_json::json!(t);
                    }
                }
                objects.push(v);
            }
            CanvasObject::Group(_) => {}
            CanvasObject::Pdf(p) => {
                let (w, h) = p.size();
                objects.push(serde_json::json!({
                    "id": p.id, "type": "pdf", "x": p.x, "y": p.y, "z": p.z,
                    "w": w, "h": h, "pages": p.pages, "layout": p.layout,
                }));
            }
            CanvasObject::File(f) => {
                objects.push(serde_json::json!({
                    "id": f.id, "type": "file", "x": f.x, "y": f.y, "z": f.z,
                    "w": f.width, "h": f.height, "name": f.name, "size": f.size,
                }));
            }
        }
    }
    GeometryDoc {
        v: 1,
        defaults: GeometryDefaults {
            font: "Segoe UI".into(),
            size: 11.0,
        },
        objects,
    }
}

/* ─── PDF ──────────────────────────────────────────────────────────────── */

// A4 at 96 dpi, matching the canvas' device-independent pixels.
const DIP_TO_MM: f64 = 25.4 / 96.0;
const PAGE_W_DIP: f64 = 794.0;
const PAGE_H_DIP: f64 = 1123.0;
const MARGIN_DIP: f64 = 40.0;

/// Export page size for one note: A4 portrait or landscape (explicit, or chosen
/// automatically when PDF slides make up most of the note).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sheet {
    w: f64,
    h: f64,
}

fn auto_landscape(objects: &[CanvasObject]) -> bool {
    let mut wide = 0.0_f64;
    let mut all = 0.0_f64;
    for obj in objects {
        let CanvasObject::Pdf(pdf) = obj else { continue };
        let w = pdf.page_width.max(1.0);
        for i in 0..pdf.pages.len() {
            let a = pdf.aspects.get(i).copied().filter(|x| x.is_finite() && *x > 0.0).unwrap_or(1.294);
            let area = w * w * a;
            all += area;
            if a < 0.9 {
                wide += area;
            }
        }
    }
    all > 0.0 && wide / all >= 0.6
}

#[derive(Clone, Copy, Debug)]
struct PagedMeta {
    count: usize,
    w: f64,
    h: f64,
    gap: f64,
}

impl PagedMeta {
    fn nearest_page(self, y: f64) -> usize {
        let stride = self.h + self.gap;
        if stride <= 0.0 || self.count <= 1 {
            return 0;
        }
        let idx = ((y + self.gap / 2.0) / stride).floor() as isize;
        idx.clamp(0, self.count as isize - 1) as usize
    }
}

fn parse_paged(note: &NoteFile) -> Option<PagedMeta> {
    let obj = note.doc.canvas.extra.get("paged")?.as_object()?;
    let count = obj.get("count").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
    let landscape = obj.get("orientation").and_then(|v| v.as_str()) == Some("landscape");
    let (def_w, def_h) = if landscape { (PAGE_H_DIP, PAGE_W_DIP) } else { (PAGE_W_DIP, PAGE_H_DIP) };
    let w = obj.get("w").and_then(|v| v.as_f64()).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(def_w);
    let h = obj.get("h").and_then(|v| v.as_f64()).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(def_h);
    let gap = obj.get("gap").and_then(|v| v.as_f64()).filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(48.0);
    Some(PagedMeta { count, w, h, gap })
}

pub fn is_paged(note: &NoteFile) -> bool {
    parse_paged(note).is_some()
}

impl Sheet {
    const PORTRAIT: Sheet = Sheet { w: PAGE_W_DIP, h: PAGE_H_DIP };
    const LANDSCAPE: Sheet = Sheet { w: PAGE_H_DIP, h: PAGE_W_DIP };

    fn of(note: &NoteFile) -> Sheet {
        if let Some(pg) = parse_paged(note) {
            return Sheet { w: pg.w, h: pg.h };
        }
        match note.doc.canvas.extra.get("page_orientation").and_then(|v| v.as_str()) {
            Some("landscape") => Sheet::LANDSCAPE,
            Some("portrait") => Sheet::PORTRAIT,
            _ if auto_landscape(&note.doc.canvas.objects) => Sheet::LANDSCAPE,
            _ => Sheet::PORTRAIT,
        }
    }
    fn content_w(&self) -> f64 {
        self.w - 2.0 * MARGIN_DIP
    }
    fn content_h(&self) -> f64 {
        self.h - 2.0 * MARGIN_DIP
    }
    fn landscape(&self) -> bool {
        self.w > self.h
    }
    /// Canvas -> page scale. Wide content shrinks to the page width. On landscape
    /// sheets the tallest PDF page also has to fit one page (below the title), so a
    /// slide is never cut in two.
    fn scale(&self, note: &NoteFile, bw: f64) -> f64 {
        let mut scale = if bw > self.content_w() { self.content_w() / bw } else { 1.0 };
        if self.landscape() {
            let room = self.content_h() - TITLE_BLOCK_DIP;
            let tallest = pdf_slot_spans(note).iter().fold(0.0_f64, |m, (_, h)| m.max(*h));
            if tallest * scale > room && tallest > 0.0 {
                scale = room / tallest;
            }
        }
        scale
    }
}

/// (top, height) of every visible page of every PDF on the canvas.
fn pdf_slot_spans(note: &NoteFile) -> Vec<(f64, f64)> {
    let hidden = crate::note::collapsed_child_ids(&note.doc.canvas.objects);
    let mut out = Vec::new();
    for obj in &note.doc.canvas.objects {
        if let CanvasObject::Pdf(pdf) = obj {
            if hidden.contains(obj.id()) {
                continue;
            }
            for slot in pdf.slots() {
                out.push((pdf.y + slot.y, slot.h));
            }
        }
    }
    out
}
const PDF_TITLE_PT: f64 = 15.0;
const PDF_TITLE_GAP_DIP: f64 = 20.0;
/// Reserved band at the top of page 1 for the note title + breathing room.
const TITLE_BLOCK_DIP: f64 = PDF_TITLE_PT * (96.0 / 72.0) + PDF_TITLE_GAP_DIP;
/// Text windows have a 1px border plus 8px/5px padding around their content.
const TEXT_PAD_X: f64 = 9.0;
const TEXT_PAD_Y: f64 = 6.0;
const DEFAULT_PT: f64 = 11.0;
const LINE_FACTOR: f64 = 1.5;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum FontFamily {
    Sans,
    Serif,
    Mono,
}

fn family_for(name: Option<&String>) -> FontFamily {
    let n = name.map(|s| s.to_ascii_lowercase()).unwrap_or_default();
    if n.contains("times")
        || n.contains("georgia")
        || n.contains("cambria")
        || n.contains("garamond")
        || n.contains("serif")
        || n.contains("book")
    {
        FontFamily::Serif
    } else if n.contains("consolas") || n.contains("courier") || n.contains("mono") {
        FontFamily::Mono
    } else {
        FontFamily::Sans
    }
}

fn builtin(family: FontFamily, bold: bool, italic: bool) -> BuiltinFont {
    match (family, bold, italic) {
        (FontFamily::Sans, false, false) => BuiltinFont::Helvetica,
        (FontFamily::Sans, true, false) => BuiltinFont::HelveticaBold,
        (FontFamily::Sans, false, true) => BuiltinFont::HelveticaOblique,
        (FontFamily::Sans, true, true) => BuiltinFont::HelveticaBoldOblique,
        (FontFamily::Serif, false, false) => BuiltinFont::TimesRoman,
        (FontFamily::Serif, true, false) => BuiltinFont::TimesBold,
        (FontFamily::Serif, false, true) => BuiltinFont::TimesItalic,
        (FontFamily::Serif, true, true) => BuiltinFont::TimesBoldItalic,
        (FontFamily::Mono, false, false) => BuiltinFont::Courier,
        (FontFamily::Mono, true, false) => BuiltinFont::CourierBold,
        (FontFamily::Mono, false, true) => BuiltinFont::CourierOblique,
        (FontFamily::Mono, true, true) => BuiltinFont::CourierBoldOblique,
    }
}

/// Rough advance width in em units. The builtin metrics aren't exposed by
/// printpdf, so wrapping uses this approximation.
fn char_em(c: char, family: FontFamily) -> f64 {
    if family == FontFamily::Mono {
        return 0.6;
    }
    match c {
        'i' | 'l' | 'j' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' | '`' => 0.28,
        'f' | 't' | 'r' | '(' | ')' | '[' | ']' | '/' | '\\' | '-' | ' ' => 0.34,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.86,
        'A'..='Z' => 0.68,
        '0'..='9' => 0.56,
        _ => 0.52,
    }
}

fn text_width(s: &str, family: FontFamily, size_pt: f64) -> f64 {
    // returned in DIP so it can be compared with the window width
    let em: f64 = s.chars().map(|c| char_em(c, family)).sum();
    em * size_pt * (96.0 / 72.0)
}

fn soften_marker(color: &str, opacity: f64) -> String {
    let h = color.trim().trim_start_matches('#');
    if h.len() < 6 {
        return color.to_string();
    }
    let parse = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
    let keep = (0.32 + 0.28 * opacity) as f32;
    let mix = |c: u8| (c as f32 * keep + 255.0 * (1.0 - keep)).round() as u8;
    format!("#{:02x}{:02x}{:02x}", mix(parse(0)), mix(parse(2)), mix(parse(4)))
}

fn hex_color(hex: &Option<String>) -> Color {
    let fallback = Color::Rgb(Rgb::new(0.1, 0.1, 0.1, None));
    let Some(h) = hex else { return fallback };
    let h = h.trim_start_matches('#');
    if h.len() < 6 {
        return fallback;
    }
    let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0) as f32 / 255.0;
    Color::Rgb(Rgb::new(p(0), p(2), p(4), None))
}

/// One laid-out piece of text in absolute canvas coordinates.
struct Fragment {
    x: f64,
    /// baseline, canvas coords
    y: f64,
    text: String,
    size_pt: f64,
    family: FontFamily,
    bold: bool,
    italic: bool,
    color: Option<String>,
    hl: Option<String>,
}

fn layout_paragraph(
    p: &Paragraph,
    origin_x: f64,
    start_y: f64,
    max_w: f64,
    out: &mut Vec<Fragment>,
) -> f64 {
    let indent = origin_x + p.indent as f64 * 22.0;
    let bullet_glyph = p.bullet.as_deref().map(|b| match b {
        "circle" => "o",
        "square" => "-",
        "dash" => "-",
        "arrow" => ">",
        _ => "•",
    });

    // Split runs into words, keeping each word's styling.
    struct Word {
        text: String,
        run: usize,
        w: f64,
    }
    let mut words: Vec<Word> = Vec::new();
    for (ri, r) in p.runs.iter().enumerate() {
        let family = family_for(r.font.as_ref());
        let size = r.size.unwrap_or(DEFAULT_PT);
        let text = if r.math {
            format!("[{}]", r.text)
        } else {
            r.text.clone()
        };
        for w in text.split_inclusive(' ') {
            if w.is_empty() {
                continue;
            }
            words.push(Word {
                w: text_width(w, family, size),
                text: w.to_string(),
                run: ri,
            });
        }
    }

    let max_size = p
        .runs
        .iter()
        .map(|r| r.size.unwrap_or(DEFAULT_PT))
        .fold(DEFAULT_PT, f64::max);
    let line_h = max_size * (96.0 / 72.0) * LINE_FACTOR;

    if words.is_empty() {
        return start_y + line_h;
    }

    let mut y = start_y;
    let mut x = indent;
    let bullet_w = if bullet_glyph.is_some() { 16.0 } else { 0.0 };

    if let Some(g) = bullet_glyph {
        out.push(Fragment {
            x: indent,
            y: y + max_size * 0.95,
            text: g.to_string(),
            size_pt: max_size,
            family: FontFamily::Sans,
            bold: false,
            italic: false,
            color: None,
            hl: None,
        });
    }
    x += bullet_w;

    for word in words {
        let line_start = indent + bullet_w;
        if x > line_start && x + word.w > origin_x + max_w {
            y += line_h;
            x = line_start;
        }
        let r = &p.runs[word.run];
        out.push(Fragment {
            x,
            y: y + max_size * 0.95,
            text: word.text.clone(),
            size_pt: r.size.unwrap_or(DEFAULT_PT),
            family: family_for(r.font.as_ref()),
            bold: r.bold,
            italic: r.italic,
            color: r.color.clone(),
            hl: r.hl.clone(),
        });
        x += word.w;
    }
    y + line_h
}

fn layout_text_object(t: &crate::note::TextObject) -> Vec<Fragment> {
    let mut out = Vec::new();
    let origin_x = t.x + TEXT_PAD_X;
    let mut y = t.y + TEXT_PAD_Y;
    let max_w = t.width - 2.0 * TEXT_PAD_X;
    for block in &t.blocks {
        match block {
            Block::P(p) => {
                y = layout_paragraph(p, origin_x, y, max_w, &mut out);
            }
            Block::Table(tb) => {
                let row_h = 26.0;
                for (ri, row) in tb.rows.iter().enumerate() {
                    let mut cx = origin_x;
                    for (ci, cell) in row.cells.iter().enumerate() {
                        let w = tb.col_widths.get(ci).copied().unwrap_or(120.0);
                        let mut cy = y + ri as f64 * row_h + 4.0;
                        for p in &cell.blocks {
                            cy = layout_paragraph(p, cx + 6.0, cy, w - 12.0, &mut out);
                        }
                        cx += w;
                    }
                }
                y += tb.rows.len() as f64 * row_h + 6.0;
            }
        }
    }
    out
}

struct Mapper {
    bx: f64,
    page_top: f64,
    scale: f64,
    /// Sheet height in DIP (PDF y runs up from the bottom edge).
    page_h: f64,
    /// Shifts content right inside the margins (centred slides).
    content_offset_x: f64,
    /// Pushes page-1 canvas content below the title band (and centres slides).
    content_offset_y: f64,
}

impl Mapper {
    /// canvas DIP -> page mm (PDF origin is bottom-left)
    fn point(&self, x: f64, y: f64) -> Point {
        let px = MARGIN_DIP + self.content_offset_x + (x - self.bx) * self.scale;
        let py = MARGIN_DIP + self.content_offset_y + (y - self.page_top) * self.scale;
        Point::new(Mm((px * DIP_TO_MM) as f32), Mm(((self.page_h - py) * DIP_TO_MM) as f32))
    }
    fn mm_x(&self, x: f64) -> Mm {
        Mm(((MARGIN_DIP + self.content_offset_x + (x - self.bx) * self.scale) * DIP_TO_MM) as f32)
    }
    fn mm_y(&self, y: f64) -> Mm {
        let py = MARGIN_DIP + self.content_offset_y + (y - self.page_top) * self.scale;
        Mm(((self.page_h - py) * DIP_TO_MM) as f32)
    }
}

/// The content of one PDF page, recorded as printpdf operations.
struct Layer {
    ops: Vec<Op>,
    /// Graphics state with the multiply blend mode, for highlighter strokes.
    multiply: Option<ExtendedGraphicsStateId>,
    /// Page size in mm (A4 portrait unless set).
    size_mm: (f32, f32),
}

impl Layer {
    fn new(multiply: Option<ExtendedGraphicsStateId>) -> Self {
        Self { ops: Vec::new(), multiply, size_mm: (210.0, 297.0) }
    }
    fn sized(mut self, sheet: Sheet) -> Self {
        self.size_mm = if sheet.landscape() { (297.0, 210.0) } else { (210.0, 297.0) };
        self
    }
    fn set_fill_color(&mut self, col: Color) {
        self.ops.push(Op::SetFillColor { col });
    }
    fn set_outline_color(&mut self, col: Color) {
        self.ops.push(Op::SetOutlineColor { col });
    }
    fn set_outline_thickness(&mut self, pt: f32) {
        self.ops.push(Op::SetOutlineThickness { pt: Pt(pt) });
    }
    fn use_text(&mut self, text: impl Into<String>, size: f32, x: Mm, y: Mm, font: BuiltinFont) {
        self.ops.extend([
            Op::StartTextSection,
            Op::SetTextCursor { pos: Point::new(x, y) },
            Op::SetFont { font: PdfFontHandle::Builtin(font), size: Pt(size) },
            Op::ShowText { items: vec![TextItem::Text(text.into())] },
            Op::EndTextSection,
        ]);
    }
    fn into_page(self) -> PdfPage {
        PdfPage::new(Mm(self.size_mm.0), Mm(self.size_mm.1), self.ops)
    }
}

fn line_points(pts: Vec<Point>) -> Vec<LinePoint> {
    pts.into_iter().map(|p| LinePoint { p, bezier: false }).collect()
}

fn stroke_path(layer: &mut Layer, pts: Vec<Point>, closed: bool) {
    if pts.len() < 2 {
        return;
    }
    let line = Line {
        points: line_points(pts),
        is_closed: closed,
    };
    layer.ops.push(Op::DrawLine { line });
}

/// Exact cubic matching SVG `C` — avoids 48-segment polyline drift on hand-drawn arrows.
fn stroke_cubic(layer: &mut Layer, p0: Point, c1: Point, c2: Point, p3: Point) {
    let line = Line {
        points: vec![
            LinePoint { p: p0, bezier: false },
            LinePoint { p: c1, bezier: true },
            LinePoint { p: c2, bezier: true },
            LinePoint { p: p3, bezier: false },
        ],
        is_closed: false,
    };
    layer.ops.push(Op::DrawLine { line });
}

fn set_stroke_style(layer: &mut Layer, cap: LineCapStyle, join: LineJoinStyle) {
    layer.ops.push(Op::SetLineCapStyle { cap });
    layer.ops.push(Op::SetLineJoinStyle { join });
}

fn fill_polygon(layer: &mut Layer, pts: Vec<Point>) {
    if pts.len() < 3 {
        return;
    }
    fill_rings(layer, vec![pts]);
}

/// Several contours in one fill. Overlaps stay one ink level instead of stacking.
fn fill_rings(layer: &mut Layer, rings: Vec<Vec<Point>>) {
    let rings: Vec<PolygonRing> = rings
        .into_iter()
        .filter(|pts| pts.len() >= 3)
        .map(|pts| PolygonRing {
            points: line_points(pts),
        })
        .collect();
    if rings.is_empty() {
        return;
    }
    layer.ops.push(Op::DrawPolygon {
        polygon: Polygon {
            rings,
            mode: PaintMode::Fill,
            winding_order: WindingOrder::NonZero,
        },
    });
}

fn save_pdf(mut doc: PdfDocument, pages: Vec<Layer>, dest: &Path) -> Result<()> {
    doc.with_pages(pages.into_iter().map(Layer::into_page).collect());
    let mut warnings = Vec::new();
    let bytes = doc.save(&PdfSaveOptions::default(), &mut warnings);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    crate::atomic::atomic_write(dest, &bytes, false)
        .with_context(|| format!("create {}", dest.display()))?;
    Ok(())
}

fn ellipse_points(cx: f64, cy: f64, rx: f64, ry: f64) -> Vec<[f64; 2]> {
    (0..=48)
        .map(|i| {
            let a = (i as f64 / 48.0) * std::f64::consts::TAU;
            [cx + rx * a.cos(), cy + ry * a.sin()]
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn draw_image(
    doc: &mut PdfDocument,
    layer: &mut Layer,
    bytes: &[u8],
    map: &Mapper,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Result<()> {
    let decoded = image::load_from_memory(bytes)?.to_rgb8();
    let (pw, ph) = decoded.dimensions();
    if pw == 0 || ph == 0 {
        return Ok(());
    }
    let id = doc.add_image(&RawImage {
        pixels: RawImageData::U8(decoded.into_raw()),
        width: pw as usize,
        height: ph as usize,
        data_format: RawImageFormat::RGB8,
        tag: Vec::new(),
    });
    // Choose a dpi such that the image lands at exactly the requested size.
    let target_w_pt = w * map.scale * 0.75;
    let dpi = (pw as f64) * 72.0 / target_w_pt.max(1.0);
    layer.ops.push(Op::UseXobject {
        id,
        transform: XObjectTransform {
            translate_x: Some(map.mm_x(x).into()),
            // translate refers to the bottom edge of the image
            translate_y: Some(map.mm_y(y + h).into()),
            dpi: Some(dpi as f32),
            ..Default::default()
        },
    });
    Ok(())
}

/// Rasterise one area of the canvas from the note's own data (Analyze): the objects are
/// drawn exactly as the PDF export draws them, onto a page the size of the area, and Windows
/// renders that page. Image pixel (px, py) is note point (x + px / k, y + py / k) for
/// k = `px_per_dip`. Returns the PNG and its size.
pub fn render_area_png(
    objects: &[CanvasObject],
    media: &HashMap<String, Vec<u8>>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    px_per_dip: f64,
) -> Result<(Vec<u8>, u32, u32)> {
    if !(w > 0.0 && h > 0.0 && px_per_dip > 0.0) {
        anyhow::bail!("empty area");
    }
    let hidden = crate::note::collapsed_child_ids(objects);
    let mut objs: Vec<&CanvasObject> = objects.iter().filter(|o| !hidden.contains(o.id())).collect();
    objs.sort_by_key(|o| o.z());

    let mut doc = PdfDocument::new("Paperlike area");
    let multiply = doc.add_graphics_state(
        ExtendedGraphicsState::default()
            .with_blend_mode(BlendMode::Seperable(SeperableBlendMode::Multiply)),
    );
    let mut layer = Layer::new(Some(multiply));
    layer.size_mm = ((w * DIP_TO_MM) as f32, (h * DIP_TO_MM) as f32);
    // No margins: the page is the area.
    let map = Mapper {
        bx: x,
        page_top: y,
        scale: 1.0,
        page_h: h,
        content_offset_x: -MARGIN_DIP,
        content_offset_y: -MARGIN_DIP,
    };
    let view = View { top: y, bottom: y + h, left: x, right: x + w, only: None, labels: None };
    layer.ops.push(Op::SaveGraphicsState);
    layer.ops.push(Op::DrawPolygon {
        polygon: Polygon {
            rings: vec![PolygonRing {
                points: line_points(vec![
                    map.point(x, y),
                    map.point(x + w, y),
                    map.point(x + w, y + h),
                    map.point(x, y + h),
                ]),
            }],
            mode: PaintMode::Clip,
            winding_order: WindingOrder::NonZero,
        },
    });
    let mut cache = HashMap::new();
    draw_objects(
        &mut doc,
        &mut layer,
        &objs,
        media,
        &map,
        &view,
        &mut cache,
        &|slot_w| (slot_w * px_per_dip).clamp(160.0, 4096.0) as u32,
    );
    layer.ops.push(Op::RestoreGraphicsState);
    doc.with_pages(vec![layer.into_page()]);
    let mut warnings = Vec::new();
    let pdf = doc.save(&PdfSaveOptions::default(), &mut warnings);
    let px_w = (w * px_per_dip).round().max(1.0) as u32;
    let png = crate::pdf_render::render_pdf_page(&pdf, 1, px_w)?;
    let (pw, ph) = image::ImageReader::new(std::io::Cursor::new(&png))
        .with_guessed_format()?
        .into_dimensions()?;
    if pw == px_w {
        return Ok((png, pw, ph));
    }
    // Windows sizes the render in display pixels (x1.4 at 140 % scaling); bring it back to
    // the planned size so the pixel <-> note mapping and the size cap hold.
    let px_h = (h * px_per_dip).round().max(1.0) as u32;
    let img = image::load_from_memory(&png)?;
    let small = img.resize_exact(px_w, px_h, image::imageops::FilterType::Triangle);
    let mut out = Vec::new();
    small.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)?;
    Ok((out, px_w, px_h))
}

/// One image of an area render: its part of the area in note units, and pixels per unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AreaShot {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub k: f64,
    /// A downscaled view of the whole area, sent before its tiles.
    pub overview: bool,
}

/// Longest image side the chat sites take without shrinking it much.
pub const AREA_MAX_SIDE: f64 = 2048.0;
const AREA_MAX_TILES: usize = 6;
/// Below this (about 120 dpi) small handwriting gets hard to read, so tile instead.
const AREA_MIN_SINGLE_K: f64 = 1.25;

/// How to cut an area into images: one image at `k` pixels per note unit when it fits,
/// else one at a lower k down to ~120 dpi, else an overview plus up to six tiles.
pub fn plan_area_shots(x: f64, y: f64, w: f64, h: f64, k: f64) -> Vec<AreaShot> {
    let long = w.max(h);
    let one = |k: f64, overview: bool| AreaShot { x, y, w, h, k, overview };
    if long * k <= AREA_MAX_SIDE {
        return vec![one(k, false)];
    }
    let fit = AREA_MAX_SIDE / long;
    if fit >= AREA_MIN_SINGLE_K {
        return vec![one(fit, false)];
    }
    let mut kt = k;
    let (mut nx, mut ny);
    loop {
        nx = ((w * kt) / AREA_MAX_SIDE).ceil().max(1.0) as usize;
        ny = ((h * kt) / AREA_MAX_SIDE).ceil().max(1.0) as usize;
        if nx * ny <= AREA_MAX_TILES || kt <= 0.75 {
            break;
        }
        kt *= 0.9;
    }
    let mut out = vec![one(fit, true)];
    let (tw, th) = (w / nx as f64, h / ny as f64);
    for j in 0..ny {
        for i in 0..nx {
            out.push(AreaShot {
                x: x + i as f64 * tw,
                y: y + j as f64 * th,
                w: tw,
                h: th,
                k: kt.min(AREA_MAX_SIDE / tw.max(th)),
                overview: false,
            });
        }
    }
    out
}

/// Renders the note onto A4 pages, matching the in-app PDF preview.
pub fn export_pdf(
    notes: &[(&NoteFile, &str, Option<&str>)],
    dest: &Path,
    opts: &ExportOptions,
) -> Result<()> {
    if notes.is_empty() {
        anyhow::bail!("no notes to export");
    }

    struct NotePages<'a> {
        note: &'a NoteFile,
        header: Option<&'a str>,
        sheet: Sheet,
        pages: Vec<PageSpec>,
        /// Fold appendix sheets after the note's pages, and the folds' labels.
        appendix: Vec<Vec<FoldSection>>,
        labels: HashMap<String, String>,
    }

    let layouts: Vec<NotePages<'_>> = notes
        .iter()
        .map(|(note, title, header)| {
            let sheet = Sheet::of(note);
            let paged = is_paged(note);
            let header_text = if paged { None } else { header.as_deref().or(Some(*title)) };
            let with_title = !paged && header_text.is_some_and(|h: &str| !h.is_empty());
            let pages = note_pages(note, sheet, with_title);
            let appendix = fold_appendix(note, sheet, &pages);
            NotePages {
                note,
                header: header_text,
                sheet,
                pages,
                appendix,
                labels: fold_label_map(note),
            }
        })
        .collect();

    let total_pages: usize = layouts.iter().map(|l| l.pages.len() + l.appendix.len()).sum();
    let doc_title = notes
        .first()
        .map(|(_, t, _)| *t)
        .unwrap_or("Paperlike export");

    let mut doc = PdfDocument::new(doc_title);
    let multiply = doc.add_graphics_state(
        ExtendedGraphicsState::default()
            .with_blend_mode(BlendMode::Seperable(SeperableBlendMode::Multiply)),
    );
    let base_font = BuiltinFont::Helvetica;

    let mut pages: Vec<Layer> = Vec::with_capacity(total_pages);
    let mut global_page = 0usize;
    let mut pdf_cache: HashMap<(String, u32, u32), Vec<u8>> = HashMap::new();
    let footer = |layer: &mut Layer, sheet: Sheet, global_page: usize| {
        layer.set_fill_color(Color::Rgb(Rgb::new(0.35, 0.35, 0.35, None)));
        if opts.page_numbers {
            let label = format!("{} / {}", global_page + 1, total_pages);
            let mid = (sheet.w * DIP_TO_MM / 2.0 - 5.0) as f32;
            layer.use_text(label, 9.0, Mm(mid), Mm(8.0), base_font);
        }
        if opts.export_date {
            let d = chrono::Local::now().format("%Y. %m. %d.").to_string();
            layer.use_text(d, 9.0, Mm((MARGIN_DIP * DIP_TO_MM) as f32), Mm(8.0), base_font);
        }
    };
    for layout in &layouts {
        // `from_page` counts within the note; page numbers run across the whole file.
        let first_page = global_page;
        let hidden = crate::note::collapsed_child_ids(&layout.note.doc.canvas.objects);
        let mut objects: Vec<&CanvasObject> = layout
            .note
            .doc
            .canvas
            .objects
            .iter()
            .filter(|o| !hidden.contains(o.id()))
            .collect();
        objects.sort_by_key(|o| o.z());

        for (page_idx, spec) in layout.pages.iter().enumerate() {
            let page_top = spec.top;
            let page_bottom = spec.bottom;
            let (page_left, page_right) = (spec.left, spec.right);
            let title_offset = if page_idx == 0 && layout.header.is_some_and(|h| !h.is_empty()) {
                TITLE_BLOCK_DIP
            } else {
                0.0
            };
            let paged = is_paged(layout.note);
            let mut layer = Layer::new(Some(multiply.clone())).sized(layout.sheet);
            let map = Mapper {
                bx: spec.origin_x,
                page_top,
                scale: spec.scale,
                page_h: layout.sheet.h,
                content_offset_x: if paged { -MARGIN_DIP + spec.off_x } else { spec.off_x },
                content_offset_y: if paged { -MARGIN_DIP + spec.off_y } else { title_offset + spec.off_y },
            };
            let scale = spec.scale;
            if spec.clip {
                // A slide page shows only its slide: neighbours and stray ink stay off it.
                layer.ops.push(Op::SaveGraphicsState);
                layer.ops.push(Op::DrawPolygon {
                    polygon: Polygon {
                        rings: vec![PolygonRing {
                            points: line_points(vec![
                                map.point(page_left, page_top),
                                map.point(page_right, page_top),
                                map.point(page_right, page_bottom),
                                map.point(page_left, page_bottom),
                            ]),
                        }],
                        mode: PaintMode::Clip,
                        winding_order: WindingOrder::NonZero,
                    },
                });
            }

            let view = View {
                top: page_top,
                bottom: page_bottom,
                left: page_left,
                right: page_right,
                only: spec.only.as_deref(),
                labels: Some(&layout.labels),
            };
            draw_objects(
                &mut doc,
                &mut layer,
                &objects,
                &layout.note.media,
                &map,
                &view,
                &mut pdf_cache,
                &|w| (w * scale * 2.0).clamp(160.0, 1600.0) as u32,
            );

            if spec.clip {
                layer.ops.push(Op::RestoreGraphicsState);
            }
            layer.set_fill_color(Color::Rgb(Rgb::new(0.35, 0.35, 0.35, None)));
            if let Some(h) = layout.header {
                if page_idx == 0 && !h.is_empty() {
                    let title_baseline = MARGIN_DIP + PDF_TITLE_PT * (96.0 / 72.0) * 0.78;
                    layer.set_fill_color(Color::Rgb(Rgb::new(0.1, 0.1, 0.1, None)));
                    layer.use_text(
                        pdf_text(h),
                        PDF_TITLE_PT as f32,
                        Mm((MARGIN_DIP * DIP_TO_MM) as f32),
                        Mm(((layout.sheet.h - title_baseline) * DIP_TO_MM) as f32),
                        BuiltinFont::HelveticaBold,
                    );
                    layer.set_fill_color(Color::Rgb(Rgb::new(0.35, 0.35, 0.35, None)));
                }
            }
            footer(&mut layer, layout.sheet, global_page);
            pages.push(layer);
            global_page += 1;
        }

        // Collapsed folds' contents, each under its label (see `fold_appendix`).
        for sections in &layout.appendix {
            let mut layer = Layer::new(Some(multiply.clone())).sized(layout.sheet);
            for sec in sections {
                let head = match (sec.continued, sec.from_page) {
                    (true, _) => format!("{} (continued)", sec.label),
                    (false, Some(p)) => format!("{}  ·  from page {}", sec.label, p + first_page),
                    (false, None) => sec.label.clone(),
                };
                layer.set_fill_color(Color::Rgb(Rgb::new(0.1, 0.1, 0.1, None)));
                layer.use_text(
                    pdf_text(&head),
                    12.0,
                    Mm((sec.left * DIP_TO_MM) as f32),
                    Mm(((layout.sheet.h - sec.top - 16.0) * DIP_TO_MM) as f32),
                    BuiltinFont::HelveticaBold,
                );
                let map = Mapper {
                    bx: sec.x,
                    page_top: sec.y,
                    scale: sec.scale,
                    page_h: layout.sheet.h,
                    content_offset_x: sec.left - MARGIN_DIP,
                    content_offset_y: sec.top + FOLD_HEAD_DIP - MARGIN_DIP,
                };
                layer.ops.push(Op::SaveGraphicsState);
                layer.ops.push(Op::DrawPolygon {
                    polygon: Polygon {
                        rings: vec![PolygonRing {
                            points: line_points(vec![
                                map.point(sec.x, sec.y),
                                map.point(sec.x + sec.w, sec.y),
                                map.point(sec.x + sec.w, sec.y + sec.h),
                                map.point(sec.x, sec.y + sec.h),
                            ]),
                        }],
                        mode: PaintMode::Clip,
                        winding_order: WindingOrder::NonZero,
                    },
                });
                let filter = PageFilter { ids: sec.ids.iter().cloned().collect(), slots: sec.slot_keys.iter().cloned().collect() };
                let mut members: Vec<&CanvasObject> = layout
                    .note
                    .doc
                    .canvas
                    .objects
                    .iter()
                    .filter(|o| filter.ids.contains(o.id()) || filter.slots.iter().any(|(pdf, _)| pdf == o.id()))
                    .collect();
                members.sort_by_key(|o| o.z());
                let view = View {
                    top: sec.y,
                    bottom: sec.y + sec.h,
                    left: f64::NEG_INFINITY,
                    right: f64::INFINITY,
                    only: Some(&filter),
                    labels: None,
                };
                let scale = sec.scale;
                draw_objects(
                    &mut doc,
                    &mut layer,
                    &members,
                    &layout.note.media,
                    &map,
                    &view,
                    &mut pdf_cache,
                    &|w| (w * scale * 2.0).clamp(160.0, 1600.0) as u32,
                );
                layer.ops.push(Op::RestoreGraphicsState);
            }
            footer(&mut layer, layout.sheet, global_page);
            pages.push(layer);
            global_page += 1;
        }
    }

    save_pdf(doc, pages, dest)
}

/// The part of the canvas a page shows; objects outside it are skipped.
struct View<'a> {
    top: f64,
    bottom: f64,
    left: f64,
    right: f64,
    /// Draw only these objects and PDF pages (see `PageFilter`).
    only: Option<&'a PageFilter>,
    /// Collapsed folds' labels (L1, ...), drawn beside their markers.
    labels: Option<&'a HashMap<String, String>>,
}

/// Draw the canvas objects that fall in `view` onto one page. Shared by the PDF export and
/// the Analyze area render, so both show the note the same way.
#[allow(clippy::too_many_arguments)]
fn draw_objects(
    doc: &mut PdfDocument,
    layer: &mut Layer,
    objects: &[&CanvasObject],
    media: &HashMap<String, Vec<u8>>,
    map: &Mapper,
    view: &View<'_>,
    pdf_cache: &mut HashMap<(String, u32, u32), Vec<u8>>,
    pdf_px: &dyn Fn(f64) -> u32,
) {
    let (page_top, page_bottom, page_left, page_right) = (view.top, view.bottom, view.left, view.right);
    let across = |x: f64, w: f64| x <= page_right && x + w >= page_left;
    let scale = map.scale;
    for obj in objects {
        if view.only.is_some_and(|f| !matches!(obj, CanvasObject::Pdf(_)) && !f.ids.contains(obj.id())) {
            continue;
        }
        match obj {
            CanvasObject::Text(t) => {
                for f in layout_text_object(t) {
                    if f.y < page_top || f.y > page_bottom || !across(f.x, 0.0) || f.text.trim().is_empty() {
                        continue;
                    }
                    // Highlight behind the glyphs (run.hl → CSS background-color).
                    if let Some(hl) = &f.hl {
                        let dip = f.size_pt * (96.0 / 72.0);
                        let ascent = dip * 0.85;
                        let descent = dip * 0.25;
                        let tw = text_width(&f.text, f.family, f.size_pt).max(1.0);
                        let pad = 1.0;
                        layer.set_fill_color(hex_color(&Some(hl.clone())));
                        fill_polygon(
                            layer,
                            vec![
                                map.point(f.x - pad, f.y - ascent),
                                map.point(f.x + tw + pad, f.y - ascent),
                                map.point(f.x + tw + pad, f.y + descent),
                                map.point(f.x - pad, f.y + descent),
                            ],
                        );
                    }
                    layer.set_fill_color(hex_color(&f.color));
                    layer.use_text(
                        pdf_text(&f.text),
                        (f.size_pt * scale) as f32,
                        map.mm_x(f.x),
                        map.mm_y(f.y),
                        builtin(f.family, f.bold, f.italic),
                    );
                }
            }
            CanvasObject::Image(img) => {
                if img.y > page_bottom || img.y + img.height < page_top || !across(img.x, img.width) {
                    continue;
                }
                if let Some(bytes) = media.get(&img.media) {
                    let _ = draw_image(
                        doc, layer, bytes, map, img.x, img.y, img.width,
                        img.height,
                    );
                }
            }
            CanvasObject::Drawing(d) => {
                let (ox, oy, ow, oh) = obj.bbox();
                if oy > page_bottom || oy + oh < page_top || !across(ox, ow) {
                    continue;
                }
                draw_drawing(layer, d, map, scale);
            }
            CanvasObject::Group(g) => {
                if !g.collapsed {
                    continue;
                }
                let (mx, my) = fold_marker_xy(g);
                if my > page_bottom || my + FOLD_MARK_DIP < page_top || !across(mx, FOLD_MARK_W_DIP) {
                    continue;
                }
                draw_fold_marker(layer, mx, my, view.labels.and_then(|l| l.get(&g.id)).map(String::as_str), map, scale);
            }
            CanvasObject::File(f) => {
                if f.y > page_bottom || f.y + f.height < page_top || !across(f.x, f.width) {
                    continue;
                }
                draw_file_chip(layer, f, map, scale);
            }
            CanvasObject::Pdf(pdf) => {
                let (ox, oy, ow, oh) = obj.bbox();
                if oy > page_bottom || oy + oh < page_top || !across(ox, ow) {
                    continue;
                }
                let Some(bytes) = media.get(&pdf.media) else {
                    continue;
                };
                let custom = pdf.custom_numbers();
                let all_slots = pdf.slots();
                let slot_count = all_slots.len();
                for (slot_idx, slot) in all_slots.into_iter().enumerate() {
                    if view.only.is_some_and(|f| !f.slots.contains(&(pdf.id.clone(), slot_idx))) {
                        continue;
                    }
                    let y = pdf.y + slot.y;
                    if y > page_bottom || y + slot.h < page_top || !across(ox + slot.x, slot.w) {
                        continue;
                    }
                    let px = pdf_px(slot.w);
                    let key = (pdf.media.clone(), slot.page, px);
                    let png = if let Some(hit) = pdf_cache.get(&key) {
                        hit.clone()
                    } else {
                        match crate::pdf_render::render_pdf_page(bytes, slot.page, px) {
                            Ok(buf) => {
                                pdf_cache.insert(key, buf.clone());
                                buf
                            }
                            Err(err) => {
                                eprintln!("pdf page {} of {}: {err}", slot.page, pdf.media);
                                continue;
                            }
                        }
                    };
                    let _ = draw_image(
                        doc,
                        layer,
                        &png,
                        map,
                        ox + slot.x,
                        y,
                        slot.w,
                        slot.h,
                    );
                    // Custom numbering: printed page numbers are covered (masks are fractions
                    // of the page, painted over the render) and our index goes bottom right,
                    // like `.pdf-num` in the app.
                    if !custom {
                        continue;
                    }
                    let (sx, sy) = (ox + slot.x, y);
                    let label = format!("{} / {}", slot_idx + 1, slot_count);
                    let size_pt = 7.5; // 10px
                    let tw = text_width(&label, FontFamily::Sans, size_pt);
                    let (r, b) = (sx + slot.w - 20.0, sy + slot.h - 6.0);
                    let (l, t) = (r - tw - 8.0, b - 14.0);
                    for m in pdf.masks.iter().filter(|m| m.page == slot.page) {
                        layer.set_fill_color(hex_color(&Some(m.color.clone())));
                        let (x0, y0) = (ox + slot.x + m.x * slot.w, y + m.y * slot.h);
                        let (x1, y1) = (x0 + m.w * slot.w, y0 + m.h * slot.h);
                        fill_polygon(
                            layer,
                            vec![map.point(x0, y0), map.point(x1, y0), map.point(x1, y1), map.point(x0, y1)],
                        );
                    }
                    layer.set_fill_color(Color::Rgb(Rgb::new(0.97, 0.97, 0.96, None)));
                    fill_polygon(layer, vec![map.point(l, t), map.point(r, t), map.point(r, b), map.point(l, b)]);
                    layer.set_fill_color(Color::Rgb(Rgb::new(0.3, 0.27, 0.25, None)));
                    layer.use_text(
                        label,
                        (size_pt * map.scale) as f32,
                        map.mm_x(l + 4.0),
                        map.mm_y(b - 4.5),
                        BuiltinFont::Helvetica,
                    );
                }
            }
        }
    }

}

/// A study-sheet PDF from plain text (markdown-ish headings and bullets).
pub fn write_summary_pdf(title: &str, body: &str, dest: &Path) -> Result<()> {
    let safe_title = pdf_plain(title);
    let doc = PdfDocument::new(if safe_title.is_empty() { "Brief" } else { &safe_title });
    let ink = Color::Rgb(Rgb::new(0.12, 0.11, 0.1, None));
    let muted = Color::Rgb(Rgb::new(0.45, 0.42, 0.38, None));

    let mut pages = vec![Layer::new(None)];
    let mut y = 274.0f64;

    let break_page = |pages: &mut Vec<Layer>, y: &mut f64| {
        pages.push(Layer::new(None));
        *y = 274.0;
    };
    let paint = |pages: &mut [Layer], text: &str, size: f32, x: f64, y: f64, bold: bool| {
        let layer = pages.last_mut().expect("at least one page");
        layer.set_fill_color(ink.clone());
        let face = if bold { BuiltinFont::HelveticaBold } else { BuiltinFont::Helvetica };
        layer.use_text(text, size, Mm(x as f32), Mm(y as f32), face);
    };

    if !safe_title.is_empty() {
        for (i, line) in wrap_pdf(&safe_title, 42).into_iter().enumerate() {
            let size = if i == 0 { 16.0 } else { 14.0 };
            paint(&mut pages, &line, size, 18.0, y, true);
            y -= 7.2;
        }
        y -= 3.0;
    }

    for raw in body.split('\n') {
        let line = raw.trim_end();
        if line.trim().is_empty() {
            y -= 3.2;
            if y < 18.0 {
                break_page(&mut pages, &mut y);
            }
            continue;
        }
        let (text, size, bold, indent) = if let Some(rest) = line.trim_start().strip_prefix("### ") {
            (pdf_plain(rest), 12.0f32, true, 0.0)
        } else if let Some(rest) = line.trim_start().strip_prefix("## ") {
            (pdf_plain(rest), 13.0, true, 0.0)
        } else if let Some(rest) = line.trim_start().strip_prefix("# ") {
            (pdf_plain(rest), 15.0, true, 0.0)
        } else if let Some(rest) = line.trim_start().strip_prefix("- ") {
            (pdf_plain(&format!("- {rest}")), 11.0, false, 4.0)
        } else {
            (pdf_plain(line), 11.0, false, 0.0)
        };
        let max_chars = if size >= 15.0 { 48 } else if size >= 13.0 { 58 } else { 86 };
        let step = if size >= 15.0 { 7.0 } else if size >= 13.0 { 6.2 } else { 5.15 };
        if bold {
            y -= 1.6;
        }
        for piece in wrap_pdf(&text, max_chars) {
            if y < 18.0 {
                break_page(&mut pages, &mut y);
            }
            paint(&mut pages, &piece, size, 18.0 + indent, y, bold);
            y -= step;
        }
    }

    let total = pages.len();
    for (i, layer) in pages.iter_mut().enumerate() {
        layer.set_fill_color(muted.clone());
        layer.use_text(
            format!("{} / {}", i + 1, total),
            9.0,
            Mm(168.0),
            Mm(10.0),
            BuiltinFont::Helvetica,
        );
    }

    save_pdf(doc, pages, dest)
}

fn wrap_pdf(text: &str, max_chars: usize) -> Vec<String> {
    let max_chars = max_chars.max(8);
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        if cur.is_empty() {
            cur = word.to_string();
        } else if cur.chars().count() + 1 + word.chars().count() <= max_chars {
            cur.push(' ');
            cur.push_str(word);
        } else {
            out.push(std::mem::take(&mut cur));
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// Builtin PDF fonts are WinAnsi. Keep the prose readable when a symbol won't fit.
/// `c` as a character the builtin PDF fonts can show (WinAnsi), if there is one.
fn winansi_char(c: char) -> Option<char> {
    const TYPOGRAPHIC: &str = "€‚ƒ„…†‡ˆ‰Š‹ŒŽ‘’“”•–—˜™š›œžŸ";
    match c {
        ' '..='~' | '\u{A0}'..='\u{FF}' => Some(c),
        _ if TYPOGRAPHIC.contains(c) => Some(c),
        'ő' => Some('ö'),
        'ű' => Some('ü'),
        'Ő' => Some('Ö'),
        'Ű' => Some('Ü'),
        '−' => Some('-'),
        '∙' | '⋅' => Some('·'),
        '≈' | '∼' => Some('~'),
        _ => None,
    }
}

/// Text for the builtin PDF fonts; characters they can't show become `?`.
fn pdf_text(text: &str) -> String {
    text.chars().map(|c| winansi_char(c).unwrap_or('?')).collect()
}

fn greek_name(c: char) -> Option<&'static str> {
    Some(match c {
        'α' => "alpha",
        'β' => "beta",
        'γ' => "gamma",
        'δ' => "delta",
        'ε' => "epsilon",
        'η' => "eta",
        'θ' => "theta",
        'κ' => "kappa",
        'λ' => "lambda",
        'μ' => "mu",
        'ν' => "nu",
        'ξ' => "xi",
        'π' => "pi",
        'ρ' => "rho",
        'σ' => "sigma",
        'τ' => "tau",
        'φ' => "phi",
        'χ' => "chi",
        'ψ' => "psi",
        'ω' => "omega",
        'Γ' => "Gamma",
        'Δ' => "Delta",
        'Θ' => "Theta",
        'Λ' => "Lambda",
        'Π' => "Pi",
        'Σ' => "Sigma",
        'Φ' => "Phi",
        'Ψ' => "Psi",
        'Ω' => "Omega",
        _ => return None,
    })
}

/// Summary text for the builtin fonts: Greek is spelled out, the rest of
/// what WinAnsi lacks gets a close ASCII stand-in or is dropped.
fn pdf_plain(text: &str) -> String {
    let mut out = String::new();
    let mut after_word = false;
    for c in text.chars() {
        if let Some(name) = greek_name(c) {
            if out.chars().last().is_some_and(|p| p.is_alphanumeric()) {
                out.push(' ');
            }
            out.push_str(name);
            after_word = true;
            continue;
        }
        let mapped: Option<&str> = match c {
            '≤' => Some("<="),
            '≥' => Some(">="),
            '≠' => Some("!="),
            '→' => Some("->"),
            '←' => Some("<-"),
            '∞' => Some("inf"),
            '√' => Some("sqrt"),
            '∂' => Some("d"),
            '∫' => Some("int"),
            '∑' => Some("sum"),
            '\n' | '\t' => Some(" "),
            _ => None,
        };
        let piece = match (mapped, winansi_char(c)) {
            (Some(s), _) => s.to_string(),
            (None, Some(w)) => w.to_string(),
            (None, None) => continue,
        };
        if after_word && piece.starts_with(|p: char| p.is_alphanumeric()) {
            out.push(' ');
        }
        after_word = false;
        out.push_str(&piece);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Variable-width pen outline. Keep in step with `src/ink.ts`.
mod ink {
    const THINNING: f64 = 0.5;
    const CAP_STEPS: usize = 8;
    const MIN_RADIUS: f64 = 0.01;

    fn clamp01(p: f64) -> f64 {
        if !p.is_finite() {
            return 0.5;
        }
        p.clamp(0.0, 1.0)
    }

    fn stroke_radius(size: f64, pressure: f64) -> f64 {
        let p = clamp01(pressure);
        size * (0.5 - THINNING * (0.5 - p))
    }

    fn ease_start(t: f64) -> f64 {
        t * (2.0 - t)
    }

    fn ease_end(t: f64) -> f64 {
        let u = t - 1.0;
        u * u * u + 1.0
    }

    fn unit(dx: f64, dy: f64) -> (f64, f64) {
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-9 {
            (1.0, 0.0)
        } else {
            (dx / len, dy / len)
        }
    }

    /// Semicircle from the left of `outward` around to the right, excluding the endpoints.
    fn semicircle(cx: f64, cy: f64, ox: f64, oy: f64, radius: f64) -> Vec<[f64; 2]> {
        let mid = oy.atan2(ox);
        let start = mid + std::f64::consts::PI / 2.0;
        let mut out = Vec::with_capacity(CAP_STEPS);
        let steps = CAP_STEPS as f64;
        for s in 1..CAP_STEPS {
            let a = start - (std::f64::consts::PI * s as f64) / steps;
            out.push([cx + a.cos() * radius, cy + a.sin() * radius]);
        }
        out
    }

    /// Filled polygon. Empty and single-point input return an empty vec. The ring repeats its first point.
    /// `taper_ends` pinches the stroke to a point and rounds the caps. Highlighter strokes pass false so the ends stay full width and square.
    pub fn stroke_outline(
        points: &[[f64; 2]],
        pressures: &[f64],
        base_width: f64,
        taper_ends: bool,
    ) -> Vec<[f64; 2]> {
        let n = points.len();
        if n < 2 || base_width.is_nan() || base_width <= 0.0 {
            return Vec::new();
        }
        let mut run = vec![0.0; n];
        for i in 1..n {
            let dx = points[i][0] - points[i - 1][0];
            let dy = points[i][1] - points[i - 1][1];
            run[i] = run[i - 1] + (dx * dx + dy * dy).sqrt();
        }
        let total = run[n - 1];
        if total.is_nan() || total <= 1e-6 {
            return Vec::new();
        }
        let taper = if taper_ends { base_width.min(total / 2.0) } else { 0.0 };
        let mut left = Vec::with_capacity(n);
        let mut right = Vec::with_capacity(n);
        let mut radii = Vec::with_capacity(n);
        for i in 0..n {
            let prev = points[i.saturating_sub(1)];
            let next = points[(i + 1).min(n - 1)];
            let (dx, dy) = unit(next[0] - prev[0], next[1] - prev[1]);
            let (px, py) = (-dy, dx);
            let p = if i < pressures.len() { clamp01(pressures[i]) } else { 0.5 };
            let mut radius = stroke_radius(base_width, p);
            let ts = if run[i] < taper { ease_start(run[i] / taper) } else { 1.0 };
            let te = if total - run[i] < taper {
                ease_end((total - run[i]) / taper)
            } else {
                1.0
            };
            radius = MIN_RADIUS.max(radius * ts.min(te));
            radii.push(radius);
            let (x, y) = (points[i][0], points[i][1]);
            left.push([x + px * radius, y + py * radius]);
            right.push([x - px * radius, y - py * radius]);
        }
        let mut poly = left;
        right.reverse();
        if taper_ends {
            let (edx, edy) = unit(
                points[n - 1][0] - points[n - 2][0],
                points[n - 1][1] - points[n - 2][1],
            );
            let (sdx, sdy) = unit(points[1][0] - points[0][0], points[1][1] - points[0][1]);
            poly.extend(semicircle(
                points[n - 1][0],
                points[n - 1][1],
                edx,
                edy,
                radii[n - 1],
            ));
            poly.extend(right);
            poly.extend(semicircle(points[0][0], points[0][1], -sdx, -sdy, radii[0]));
        } else {
            poly.extend(right);
        }
        if poly.len() < 3 {
            return Vec::new();
        }
        let first = poly[0];
        poly.push(first);
        poly
    }

    #[cfg(test)]
    mod tests {
        use super::stroke_outline;

        #[test]
        fn constant_pressure_stroke_is_a_closed_polygon() {
            let pts = [[0.0, 0.0], [10.0, 0.0], [20.0, 0.0], [30.0, 1.0]];
            let pressure = [0.5, 0.5, 0.5, 0.5];
            let poly = stroke_outline(&pts, &pressure, 4.0, true);
            assert!(poly.len() >= 8, "len {}", poly.len());
            let a = poly[0];
            let b = poly[poly.len() - 1];
            assert!((a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
            let min_y = poly.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
            let max_y = poly.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
            assert!(max_y > min_y + 1.0, "{min_y}..{max_y}");
        }

        #[test]
        fn empty_and_one_point_do_not_panic() {
            assert!(stroke_outline(&[], &[], 3.0, true).is_empty());
            assert!(stroke_outline(&[[1.0, 2.0]], &[1.0], 3.0, true).is_empty());
            assert!(stroke_outline(&[[1.0, 2.0]], &[], 3.0, true).is_empty());
            assert!(stroke_outline(&[[0.0, 0.0], [0.0, 0.0]], &[0.5, 0.5], 2.0, true).is_empty());
            assert!(stroke_outline(&[[0.0, 0.0], [1.0, 0.0]], &[], 0.0, true).is_empty());
        }

        #[test]
        fn highlighter_ends_are_square() {
            let poly = stroke_outline(&[[0.0, 0.0], [30.0, 0.0]], &[], 10.0, false);
            let max_x = poly.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
            let min_x = poly.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
            assert!(max_x < 30.5, "round cap would pass the end, max_x {max_x}");
            assert!(min_x > -0.5, "round cap would pass the start, min_x {min_x}");
        }
    }
}

/// A collapsed fold on paper: a small page-with-lines mark and its label (L1, ...).
fn draw_fold_marker(layer: &mut Layer, x: f64, y: f64, label: Option<&str>, map: &Mapper, scale: f64) {
    let mark = |kind: DrawingItem| crate::note::DrawingObject {
        id: String::new(),
        x: x + 6.0,
        y: y + 4.0,
        z: 0,
        item: kind,
        locked: false,
        extra: Default::default(),
    };
    let ink = "#6f6a60";
    draw_drawing(
        layer,
        &mark(DrawingItem::Shape { shape: "rect".into(), w: 15.0, h: 19.0, width: 1.4, color: ink.into(), fill: None }),
        map,
        scale,
    );
    for (dy, w) in [(9.0, 9.0), (13.0, 6.0)] {
        draw_drawing(
            layer,
            &mark(DrawingItem::Stroke {
                points: vec![[3.0, dy], [3.0 + w, dy]],
                width: 1.4,
                color: ink.into(),
                highlighter: false,
                opacity: None,
                pressure: Vec::new(),
                parts: Vec::new(),
            }),
            map,
            scale,
        );
    }
    if let Some(label) = label {
        layer.set_fill_color(hex_color(&Some("#2a2722".into())));
        layer.use_text(pdf_text(label), (10.0 * scale) as f32, map.mm_x(x + 26.0), map.mm_y(y + 19.0), BuiltinFont::HelveticaBold);
    }
}

/// A file chip on paper: the frame, the file name, and its type and size.
fn draw_file_chip(layer: &mut Layer, f: &crate::note::FileObject, map: &Mapper, scale: f64) {
    let frame = crate::note::DrawingObject {
        id: f.id.clone(),
        x: f.x,
        y: f.y,
        z: f.z,
        item: DrawingItem::Shape {
            shape: "rect".into(),
            w: f.width,
            h: f.height,
            width: 1.0,
            color: "#c9c3b8".into(),
            fill: Some("#fbfaf6".into()),
        },
        locked: false,
        extra: Default::default(),
    };
    draw_drawing(layer, &frame, map, scale);
    let fits = (((f.width - 28.0) / 6.6).floor().max(4.0)) as usize;
    let mut name: String = f.name.chars().take(fits).collect();
    if f.name.chars().count() > fits {
        name = format!("{}...", name.chars().take(fits.saturating_sub(3)).collect::<String>());
    }
    layer.set_fill_color(hex_color(&Some("#2a2722".into())));
    layer.use_text(pdf_text(&name), (10.5 * scale) as f32, map.mm_x(f.x + 14.0), map.mm_y(f.y + 22.0), BuiltinFont::Helvetica);
    let ext = Path::new(&f.name)
        .extension()
        .map(|e| e.to_string_lossy().to_uppercase())
        .unwrap_or_else(|| "FILE".into());
    layer.set_fill_color(hex_color(&Some("#8a8478".into())));
    layer.use_text(
        pdf_text(&format!("{ext} · {}", size_label(f.size))),
        (8.0 * scale) as f32,
        map.mm_x(f.x + 14.0),
        map.mm_y(f.y + 38.0),
        BuiltinFont::Helvetica,
    );
}

fn draw_drawing(
    layer: &mut Layer,
    d: &crate::note::DrawingObject,
    map: &Mapper,
    scale: f64,
) {
    let thickness = |w: f64| ((w * scale * 0.75) as f32).max(0.3);
    match &d.item {
        DrawingItem::Stroke {
            points,
            width,
            color,
            highlighter,
            opacity,
            pressure,
            parts,
        } => {
            if *highlighter {
                let alpha = opacity.unwrap_or(0.4).clamp(0.15, 0.72);
                let softened = soften_marker(color, alpha);
                let mut rings = Vec::new();
                let mut runs: Vec<&Vec<[f64; 2]>> = Vec::new();
                if points.len() >= 2 {
                    runs.push(points);
                }
                for part in parts {
                    if part.len() >= 2 {
                        runs.push(part);
                    }
                }
                for run in runs {
                    let outline = ink::stroke_outline(run, &[], *width, false);
                    if outline.len() >= 3 {
                        rings.push(
                            outline
                                .into_iter()
                                .map(|p| map.point(d.x + p[0], d.y + p[1]))
                                .collect(),
                        );
                    }
                }
                if !rings.is_empty() {
                    let multiply = layer.multiply.clone();
                    if let Some(gs) = &multiply {
                        layer.ops.push(Op::SaveGraphicsState);
                        layer.ops.push(Op::LoadGraphicsState { gs: gs.clone() });
                    }
                    layer.set_fill_color(hex_color(&Some(softened)));
                    // One fill, so crossings of the same marker do not stack.
                    fill_rings(layer, rings);
                    if multiply.is_some() {
                        layer.ops.push(Op::RestoreGraphicsState);
                    }
                    return;
                }
            }
            if !*highlighter && points.len() >= 2 && !pressure.is_empty() {
                let outline = ink::stroke_outline(points, pressure, *width, true);
                if outline.len() >= 3 {
                    layer.set_fill_color(hex_color(&Some(color.clone())));
                    fill_polygon(
                        layer,
                        outline
                            .into_iter()
                            .map(|p| map.point(d.x + p[0], d.y + p[1]))
                            .collect(),
                    );
                    return;
                }
            }
            let multiply = layer.multiply.clone().filter(|_| *highlighter);
            if let Some(gs) = &multiply {
                layer.ops.push(Op::SaveGraphicsState);
                layer.ops.push(Op::LoadGraphicsState { gs: gs.clone() });
            }
            layer.set_outline_color(hex_color(&Some(color.clone())));
            layer.set_outline_thickness(thickness(*width));
            // Match canvas StrokeInk: round caps on pen, butt on highlighter.
            set_stroke_style(
                layer,
                if *highlighter {
                    LineCapStyle::Butt
                } else {
                    LineCapStyle::Round
                },
                LineJoinStyle::Round,
            );
            stroke_path(
                layer,
                points
                    .iter()
                    .map(|p| map.point(d.x + p[0], d.y + p[1]))
                    .collect(),
                false,
            );
            if multiply.is_some() {
                layer.ops.push(Op::RestoreGraphicsState);
            }
        }
        DrawingItem::Shape {
            shape,
            w,
            h,
            width,
            color,
            fill,
        } => {
            layer.set_outline_color(hex_color(&Some(color.clone())));
            layer.set_outline_thickness(thickness(*width));
            set_stroke_style(layer, LineCapStyle::Butt, LineJoinStyle::Miter);
            let pts: Vec<[f64; 2]> = match shape.as_str() {
                "ellipse" => ellipse_points(d.x + w / 2.0, d.y + h / 2.0, w / 2.0, h / 2.0),
                "triangle" => vec![
                    [d.x + w / 2.0, d.y],
                    [d.x + w, d.y + h],
                    [d.x, d.y + h],
                ],
                "diamond" => vec![
                    [d.x + w / 2.0, d.y],
                    [d.x + w, d.y + h / 2.0],
                    [d.x + w / 2.0, d.y + h],
                    [d.x, d.y + h / 2.0],
                ],
                _ => vec![
                    [d.x, d.y],
                    [d.x + w, d.y],
                    [d.x + w, d.y + h],
                    [d.x, d.y + h],
                ],
            };
            if let Some(f) = fill {
                layer.set_fill_color(hex_color(&Some(f.clone())));
                fill_polygon(layer, pts.iter().map(|p| map.point(p[0], p[1])).collect());
            }
            stroke_path(
                layer,
                pts.iter().map(|p| map.point(p[0], p[1])).collect(),
                true,
            );
        }
        DrawingItem::Arrow {
            tail,
            head,
            c1,
            c2,
            width,
            color,
            head_style,
            tail_style,
            body,
            shaft,
        } => {
            layer.set_outline_color(hex_color(&Some(color.clone())));
            set_stroke_style(layer, LineCapStyle::Round, LineJoinStyle::Round);
            let abs = |p: &[f64; 2]| [d.x + p[0], d.y + p[1]];
            let t = abs(tail);
            let a = abs(c1);
            let b = abs(c2);
            let h = abs(head);
            let double = body.as_deref() == Some("double");
            // Each line of a ⇒ body is half the stroke. The tip below uses the original width.
            layer.set_outline_thickness(thickness(if double { (*width * 0.5).max(0.6) } else { *width }));
            // The centerline the head sits on: the free shaft, or the bezier sampled like
            // frontend `cubicPoints`. Its length (not the chord) sizes a very short arrow's head.
            let line: Vec<[f64; 2]> = if shaft.len() >= 2 {
                shaft.iter().map(&abs).collect()
            } else {
                cubic_points(t, a, b, h, 28)
            };
            let chord = path_length(&line);
            let reach = if head_style == "none" { 0.0 } else { arrow_reach(chord, *width) };
            let trim = if head_style == "open" { reach * 0.2 } else { reach * 0.62 };
            if shaft.len() >= 2 {
                let raw: Vec<[f64; 2]> = shaft.iter().map(&abs).collect();
                let pts = trim_end(&raw, trim);
                let paint = |layer: &mut Layer, shift: [f64; 2]| {
                    stroke_path(
                        layer,
                        pts.iter().map(|p| map.point(p[0] + shift[0], p[1] + shift[1])).collect(),
                        false,
                    );
                };
                if double {
                    let gap = (*width * 1.05).max(2.6);
                    let (dx, dy) = (h[0] - t[0], h[1] - t[1]);
                    let len = (dx * dx + dy * dy).sqrt().max(0.001);
                    let (nx, ny) = (-dy / len * gap / 2.0, dx / len * gap / 2.0);
                    paint(layer, [nx, ny]);
                    paint(layer, [-nx, -ny]);
                } else {
                    paint(layer, [0.0, 0.0]);
                }
            } else if double {
                let gap = (*width * 1.05).max(2.6);
                let (dx, dy) = (h[0] - t[0], h[1] - t[1]);
                let len = (dx * dx + dy * dy).sqrt().max(0.001);
                let (nx, ny) = (-dy / len * gap / 2.0, dx / len * gap / 2.0);
                let end = pull_back(b, h, trim);
                for (sx, sy) in [(nx, ny), (-nx, -ny)] {
                    stroke_cubic(
                        layer,
                        map.point(t[0] + sx, t[1] + sy),
                        map.point(a[0] + sx, a[1] + sy),
                        map.point(b[0] + sx, b[1] + sy),
                        map.point(end[0] + sx, end[1] + sy),
                    );
                }
            } else {
                let end = pull_back(b, h, trim);
                stroke_cubic(
                    layer,
                    map.point(t[0], t[1]),
                    map.point(a[0], a[1]),
                    map.point(b[0], b[1]),
                    map.point(end[0], end[1]),
                );
            }
            if double {
                layer.set_outline_thickness(thickness(*width));
            }
            layer.set_fill_color(hex_color(&Some(color.clone())));
            // Aim along the end of the line, not the last tiny mouse segment.
            // The tail still uses the control point.
            let tip = if shaft.len() >= 2 {
                abs(shaft.last().unwrap_or(head))
            } else {
                h
            };
            if head_style != "none" {
                // Aim along the last stretch of the line (as long as the head), tip on the end.
                let back = aim_back(&line, arrow_reach(chord, *width).max(3.0));
                let from = directed_from(back, tip, line[0]);
                arrow_head(layer, map, from, tip, *width, head_style, chord);
            }
            if tail_style != "none" {
                arrow_head(layer, map, a, t, *width, "full", chord);
            }
        }
    }
}

/// Same reach as frontend `arrowReach`: 6px + 2.5px per stroke-px, whatever the length;
/// only a very short shaft (head over 40% of it) shrinks it.
fn arrow_reach(len: f64, width: f64) -> f64 {
    if len.is_nan() || len <= 1.0 {
        return (width * 1.6).max(3.0);
    }
    let ideal = (8.0_f64).max(6.0 + width * 2.5);
    ideal.min(len * 0.4)
}

fn path_length(pts: &[[f64; 2]]) -> f64 {
    pts.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt()).sum()
}

/// Matches frontend `cubicPoints`.
fn cubic_points(p0: [f64; 2], c1: [f64; 2], c2: [f64; 2], p1: [f64; 2], steps: usize) -> Vec<[f64; 2]> {
    (0..=steps)
        .map(|i| {
            let u = i as f64 / steps as f64;
            let m = 1.0 - u;
            let (b0, b1, b2, b3) = (m * m * m, 3.0 * m * m * u, 3.0 * m * u * u, u * u * u);
            [
                b0 * p0[0] + b1 * c1[0] + b2 * c2[0] + b3 * p1[0],
                b0 * p0[1] + b1 * c1[1] + b2 * c2[1] + b3 * p1[1],
            ]
        })
        .collect()
}

/// Stable 0..1 wobble. Matches frontend `wobble` (floor, not Rust `fract`, so negatives stay in range).
fn wobble(seed: f64) -> f64 {
    let x = (seed * 12.9898).sin() * 43758.5453;
    x - x.floor()
}

/// Drop `dist` off the end of a polyline. Matches frontend `trimEnd`.
fn trim_end(pts: &[[f64; 2]], dist: f64) -> Vec<[f64; 2]> {
    if pts.len() < 2 || dist <= 0.5 {
        return pts.to_vec();
    }
    let mut out = pts.to_vec();
    let mut left = dist;
    while out.len() >= 2 && left > 0.0 {
        let a = out[out.len() - 2];
        let b = out[out.len() - 1];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let seg = (dx * dx + dy * dy).sqrt();
        if seg > left + 0.01 {
            let t = (seg - left) / seg;
            let last = out.len() - 1;
            out[last] = [a[0] + dx * t, a[1] + dy * t];
            break;
        }
        left -= seg;
        out.pop();
    }
    if out.len() >= 2 { out } else { pts[..2].to_vec() }
}

/// Shorten a cubic's end along its end tangent (c2 → head) so the shaft stops inside the tip.
fn pull_back(anchor: [f64; 2], end: [f64; 2], dist: f64) -> [f64; 2] {
    if dist <= 0.5 {
        return end;
    }
    let dx = end[0] - anchor[0];
    let dy = end[1] - anchor[1];
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.001 {
        return end;
    }
    let d = dist.min(len * 0.85);
    let t = (len - d) / len;
    [anchor[0] + dx * t, anchor[1] + dy * t]
}

/// The point `need` px (straight distance) back from the line's end, interpolated.
/// Matches frontend `aimBack`. A shorter line returns its first point.
fn aim_back(pts: &[[f64; 2]], need: f64) -> [f64; 2] {
    let n = pts.len();
    if n == 0 {
        return [0.0, 0.0];
    }
    let end = pts[n - 1];
    let dist = |p: [f64; 2]| ((p[0] - end[0]).powi(2) + (p[1] - end[1]).powi(2)).sqrt();
    for i in (0..n.saturating_sub(1)).rev() {
        let p = pts[i];
        let d = dist(p);
        if d >= need {
            let q = pts[i + 1];
            let dq = dist(q);
            let t = if d - dq > 1e-6 { (need - dq) / (d - dq) } else { 1.0 };
            return [q[0] + (p[0] - q[0]) * t, q[1] + (p[1] - q[1]) * t];
        }
    }
    pts[0]
}

/// Keep a real direction. A look-back that landed on the tip falls back to `start`.
fn directed_from(back: [f64; 2], tip: [f64; 2], start: [f64; 2]) -> [f64; 2] {
    let dx = tip[0] - back[0];
    let dy = tip[1] - back[1];
    if dx * dx + dy * dy < 1.0e-6 { start } else { back }
}

/// Tip matching frontend `arrowHeadPoints`. `from` → `tip` is the pointing direction.
/// `shaft_len` is the whole shaft chord, so the head isn't sized off the last segment.
/// Open is two strokes. Drawn and full are filled. Legacy "arrow" stays the triangle.
fn arrow_head(
    layer: &mut Layer,
    map: &Mapper,
    from: [f64; 2],
    tip: [f64; 2],
    width: f64,
    style: &str,
    shaft_len: f64,
) {
    let dx = tip[0] - from[0];
    let dy = tip[1] - from[1];
    let seg = (dx * dx + dy * dy).sqrt();
    if seg < 0.001 {
        return;
    }
    let (ux, uy) = (dx / seg, dy / seg);
    let reach = arrow_reach(shaft_len.max(seg), width);
    let (px, py) = (-uy, ux);
    let at = |along: f64, side: f64| {
        [
            tip[0] + ux * along * reach + px * side * reach,
            tip[1] + uy * along * reach + py * side * reach,
        ]
    };
    let poly: Vec<[f64; 2]> = if style == "drawn" {
        // Blunt nose, long barb / short barb, concave notch. Same fractions as drawGeom.ts.
        const SKETCH: [(f64, f64); 15] = [
            (0.0, 0.07),
            (-0.37, 0.31),
            (-0.65, 0.50),
            (-0.92, 0.58),
            (-0.96, 0.39),
            (-0.69, 0.21),
            (-0.48, 0.07),
            (-0.42, -0.04),
            (-0.61, -0.13),
            (-0.85, -0.25),
            (-0.88, -0.40),
            (-0.80, -0.42),
            (-0.53, -0.34),
            (-0.18, -0.19),
            (0.0, -0.04),
        ];
        let s = tip[0] * 12.3 + tip[1] * 4.7 + from[0] * 0.3 + from[1];
        SKETCH
            .iter()
            .enumerate()
            .map(|(i, (along, side))| {
                let nose = i == 0 || i == SKETCH.len() - 1;
                let i = i as f64;
                // The nose stays on the line end; the rest wobbles a little.
                let ja = if nose { 0.0 } else { (wobble(s + i * 2.2) - 0.5) * 0.08 };
                let js = (wobble(s + i * 2.2 + 9.1) - 0.5) * 0.08;
                at((along + ja).min(0.0), (side + js) * 0.6)
            })
            .collect()
    } else {
        let wing = reach * if style == "open" { 0.42 } else { 0.36 };
        let base = at(-1.0, 0.0);
        vec![tip, [base[0] + px * wing, base[1] + py * wing], [base[0] - px * wing, base[1] - py * wing]]
    };
    if style == "open" {
        let left = poly[1];
        let right = poly[2];
        stroke_path(layer, vec![map.point(tip[0], tip[1]), map.point(left[0], left[1])], false);
        stroke_path(layer, vec![map.point(tip[0], tip[1]), map.point(right[0], right[1])], false);
        return;
    }
    fill_polygon(layer, poly.into_iter().map(|p| map.point(p[0], p[1])).collect());
}

#[derive(Debug, Clone, Serialize)]
pub struct PageRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Canvas -> sheet scale of this page.
    pub scale: f64,
    /// Where the area starts inside the margins (DIP; slides are centred).
    pub ox: f64,
    pub oy: f64,
    /// Only the area shows (a slide page); otherwise content may run past the cut.
    pub clip: bool,
    /// When set, the page shows only these objects (not PDFs) ...
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<String>>,
    /// ... and only these PDF pages (canvas x, y, w, h).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdf_slots: Option<Vec<[f64; 4]>>,
    /// A fold appendix sheet: what it shows instead of a canvas area (see `fold_appendix`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sections: Option<Vec<FoldSection>>,
}

/* ── Folds in the PDF (specs/export.md "Folds") ──
   A collapsed fold prints as its marker with a label (L1, L2, ... in reading order), and its
   contents follow the note's pages under that label, so nothing in a fold is lost on paper.
   Open folds print in place as before. */

/// The fold marker on the page (the in-app chevron button).
const FOLD_MARK_DIP: f64 = 28.0;
/// Marker plus its label: what a collapsed fold takes up on the page.
const FOLD_MARK_W_DIP: f64 = 60.0;
/// Heading line above each fold in the appendix.
pub const FOLD_HEAD_DIP: f64 = 26.0;
/// Space between two folds on one appendix sheet.
const FOLD_GAP_DIP: f64 = 18.0;
/// Room kept around a fold's contents.
const FOLD_PAD_DIP: f64 = 8.0;

/// Top-left of a collapsed fold's marker. The editor stores it apart from the frame.
fn fold_marker_xy(g: &GroupObject) -> (f64, f64) {
    let get = |k: &str, d: f64| g.extra.get(k).and_then(|v| v.as_f64()).filter(|v| v.is_finite()).unwrap_or(d);
    (get("marker_x", g.x), get("marker_y", g.y))
}

/// A collapsed fold with something to show, and its label.
#[derive(Debug, Clone)]
struct FoldEntry {
    id: String,
    label: String,
    /// Members drawn in the appendix, other than PDFs.
    ids: Vec<String>,
    /// PDF members' pages: (PDF id, slot index) and canvas (x, y, w, h).
    slots: Vec<((String, usize), [f64; 4])>,
    /// What the members show, padded (canvas x, y, w, h).
    area: (f64, f64, f64, f64),
    marker: (f64, f64),
}

/// Collapsed folds that hold visible content, labelled L1, L2, ... in reading order of their
/// markers. Empty folds keep a plain marker and are not listed.
fn fold_entries(note: &NoteFile) -> Vec<FoldEntry> {
    let objects = &note.doc.canvas.objects;
    let by_id: HashMap<&str, &CanvasObject> = objects.iter().map(|o| (o.id(), o)).collect();
    let mut out = Vec::new();
    for obj in objects {
        let CanvasObject::Group(g) = obj else { continue };
        if !g.collapsed {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut grow = |(x, y, w, h): (f64, f64, f64, f64)| {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + w);
            y1 = y1.max(y + h);
        };
        let (mut ids, mut slots) = (Vec::new(), Vec::new());
        for cid in &g.children {
            let Some(c) = by_id.get(cid.as_str()) else { continue };
            match c {
                CanvasObject::Group(_) => {}
                CanvasObject::Pdf(p) => {
                    for (i, sl) in p.slots().into_iter().enumerate() {
                        let r = [p.x + sl.x, p.y + sl.y, sl.w, sl.h];
                        grow((r[0], r[1], r[2], r[3]));
                        slots.push(((p.id.clone(), i), r));
                    }
                }
                _ => {
                    let Some(b) = shown_box(c) else { continue };
                    grow(b);
                    ids.push(cid.clone());
                }
            }
        }
        if ids.is_empty() && slots.is_empty() {
            continue;
        }
        let p = FOLD_PAD_DIP;
        out.push(FoldEntry {
            id: g.id.clone(),
            label: String::new(),
            ids,
            slots,
            area: (x0 - p, y0 - p, x1 - x0 + 2.0 * p, y1 - y0 + 2.0 * p),
            marker: fold_marker_xy(g),
        });
    }
    sort_by_reading_order(&mut out, |e| (e.marker.0, e.marker.1, FOLD_MARK_DIP, FOLD_MARK_DIP));
    for (i, e) in out.iter_mut().enumerate() {
        e.label = format!("L{}", i + 1);
    }
    out
}

/// Fold id -> label, for the markers on the pages.
pub fn fold_label_map(note: &NoteFile) -> HashMap<String, String> {
    fold_entries(note).into_iter().map(|e| (e.id, e.label)).collect()
}

/// One fold (or a part of a tall one) on an appendix sheet.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoldSection {
    /// The fold (its members are drawn although it is collapsed).
    pub fold: String,
    pub label: String,
    /// A later part of a fold too tall for one sheet.
    pub continued: bool,
    /// The note page (1-based) its marker is on.
    pub from_page: Option<usize>,
    /// Canvas area shown.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub scale: f64,
    /// Top-left of the heading on the sheet (DIP from the sheet's edge); the area follows
    /// `FOLD_HEAD_DIP` below it.
    pub left: f64,
    pub top: f64,
    /// Members to draw (they are hidden on the note's own pages) ...
    pub ids: Vec<String>,
    /// ... and PDF member pages (canvas x, y, w, h).
    pub pdf_slots: Vec<[f64; 4]>,
    /// Those PDF pages as (PDF id, slot index), for the built-in exporter.
    #[serde(skip)]
    slot_keys: Vec<(String, usize)>,
}

/// The note page (1-based) a fold's marker is drawn on.
fn marker_page(e: &FoldEntry, main: &[PageSpec]) -> Option<usize> {
    let (mx, my) = e.marker;
    main.iter()
        .position(|p| {
            let on = my >= p.top && my < p.bottom && mx + FOLD_MARK_DIP >= p.left && mx <= p.right;
            on && p.only.as_ref().is_none_or(|f| f.ids.contains(&e.id))
        })
        .map(|i| i + 1)
}

/// Appendix sheets for a note's collapsed folds, in label order. Folds stack on a sheet while
/// they fit; one that does not starts a new sheet; one taller than a sheet runs on over the
/// next ones, cut where no text line or drawing is split (`page_cuts`). Contents keep their
/// size unless wider than the sheet.
fn fold_appendix(note: &NoteFile, sheet: Sheet, main: &[PageSpec]) -> Vec<Vec<FoldSection>> {
    let (content_w, content_h) = (sheet.content_w(), sheet.content_h());
    let mut sheets: Vec<Vec<FoldSection>> = Vec::new();
    let mut cur: Vec<FoldSection> = Vec::new();
    let mut used = 0.0_f64;
    for e in fold_entries(note) {
        let (ax, ay, aw, ah) = e.area;
        let scale = if aw > content_w { content_w / aw } else { 1.0 };
        let from_page = marker_page(&e, main);
        let part = |y: f64, h: f64, continued: bool, at: f64| FoldSection {
            fold: e.id.clone(),
            label: e.label.clone(),
            continued,
            from_page,
            x: ax,
            y,
            w: aw,
            h,
            scale,
            left: MARGIN_DIP,
            top: MARGIN_DIP + at,
            ids: e.ids.clone(),
            pdf_slots: e.slots.iter().map(|(_, r)| *r).collect(),
            slot_keys: e.slots.iter().map(|(k, _)| k.clone()).collect(),
        };
        let need = FOLD_HEAD_DIP + ah * scale;
        let gap = if cur.is_empty() { 0.0 } else { FOLD_GAP_DIP };
        if used + gap + need <= content_h {
            cur.push(part(ay, ah, false, used + gap));
            used += gap + need;
            continue;
        }
        if need <= content_h {
            if !cur.is_empty() {
                sheets.push(std::mem::take(&mut cur));
            }
            cur.push(part(ay, ah, false, 0.0));
            used = need;
            continue;
        }
        // Taller than a sheet: begin in the space left when there is a fair amount of it.
        let room = content_h - used - gap - FOLD_HEAD_DIP;
        let here = !cur.is_empty() && room >= content_h / 3.0;
        if !cur.is_empty() && !here {
            sheets.push(std::mem::take(&mut cur));
        }
        let filter = PageFilter {
            ids: e.ids.iter().cloned().collect(),
            slots: e.slots.iter().map(|(k, _)| k.clone()).collect(),
        };
        let span = (content_h - FOLD_HEAD_DIP) / scale;
        let first_span = if here { room / scale } else { span };
        let cuts = page_cuts(note, ay, ay + ah, first_span, span, Some(&filter));
        for (i, &top) in cuts.iter().enumerate() {
            let bottom = cuts.get(i + 1).copied().unwrap_or(ay + ah);
            if i == 0 && here {
                cur.push(part(top, bottom - top, false, used + gap));
                sheets.push(std::mem::take(&mut cur));
            } else {
                sheets.push(vec![part(top, bottom - top, i > 0, 0.0)]);
            }
        }
        // The last part may have room left for the next fold.
        if let Some(last) = sheets.pop() {
            used = FOLD_HEAD_DIP + last[0].h * scale;
            cur = last;
        }
    }
    if !cur.is_empty() {
        sheets.push(cur);
    }
    sheets
}

/// One export page: the canvas area it shows and where that lands on the sheet.
#[derive(Clone, Debug)]
struct PageSpec {
    /// Canvas x drawn at the left margin (before `off_x`).
    origin_x: f64,
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
    scale: f64,
    off_x: f64,
    off_y: f64,
    clip: bool,
    /// Set when the note mixes main-PDF pages with other content: what this page draws.
    only: Option<std::sync::Arc<PageFilter>>,
}

/// What a page draws when main-PDF pages and the rest of the note are paged apart.
/// Every object belongs to exactly one kind of page, so nothing is cut off or drawn twice.
#[derive(Debug, Default)]
struct PageFilter {
    /// Objects other than PDFs.
    ids: HashSet<String>,
    /// PDF pages, as (PDF id, page slot index).
    slots: HashSet<(String, usize)>,
}

/// Pages of a note. Pages of a main PDF (see `pdf_pages_layout`) get an export page each;
/// everything else is cut top to bottom at the page width.
fn note_pages(note: &NoteFile, sheet: Sheet, with_title: bool) -> Vec<PageSpec> {
    if let Some(pg) = parse_paged(note) {
        let stride = pg.h + pg.gap;
        return (0..pg.count)
            .map(|i| {
                let top = i as f64 * stride;
                PageSpec {
                    origin_x: 0.0,
                    left: 0.0,
                    top,
                    right: pg.w,
                    bottom: top + pg.h,
                    scale: 1.0,
                    off_x: 0.0,
                    off_y: 0.0,
                    clip: true,
                    only: None,
                }
            })
            .collect();
    }
    if let Some(pages) = pdf_pages_layout(note, sheet, with_title) {
        return pages;
    }
    let (bx, by, bw, bh) = page_content_bbox(note).unwrap_or_else(|| empty_pagination_bbox(sheet));
    let scale = sheet.scale(note, bw);
    let (first_span, full_span, _) = paginate_spans(bh, scale, with_title, sheet);
    let cuts = page_cuts(note, by, by + bh, first_span, full_span, None);
    cuts.iter()
        .enumerate()
        .map(|(i, &top)| PageSpec {
            origin_x: bx,
            left: f64::NEG_INFINITY,
            top,
            right: f64::INFINITY,
            bottom: cuts.get(i + 1).copied().unwrap_or(by + bh),
            scale,
            off_x: 0.0,
            off_y: 0.0,
            clip: false,
            only: None,
        })
        .collect()
}

/// Extent of what an object shows, for deciding which page it belongs to. Text is its
/// laid-out lines (its box is a fixed 80px); strokes get a little room for their width.
/// A collapsed fold shows its marker and label; an open fold shows only its members.
fn shown_box(obj: &CanvasObject) -> Option<(f64, f64, f64, f64)> {
    match obj {
        CanvasObject::Group(g) if g.collapsed => {
            let (x, y) = fold_marker_xy(g);
            Some((x, y, FOLD_MARK_W_DIP, FOLD_MARK_DIP))
        }
        CanvasObject::Group(_) | CanvasObject::Pdf(_) => None,
        CanvasObject::Text(t) => {
            let (mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY);
            for f in layout_text_object(t) {
                if f.text.trim().is_empty() {
                    continue;
                }
                let top = f.y - f.size_pt * 0.95;
                y0 = y0.min(top);
                y1 = y1.max(top + f.size_pt * (96.0 / 72.0) * 1.35);
            }
            y0.is_finite().then(|| (t.x, y0, t.width.max(1.0), y1 - y0))
        }
        CanvasObject::Drawing(_) => {
            let (x, y, w, h) = obj.bbox();
            Some((x - 4.0, y - 4.0, w + 8.0, h + 8.0))
        }
        _ => Some(obj.bbox()),
    }
}

/// A PDF is the main thing on the note (its pages get an export page each) when its pages
/// are big and about as wide as the note: a lecture PDF with notes around it, not a small
/// PDF placed among handwriting or two PDFs side by side.
fn is_main_pdf(widest_page: f64, note_w: f64) -> bool {
    widest_page >= 320.0 && widest_page >= 0.55 * note_w
}

/// Pages for notes with a main PDF (see `is_main_pdf`), portrait or landscape:
/// - Each main-PDF page gets its own export page. Its box is the PDF page plus the ink that
///   belongs to it (on the page, or touching it and running a bit past an edge), scaled
///   to fit the width or height and centred, so ink past an edge is never cut off: the
///   PDF shrinks a little to make room.
/// - Everything else (notes beside or between the PDFs, small PDFs) runs in the usual top
///   to bottom flow, with cuts that do not slice text lines, drawings or small-PDF pages.
/// - Pages follow the canvas from top to bottom; page 1 keeps room for the title.
///
/// Every object is drawn on exactly one kind of page (`PageFilter`).
fn pdf_pages_layout(note: &NoteFile, sheet: Sheet, with_title: bool) -> Option<Vec<PageSpec>> {
    use std::sync::Arc;
    type Rect = (f64, f64, f64, f64);
    let objects = &note.doc.canvas.objects;
    let hidden = crate::note::collapsed_child_ids(objects);
    let (_, _, note_w, _) = page_content_bbox(note)?;

    struct Main {
        pdf: String,
        idx: usize,
        rect: Rect,
        ink: Vec<Rect>,
        ids: HashSet<String>,
    }
    let mut mains: Vec<Main> = Vec::new();
    let mut flow = PageFilter::default();
    let mut flow_boxes: Vec<Rect> = Vec::new();
    // Tallest small-PDF page, which has to fit on one page.
    let mut flow_tallest: Vec<Rect> = Vec::new();
    for obj in objects {
        if hidden.contains(obj.id()) {
            continue;
        }
        if let CanvasObject::Pdf(pdf) = obj {
            let slots = pdf.slots();
            let widest = slots.iter().fold(0.0_f64, |m, s| m.max(s.w));
            for (idx, s) in slots.iter().enumerate() {
                let rect = (pdf.x + s.x, pdf.y + s.y, s.w.max(1.0), s.h.max(1.0));
                if is_main_pdf(widest, note_w) {
                    mains.push(Main { pdf: pdf.id.clone(), idx, rect, ink: Vec::new(), ids: HashSet::new() });
                } else {
                    flow.slots.insert((pdf.id.clone(), idx));
                    flow_boxes.push(rect);
                    flow_tallest.push(rect);
                }
            }
        }
    }
    if mains.is_empty() {
        return None;
    }

    let overlap = |a: Rect, b: Rect| {
        let w = (a.0 + a.2).min(b.0 + b.2) - a.0.max(b.0);
        let h = (a.1 + a.3).min(b.1 + b.3) - a.1.max(b.1);
        if w >= 0.0 && h >= 0.0 { Some(w * h) } else { None }
    };
    let grow = |r: Rect, dx: f64, dy: f64| (r.0 - dx, r.1 - dy, r.2 + 2.0 * dx, r.3 + 2.0 * dy);
    let inside = |a: Rect, b: Rect| a.0 >= b.0 && a.1 >= b.1 && a.0 + a.2 <= b.0 + b.2 && a.1 + a.3 <= b.1 + b.3;
    for obj in objects {
        if hidden.contains(obj.id()) || matches!(obj, CanvasObject::Pdf(_)) {
            continue;
        }
        let Some(b) = shown_box(obj) else { continue };
        // Ink belongs to a main-PDF page when it is on it or touches it (within `near`) and
        // runs past its edges by no more than about a third of the page.
        let mut best: Option<(usize, f64)> = None;
        for (k, m) in mains.iter().enumerate() {
            let near = (0.04 * m.rect.2.max(m.rect.3)).max(24.0);
            let Some(area) = overlap(b, grow(m.rect, near, near)) else { continue };
            if !inside(b, grow(m.rect, 0.35 * m.rect.2, 0.35 * m.rect.3)) {
                continue;
            }
            if best.is_none_or(|(_, a)| area > a) {
                best = Some((k, area));
            }
        }
        match best {
            Some((k, _)) => {
                mains[k].ink.push(b);
                mains[k].ids.insert(obj.id().to_string());
            }
            None => {
                flow.ids.insert(obj.id().to_string());
                flow_boxes.push(b);
            }
        }
    }

    // Flow content in bands: things that overlap top to bottom (or nearly) page together.
    flow_boxes.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut bands: Vec<(f64, f64, f64, f64)> = Vec::new();
    for b in flow_boxes {
        if let Some(last) = bands.last_mut() {
            if b.1 <= last.3 + 24.0 {
                last.0 = last.0.min(b.0);
                last.2 = last.2.max(b.0 + b.2);
                last.3 = last.3.max(b.1 + b.3);
                continue;
            }
        }
        bands.push((b.0, b.1, b.0 + b.2, b.1 + b.3));
    }

    // Canvas order: (top, left, Some(main index) | None for a band index).
    let mut order: Vec<(f64, f64, Result<usize, usize>)> = Vec::new();
    order.extend(mains.iter().enumerate().map(|(k, m)| (m.rect.1, m.rect.0, Ok(k))));
    order.extend(bands.iter().enumerate().map(|(k, b)| (b.1, b.0, Err(k))));
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));

    let avail_w = sheet.content_w();
    let title_h = if with_title { TITLE_BLOCK_DIP } else { 0.0 };
    let room_h = |first: bool| sheet.content_h() - if first { title_h } else { 0.0 };
    let flow = Arc::new(flow);
    let mut pages: Vec<PageSpec> = Vec::new();
    for (_, _, which) in order {
        match which {
            Ok(k) => {
                let m = &mains[k];
                let (mut x0, mut y0) = (m.rect.0, m.rect.1);
                let (mut x1, mut y1) = (m.rect.0 + m.rect.2, m.rect.1 + m.rect.3);
                for b in &m.ink {
                    x0 = x0.min(b.0);
                    y0 = y0.min(b.1);
                    x1 = x1.max(b.0 + b.2);
                    y1 = y1.max(b.1 + b.3);
                }
                let (w, h) = (x1 - x0, y1 - y0);
                let avail_h = room_h(pages.is_empty());
                let scale = (avail_w / w).min(avail_h / h);
                let mut only = PageFilter { ids: m.ids.clone(), slots: HashSet::new() };
                only.slots.insert((m.pdf.clone(), m.idx));
                pages.push(PageSpec {
                    origin_x: x0,
                    left: x0,
                    top: y0,
                    right: x1,
                    bottom: y1,
                    scale,
                    off_x: (avail_w - w * scale) / 2.0,
                    off_y: (avail_h - h * scale) / 2.0,
                    clip: true,
                    only: Some(Arc::new(only)),
                });
            }
            Err(k) => {
                // The usual flow: keep the size (shrink only to fit the width, or so a
                // small-PDF page fits on one page) and run on to more pages.
                let (x0, y0, x1, y1) = bands[k];
                let w = (x1 - x0).max(1.0);
                let mut scale = (avail_w / w).min(1.0);
                let tallest = flow_tallest
                    .iter()
                    .filter(|r| r.1 >= y0 - 0.5 && r.1 + r.3 <= y1 + 0.5)
                    .fold(0.0_f64, |t, r| t.max(r.3));
                if tallest * scale > room_h(true) && tallest > 0.0 {
                    scale = room_h(true) / tallest;
                }
                let first_span = room_h(pages.is_empty()) / scale;
                let full_span = sheet.content_h() / scale;
                let cuts = page_cuts(note, y0, y1, first_span, full_span, Some(flow.as_ref()));
                for (i, &top) in cuts.iter().enumerate() {
                    pages.push(PageSpec {
                        origin_x: x0,
                        left: x0,
                        top,
                        right: x1,
                        bottom: cuts.get(i + 1).copied().unwrap_or(y1),
                        scale,
                        off_x: 0.0,
                        off_y: 0.0,
                        clip: true,
                        only: Some(flow.clone()),
                    });
                }
            }
        }
    }
    Some(pages)
}

/// Page tops. A cut that would slice a text line, or an image or drawing that fits on a
/// page, moves up to just above it, but never by more than 40% of the page.
fn page_cuts(
    note: &NoteFile,
    top: f64,
    bottom: f64,
    first_span: f64,
    full_span: f64,
    only: Option<&PageFilter>,
) -> Vec<f64> {
    let hidden = crate::note::collapsed_child_ids(&note.doc.canvas.objects);
    // A filter that names a collapsed fold's member pages that member (the fold appendix).
    let listed = |o: &CanvasObject| {
        only.is_some_and(|f| f.ids.contains(o.id()) || f.slots.iter().any(|(pdf, _)| pdf == o.id()))
    };
    let mut lines: Vec<(f64, f64)> = Vec::new();
    let mut wholes: Vec<(f64, f64)> = Vec::new();
    for obj in &note.doc.canvas.objects {
        if hidden.contains(obj.id()) && !listed(obj) {
            continue;
        }
        if only.is_some_and(|f| !matches!(obj, CanvasObject::Pdf(_)) && !f.ids.contains(obj.id())) {
            continue;
        }
        match obj {
            CanvasObject::Text(t) => {
                for f in layout_text_object(t) {
                    if f.text.trim().is_empty() {
                        continue;
                    }
                    let y0 = f.y - f.size_pt * 0.95;
                    let y1 = y0 + f.size_pt * (96.0 / 72.0) * 1.35;
                    lines.push((y0, y1));
                }
            }
            CanvasObject::Image(_) | CanvasObject::Drawing(_) | CanvasObject::File(_) => {
                let (_, y, _, h) = obj.bbox();
                wholes.push((y, h));
            }
            _ => {}
        }
    }
    // PDF pages (slides) are kept whole: a cut may move up to any page top on the sheet.
    let pdf_pages: Vec<(f64, f64)> = match only {
        None => pdf_slot_spans(note),
        Some(f) => note
            .doc
            .canvas
            .objects
            .iter()
            .filter(|o| !hidden.contains(o.id()) || listed(o))
            .filter_map(|o| if let CanvasObject::Pdf(p) = o { Some(p) } else { None })
            .flat_map(|p| {
                p.slots()
                    .into_iter()
                    .enumerate()
                    .filter(|(i, _)| f.slots.contains(&(p.id.clone(), *i)))
                    .map(|(_, sl)| (p.y + sl.y, sl.h))
                    .collect::<Vec<_>>()
            })
            .collect(),
    };
    let mut cuts = vec![top];
    let mut y = top;
    let mut first = true;
    for _ in 0..200 {
        if bottom - y <= 0.5 {
            break;
        }
        let span = if first { first_span } else { full_span };
        first = false;
        let raw = y + span;
        if raw >= bottom - 0.5 {
            break;
        }
        let floor = raw - 0.4 * span;
        let mut best = raw;
        for (y0, y1) in &lines {
            if *y0 < raw && *y1 > raw && *y0 >= floor && *y0 < best {
                best = *y0;
            }
        }
        for (oy, h) in &wholes {
            if *h <= span && *oy < raw && *oy + *h > raw && *oy >= floor && *oy < best {
                best = *oy;
            }
        }
        for (oy, h) in &pdf_pages {
            if *h <= span && *oy < raw && *oy + *h > raw && *oy > y + 1.0 && *oy < best {
                best = *oy;
            }
        }
        if best <= y + 1.0 {
            best = raw;
        }
        cuts.push(best);
        y = best;
    }
    cuts
}

/// Content box for page cuts. Same union as `NoteFile::content_bbox`, but text
/// with no visible glyphs is skipped: `CanvasObject::bbox` gives every text box
/// 80px, so a blank one still stretched the page. Images, drawings, pdfs, and
/// non-empty text stay. A collapsed fold is only its marker.
fn page_content_bbox(note: &NoteFile) -> Option<(f64, f64, f64, f64)> {
    let hidden = crate::note::collapsed_child_ids(&note.doc.canvas.objects);
    let skips_empty_text = note.doc.canvas.objects.iter().any(|obj| {
        !hidden.contains(obj.id()) && matches!(obj, CanvasObject::Text(t) if text_content_empty(t))
    });
    // Nothing blank to ignore: the saved-note box is already the page box.
    if !skips_empty_text {
        return note.content_bbox();
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for obj in &note.doc.canvas.objects {
        if hidden.contains(obj.id()) {
            continue;
        }
        if let CanvasObject::Text(t) = obj {
            if text_content_empty(t) {
                continue;
            }
        }
        let (x, y, w, h) = if let CanvasObject::Group(g) = obj {
            if g.collapsed {
                let (mx, my) = fold_marker_xy(g);
                (mx, my, FOLD_MARK_W_DIP, FOLD_MARK_DIP)
            } else {
                obj.bbox()
            }
        } else {
            obj.bbox()
        };
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x + w);
        max_y = max_y.max(y + h);
    }
    if min_x.is_finite() {
        Some((min_x, min_y, max_x - min_x, max_y - min_y))
    } else {
        None
    }
}

/// No real content. Width fits the page (scale 1). Height stays strictly under the
/// titled first span — a fallback of `CONTENT_H_DIP` is one title-block too tall
/// and `page_cuts` opens a second, nearly empty page.
fn empty_pagination_bbox(sheet: Sheet) -> (f64, f64, f64, f64) {
    let (first_span, _, _) = paginate_spans(0.0, 1.0, true, sheet);
    (0.0, 0.0, sheet.content_w(), (first_span - 1.0).max(1.0))
}

/// Sheet size in DIP (96 dpi). Portrait A4, or landscape when the note asks for it.
pub fn sheet_dip(note: &NoteFile) -> (f64, f64) {
    let sheet = Sheet::of(note);
    (sheet.w, sheet.h)
}

pub const EXPORT_MARGIN_DIP: f64 = MARGIN_DIP;
pub const EXPORT_TITLE_BLOCK_DIP: f64 = TITLE_BLOCK_DIP;

/// Compute locked page rects for PDF Preview. Must match `export_pdf` with a title.
pub fn compute_pages(note: &NoteFile) -> Vec<PageRect> {
    layout_pages(note, true)
}

/// Page rectangles. `with_title` reserves the title band on the first page, the same
/// switch `export_pdf` uses when a title header is set.
pub fn layout_pages(note: &NoteFile, with_title: bool) -> Vec<PageRect> {
    let sheet = Sheet::of(note);
    let mut slot_rects: HashMap<(String, usize), [f64; 4]> = HashMap::new();
    for obj in &note.doc.canvas.objects {
        if let CanvasObject::Pdf(p) = obj {
            for (i, sl) in p.slots().into_iter().enumerate() {
                slot_rects.insert((p.id.clone(), i), [p.x + sl.x, p.y + sl.y, sl.w, sl.h]);
            }
        }
    }
    let main = note_pages(note, sheet, with_title);
    let appendix = fold_appendix(note, sheet, &main);
    let mut rects: Vec<PageRect> = main
        .into_iter()
        .map(|p| PageRect {
            ids: p.only.as_ref().map(|f| {
                let mut v: Vec<String> = f.ids.iter().cloned().collect();
                v.sort();
                v
            }),
            pdf_slots: p.only.as_ref().map(|f| {
                let mut keys: Vec<&(String, usize)> = f.slots.iter().collect();
                keys.sort();
                keys.into_iter().filter_map(|k| slot_rects.get(k).copied()).collect()
            }),
            x: p.origin_x,
            y: p.top,
            w: if p.clip { p.right - p.left } else { sheet.content_w() / p.scale },
            h: (p.bottom - p.top).max(1.0),
            scale: p.scale,
            ox: p.off_x,
            oy: p.off_y,
            clip: p.clip,
            sections: None,
        })
        .collect();
    // Fold appendix sheets: no canvas area of their own (an empty filter), only sections.
    rects.extend(appendix.into_iter().map(|sections| PageRect {
        x: 0.0,
        y: 0.0,
        w: sheet.content_w(),
        h: sheet.content_h(),
        scale: 1.0,
        ox: 0.0,
        oy: 0.0,
        clip: true,
        ids: Some(Vec::new()),
        pdf_slots: Some(Vec::new()),
        sections: Some(sections),
    }));
    rects
}

fn paginate_spans(bh: f64, scale: f64, with_title: bool, sheet: Sheet) -> (f64, f64, usize) {
    let content_h = sheet.content_h();
    let first_h = if with_title {
        content_h - TITLE_BLOCK_DIP
    } else {
        content_h
    };
    let first_span = first_h / scale;
    let full_span = content_h / scale;
    let n = if bh <= first_span {
        1
    } else {
        1 + ((bh - first_span) / full_span).ceil() as usize
    };
    (first_span, full_span, n.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::{Canvas, DrawingObject, ImageObject, NoteDocument, NoteMeta, TextObject};
    use std::collections::HashMap;

    fn note_with(objects: Vec<CanvasObject>, media: HashMap<String, Vec<u8>>) -> NoteFile {
        NoteFile {
            doc: NoteDocument {
                extra: Default::default(),
                format: "paperlike.note".into(),
                version: 1,
                meta: NoteMeta {
                    extra: Default::default(),
                    created: chrono::Utc::now(),
                    modified: chrono::Utc::now(),
                    app_version: "test".into(),
                },
                canvas: Canvas { extra: Default::default(), unknown_objects: Vec::new(), objects, paper: None },
            },
            media,
        }
    }

    fn run(text: &str) -> Run {
        Run {
            text: text.into(),
            ..Default::default()
        }
    }

    fn pdf_note_orient(orientation: Option<&str>, aspect: f64) -> NoteFile {
        let pdf: CanvasObject = serde_json::from_value(serde_json::json!({
            "type": "pdf", "id": "p1", "x": 0.0, "y": 0.0, "z": 1, "media": "m.pdf",
            "pages": [1, 2, 3, 4, 5], "aspects": vec![aspect; 5],
            "layout": "stack", "pageWidth": 900.0, "gap": 14.0
        }))
        .unwrap();
        let mut note = note_with(vec![pdf], HashMap::new());
        if let Some(o) = orientation {
            note.doc.canvas.extra.insert("page_orientation".into(), o.into());
        }
        note
    }

    fn slides_note(landscape: bool) -> NoteFile {
        pdf_note(landscape, 0.5625)
    }

    /// Five PDF pages of one aspect (height / width), 900 wide, stacked.
    fn pdf_note(landscape: bool, aspect: f64) -> NoteFile {
        pdf_note_orient(landscape.then_some("landscape"), aspect)
    }

    /// Every cut lands on a slide top, so no slide is split across pages.
    fn cuts_on_slide_tops(note: &NoteFile) -> bool {
        let tops: Vec<f64> = pdf_slot_spans(note).iter().map(|(y, _)| *y).collect();
        compute_pages(note).iter().all(|p| tops.iter().any(|t| (t - p.y).abs() < 0.01))
    }

    #[test]
    fn landscape_sheet_puts_one_slide_per_page() {
        let note = slides_note(true);
        let pages = compute_pages(&note);
        assert_eq!(pages.len(), 5);
        assert!(cuts_on_slide_tops(&note));
        let sheet = Sheet::LANDSCAPE;
        for (i, p) in pages.iter().enumerate() {
            // Exactly one slide, filling the width (16:9 is wider than the content box), centred.
            assert!(p.clip && (p.w - 900.0).abs() < 0.01 && (p.h - 506.25).abs() < 0.01, "page {i}: {p:?}");
            assert!((p.w * p.scale - sheet.content_w()).abs() < 0.01, "page {i} fills the width");
            let room = sheet.content_h() - if i == 0 { TITLE_BLOCK_DIP } else { 0.0 };
            assert!(p.oy >= 0.0 && p.h * p.scale + p.oy <= room + 0.01, "page {i} fits below the title");
        }
    }

    #[test]
    fn area_plan_single_then_lower_dpi_then_tiles() {
        let k = 175.0 / 96.0;
        // A screen-sized area: one image at full resolution.
        let one = plan_area_shots(10.0, 20.0, 800.0, 600.0, k);
        assert_eq!(one.len(), 1);
        assert!((one[0].k - k).abs() < 1e-9 && !one[0].overview);
        // Slightly too big: one image, a bit coarser, still above ~120 dpi.
        let fit = plan_area_shots(0.0, 0.0, 1500.0, 900.0, k);
        assert_eq!(fit.len(), 1);
        assert!(fit[0].k * 1500.0 <= AREA_MAX_SIDE + 1e-6 && fit[0].k >= AREA_MIN_SINGLE_K);
        // A long page: overview first, then tiles that cover the area exactly.
        let tiles = plan_area_shots(5.0, 7.0, 1000.0, 6000.0, k);
        assert!(tiles[0].overview && tiles.len() >= 3 && tiles.len() <= AREA_MAX_TILES + 1);
        let area: f64 = tiles[1..].iter().map(|t| t.w * t.h).sum();
        assert!((area - 6_000_000.0).abs() < 1e-3);
        for t in &tiles {
            assert!(t.w.max(t.h) * t.k <= AREA_MAX_SIDE + 1e-6, "{t:?}");
        }
    }

    #[test]
    fn area_render_draws_ink_at_the_mapped_pixels() {
        let line = CanvasObject::Drawing(DrawingObject {
            locked: false,
            extra: Default::default(),
            id: "d1".into(),
            x: 100.0,
            y: 100.0,
            z: 1,
            item: DrawingItem::Arrow {
                tail: [0.0, 50.0],
                head: [200.0, 50.0],
                c1: [60.0, 50.0],
                c2: [140.0, 50.0],
                width: 6.0,
                color: "#000000".into(),
                head_style: "none".into(),
                tail_style: "none".into(),
                body: None,
                shaft: Vec::new(),
            },
        });
        let k = 2.0;
        let (png, w, h) = render_area_png(&[line], &HashMap::new(), 50.0, 100.0, 300.0, 100.0, k).unwrap();
        assert_eq!((w, h), (600, 200));
        let img = image::load_from_memory(&png).unwrap().to_luma8();
        // Note point (200, 150) is on the line: pixel ((200-50)*2, (150-100)*2).
        assert!(img.get_pixel(300, 100)[0] < 100, "ink on the line");
        // Note point (200, 110) is blank paper.
        assert!(img.get_pixel(300, 20)[0] > 200, "paper off the line");
    }

    #[test]
    fn portrait_sheet_never_splits_a_slide() {
        let note = pdf_note_orient(Some("portrait"), 0.5625);
        assert!(cuts_on_slide_tops(&note));
    }

    #[test]
    fn auto_landscape_prefers_slides_unless_overridden() {
        assert_eq!(Sheet::of(&pdf_note_orient(None, 0.5625)), Sheet::LANDSCAPE);
        assert_eq!(Sheet::of(&pdf_note_orient(None, 1.414)), Sheet::PORTRAIT);
        assert_eq!(Sheet::of(&pdf_note_orient(Some("portrait"), 0.5625)), Sheet::PORTRAIT);
        // 60% wide area (3 * 100^2 * 0.5 = 15_000) vs 40% tall (1 * 100^2 * 1.0 = 10_000) -> landscape.
        let mixed_60 = note_with(
            vec![
                pdf_obj("w", 0.0, 0.0, 100.0, &[0.5, 0.5, 0.5]),
                pdf_obj("t", 0.0, 500.0, 100.0, &[1.0]),
            ],
            HashMap::new(),
        );
        assert_eq!(Sheet::of(&mixed_60), Sheet::LANDSCAPE);
        // Under 60% wide area -> portrait.
        let mixed_50 = note_with(
            vec![
                pdf_obj("w", 0.0, 0.0, 100.0, &[0.5, 0.5]),
                pdf_obj("t", 0.0, 500.0, 100.0, &[1.0]),
            ],
            HashMap::new(),
        );
        assert_eq!(Sheet::of(&mixed_50), Sheet::PORTRAIT);
    }

    fn stroke_obj(id: &str, pts: &[[f64; 2]]) -> CanvasObject {
        serde_json::from_value(serde_json::json!({
            "type": "drawing", "id": id, "x": 0.0, "y": 0.0, "z": 5,
            "item": { "kind": "stroke", "points": pts, "width": 3.0, "color": "#2060ff" }
        }))
        .unwrap()
    }

    fn pdf_obj(id: &str, x: f64, y: f64, width: f64, aspects: &[f64]) -> CanvasObject {
        let pages: Vec<u32> = (1..=aspects.len() as u32).collect();
        serde_json::from_value(serde_json::json!({
            "type": "pdf", "id": id, "x": x, "y": y, "z": 1, "media": format!("{id}.pdf"),
            "pages": pages, "aspects": aspects, "layout": "stack", "pageWidth": width, "gap": 14.0
        }))
        .unwrap()
    }

    #[test]
    fn markdown_carries_the_text_of_an_embedded_pdf() {
        let bytes = crate::pdftext::tests::pdf_with_pages(&["Support reactions first", "Cut the beam at x"]);
        let key = format!("media/{:016x}.pdf", 0xabcd_0000_0000_0000u64 + std::process::id() as u64);
        let mut note = NoteFile::new_empty();
        let pdf: crate::note::PdfObject = serde_json::from_value(serde_json::json!({
            "id": "p1", "x": 0.0, "y": 0.0, "z": 1, "media": key, "pages": [1, 2],
            "aspects": [1.4, 1.4], "layout": "stack", "pageWidth": 600.0, "gap": 14.0
        }))
        .unwrap();
        note.doc.canvas.objects.push(CanvasObject::Pdf(pdf));
        note.media.insert(key.clone(), bytes);
        let opts = ExportOptions { format: "md".into(), page_numbers: false, title_header: None, export_date: false, geometry_block: false };
        let md = note_to_md(&note, "Lecture", &opts).unwrap();
        assert!(md.contains("#### PDF page 1"), "{md}");
        assert!(md.contains("Support reactions first"));
        assert!(md.contains("#### PDF page 2") && md.contains("Cut the beam at x"));
        // A page the object does not show is left out.
        note.doc.canvas.objects.clear();
        let pdf: crate::note::PdfObject = serde_json::from_value(serde_json::json!({
            "id": "p2", "x": 0.0, "y": 0.0, "z": 1, "media": key, "pages": [2],
            "aspects": [1.4], "layout": "stack", "pageWidth": 600.0, "gap": 14.0
        }))
        .unwrap();
        note.doc.canvas.objects.push(CanvasObject::Pdf(pdf));
        let md = note_to_md(&note, "Lecture", &opts).unwrap();
        assert!(!md.contains("Support reactions first") && md.contains("Cut the beam at x"));
        let _ = std::fs::remove_file(crate::state::cache_dir("pdftext").join(format!("{}.json", &key[6..22])));
    }

    #[test]
    fn page_numbering_default_custom_and_old_notes() {
        let with = |extra: serde_json::Value| -> crate::note::PdfObject {
            let mut v = serde_json::json!({
                "id": "p", "x": 0.0, "y": 0.0, "z": 1, "media": "m.pdf", "pages": [1, 2],
                "aspects": [1.4, 1.4], "layout": "stack", "pageWidth": 600.0, "gap": 14.0
            });
            for (k, val) in extra.as_object().unwrap() {
                v[k] = val.clone();
            }
            serde_json::from_value(v).unwrap()
        };
        let mask = serde_json::json!([{ "page": 1, "x": 0.9, "y": 0.95, "w": 0.05, "h": 0.03, "color": "#ffffff" }]);
        // New PDFs and old ones that showed both: the PDF's own numbers.
        assert!(!with(serde_json::json!({})).custom_numbers());
        // Old "hidden" with printed numbers found and covered: our numbering.
        assert!(with(serde_json::json!({ "hideNumbers": true, "masks": mask })).custom_numbers());
        // Old "hidden" with nothing to cover: the PDF's own numbers.
        assert!(!with(serde_json::json!({ "hideNumbers": true })).custom_numbers());
        // An explicit choice wins.
        assert!(with(serde_json::json!({ "numbering": "custom" })).custom_numbers());
        assert!(!with(serde_json::json!({ "numbering": "default", "hideNumbers": true, "masks": mask })).custom_numbers());
    }

    #[test]
    fn ink_past_a_pdf_page_edge_is_kept_and_the_page_shrinks() {
        for orient in ["portrait", "landscape"] {
            let mut note = pdf_note_orient(Some(orient), 0.5625);
            // Brackets drawn just outside the first slide, left and right.
            note.doc.canvas.objects.push(stroke_obj("l", &[[-25.0, 100.0], [-35.0, 100.0], [-35.0, 300.0], [-25.0, 300.0]]));
            note.doc.canvas.objects.push(stroke_obj("r", &[[925.0, 100.0], [935.0, 100.0], [935.0, 300.0], [925.0, 300.0]]));
            let sheet = Sheet::of(&note);
            let pages = compute_pages(&note);
            assert_eq!(pages.len(), 5, "no extra page for the brackets");
            let p = &pages[0];
            // The page box holds both brackets (stroke room included) and still fits the sheet.
            assert!(p.x <= -39.0 && p.x + p.w >= 939.0, "{p:?}");
            assert!(p.w * p.scale <= sheet.content_w() + 0.01);
            let fit = sheet.content_w() / 900.0;
            assert!(p.scale < fit - 1e-6, "the slide shrinks to make room");
            assert_eq!(p.ids.as_deref(), Some(&["l".to_string(), "r".to_string()][..]));
            assert_eq!(p.pdf_slots.as_ref().map(|v| v.len()), Some(1));
            // Other slides are unaffected and carry no stray ink.
            for q in &pages[1..] {
                assert!((q.w - 900.0).abs() < 0.01 && q.ids.as_ref().is_some_and(|v| v.is_empty()), "{q:?}");
            }
        }
    }

    #[test]
    fn small_pdf_among_handwriting_stays_in_the_flow() {
        let mut objects = Vec::new();
        for i in 0..30 {
            let y = 40.0 + i as f64 * 60.0;
            objects.push(stroke_obj(&format!("w{i}"), &[[0.0, y], [300.0, y + 10.0], [700.0, y]]));
        }
        // A small two-page PDF placed among the notes.
        let a4 = std::f64::consts::SQRT_2;
        objects.push(pdf_obj("small", 380.0, 500.0, 300.0, &[a4, a4]));
        let note = note_with(objects, HashMap::new());
        let pages = compute_pages(&note);
        assert!(pages.len() >= 2);
        assert!(pages.iter().all(|p| !p.clip && p.ids.is_none()), "regular flow: {pages:?}");
        // No page of the small PDF is sliced by a cut.
        let tops: Vec<f64> = pages.iter().map(|p| p.y).collect();
        for (y, h) in [(500.0, 300.0 * a4), (500.0 + 300.0 * a4 + 14.0, 300.0 * a4)] {
            assert!(!tops.iter().any(|t| *t > y + 1.0 && *t < y + h - 1.0), "cut inside the PDF page at {y}: {tops:?}");
        }
    }

    #[test]
    fn two_pdfs_page_in_canvas_order_with_notes_between() {
        let a_h = 900.0 * 0.5625;
        let a_bottom = 2.0 * a_h + 14.0;
        let objects = vec![
            pdf_obj("a", 0.0, 0.0, 900.0, &[0.5625, 0.5625]),
            // Notes between the two PDFs, clear of both.
            stroke_obj("mid", &[[50.0, a_bottom + 150.0], [800.0, a_bottom + 200.0]]),
            pdf_obj("b", 0.0, a_bottom + 400.0, 900.0, &[std::f64::consts::SQRT_2, std::f64::consts::SQRT_2]),
            // Ink on B's first page.
            stroke_obj("onb", &[[100.0, a_bottom + 500.0], [400.0, a_bottom + 520.0]]),
        ];
        let note = note_with(objects, HashMap::new());
        let pages = compute_pages(&note);
        assert_eq!(pages.len(), 5, "{pages:?}");
        let slots = |i: usize| pages[i].pdf_slots.clone().unwrap_or_default();
        let ids = |i: usize| pages[i].ids.clone().unwrap_or_default();
        assert!(slots(0).len() == 1 && (slots(0)[0][1] - 0.0).abs() < 0.01);
        assert!(slots(1).len() == 1 && (slots(1)[0][1] - (a_h + 14.0)).abs() < 0.01);
        assert!(slots(2).is_empty() && ids(2).contains(&"mid".to_string()), "notes between: {:?}", pages[2]);
        assert!(slots(3).len() == 1 && (slots(3)[0][1] - (a_bottom + 400.0)).abs() < 0.01);
        assert_eq!(ids(3), vec!["onb".to_string()]);
        assert!(slots(4).len() == 1 && ids(4).is_empty());
        // Page 1 keeps room for the title.
        let sheet = Sheet::PORTRAIT;
        assert!(pages[0].oy + pages[0].h * pages[0].scale <= sheet.content_h() - TITLE_BLOCK_DIP + 0.01);
    }

    #[test]
    fn portrait_sheet_puts_one_pdf_page_per_page() {
        let sheet = Sheet::PORTRAIT;
        // Slides (16:9) are limited by the width, tall pages (1:2) by the height.
        for (aspect, width_limited) in [(0.5625, true), (2.0, false)] {
            let note = pdf_note_orient(Some("portrait"), aspect);
            let pages = compute_pages(&note);
            assert_eq!(pages.len(), 5, "aspect {aspect}");
            assert!(cuts_on_slide_tops(&note));
            for (i, p) in pages.iter().enumerate() {
                assert!(p.clip && (p.w - 900.0).abs() < 0.01 && (p.h - 900.0 * aspect).abs() < 0.01, "page {i}: {p:?}");
                let room = sheet.content_h() - if i == 0 { TITLE_BLOCK_DIP } else { 0.0 };
                let (w, h) = (p.w * p.scale, p.h * p.scale);
                assert!(w <= sheet.content_w() + 0.01 && h <= room + 0.01, "page {i} fits");
                if width_limited {
                    assert!((w - sheet.content_w()).abs() < 0.01 && p.ox.abs() < 0.01, "page {i} fills the width");
                    assert!((p.oy - (room - h) / 2.0).abs() < 0.01, "page {i} centred vertically");
                } else {
                    assert!((h - room).abs() < 0.01 && p.oy.abs() < 0.01, "page {i} fills the height");
                    assert!((p.ox - (sheet.content_w() - w) / 2.0).abs() < 0.01, "page {i} centred across");
                }
            }
        }
    }

    #[test]
    fn compute_pages_empty_note_is_one_page() {
        let empty = note_with(vec![], HashMap::new());
        assert_eq!(compute_pages(&empty).len(), 1, "note with no objects");

        let blank = note_with(
            vec![CanvasObject::Text(TextObject {
                locked: false,
                extra: Default::default(),
                id: "t_blank".into(),
                x: 48.0,
                y: 64.0,
                z: 1,
                width: 280.0,
                min_height: None,
                blocks: vec![Block::P(Paragraph {
                    extra: Default::default(),
                    indent: 0,
                    bullet: None,
                    align: "left".into(),
                    runs: vec![run("")],
                })],
            })],
            HashMap::new(),
        );
        assert_eq!(compute_pages(&blank).len(), 1, "only an empty text box");
    }

    #[test]
    fn pdf_export_includes_all_object_kinds() {
        let long = "The quick brown fox jumps over the lazy dog, repeatedly and at length. "
            .repeat(6);
        let text = CanvasObject::Text(TextObject {
            locked: false,
            extra: Default::default(),
            id: "t1".into(),
            x: 40.0,
            y: 40.0,
            z: 1,
            width: 320.0,
            min_height: None,
            blocks: vec![
                Block::P(Paragraph {
                    extra: Default::default(),
                    indent: 0,
                    bullet: None,
                    align: "left".into(),
                    runs: vec![
                        Run {
                            text: "Bold ".into(),
                            bold: true,
                            size: Some(18.0),
                            color: Some("#c0392b".into()),
                            ..Default::default()
                        },
                        run(&long),
                    ],
                }),
                Block::P(Paragraph {
                    extra: Default::default(),
                    indent: 1,
                    bullet: Some("disc".into()),
                    align: "left".into(),
                    runs: vec![run("a bulleted line")],
                }),
            ],
        });
        let arrow = CanvasObject::Drawing(DrawingObject {
            locked: false,
            extra: Default::default(),
            id: "d1".into(),
            x: 400.0,
            y: 60.0,
            z: 2,
            item: DrawingItem::Arrow {
                tail: [0.0, 0.0],
                head: [120.0, 90.0],
                c1: [40.0, 10.0],
                c2: [80.0, 80.0],
                width: 2.0,
                color: "#2d7a4f".into(),
                head_style: "arrow".into(),
                tail_style: "none".into(),
                body: None,
                shaft: Vec::new(),
            },
        });
        let stroke = CanvasObject::Drawing(DrawingObject {
            locked: false,
            extra: Default::default(),
            id: "d2".into(),
            x: 60.0,
            y: 400.0,
            z: 3,
            item: DrawingItem::Stroke {
                points: (0..40).map(|i| [i as f64 * 4.0, (i as f64).sin() * 20.0]).collect(),
                width: 3.0,
                color: "#333333".into(),
                highlighter: false,
                opacity: None,
                pressure: vec![],
                parts: vec![],
            },
        });
        let shape = CanvasObject::Drawing(DrawingObject {
            locked: false,
            extra: Default::default(),
            id: "d3".into(),
            x: 300.0,
            y: 400.0,
            z: 4,
            item: DrawingItem::Shape {
                shape: "ellipse".into(),
                w: 140.0,
                h: 90.0,
                width: 2.0,
                color: "#3355aa".into(),
                fill: None,
            },
        });

        // a tiny 2x2 PNG
        let mut png = Vec::new();
        {
            let img = image::RgbImage::from_fn(2, 2, |x, _| {
                if x == 0 {
                    image::Rgb([255, 0, 0])
                } else {
                    image::Rgb([0, 0, 255])
                }
            });
            image::DynamicImage::ImageRgb8(img)
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
        }
        let image_obj = CanvasObject::Image(ImageObject {
            locked: false,
            extra: Default::default(),
            id: "i1".into(),
            x: 500.0,
            y: 400.0,
            z: 5,
            media: "media/a.png".into(),
            width: 120.0,
            height: 80.0,
        });
        let mut media = HashMap::new();
        media.insert("media/a.png".to_string(), png);

        let marker = CanvasObject::Drawing(DrawingObject {
            locked: false,
            extra: Default::default(),
            id: "d4".into(),
            x: 60.0,
            y: 120.0,
            z: 6,
            item: DrawingItem::Stroke {
                points: vec![[0.0, 0.0], [200.0, 0.0]],
                width: 14.0,
                color: "#ffe066".into(),
                highlighter: true,
                opacity: None,
                pressure: vec![],
                parts: vec![],
            },
        });

        let note = note_with(vec![text, arrow, stroke, shape, image_obj, marker], media);
        let dir = std::env::temp_dir().join("paperlike_pdf_test");
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("out.pdf");
        let opts = ExportOptions {
            format: "pdf".into(),
            page_numbers: true,
            title_header: Some("Test note".into()),
            export_date: true,
            geometry_block: false,
        };
        export_pdf(&[( &note, "Test note", opts.title_header.as_deref())], &dest, &opts).unwrap();

        let bytes = std::fs::read(&dest).unwrap();
        assert!(bytes.starts_with(b"%PDF"), "not a pdf");
        // text + vector paths + an embedded image should be well past a stub file
        assert!(bytes.len() > 3000, "pdf suspiciously small: {}", bytes.len());
        assert!(inked_pixels(&bytes) > 2000, "page 1 rendered nearly blank");
        let _ = std::fs::remove_file(dest);
    }

    /// Non-white pixels on page 1, as rendered by the Windows PDF engine.
    fn inked_pixels(pdf: &[u8]) -> usize {
        let png = crate::pdf_render::render_pdf_page(pdf, 1, 600).expect("pdf renders");
        let img = image::load_from_memory(&png).expect("render decodes").to_rgb8();
        img.pixels().filter(|p| p.0.iter().any(|&c| c < 200)).count()
    }

    #[test]
    fn summary_pdf_renders_text() {
        let dest = std::env::temp_dir().join("paperlike_summary_test.pdf");
        let body = "# Lift\n\nLift grows with α and with v².\n\n- Bernoulli: p + ½ρv² = const\n- Thin airfoil: c_l ≈ 2πα\n";
        write_summary_pdf("Aerodynamics — lift", &body.repeat(30), &dest).unwrap();
        let bytes = std::fs::read(&dest).unwrap();
        assert!(bytes.starts_with(b"%PDF"), "not a pdf");
        assert!(inked_pixels(&bytes) > 2000, "summary page rendered nearly blank");
        let _ = std::fs::remove_file(dest);
    }

    #[test]
    fn wrapping_produces_multiple_lines() {
        let p = Paragraph {
            extra: Default::default(),
            indent: 0,
            bullet: None,
            align: "left".into(),
            runs: vec![run(&"word ".repeat(60))],
        };
        let mut out = Vec::new();
        let end = layout_paragraph(&p, 0.0, 0.0, 200.0, &mut out);
        let distinct_lines: std::collections::BTreeSet<i64> =
            out.iter().map(|f| (f.y * 10.0) as i64).collect();
        assert!(distinct_lines.len() > 3, "expected wrapping, got {} lines", distinct_lines.len());
        assert!(end > 0.0);
    }

    #[test]
    fn md_export_uses_annotated_format() {
        let text = CanvasObject::Text(TextObject {
            locked: false,
            extra: Default::default(),
            id: "t1".into(),
            x: 40.0,
            y: 40.0,
            z: 1,
            width: 320.0,
            min_height: None,
            blocks: vec![
                Block::P(Paragraph {
                    extra: Default::default(),
                    indent: 0,
                    bullet: None,
                    align: "left".into(),
                    runs: vec![Run {
                        text: "Hello".into(),
                        bold: true,
                        size: Some(18.0),
                        color: Some("#c0392b".into()),
                        ..Default::default()
                    }],
                }),
                Block::P(Paragraph {
                    extra: Default::default(),
                    indent: 0,
                    bullet: None,
                    align: "left".into(),
                    runs: vec![run("body text at default size")],
                }),
                Block::P(Paragraph {
                    extra: Default::default(),
                    indent: 0,
                    bullet: None,
                    align: "left".into(),
                    runs: vec![run("more body")],
                }),
            ],
        });
        let note = note_with(vec![text], HashMap::new());
        let opts = ExportOptions {
            format: "md".into(),
            page_numbers: false,
            title_header: None,
            export_date: false,
            geometry_block: true,
        };
        let md = note_to_md(&note, "Hello note", &opts).unwrap();
        assert!(md.contains("<!--pl:doc v=1"));
        assert!(md.contains("<!--pl:text id=t1"));
        assert!(md.contains("label=\"Hello\""));
        assert!(md.contains("role=heading"));
        assert!(md.contains("<!--pl:palette"));
        assert!(md.contains("<span ow="));
        assert!(md.contains("c:red") || md.contains("c:#c0392b"));
        assert!(md.contains("<!--pl:geometry-->"));
        assert!(!md.contains("*[drawing]*"));
    }

    fn rt(id: &str, label: &str, x: f64, y: f64, w: f64, h: f64) -> RelTarget {
        RelTarget {
            id: id.into(),
            label: label.into(),
            x,
            y,
            w,
            h,
        }
    }

    #[test]
    fn rel_desc_prefers_edge_gap_over_center() {
        // Same-column neighbor A is farther in center-distance than diagonal B.
        let prev = vec![
            rt("a", "col", 0.0, 0.0, 100.0, 50.0),
            rt("b", "diag", 220.0, 80.0, 100.0, 50.0),
        ];
        let rel = rel_desc(0.0, 200.0, 100.0, 50.0, &prev);
        assert!(
            rel.contains("below a(col)"),
            "expected same-column neighbor, got {rel}"
        );
        assert!(!rel.contains("b(diag)") || rel.starts_with("below a"), "{rel}");
    }

    #[test]
    fn rel_labels_reference_first_line_text() {
        let a = CanvasObject::Text(TextObject {
            locked: false,
            extra: Default::default(),
            id: "t_a".into(),
            x: 40.0,
            y: 40.0,
            z: 1,
            width: 280.0,
            min_height: None,
            blocks: vec![Block::P(Paragraph {
                extra: Default::default(),
                indent: 0,
                bullet: None,
                align: "left".into(),
                runs: vec![run("Rocket equation")],
            })],
        });
        let b = CanvasObject::Text(TextObject {
            locked: false,
            extra: Default::default(),
            id: "t_b".into(),
            x: 40.0,
            y: 200.0,
            z: 2,
            width: 280.0,
            min_height: None,
            blocks: vec![Block::P(Paragraph {
                extra: Default::default(),
                indent: 0,
                bullet: None,
                align: "center".into(),
                runs: vec![run("Derivation")],
            })],
        });
        let note = note_with(vec![a, b], HashMap::new());
        let opts = ExportOptions {
            format: "md".into(),
            page_numbers: false,
            title_header: None,
            export_date: false,
            geometry_block: false,
        };
        let md = note_to_md(&note, "n", &opts).unwrap();
        assert!(
            md.contains("below t_a(Rocket equation)"),
            "missing labeled rel: {md}"
        );
        assert!(md.contains("<!--pl:align center-->"), "{md}");
        assert!(md.contains("label=\"Rocket equation\""));
    }

    #[test]
    fn overlaps_picks_largest_area_not_first() {
        let small = rt("small", "s", 40.0, 40.0, 20.0, 20.0);
        let large = rt("large", "L", 0.0, 0.0, 120.0, 120.0);
        let rel = rel_desc(50.0, 50.0, 40.0, 40.0, &[small, large]);
        assert_eq!(rel, "overlaps large(L)");
    }

    #[test]
    fn palette_assigns_friendly_names_only_when_close() {
        assert_eq!(nearest_named_color("#ff0000"), Some("red"));
        assert_eq!(nearest_named_color("#c0392b"), Some("red"));
        assert_eq!(nearest_named_color("#8f3cff"), None);
    }

    #[test]
    fn stroke_grouping_merges_nearby_same_color_strokes() {
        let mk = |id: &str, x: f64, y: f64| {
            CanvasObject::Drawing(DrawingObject {
                locked: false,
                extra: Default::default(),
                id: id.into(),
                x,
                y,
                z: 1,
                item: DrawingItem::Stroke {
                    points: vec![[0.0, 0.0], [8.0, 4.0], [16.0, 0.0]],
                    width: 2.0,
                    color: "#333333".into(),
                    highlighter: false,
                opacity: None,
                pressure: vec![],
                parts: vec![],
                },
            })
        };
        let note = note_with(vec![mk("d1", 10.0, 10.0), mk("d2", 20.0, 12.0), mk("d3", 28.0, 8.0)], HashMap::new());
        let opts = ExportOptions {
            format: "md".into(),
            page_numbers: false,
            title_header: None,
            export_date: false,
            geometry_block: false,
        };
        let md = note_to_md(&note, "n", &opts).unwrap();
        assert!(md.contains("kind=sketch n=3"), "{md}");
        let drawing_lines = md.matches("<!--pl:drawing").count();
        assert_eq!(drawing_lines, 1, "{md}");
    }

    #[test]
    fn drawing_encloses_detected_for_containing_shape() {
        let text = CanvasObject::Text(TextObject {
            locked: false,
            extra: Default::default(),
            id: "t1".into(),
            x: 40.0,
            y: 80.0,
            z: 1,
            width: 120.0,
            min_height: Some(40.0),
            blocks: vec![Block::P(Paragraph {
                extra: Default::default(),
                indent: 0,
                bullet: None,
                align: "left".into(),
                runs: vec![run("Important")],
            })],
        });
        let shape = CanvasObject::Drawing(DrawingObject {
            locked: false,
            extra: Default::default(),
            id: "d1".into(),
            x: 45.0,
            y: 60.0,
            z: 2,
            item: DrawingItem::Shape {
                shape: "ellipse".into(),
                w: 200.0,
                h: 160.0,
                width: 2.0,
                color: "#3355aa".into(),
                fill: None,
            },
        });
        let note = note_with(vec![text, shape], HashMap::new());
        let opts = ExportOptions {
            format: "md".into(),
            page_numbers: false,
            title_header: None,
            export_date: false,
            geometry_block: false,
        };
        let md = note_to_md(&note, "n", &opts).unwrap();
        assert!(md.contains("encloses=\"t1(Important)\""), "{md}");
        assert!(
            md.contains("color=blue") || md.contains("color=teal") || md.contains("color=#3355aa"),
            "{md}"
        );
    }

    fn sample_note() -> (NoteFile, Vec<u8>) {
        use crate::note::{TableBlock, TableCell, TableRow};
        let text = CanvasObject::Text(TextObject {
            locked: false,
            extra: Default::default(),
            id: "t1".into(),
            x: 40.0,
            y: 40.0,
            z: 1,
            width: 320.0,
            min_height: None,
            blocks: vec![
                Block::P(Paragraph {
                    extra: Default::default(),
                    indent: 0,
                    bullet: None,
                    align: "left".into(),
                    runs: vec![Run {
                        text: "Hello".into(),
                        bold: true,
                        size: Some(18.0),
                        color: Some("#c0392b".into()),
                        ..Default::default()
                    }],
                }),
                Block::P(Paragraph {
                    extra: Default::default(),
                    indent: 0,
                    bullet: None,
                    align: "center".into(),
                    runs: vec![run("Centered")],
                }),
                Block::P(Paragraph {
                    extra: Default::default(),
                    indent: 0,
                    bullet: Some("dash".into()),
                    align: "left".into(),
                    runs: vec![run("dash item")],
                }),
                Block::P(Paragraph {
                    extra: Default::default(),
                    indent: 1,
                    bullet: Some("dash".into()),
                    align: "left".into(),
                    runs: vec![run("nested")],
                }),
                Block::Table(TableBlock {
                    extra: Default::default(),
                    col_widths: vec![120.0, 180.0],
                    borders: true,
                    rows: vec![
                        TableRow {
                            extra: Default::default(),
                            cells: vec![
                                TableCell {
                                    extra: Default::default(),
                                    blocks: vec![Paragraph {
                                        extra: Default::default(),
                                        indent: 0,
                                        bullet: None,
                                        align: "left".into(),
                                        runs: vec![Run { text: "A".into(), bold: true, ..Default::default() }],
                                    }],
                                },
                                TableCell {
                                    extra: Default::default(),
                                    blocks: vec![Paragraph {
                                        extra: Default::default(),
                                        indent: 0,
                                        bullet: None,
                                        align: "left".into(),
                                        runs: vec![run("B")],
                                    }],
                                },
                            ],
                        },
                        TableRow {
                            extra: Default::default(),
                            cells: vec![
                                TableCell {
                                    extra: Default::default(),
                                    blocks: vec![Paragraph {
                                        extra: Default::default(),
                                        indent: 0,
                                        bullet: None,
                                        align: "left".into(),
                                        runs: vec![run("1")],
                                    }],
                                },
                                TableCell {
                                    extra: Default::default(),
                                    blocks: vec![Paragraph {
                                        extra: Default::default(),
                                        indent: 0,
                                        bullet: None,
                                        align: "left".into(),
                                        runs: vec![run("2")],
                                    }],
                                },
                            ],
                        },
                    ],
                }),
            ],
        });
        let arrow = CanvasObject::Drawing(DrawingObject {
            locked: false,
            extra: Default::default(),
            id: "d_arrow".into(),
            x: 400.0,
            y: 60.0,
            z: 2,
            item: DrawingItem::Arrow {
                tail: [0.0, 0.0],
                head: [120.0, 90.0],
                c1: [40.0, 10.0],
                c2: [80.0, 80.0],
                width: 2.0,
                color: "#2d7a4f".into(),
                head_style: "arrow".into(),
                tail_style: "none".into(),
                body: None,
                shaft: Vec::new(),
            },
        });
        let shape = CanvasObject::Drawing(DrawingObject {
            locked: false,
            extra: Default::default(),
            id: "d_shape".into(),
            x: 300.0,
            y: 400.0,
            z: 4,
            item: DrawingItem::Shape {
                shape: "ellipse".into(),
                w: 140.0,
                h: 90.0,
                width: 2.0,
                color: "#3355aa".into(),
                fill: Some("#ffeeaa".into()),
            },
        });
        let ink = CanvasObject::Drawing(DrawingObject {
            locked: false,
            extra: Default::default(),
            id: "d_ink".into(),
            x: 60.0,
            y: 520.0,
            z: 6,
            item: DrawingItem::Stroke {
                points: vec![[0.0, 0.0], [30.0, 10.0]],
                width: 14.0,
                color: "#ffe066".into(),
                highlighter: true,
                opacity: None,
                pressure: vec![],
                parts: vec![],
            },
        });
        let mut png = Vec::new();
        let img = image::RgbImage::from_fn(2, 2, |x, _| {
            if x == 0 { image::Rgb([255, 0, 0]) } else { image::Rgb([0, 0, 255]) }
        });
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let image_obj = CanvasObject::Image(ImageObject {
            locked: false,
            extra: Default::default(),
            id: "i1".into(),
            x: 40.0,
            y: 280.0,
            z: 5,
            media: "media/a.png".into(),
            width: 120.0,
            height: 80.0,
        });
        let mut media = HashMap::new();
        media.insert("media/a.png".to_string(), png.clone());
        (note_with(vec![text, arrow, shape, ink, image_obj], media), png)
    }

    fn obj<'a>(note: &'a NoteFile, id: &str) -> &'a CanvasObject {
        note.doc.canvas.objects.iter().find(|o| o.id() == id).unwrap_or_else(|| panic!("missing {id}"))
    }

    #[test]
    fn md_round_trip_restores_geometry_drawings_and_images() {
        let (note, png) = sample_note();
        let opts = ExportOptions {
            format: "md".into(),
            page_numbers: false,
            title_header: None,
            export_date: false,
            geometry_block: true,
        };
        let md = note_to_md(&note, "Round trip", &opts).unwrap();
        let imported = crate::md_import::parse_markdown(&md).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        assert_eq!(imported.title.as_deref(), Some("Round trip"));
        assert_eq!(
            imported.note.doc.meta.created.format("%Y-%m-%d").to_string(),
            note.doc.meta.created.format("%Y-%m-%d").to_string()
        );

        let CanvasObject::Text(t) = obj(&imported.note, "t1") else { panic!("text") };
        assert_eq!(t.x, 40.0);
        assert_eq!(t.y, 40.0);
        assert_eq!(t.width, 320.0);
        let Block::P(hello) = &t.blocks[0] else { panic!("hello") };
        assert_eq!(hello.runs[0].text, "Hello");
        assert!(hello.runs[0].bold);
        assert_eq!(hello.runs[0].size, Some(18.0));
        assert_eq!(hello.runs[0].color.as_deref(), Some("#c0392b"));
        let Block::P(centered) = &t.blocks[1] else { panic!("center") };
        assert_eq!(centered.align, "center");
        assert_eq!(centered.runs[0].text, "Centered");
        let Block::P(dash) = &t.blocks[2] else { panic!("dash") };
        assert_eq!(dash.bullet.as_deref(), Some("dash"));
        assert_eq!(dash.runs[0].text, "dash item");
        let Block::P(nested) = &t.blocks[3] else { panic!("nested") };
        assert_eq!(nested.indent, 1);
        assert_eq!(nested.bullet.as_deref(), Some("dash"));
        let Block::Table(table) = &t.blocks[4] else { panic!("table") };
        assert_eq!(table.rows.len(), 2);
        assert!(table.rows[0].cells[0].blocks[0].runs[0].bold);
        assert_eq!(table.rows[0].cells[0].blocks[0].runs[0].text, "A");
        assert_eq!(table.rows[1].cells[1].blocks[0].runs[0].text, "2");

        let CanvasObject::Image(img) = obj(&imported.note, "i1") else { panic!("image") };
        assert_eq!(img.x, 40.0);
        assert_eq!(img.y, 280.0);
        assert_eq!(img.width, 120.0);
        assert_eq!(img.height, 80.0);
        assert_eq!(imported.note.media.get(&img.media).map(Vec::as_slice), Some(png.as_slice()));

        for id in ["d_arrow", "d_shape", "d_ink"] {
            let CanvasObject::Drawing(d) = obj(&imported.note, id) else { panic!("{id}") };
            let CanvasObject::Drawing(src) = obj(&note, id) else { panic!("src {id}") };
            assert_eq!(d.x, src.x);
            assert_eq!(d.y, src.y);
            assert_eq!(d.z, src.z);
            assert_eq!(serde_json::to_value(&d.item).unwrap(), serde_json::to_value(&src.item).unwrap());
        }
    }

    #[test]
    fn md_import_without_geometry_drops_drawings() {
        let (note, _) = sample_note();
        let opts = ExportOptions {
            format: "md".into(),
            page_numbers: false,
            title_header: None,
            export_date: false,
            geometry_block: false,
        };
        let md = note_to_md(&note, "Round trip", &opts).unwrap();
        let imported = crate::md_import::parse_markdown(&md).unwrap();
        let CanvasObject::Text(t) = obj(&imported.note, "t1") else { panic!("text") };
        assert_eq!(t.x, 48.0);
        assert_eq!(t.y, 48.0);
        assert_eq!(t.width, 480.0);
        let Block::P(hello) = &t.blocks[0] else { panic!("hello") };
        assert_eq!(hello.runs[0].text, "Hello");
        let CanvasObject::Image(img) = obj(&imported.note, "i1") else { panic!("image") };
        assert_eq!(img.width, 300.0);
        assert!(img.media.is_empty());
        assert!(imported.note.doc.canvas.objects.iter().all(|o| !matches!(o, CanvasObject::Drawing(_))));
        let msg = imported.warnings.join(" ");
        assert!(msg.contains("d_arrow") && msg.contains("d_shape") && msg.contains("d_ink") && msg.contains("i1"), "{msg}");
    }

    #[test]
    fn grouped_strokes_round_trip_from_geometry() {
        let mk = |id: &str, x: f64, y: f64| {
            CanvasObject::Drawing(DrawingObject {
                locked: false,
                extra: Default::default(),
                id: id.into(),
                x,
                y,
                z: 1,
                item: DrawingItem::Stroke {
                    points: vec![[0.0, 0.0], [8.0, 4.0], [16.0, 0.0]],
                    width: 2.0,
                    color: "#333333".into(),
                    highlighter: false,
                opacity: None,
                pressure: vec![],
                parts: vec![],
                },
            })
        };
        let note = note_with(vec![mk("d1", 10.0, 10.0), mk("d2", 20.0, 12.0), mk("d3", 28.0, 8.0)], HashMap::new());
        let opts = ExportOptions {
            format: "md".into(),
            page_numbers: false,
            title_header: None,
            export_date: false,
            geometry_block: true,
        };
        let md = note_to_md(&note, "sketch", &opts).unwrap();
        assert!(md.contains("kind=sketch n=3"), "{md}");
        let imported = crate::md_import::parse_markdown(&md).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        assert_eq!(imported.note.doc.canvas.objects.len(), 3);
        for id in ["d1", "d2", "d3"] {
            let CanvasObject::Drawing(d) = obj(&imported.note, id) else { panic!("{id}") };
            let CanvasObject::Drawing(src) = obj(&note, id) else { panic!("src") };
            assert_eq!(serde_json::to_value(&d.item).unwrap(), serde_json::to_value(&src.item).unwrap());
            assert_eq!(d.x, src.x);
            assert_eq!(d.y, src.y);
        }
    }

    #[test]
    fn paged_note_compute_pages_returns_exact_page_rects() {
        let mut note = note_with(Vec::new(), HashMap::new());
        note.doc.canvas.extra.insert(
            "paged".into(),
            serde_json::json!({ "count": 3, "w": 794, "h": 1123, "gap": 48 }),
        );
        let pages = compute_pages(&note);
        assert_eq!(pages.len(), 3);
        for (i, p) in pages.iter().enumerate() {
            assert!(p.clip);
            assert!((p.scale - 1.0).abs() < 1e-6);
            assert_eq!(p.x, 0.0);
            assert!((p.y - (i as f64) * (1123.0 + 48.0)).abs() < 1e-6);
            assert_eq!(p.w, 794.0);
            assert_eq!(p.h, 1123.0);
        }
    }

    #[test]
    fn landscape_paged_note_exports_in_landscape() {
        let mut note = note_with(Vec::new(), HashMap::new());
        note.doc.canvas.extra.insert(
            "paged".into(),
            serde_json::json!({ "size": "A4", "orientation": "landscape", "count": 2, "gap": 48 }),
        );
        let sheet = Sheet::of(&note);
        assert_eq!(sheet.w, PAGE_H_DIP);
        assert_eq!(sheet.h, PAGE_W_DIP);
        let pages = compute_pages(&note);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].w, PAGE_H_DIP);
        assert_eq!(pages[0].h, PAGE_W_DIP);
        assert!((pages[1].y - (PAGE_W_DIP + 48.0)).abs() < 1e-6);
    }
    /* ── Folds in the PDF ── */

    fn json_obj(v: serde_json::Value) -> CanvasObject {
        serde_json::from_value(v).unwrap()
    }
    fn fold(id: &str, collapsed: bool, marker: (f64, f64), children: &[&str]) -> CanvasObject {
        json_obj(serde_json::json!({
            "type": "group", "id": id, "x": marker.0 - 8.0, "y": marker.1 + 8.0, "z": 5, "width": 300.0,
            "collapsed": collapsed, "children": children, "marker_x": marker.0, "marker_y": marker.1
        }))
    }
    fn ink(id: &str, x: f64, y: f64, h: f64) -> CanvasObject {
        json_obj(serde_json::json!({
            "type": "drawing", "id": id, "x": x, "y": y, "z": 1,
            "item": { "kind": "stroke", "points": [[0.0, 0.0], [60.0, h]], "width": 2.0, "color": "#222222" }
        }))
    }
    fn words(id: &str, x: f64, y: f64) -> CanvasObject {
        json_obj(serde_json::json!({
            "type": "text", "id": id, "x": x, "y": y, "z": 1, "width": 300.0,
            "blocks": [{ "kind": "p", "runs": [{ "text": "inside the fold" }] }]
        }))
    }

    #[test]
    fn collapsed_folds_are_labelled_in_reading_order() {
        let note = note_with(
            vec![
                words("top", 0.0, 0.0),
                fold("right", true, (400.0, 100.0), &["a"]),
                ink("a", 2000.0, 0.0, 30.0),
                fold("left", true, (50.0, 104.0), &["b"]),
                words("b", 2000.0, 400.0),
                fold("low", true, (50.0, 600.0), &["c"]),
                ink("c", 2000.0, 800.0, 30.0),
                fold("empty", true, (50.0, 900.0), &[]),
                fold("open", false, (50.0, 1000.0), &["d"]),
                ink("d", 60.0, 1040.0, 30.0),
            ],
            HashMap::new(),
        );
        let labels = fold_label_map(&note);
        assert_eq!(labels.get("left").map(String::as_str), Some("L1"));
        assert_eq!(labels.get("right").map(String::as_str), Some("L2"));
        assert_eq!(labels.get("low").map(String::as_str), Some("L3"));
        assert!(!labels.contains_key("empty"), "nothing to show: plain marker");
        assert!(!labels.contains_key("open"), "an open fold prints in place");
    }

    #[test]
    fn fold_contents_follow_the_note_pages() {
        let note = note_with(
            vec![
                words("top", 0.0, 0.0),
                fold("f1", true, (40.0, 200.0), &["a"]),
                ink("a", 900.0, 3000.0, 80.0),
                fold("f2", true, (40.0, 300.0), &["b"]),
                words("b", 900.0, 5000.0),
            ],
            HashMap::new(),
        );
        let pages = compute_pages(&note);
        let first_appendix = pages.iter().position(|p| p.sections.is_some()).expect("an appendix sheet");
        assert!(pages[..first_appendix].iter().all(|p| p.sections.is_none()), "appendix comes last");
        assert_eq!(pages.len(), first_appendix + 1, "two small folds share one sheet");
        let secs = pages[first_appendix].sections.as_ref().unwrap();
        let labels: Vec<&str> = secs.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["L1", "L2"]);
        assert_eq!(secs[0].ids, ["a"]);
        assert_eq!(secs[0].from_page, Some(1));
        assert!(secs[1].top >= secs[0].top + FOLD_HEAD_DIP + secs[0].h * secs[0].scale, "stacked, not overlapping");
        // The appendix sheet shows nothing of the canvas itself.
        assert_eq!(pages[first_appendix].ids.as_deref(), Some(&[][..]));
    }

    #[test]
    fn a_tall_fold_runs_on_without_cutting_its_drawings() {
        // Forty strokes 40 tall, one every 60: about 2,400 DIP, more than two sheets.
        let mut objects = vec![words("top", 0.0, 0.0)];
        let ids: Vec<String> = (0..40).map(|i| format!("s{i}")).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        objects.push(fold("tall", true, (40.0, 120.0), &refs));
        for (i, id) in ids.iter().enumerate() {
            objects.push(ink(id, 900.0, 2000.0 + i as f64 * 60.0, 40.0));
        }
        let note = note_with(objects, HashMap::new());
        let parts: Vec<FoldSection> = compute_pages(&note).into_iter().filter_map(|p| p.sections).flatten().collect();
        assert!(parts.len() >= 3, "runs over several sheets: {}", parts.len());
        assert!(!parts[0].continued && parts[1..].iter().all(|p| p.continued));
        let span = Sheet::PORTRAIT.content_h() - FOLD_HEAD_DIP;
        for p in &parts {
            assert!(p.h * p.scale <= span + 0.5, "part fits its sheet");
        }
        // No cut runs through a stroke: each covers 2000 + 60i .. +40, and 1 more each side for
        // its width. A cut on that edge touches the stroke without splitting it.
        for p in &parts[1..] {
            let inside = (0..40).any(|i| {
                let y = 2000.0 + i as f64 * 60.0;
                p.y > y - 1.0 + 0.01 && p.y < y + 41.0 - 0.01
            });
            assert!(!inside, "cut at {} splits a stroke", p.y);
        }
    }

    #[test]
    fn a_tall_fold_begins_in_the_space_a_small_one_left() {
        let mut objects = vec![
            words("top", 0.0, 0.0),
            fold("small", true, (40.0, 100.0), &["w"]),
            words("w", 900.0, 1500.0),
        ];
        let ids: Vec<String> = (0..40).map(|i| format!("s{i}")).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        objects.push(fold("tall", true, (40.0, 200.0), &refs));
        for (i, id) in ids.iter().enumerate() {
            objects.push(ink(id, 900.0, 2000.0 + i as f64 * 60.0, 40.0));
        }
        let note = note_with(objects, HashMap::new());
        let sheets: Vec<Vec<FoldSection>> = compute_pages(&note).into_iter().filter_map(|p| p.sections).collect();
        let first: Vec<&str> = sheets[0].iter().map(|s| s.label.as_str()).collect();
        assert_eq!(first, ["L1", "L2"], "the tall fold starts under the small one");
        assert!(!sheets[0][1].continued && sheets[1][0].continued);
        let bottom = sheets[0][1].top + FOLD_HEAD_DIP + sheets[0][1].h * sheets[0][1].scale;
        assert!(bottom <= MARGIN_DIP + Sheet::PORTRAIT.content_h() + 0.5, "its first part fits what was left");
    }

    #[test]
    fn a_collapsed_fold_marker_is_on_a_lecture_page() {
        let mut note = pdf_note(false, 1.294);
        // Marker on the second PDF page, contents elsewhere.
        let page2_y = pdf_slot_spans(&note)[1].0;
        note.doc.canvas.objects.push(fold("g", true, (100.0, page2_y + 200.0), &["m"]));
        note.doc.canvas.objects.push(ink("m", 3000.0, 0.0, 40.0));
        let pages = compute_pages(&note);
        assert!(
            pages.iter().any(|p| p.sections.is_none() && p.ids.as_ref().is_some_and(|ids| ids.iter().any(|i| i == "g"))),
            "the marker is drawn on a page"
        );
        let sec = pages.iter().find_map(|p| p.sections.as_ref()).expect("appendix")[0].clone();
        assert_eq!(sec.from_page, Some(2));
    }

    #[test]
    fn builtin_pdf_export_includes_the_fold_appendix() {
        let note = note_with(
            vec![words("top", 0.0, 0.0), fold("f", true, (40.0, 200.0), &["a"]), ink("a", 900.0, 3000.0, 80.0)],
            HashMap::new(),
        );
        let dest = std::env::temp_dir().join(format!("paperlike_fold_test_{}.pdf", uuid::Uuid::new_v4()));
        let opts = ExportOptions { format: "pdf".into(), page_numbers: true, title_header: Some("Folds".into()), export_date: false, geometry_block: false };
        export_note(&note, "Folds", &dest, &opts).unwrap();
        let pdf = lopdf::Document::load(&dest).unwrap();
        assert_eq!(pdf.get_pages().len(), layout_pages(&note, true).len());
        assert_eq!(pdf.get_pages().len(), 2, "one note page and one fold sheet");
        let _ = std::fs::remove_file(&dest);
    }
}
