//! `.note` ZIP container — specs/file-formats.md §1

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};
use std::path::Path;

use anyhow::{bail, Context, Result};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::atomic;

pub const APP_VERSION: &str = "1.4.5";
pub const NOTE_FORMAT: &str = "paperlike-note";
/// Newest `version` this build understands; newer notes open read-only.
pub const NOTE_VERSION: u32 = 1;

pub type Extra = serde_json::Map<String, serde_json::Value>;

/** RFC3339 with millisecond precision — JS Date.parse is unreliable on ns fractions. */
pub fn ts_rfc3339(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteDocument {
    pub format: String,
    pub version: u32,
    pub meta: NoteMeta,
    pub canvas: Canvas,
    /// Fields this version does not know, kept so a save writes them back.
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteMeta {
    pub created: DateTime<Utc>,
    pub modified: DateTime<Utc>,
    pub app_version: String,
    /// Fields this version does not know, kept so a save writes them back.
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(from = "CanvasJson", into = "CanvasJson")]
pub struct Canvas {
    pub objects: Vec<CanvasObject>,
    /// Editor background: "blank" | "dots" | "lines" | "grid". None = dots. Not exported.
    pub paper: Option<String>,
    /// Objects this version cannot read (a newer kind, say), written back unchanged.
    pub unknown_objects: Vec<serde_json::Value>,
    pub extra: Extra,
}

#[derive(Serialize, Deserialize)]
struct CanvasJson {
    objects: Vec<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    paper: Option<String>,
    #[serde(flatten)]
    extra: Extra,
}

impl From<CanvasJson> for Canvas {
    fn from(raw: CanvasJson) -> Self {
        let mut objects = Vec::with_capacity(raw.objects.len());
        let mut unknown_objects = Vec::new();
        for value in raw.objects {
            match serde_json::from_value::<CanvasObject>(value.clone()) {
                Ok(obj) => objects.push(obj),
                Err(_) => unknown_objects.push(value),
            }
        }
        Canvas { objects, paper: raw.paper, unknown_objects, extra: raw.extra }
    }
}

impl From<Canvas> for CanvasJson {
    fn from(canvas: Canvas) -> Self {
        let mut objects: Vec<serde_json::Value> = canvas
            .objects
            .iter()
            .filter_map(|o| serde_json::to_value(o).ok())
            .collect();
        objects.extend(canvas.unknown_objects);
        CanvasJson { objects, paper: canvas.paper, extra: canvas.extra }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum CanvasObject {
    Text(TextObject),
    Image(ImageObject),
    Drawing(DrawingObject),
    Group(GroupObject),
    Pdf(PdfObject),
    File(FileObject),
}

impl CanvasObject {
    pub fn id(&self) -> &str {
        match self {
            CanvasObject::Text(o) => &o.id,
            CanvasObject::Image(o) => &o.id,
            CanvasObject::Drawing(o) => &o.id,
            CanvasObject::Group(o) => &o.id,
            CanvasObject::Pdf(o) => &o.id,
            CanvasObject::File(o) => &o.id,
        }
    }

    pub fn z(&self) -> i32 {
        match self {
            CanvasObject::Text(o) => o.z,
            CanvasObject::Image(o) => o.z,
            CanvasObject::Drawing(o) => o.z,
            CanvasObject::Group(o) => o.z,
            CanvasObject::Pdf(o) => o.z,
            CanvasObject::File(o) => o.z,
        }
    }

    pub fn shift(&mut self, dx: f64, dy: f64) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        match self {
            CanvasObject::Text(o) => { o.x += dx; o.y += dy; }
            CanvasObject::Image(o) => { o.x += dx; o.y += dy; }
            CanvasObject::Drawing(o) => { o.x += dx; o.y += dy; }
            CanvasObject::Group(o) => {
                o.x += dx;
                o.y += dy;
                if let Some(v) = o.extra.get_mut("marker_x").and_then(|v| v.as_f64()) {
                    o.extra.insert("marker_x".into(), serde_json::json!(v + dx));
                }
                if let Some(v) = o.extra.get_mut("marker_y").and_then(|v| v.as_f64()) {
                    o.extra.insert("marker_y".into(), serde_json::json!(v + dy));
                }
            }
            CanvasObject::Pdf(o) => { o.x += dx; o.y += dy; }
            CanvasObject::File(o) => { o.x += dx; o.y += dy; }
        }
    }

    pub fn bbox(&self) -> (f64, f64, f64, f64) {
        match self {
            CanvasObject::Text(o) => (o.x, o.y, o.width, 80.0),
            CanvasObject::Image(o) => (o.x, o.y, o.width, o.height),
            CanvasObject::Drawing(o) => o.item.bbox_abs(o.x, o.y),
            CanvasObject::Group(o) => (o.x, o.y, o.width, o.min_height.unwrap_or(64.0)),
            CanvasObject::Pdf(o) => {
                let (w, h) = o.size();
                (o.x, o.y, w, h)
            }
            CanvasObject::File(o) => (o.x, o.y, o.width, o.height),
        }
    }
}

/// Any other file, embedded whole and shown as a chip. `name` is the original
/// file name, used for Open and Save as; the bytes are in `media`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileObject {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub z: i32,
    pub media: String,
    pub name: String,
    #[serde(default)]
    pub size: u64,
    pub width: f64,
    pub height: f64,
    /// Audio chips only: drawn as a short bar (expand and play) instead of the full card.
    #[serde(default, skip_serializing_if = "is_false")]
    pub collapsed: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Fields this version does not know, kept so a save writes them back.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A collapsible note on the canvas. Members are other objects (absolute coordinates)
/// listed in `children`. `fill` is the paper wash behind them, 0–1; omitted uses the default.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupObject {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub z: i32,
    pub width: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_height: Option<f64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub collapsed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<f64>,
    /// "blank" | "dots" | "lines" | "grid". Omitted is a plain wash.
    /// The pattern is anchored at the fold's collapse chevron, not the page grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<String>,
    /// Always written. An omitted list crashes the canvas, which treats it as missing.
    #[serde(default)]
    pub children: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Fields this version does not know, kept so a save writes them back.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A joined PDF. The original file lives in `media`; pages are rendered live.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfObject {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub z: i32,
    pub media: String,
    pub pages: Vec<u32>,
    pub aspects: Vec<f64>,
    pub layout: String,
    pub page_width: f64,
    #[serde(default = "default_pdf_gap")]
    pub gap: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Cover-up rectangles (printed page numbers). Fractions 0-1 of the page width/height.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<PdfMask>,
    /// Older notes: hid the on-page index and printed numbers both. Read only through
    /// `custom_numbers` (hidden with masks found counts as custom numbering).
    #[serde(default, skip_serializing_if = "is_false")]
    pub hide_numbers: bool,
    /// "default": the PDF's own printed page numbers. "custom": printed numbers covered by
    /// `masks`, and our own "i / n" index on each page instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbering: Option<String>,
    /// Fields this version does not know, kept so a save writes them back.
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfMask {
    pub page: u32,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub color: String,
}

fn default_pdf_gap() -> f64 {
    14.0
}

#[derive(Debug, Clone, Copy)]
pub struct PdfSlot {
    pub page: u32,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl PdfObject {
    /// Custom page numbering (see `numbering`); same rule as `pdfCustomNumbers` in the app.
    pub fn custom_numbers(&self) -> bool {
        match self.numbering.as_deref() {
            Some(n) => n == "custom",
            None => self.hide_numbers && !self.masks.is_empty(),
        }
    }

    /// Same placement as the editor (`pdfSlots` in the frontend).
    pub fn slots(&self) -> Vec<PdfSlot> {
        let gap = if self.gap.is_finite() { self.gap } else { 14.0 };
        let page_width = self.page_width.max(1.0);
        let aspect_of = |i: usize| self.aspects.get(i).copied().filter(|a| *a > 0.0).unwrap_or(1.294);
        let cells: Vec<(u32, f64, i32, i32)> = self
            .pages
            .iter()
            .enumerate()
            .map(|(i, &page)| {
                let aspect = aspect_of(i);
                let (col, row) = match self.layout.as_str() {
                    "row" => (i as i32, 0),
                    "pair-odd" => ((i % 2) as i32, (i / 2) as i32),
                    "pair-even" => {
                        let idx = i + 1;
                        ((idx % 2) as i32, (idx / 2) as i32)
                    }
                    _ => (0, i as i32),
                };
                (page, aspect, col, row)
            })
            .collect();
        let mut rows: Vec<i32> = cells.iter().map(|c| c.3).collect();
        rows.sort_unstable();
        rows.dedup();
        let mut row_h: std::collections::HashMap<i32, f64> = std::collections::HashMap::new();
        for (_, aspect, _, row) in &cells {
            let h = page_width * aspect;
            row_h.entry(*row).and_modify(|m| *m = m.max(h)).or_insert(h);
        }
        let mut row_y = std::collections::HashMap::new();
        let mut y = 0.0;
        for row in rows {
            row_y.insert(row, y);
            y += row_h.get(&row).copied().unwrap_or(0.0) + gap;
        }
        cells
            .into_iter()
            .map(|(page, aspect, col, row)| PdfSlot {
                page,
                x: col as f64 * (page_width + gap),
                y: row_y.get(&row).copied().unwrap_or(0.0),
                w: page_width,
                h: page_width * aspect,
            })
            .collect()
    }

    pub fn size(&self) -> (f64, f64) {
        let slots = self.slots();
        if slots.is_empty() {
            return (self.page_width.max(1.0), self.page_width.max(1.0) * 1.294);
        }
        let w = slots.iter().map(|s| s.x + s.w).fold(0.0, f64::max);
        let h = slots.iter().map(|s| s.y + s.h).fold(0.0, f64::max);
        (w.max(1.0), h.max(1.0))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextObject {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub z: i32,
    pub width: f64,
    /// Optional minimum height in DIP; content may still grow taller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_height: Option<f64>,
    pub blocks: Vec<Block>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Fields this version does not know, kept so a save writes them back.
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Block {
    P(Paragraph),
    Table(TableBlock),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Paragraph {
    #[serde(default)]
    pub indent: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bullet: Option<String>,
    #[serde(default = "default_align")]
    pub align: String,
    pub runs: Vec<Run>,
    /// Fields this version does not know, kept so a save writes them back.
    #[serde(flatten)]
    pub extra: Extra,
}

fn default_align() -> String {
    "left".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Run {
    pub text: String,
    #[serde(default, skip_serializing_if = "is_false", rename = "b")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "is_false", rename = "i")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "is_false", rename = "u")]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "is_false", rename = "s")]
    pub strike: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub sub: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub sup: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hl: Option<String>,
    /// When true, `text` is LaTeX source rendered as inline math.
    #[serde(default, skip_serializing_if = "is_false")]
    pub math: bool,
    /// Fields this version does not know, kept so a save writes them back.
    #[serde(flatten)]
    pub extra: Extra,
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableBlock {
    pub col_widths: Vec<f64>,
    pub rows: Vec<TableRow>,
    #[serde(default = "default_true")]
    pub borders: bool,
    /// Fields this version does not know, kept so a save writes them back.
    #[serde(flatten)]
    pub extra: Extra,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableRow {
    pub cells: Vec<TableCell>,
    /// Fields this version does not know, kept so a save writes them back.
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableCell {
    pub blocks: Vec<Paragraph>,
    /// Fields this version does not know, kept so a save writes them back.
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageObject {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub z: i32,
    pub media: String,
    pub width: f64,
    pub height: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Fields this version does not know, kept so a save writes them back.
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DrawingObject {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub z: i32,
    pub item: DrawingItem,
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Fields this version does not know, kept so a save writes them back.
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum DrawingItem {
    Stroke {
        points: Vec<[f64; 2]>,
        width: f64,
        color: String,
        /// Translucent marker ink: rendered with multiply blending, below other content.
        #[serde(default, skip_serializing_if = "is_false")]
        highlighter: bool,
        /// Marker strength, 0–1. Absent on older strokes; the editor treats that as a light marker.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opacity: Option<f64>,
        /// Pen pressure in 0..=1, one value per point. Empty for mouse, touch, marker, and old notes.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pressure: Vec<f64>,
        /// Extra marker runs, same coordinates as `points`. One object, one ink level.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        parts: Vec<Vec<[f64; 2]>>,
    },
    Shape {
        shape: String,
        w: f64,
        h: f64,
        width: f64,
        color: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fill: Option<String>,
    },
    Arrow {
        tail: [f64; 2],
        head: [f64; 2],
        c1: [f64; 2],
        c2: [f64; 2],
        width: f64,
        color: String,
        #[serde(default = "default_arrow_head")]
        head_style: String,
        #[serde(default = "default_arrow_tail")]
        tail_style: String,
        /// "double" draws a pair of lines (an implication arrow). Omitted is a single line.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
        /// Freehand shaft, relative to the drawing origin. Omitted arrows use the bezier.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        shaft: Vec<[f64; 2]>,
    },
}

fn default_arrow_head() -> String {
    "arrow".into()
}
fn default_arrow_tail() -> String {
    "none".into()
}

impl DrawingItem {
    /// Absolute canvas bbox matching the frontend `drawingBBox` (point extents + origin).
    fn bbox_abs(&self, ox: f64, oy: f64) -> (f64, f64, f64, f64) {
        match self {
            DrawingItem::Stroke { points, width, pressure, parts, .. } => {
                let mut min_x = f64::INFINITY;
                let mut min_y = f64::INFINITY;
                let mut max_x = f64::NEG_INFINITY;
                let mut max_y = f64::NEG_INFINITY;
                for p in points.iter().chain(parts.iter().flatten()) {
                    min_x = min_x.min(p[0]);
                    min_y = min_y.min(p[1]);
                    max_x = max_x.max(p[0]);
                    max_y = max_y.max(p[1]);
                }
                if !min_x.is_finite() {
                    return (ox, oy, 1.0, 1.0);
                }
                // Pad by stroke radius so page cuts don't slice through thick pressure ink.
                let mut max_p = 0.5_f64;
                for p in pressure {
                    if *p > max_p {
                        max_p = *p;
                    }
                }
                let pad = if pressure.is_empty() {
                    width * 0.5
                } else {
                    width * (0.5 + max_p.clamp(0.0, 1.0)) * 0.5
                };
                (
                    ox + min_x - pad,
                    oy + min_y - pad,
                    (max_x - min_x + 2.0 * pad).max(1.0),
                    (max_y - min_y + 2.0 * pad).max(1.0),
                )
            }
            DrawingItem::Shape { w, h, .. } => (ox, oy, (*w).max(1.0), (*h).max(1.0)),
            DrawingItem::Arrow { tail, head, c1, c2, shaft, .. } => {
                let mut xs = vec![tail[0], head[0], c1[0], c2[0]];
                let mut ys = vec![tail[1], head[1], c1[1], c2[1]];
                for p in shaft {
                    xs.push(p[0]);
                    ys.push(p[1]);
                }
                let min_x = xs.iter().cloned().fold(f64::INFINITY, f64::min);
                let max_x = xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                let min_y = ys.iter().cloned().fold(f64::INFINITY, f64::min);
                let max_y = ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                (
                    ox + min_x,
                    oy + min_y,
                    (max_x - min_x).max(1.0),
                    (max_y - min_y).max(1.0),
                )
            }
        }
    }
}

/// In-memory note with media bytes.
#[derive(Debug, Clone)]
pub struct NoteFile {
    pub doc: NoteDocument,
    pub media: HashMap<String, Vec<u8>>, // path -> bytes, e.g. "media/abc.png"
}

impl NoteFile {
    pub fn new_empty() -> Self {
        let now = Utc::now();
        Self {
            doc: NoteDocument {
                extra: Default::default(),
                format: NOTE_FORMAT.into(),
                version: 1,
                meta: NoteMeta {
                    extra: Default::default(),
                    created: now,
                    modified: now,
                    app_version: APP_VERSION.into(),
                },
                canvas: Canvas::default(),
            },
            media: HashMap::new(),
        }
    }

    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for obj in &self.doc.canvas.objects {
            if let CanvasObject::Text(t) = obj {
                for block in &t.blocks {
                    match block {
                        Block::P(p) => {
                            for r in &p.runs {
                                out.push_str(&r.text);
                            }
                            out.push('\n');
                        }
                        Block::Table(tb) => {
                            for row in &tb.rows {
                                for cell in &row.cells {
                                    for p in &cell.blocks {
                                        for r in &p.runs {
                                            out.push_str(&r.text);
                                        }
                                        out.push(' ');
                                    }
                                }
                                out.push('\n');
                            }
                        }
                    }
                }
            }
        }
        out
    }

    pub fn content_bbox(&self) -> Option<(f64, f64, f64, f64)> {
        let hidden = collapsed_child_ids(&self.doc.canvas.objects);
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for obj in &self.doc.canvas.objects {
            if hidden.contains(obj.id()) {
                continue;
            }
            // A collapsed fold is only its marker. Its members stay put on the canvas
            // but must not stretch the page as if the fold were open.
            let (x, y, w, h) = if let CanvasObject::Group(g) = obj {
                if g.collapsed {
                    (g.x, g.y, 28.0, 28.0)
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
}

/// Members of a collapsed fold. Preview and export treat the fold as its marker only.
pub fn collapsed_child_ids(objects: &[CanvasObject]) -> std::collections::HashSet<&str> {
    let mut hidden = std::collections::HashSet::new();
    for obj in objects {
        if let CanvasObject::Group(g) = obj {
            if g.collapsed {
                for id in &g.children {
                    hidden.insert(id.as_str());
                }
            }
        }
    }
    hidden
}

#[allow(dead_code)] // IDs for new objects are minted in the frontend.
pub fn new_id(prefix: char) -> String {
    let u = uuid::Uuid::new_v4();
    let hex = &u.simple().to_string()[..8];
    format!("{prefix}_{hex}")
}

pub fn media_hash_name(bytes: &[u8], ext: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let hash = hasher.finalize();
    let hex = crate::atomic::hex(&hash);
    format!("media/{}{}", &hex[..16], if ext.starts_with('.') { ext.to_string() } else { format!(".{ext}") })
}

/// True for `.note` or `.notp` files (case-insensitive).
pub fn is_note_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("note") || e.eq_ignore_ascii_case("notp"))
}

/// True for paged `.notp` files (case-insensitive).
pub fn is_paged_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("notp"))
}

pub fn note_ext(p: &Path) -> &'static str {
    if is_paged_path(p) { "notp" } else { "note" }
}

pub fn default_paged_marker(count: usize) -> serde_json::Value {
    serde_json::json!({
        "size": "A4",
        "orientation": "portrait",
        "count": count.max(1),
        "gap": 48,
    })
}

/// Keep the `paged` marker aligned with the file extension (extension is source of truth).
pub fn sync_paged_marker(path: &Path, doc: &mut NoteDocument) {
    if !is_paged_path(path) {
        doc.canvas.extra.remove("paged");
        return;
    }
    if !doc.canvas.extra.contains_key("paged") {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        for o in &doc.canvas.objects {
            let (x, y, _, _) = o.bbox();
            min_x = min_x.min(x);
            min_y = min_y.min(y);
        }
        let dx = if min_x.is_finite() && min_x < 0.0 { -min_x + 24.0 } else { 0.0 };
        let dy = if min_y.is_finite() && min_y < 0.0 { -min_y + 24.0 } else { 0.0 };
        if dx != 0.0 || dy != 0.0 {
            for o in &mut doc.canvas.objects {
                o.shift(dx, dy);
            }
        }
        let max_y = doc
            .canvas
            .objects
            .iter()
            .map(|o| {
                let (_, y, _, h) = o.bbox();
                y + h
            })
            .fold(0.0_f64, f64::max);
        let needed = if max_y > 1123.0 {
            ((max_y + 48.0) / (1123.0 + 48.0)).ceil().max(1.0) as usize
        } else {
            1
        };
        doc.canvas.extra.insert("paged".into(), default_paged_marker(needed));
    }
}

pub fn load_note(path: &Path) -> Result<NoteFile> {
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    // Zero-byte placeholders (e.g. renamed empty .txt → .note in Explorer) become
    // a real empty note so opening a notebook doesn't fail.
    if bytes.is_empty() {
        let mut note = NoteFile::new_empty();
        if let Ok(meta) = std::fs::metadata(path) {
            let stamp = meta
                .created()
                .or_else(|_| meta.modified())
                .ok()
                .map(|t| {
                    let dt: DateTime<Utc> = t.into();
                    dt
                });
            if let Some(dt) = stamp {
                note.doc.meta.created = dt;
                note.doc.meta.modified = dt;
            }
        }
        // Best-effort: leave a proper ZIP on disk so the next open is normal.
        let _ = save_note(path, &mut note);
        return Ok(note);
    }
    load_note_bytes(&bytes).with_context(|| format!("parse {}", path.display()))
}

pub fn load_note_bytes(bytes: &[u8]) -> Result<NoteFile> {
    let cursor = Cursor::new(bytes);
    let mut zip = ZipArchive::new(cursor).context("not a valid .note ZIP")?;
    let mut doc_json = String::new();
    let mut media = HashMap::new();

    // Streaming paths (media::index_note + load_note_document) support arbitrarily large
    // attachments; these ceilings guard only the full-in-memory ZIP loader against ZIP bombs / OOM.
    const MAX_MEM_ENTRY: u64 = 512 * 1024 * 1024;
    const MAX_MEM_TOTAL: u64 = 2 * 1024 * 1024 * 1024;
    let mut total_media: u64 = 0;

    if zip.len() > 4_000 {
        bail!("note has too many entries");
    }
    for i in 0..zip.len() {
        let file = zip.by_index(i)?;
        let name = file.name()?.to_string();
        if name == "note.json" {
            file.take(32_000_001).read_to_string(&mut doc_json)?;
            if doc_json.len() > 32_000_000 {
                bail!("note.json is too large");
            }
        } else if name.starts_with("media/") && !name.ends_with('/') {
            if name.contains("..") || Path::new(&name).is_absolute() {
                bail!("invalid media path {name}");
            }
            let mut buf = Vec::new();
            file.take(MAX_MEM_ENTRY + 1).read_to_end(&mut buf)?;
            if (buf.len() as u64) > MAX_MEM_ENTRY {
                bail!("media entry {name} exceeds in-memory loader limit");
            }
            total_media = total_media.saturating_add(buf.len() as u64);
            if total_media > MAX_MEM_TOTAL {
                bail!("note media exceeds in-memory loader limit");
            }
            media.insert(name, buf);
        }
    }

    if doc_json.is_empty() {
        bail!("note.json missing");
    }

    let doc = parse_note_document(&doc_json)?;
    Ok(NoteFile { doc, media })
}

fn parse_note_document(doc_json: &str) -> Result<NoteDocument> {
    let doc: NoteDocument = serde_json::from_str(doc_json).context("invalid note.json")?;
    if doc.format != NOTE_FORMAT {
        bail!("unknown format {}", doc.format);
    }
    Ok(doc)
}

/// Read `note.json` from the ZIP without decompressing media blobs.
pub fn load_note_document(path: &Path) -> Result<NoteDocument> {
    let file = std::fs::File::open(path).with_context(|| format!("read {}", path.display()))?;
    let mut zip = ZipArchive::new(file).context("not a valid .note ZIP")?;
    let mut doc_json = String::new();
    {
        let mut entry = zip.by_name("note.json").context("note.json missing")?;
        entry.read_to_string(&mut doc_json)?;
    }
    parse_note_document(&doc_json).with_context(|| format!("parse {}", path.display()))
}

pub fn save_note(path: &Path, note: &mut NoteFile) -> Result<()> {
    if note.doc.version > NOTE_VERSION {
        bail!("this note was written by a newer Paperlike (version {}); it opens read-only", note.doc.version);
    }
    note.doc.meta.modified = Utc::now();
    note.doc.meta.app_version = APP_VERSION.into();
    note.doc.format = NOTE_FORMAT.into();
    sync_paged_marker(path, &mut note.doc);

    // GC unused media
    let used = used_media(&note.doc);
    note.media.retain(|k, _| used.contains(k));

    let json = serde_json::to_string_pretty(&note.doc)?;
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut buf);
        let json_opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip.start_file("note.json", json_opts)?;
        zip.write_all(json.as_bytes())?;

        let store_opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut keys: Vec<_> = note.media.keys().cloned().collect();
        keys.sort();
        for k in keys {
            zip.start_file(&k, store_opts)?;
            zip.write_all(&note.media[&k])?;
        }
        zip.finish()?;
    }

    atomic::atomic_write(path, &buf.into_inner(), true)?;
    Ok(())
}

/// Points objects at new media names (older notes' names → content keys, media.rs).
pub fn rename_media(doc: &mut NoteDocument, renames: &HashMap<String, String>) {
    if renames.is_empty() {
        return;
    }
    for obj in doc.canvas.objects.iter_mut() {
        let media = match obj {
            CanvasObject::Image(o) => &mut o.media,
            CanvasObject::Pdf(o) => &mut o.media,
            CanvasObject::File(o) => &mut o.media,
            _ => continue,
        };
        if let Some(k) = renames.get(media) {
            *media = k.clone();
        }
    }
    for obj in doc.canvas.unknown_objects.iter_mut() {
        if let Some(k) = obj.get("media").and_then(|m| m.as_str()).and_then(|m| renames.get(m)) {
            obj["media"] = serde_json::Value::String(k.clone());
        }
    }
}

/// Media the note's objects use. Objects from a newer version keep their files too.
pub fn used_media(doc: &NoteDocument) -> HashSet<String> {
    let mut used = HashSet::new();
    for obj in &doc.canvas.objects {
        match obj {
            CanvasObject::Image(o) => used.insert(o.media.clone()),
            CanvasObject::Pdf(o) => used.insert(o.media.clone()),
            CanvasObject::File(o) => used.insert(o.media.clone()),
            _ => false,
        };
    }
    for obj in &doc.canvas.unknown_objects {
        if let Some(m) = obj.get("media").and_then(|m| m.as_str()) {
            used.insert(m.to_string());
        }
    }
    used
}

/// A copy of the replaced note goes to `backups\` on its first save in a session and then
/// at most this often: autosave runs every few seconds, and a big note copied each time
/// doubled the disk writes.
const BACKUP_EVERY: std::time::Duration = std::time::Duration::from_secs(10 * 60);

fn backup_due(path: &Path) -> bool {
    use std::sync::{LazyLock, Mutex};
    static LAST: LazyLock<Mutex<HashMap<std::path::PathBuf, std::time::Instant>>> = LazyLock::new(Default::default);
    let mut last = LAST.lock().unwrap_or_else(|p| p.into_inner());
    let now = std::time::Instant::now();
    match last.get(path) {
        Some(t) if now.duration_since(*t) < BACKUP_EVERY => false,
        _ => {
            last.insert(path.to_path_buf(), now);
            true
        }
    }
}

/// Saves `doc` with the media it uses, without holding any of it in memory: each file is
/// copied as stored bytes from wherever the media store has it (this note's previous
/// version, another note, or staging). Media that was already missing is left out; the
/// object still opens, showing a missing picture (§1.1). A key in `expected` (the editor
/// had it) that can't be found fails the save instead, so nothing is quietly dropped.
pub fn save_note_streaming(path: &Path, doc: &mut NoteDocument, expected: &HashSet<String>) -> Result<()> {
    // One save at a time per note: the second one waits and then copies from the first one's file.
    let lock = save_lock(path);
    let _guard = lock.lock().unwrap_or_else(|p| p.into_inner());
    save_note_locked(path, doc, expected)
}

fn save_lock(path: &Path) -> std::sync::Arc<std::sync::Mutex<()>> {
    use std::sync::{Arc, Mutex, OnceLock};
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let key = path.to_string_lossy().to_lowercase().replace('/', "\\");
    let mut map = LOCKS.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner());
    map.entry(key).or_default().clone()
}

/// Every entry of a finished zip is read through, which checks its CRC-32.
fn verify_zip(path: &Path) -> Result<()> {
    let mut zip = ZipArchive::new(std::io::BufReader::new(std::fs::File::open(path)?))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let name = entry.name().map(|n| n.to_string()).unwrap_or_default();
        std::io::copy(&mut entry, &mut std::io::sink()).with_context(|| format!("damaged entry {name}"))?;
    }
    Ok(())
}

fn save_note_locked(path: &Path, doc: &mut NoteDocument, expected: &HashSet<String>) -> Result<()> {
    use crate::media::{self, CopyFrom};
    use std::io::BufReader;

    if doc.version > NOTE_VERSION {
        bail!("this note was written by a newer Paperlike (version {}); it opens read-only", doc.version);
    }
    // The file being replaced is always a source, even under a path the store hasn't seen
    // (the note was renamed since it was opened).
    if path.exists() {
        let _ = media::index_note(path);
    }
    doc.meta.modified = Utc::now();
    doc.meta.app_version = APP_VERSION.into();
    doc.format = NOTE_FORMAT.into();
    sync_paged_marker(path, doc);
    let json = serde_json::to_string_pretty(doc)?;
    let mut keys: Vec<String> = used_media(doc).into_iter().collect();
    keys.sort();
    if let Some(gone) = keys.iter().find(|k| expected.contains(*k) && !media::exists(k)) {
        bail!("media-missing: {gone}");
    }

    // Media the file on disk holds now. Losing one of these in a save is never right.
    let held: HashSet<String> = if path.exists() {
        std::fs::File::open(path)
            .ok()
            .and_then(|f| ZipArchive::new(BufReader::new(f)).ok())
            .map(|mut z| {
                (0..z.len())
                    .filter_map(|i| z.by_index_raw(i).ok().and_then(|e| e.name().ok().map(|n| n.into_owned())))
                    .filter(|n| n.starts_with("media/"))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        HashSet::new()
    };
    let mut kept: HashSet<String> = HashSet::new();

    // A save that removes media the file holds always keeps the previous version.
    let due = backup_due(path);
    let drops_media = held.iter().any(|h| !keys.contains(h));
    atomic::atomic_write_verified(path, due || drops_media, |w| {
        let mut zip = ZipWriter::new(w);
        zip.start_file("note.json", SimpleFileOptions::default().compression_method(CompressionMethod::Deflated))?;
        zip.write_all(json.as_bytes())?;
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut sources: HashMap<std::path::PathBuf, ZipArchive<BufReader<std::fs::File>>> = HashMap::new();
        for key in &keys {
            match media::copy_source(key) {
                Some(CopyFrom::Zip { note, name }) => {
                    if !sources.contains_key(&note) {
                        let file = std::fs::File::open(&note).with_context(|| format!("read {}", note.display()))?;
                        sources.insert(note.clone(), ZipArchive::new(BufReader::new(file))?);
                    }
                    let src = sources.get_mut(&note).expect("just opened");
                    let Some(i) = src.index_for_name(&name) else { continue };
                    kept.insert(key.clone());
                    if src.by_index_raw(i)?.compression() == CompressionMethod::Stored {
                        zip.raw_copy_file_rename(src.by_index_raw(i)?, key)?;
                    } else {
                        // Older notes compressed some media; it is stored from now on.
                        zip.start_file(key.as_str(), stored)?;
                        std::io::copy(&mut src.by_index(i)?, &mut zip)?;
                    }
                }
                Some(CopyFrom::File(p)) => {
                    zip.start_file(key.as_str(), stored)?;
                    std::io::copy(&mut std::fs::File::open(&p)?, &mut zip)?;
                    kept.insert(key.clone());
                }
                None => {}
            }
        }
        if let Some(lost) = keys.iter().find(|k| held.contains(*k) && !kept.contains(*k)) {
            bail!("media-lost: {lost} is in the saved note but could not be read, so nothing was written");
        }
        zip.finish()?;
        Ok(())
    }, verify_zip)?;
    media::reindex(path);
    Ok(())
}

/// Rename media entries to content-addressed names and rewrite the object
/// references, so the same picture inserted twice is stored once. Returns the
/// renames (old key -> stored name).
pub fn normalize_media(note: &mut NoteFile) -> HashMap<String, String> {
    let mut renames: HashMap<String, String> = HashMap::new();
    let mut next: HashMap<String, Vec<u8>> = HashMap::new();
    for (key, bytes) in note.media.drain() {
        let ext = Path::new(&key)
            .extension()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_else(|| "png".into());
        let hashed = media_hash_name(&bytes, &ext);
        if hashed != key {
            renames.insert(key, hashed.clone());
        }
        next.entry(hashed).or_insert(bytes);
    }
    note.media = next;

    for obj in note.doc.canvas.objects.iter_mut() {
        let media = match obj {
            CanvasObject::Image(img) => &mut img.media,
            CanvasObject::Pdf(pdf) => &mut pdf.media,
            CanvasObject::File(file) => &mut file.media,
            _ => continue,
        };
        if let Some(new_key) = renames.get(media) {
            *media = new_key.clone();
        }
    }
    renames
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn empty_file_becomes_valid_note() {
        let dir = std::env::temp_dir().join(format!("ow_empty_note_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("from_txt.note");
        fs::write(&path, b"").unwrap();

        let note = load_note(&path).expect("empty .note should open");
        assert_eq!(note.doc.format, NOTE_FORMAT);
        assert!(note.doc.canvas.objects.is_empty());

        let on_disk = fs::read(&path).unwrap();
        assert!(!on_disk.is_empty(), "should materialize a ZIP on disk");
        let again = load_note_bytes(&on_disk).expect("materialized note must parse");
        assert_eq!(again.doc.format, NOTE_FORMAT);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_fields_and_objects_survive_round_trip() {
        let json = r##"{"format":"paperlike-note","version":1,"future":{"a":1},
            "meta":{"created":"2026-01-01T00:00:00Z","modified":"2026-01-01T00:00:00Z","app_version":"9","tz":"CET"},
            "canvas":{"layers":2,"objects":[
                {"type":"text","id":"t","x":0,"y":0,"z":1,"width":100,"tint":"red","blocks":[{"kind":"p","runs":[{"text":"hi","glow":true}],"spacing":3}]},
                {"type":"hologram","id":"h","x":5,"y":5,"z":2}
            ]}}"##;
        let doc: NoteDocument = serde_json::from_str(json).unwrap();
        assert_eq!(doc.canvas.objects.len(), 1);
        assert_eq!(doc.canvas.unknown_objects.len(), 1);
        let out: serde_json::Value = serde_json::to_value(&doc).unwrap();
        assert_eq!(out["future"]["a"], 1);
        assert_eq!(out["meta"]["tz"], "CET");
        assert_eq!(out["canvas"]["layers"], 2);
        let objs = out["canvas"]["objects"].as_array().unwrap();
        assert_eq!(objs[0]["tint"], "red");
        assert_eq!(objs[0]["blocks"][0]["spacing"], 3);
        assert_eq!(objs[0]["blocks"][0]["runs"][0]["glow"], true);
        assert_eq!(objs[1]["type"], "hologram");
        assert!(out.get("unknown_objects").is_none() && out["canvas"].get("unknown_objects").is_none());
    }

    #[test]
    fn newer_note_versions_are_never_rewritten() {
        let dir = std::env::temp_dir().join(format!("ow_newer_note_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("future.note");
        let mut note = NoteFile::new_empty();
        note.doc.version = NOTE_VERSION + 1;
        assert!(save_note(&path, &mut note).is_err());
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn paper_and_highlighter_survive_round_trip_and_stay_optional() {
        let json = r##"{"objects":[{"type":"drawing","id":"d","x":0,"y":0,"z":1,"item":{"kind":"stroke","points":[[0,0],[9,0]],"width":14,"color":"#ffe066","highlighter":true}}],"paper":"grid"}"##;
        let c: Canvas = serde_json::from_str(json).unwrap();
        assert_eq!(c.paper.as_deref(), Some("grid"));
        let out = serde_json::to_string(&c).unwrap();
        assert!(out.contains(r#""paper":"grid""#) && out.contains(r#""highlighter":true"#));

        let plain: Canvas = serde_json::from_str(
            r##"{"objects":[{"type":"drawing","id":"d","x":0,"y":0,"z":1,"item":{"kind":"stroke","points":[[0,0]],"width":2,"color":"#000000"}}]}"##,
        )
        .unwrap();
        let out = serde_json::to_string(&plain).unwrap();
        assert!(
            !out.contains("paper") && !out.contains("highlighter") && !out.contains("pressure"),
            "defaults must not be written: {out}"
        );
    }

    #[test]
    fn stroke_pressure_round_trips_and_old_notes_omit_it() {
        let json = r##"{"objects":[{"type":"drawing","id":"d","x":1,"y":2,"z":1,"item":{"kind":"stroke","points":[[0,0],[4,1]],"width":2,"color":"#111111","pressure":[0.25,0.9]}}]}"##;
        let c: Canvas = serde_json::from_str(json).unwrap();
        let CanvasObject::Drawing(d) = &c.objects[0] else { panic!("drawing") };
        let DrawingItem::Stroke { points, pressure, highlighter, .. } = &d.item else { panic!("stroke") };
        assert_eq!(points.len(), pressure.len());
        assert!((pressure[0] - 0.25).abs() < 1e-9 && (pressure[1] - 0.9).abs() < 1e-9);
        assert!(!highlighter);
        let out = serde_json::to_string(&c).unwrap();
        assert!(out.contains("\"pressure\":[0.25,0.9]"), "{out}");
    }

    #[test]
    fn fold_round_trips_and_old_notes_still_load() {
        let json = r##"{"objects":[{"type":"group","id":"g","x":10,"y":20,"z":3,"width":300,"min_height":80,"children":["t"]},{"type":"text","id":"t","x":24,"y":40,"z":4,"width":200,"blocks":[{"kind":"p","runs":[{"text":"inside"}]}]}]}"##;
        let c: Canvas = serde_json::from_str(json).unwrap();
        match &c.objects[0] {
            CanvasObject::Group(g) => {
                assert_eq!(g.children, vec!["t".to_string()]);
                assert!(!g.collapsed);
                assert_eq!(g.min_height, Some(80.0));
            }
            _ => panic!("expected a fold"),
        }
        let out = serde_json::to_string(&c).unwrap();
        assert!(out.contains(r#""type":"group""#) && out.contains(r#""children":["t"]"#));
        assert!(!out.contains("collapsed"), "false collapsed must be omitted");
    }

    fn image(id: &str, media: &str) -> CanvasObject {
        serde_json::from_str(&format!(
            r#"{{"type":"image","id":"{id}","x":0,"y":0,"z":1,"media":"{media}","width":10,"height":10}}"#
        ))
        .unwrap()
    }

    #[test]
    fn missing_media_still_opens_and_saves() {
        let dir = std::env::temp_dir().join(format!("ow_missing_media_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("broken.note");
        let mut note = NoteFile::new_empty();
        note.doc.canvas.objects = vec![image("a", "media/gone.png")];
        save_note(&path, &mut note).unwrap();
        let mut back = load_note(&path).expect("a note with a missing picture still opens");
        assert!(back.media.is_empty());
        assert_eq!(back.doc.canvas.objects.len(), 1, "the object stays, shown as missing");
        save_note(&path, &mut back).expect("and it still saves");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Media from this note's old file, another note and staging, saved without loading it.
    #[test]
    fn streaming_save_copies_media_from_every_source() {
        use crate::media;
        let dir = std::env::temp_dir().join(format!("ow_stream_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let own = format!("own picture {}", uuid::Uuid::new_v4()).into_bytes();
        let other = format!("other note's pdf {}", uuid::Uuid::new_v4()).into_bytes();
        let fresh = format!("pasted just now {}", uuid::Uuid::new_v4()).into_bytes();
        let (k_own, k_other) = (media::key_for(&own, "png"), media::key_for(&other, "pdf"));

        let path = dir.join("a.note");
        let mut a = NoteFile::new_empty();
        a.doc.canvas.objects.push(image("i_00000001", &k_own));
        a.media.insert(k_own.clone(), own.clone());
        save_note(&path, &mut a).unwrap();
        let b_path = dir.join("b.note");
        let mut b = NoteFile::new_empty();
        b.doc.canvas.objects.push(image("i_00000002", &k_other));
        b.media.insert(k_other.clone(), other.clone());
        save_note(&b_path, &mut b).unwrap();
        media::index_note(&path).unwrap();
        media::index_note(&b_path).unwrap();
        let (k_fresh, _) = media::put_bytes(&fresh, "png").unwrap();

        let mut doc = load_note_document(&path).unwrap();
        doc.canvas.objects.push(image("i_00000003", &k_other));
        doc.canvas.objects.push(image("i_00000004", &k_fresh));
        doc.canvas.unknown_objects.push(serde_json::json!({"type": "future", "media": k_own}));
        let expected: HashSet<String> = [k_own.clone(), k_other.clone(), k_fresh.clone()].into();
        save_note_streaming(&path, &mut doc, &expected).unwrap();

        let back = load_note(&path).unwrap();
        assert_eq!(back.media.get(&k_own), Some(&own));
        assert_eq!(back.media.get(&k_other), Some(&other));
        assert_eq!(back.media.get(&k_fresh), Some(&fresh));
        assert_eq!(back.doc.canvas.unknown_objects.len(), 1);
        let mut zip = ZipArchive::new(fs::File::open(&path).unwrap()).unwrap();
        for k in [&k_own, &k_other, &k_fresh] {
            assert_eq!(zip.by_name(k).unwrap().compression(), CompressionMethod::Stored);
        }
        // Saving again copies from the file it just wrote.
        let mut again = load_note_document(&path).unwrap();
        save_note_streaming(&path, &mut again, &expected).unwrap();
        assert_eq!(load_note(&path).unwrap().media.len(), 3);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn streaming_save_leaves_out_media_that_is_gone() {
        let dir = std::env::temp_dir().join(format!("ow_stream_gone_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("gone.note");
        let mut doc = NoteFile::new_empty().doc;
        doc.canvas.objects.push(image("i_00000001", "media/ffffffffffffff00.png"));
        save_note_streaming(&path, &mut doc, &HashSet::new()).unwrap();
        let back = load_note(&path).unwrap();
        assert!(back.media.is_empty());
        assert_eq!(back.doc.canvas.objects.len(), 1, "the object stays, shown as missing");

        // The editor had it, so its loss is an error and the file on disk stays as it was.
        let before = fs::read(&path).unwrap();
        let expected: HashSet<String> = ["media/ffffffffffffff00.png".to_string()].into();
        let err = save_note_streaming(&path, &mut doc, &expected).unwrap_err();
        assert!(err.to_string().starts_with("media-missing"));
        assert_eq!(fs::read(&path).unwrap(), before);

        doc.version = NOTE_VERSION + 1;
        assert!(save_note_streaming(&path, &mut doc, &HashSet::new()).is_err(), "newer notes are never rewritten");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn simultaneous_saves_of_one_note_never_damage_it() {
        use crate::media;
        let dir = std::env::temp_dir().join(format!("ow_stream_race_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("race.note");
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        let (key, _) = media::put_bytes(&big, "png").unwrap();
        let mut doc = NoteFile::new_empty().doc;
        doc.canvas.objects.push(image("i_00000001", &key));
        let expected: HashSet<String> = [key.clone()].into();
        save_note_streaming(&path, &mut doc, &expected).unwrap();

        let threads: Vec<_> = (0..8)
            .map(|_| {
                let (path, expected) = (path.clone(), expected.clone());
                std::thread::spawn(move || {
                    for _ in 0..4 {
                        let mut d = load_note_document(&path).unwrap();
                        save_note_streaming(&path, &mut d, &expected).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        verify_zip(&path).expect("every entry is intact");
        assert_eq!(load_note(&path).unwrap().media.get(&key), Some(&big));
        let tmp_left = fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with(".tmp"));
        assert!(!tmp_left, "no temp files are left behind");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    fn peak_working_set() -> u64 {
        #[repr(C)]
        struct Counters {
            cb: u32,
            page_faults: u32,
            peak: usize,
            rest: [usize; 7],
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn K32GetProcessMemoryInfo(p: isize, c: *mut Counters, cb: u32) -> i32;
        }
        let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, page_faults: 0, peak: 0, rest: [0; 7] };
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
        c.peak as u64
    }

    /// 30 PDFs of 10 MB in one note: insert, save, reopen, save again. Run on its own:
    /// `cargo test --lib --release stress_thirty -- --ignored --nocapture`.
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn stress_thirty_large_pdfs_stay_small_in_memory_and_valid() {
        use crate::media;
        let dir = std::env::temp_dir().join(format!("ow_stress_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("stress.note");
        let mut doc = NoteFile::new_empty().doc;
        let mut keys = HashSet::new();
        for n in 0..30u32 {
            let mut bytes = b"%PDF-1.4
".to_vec();
            bytes.extend((0..10_000_000u32).map(|i| (i.wrapping_mul(2654435761).wrapping_add(n * 7919) >> 13) as u8));
            let (key, _) = media::put_bytes(&bytes, "pdf").unwrap();
            doc.canvas.objects.push(image(&format!("i_{n:08}"), &key));
            keys.insert(key);
        }
        let before = peak_working_set();
        let t = std::time::Instant::now();
        save_note_streaming(&path, &mut doc, &keys).unwrap();
        let first = t.elapsed();
        let mut again = load_note_document(&path).unwrap();
        let t = std::time::Instant::now();
        save_note_streaming(&path, &mut again, &keys).unwrap();
        let second = t.elapsed();
        let growth = peak_working_set().saturating_sub(before);
        println!("first save {first:?}, second save {second:?}, peak working set grew {} MB", growth / 1_000_000);
        verify_zip(&path).unwrap();
        assert_eq!(ZipArchive::new(fs::File::open(&path).unwrap()).unwrap().len(), 31);
        assert!(first.as_secs() < 30 && second.as_secs() < 30);
        assert!(growth < 150_000_000, "saving must not hold the media in memory");
        let _ = fs::remove_dir_all(&dir);
    }

    /// A heavy note: a 200-page PDF, 2,000 strokes, 300 text windows, 50 images. Prints how long
    /// opening it (the part Rust does) and saving it take. Run on its own:
    /// `cargo test --lib --release large_note_times -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn large_note_times() {
        use crate::media;
        let dir = std::env::temp_dir().join(format!("ow_large_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("large.note");
        let pages: Vec<String> = (1..=200).map(|n| format!("Slide {n} about internal forces")).collect();
        let refs: Vec<&str> = pages.iter().map(String::as_str).collect();
        let pdf = crate::pdftext::tests::pdf_with_pages(&refs);
        let (pdf_key, _) = media::put_bytes(&pdf, "pdf").unwrap();
        let mut doc = NoteFile::new_empty().doc;
        let obj = |v: serde_json::Value| -> CanvasObject { serde_json::from_value(v).unwrap() };
        doc.canvas.objects.push(obj(serde_json::json!({
            "type": "pdf", "id": "p1", "x": 0.0, "y": 0.0, "z": 1, "media": pdf_key,
            "pages": (1..=200).collect::<Vec<u32>>(), "aspects": vec![1.41; 200],
            "layout": "stack", "pageWidth": 600.0, "gap": 14.0
        })));
        for i in 0..2000u32 {
            let pts: Vec<[f64; 2]> = (0..40).map(|k| [k as f64 * 3.0, ((k * 7 + i) % 25) as f64]).collect();
            doc.canvas.objects.push(obj(serde_json::json!({
                "type": "drawing", "id": format!("d{i}"), "x": (i % 50) as f64 * 40.0, "y": (i / 50) as f64 * 40.0, "z": 2,
                "item": { "kind": "stroke", "points": pts, "width": 2.0, "color": "#222222" }
            })));
        }
        for i in 0..300u32 {
            doc.canvas.objects.push(obj(serde_json::json!({
                "type": "text", "id": format!("t{i}"), "x": 700.0, "y": i as f64 * 60.0, "z": 3, "width": 300.0,
                "blocks": [{ "kind": "p", "runs": [{ "text": format!("Text window {i}: the free-body diagram of the beam.") }] }]
            })));
        }
        let mut keys = HashSet::from([pdf_key]);
        for i in 0..50u32 {
            let bytes: Vec<u8> = (0..200_000u32).map(|k| (k.wrapping_mul(31).wrapping_add(i)) as u8).collect();
            let (key, _) = media::put_bytes(&bytes, "png").unwrap();
            doc.canvas.objects.push(obj(serde_json::json!({
                "type": "image", "id": format!("i{i}"), "x": 1100.0, "y": i as f64 * 150.0, "z": 4,
                "media": key, "width": 200.0, "height": 140.0
            })));
            keys.insert(key);
        }
        let t = std::time::Instant::now();
        save_note_streaming(&path, &mut doc, &keys).unwrap();
        let first_save = t.elapsed();
        let size = fs::metadata(&path).unwrap().len();
        let t = std::time::Instant::now();
        let loaded = load_note_document(&path).unwrap();
        let load_json = t.elapsed();
        let t = std::time::Instant::now();
        let _ = media::index_note(&path).unwrap();
        let index = t.elapsed();
        let mut again = loaded;
        let t = std::time::Instant::now();
        save_note_streaming(&path, &mut again, &keys).unwrap();
        let resave = t.elapsed();
        println!(
            "large note: {} objects, file {} KB; first save {first_save:?}, load note.json {load_json:?}, index media {index:?}, save again {resave:?}",
            again.canvas.objects.len(),
            size / 1024
        );
        assert!(load_json.as_secs() < 5 && resave.as_secs() < 10);
        // Kept for the front-end profile (dev-tools/perf): open this note in the app and pan around it.
        let keep = std::env::temp_dir().join("paperlike-perf");
        let _ = fs::create_dir_all(&keep);
        let _ = fs::copy(&path, keep.join("large.note"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// Writes `%TEMP%\paperlike-perf\paged.notp` for the drawing profile (dev-tools/perf): eight
    /// handwritten A4 pages, 1,600 strokes and 120 text windows. No media, so nothing lands in the
    /// app's media store. `cargo test --lib paged_perf_note -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn paged_perf_note() {
        let keep = std::env::temp_dir().join("paperlike-perf");
        fs::create_dir_all(&keep).unwrap();
        let path = keep.join("paged.notp");
        let mut doc = NoteFile::new_empty().doc;
        doc.canvas.extra.insert("paged".into(), default_paged_marker(8));
        let obj = |v: serde_json::Value| -> CanvasObject { serde_json::from_value(v).unwrap() };
        let step = 1123.0 + 48.0;
        for i in 0..1600u32 {
            let page = (i / 200) as f64;
            let line = ((i % 200) / 10) as f64;
            let col = (i % 10) as f64;
            let pts: Vec<[f64; 2]> = (0..40)
                .map(|k| [k as f64 * 1.5, ((k as f64 + i as f64) / 3.0).sin() * 8.0 + 8.0])
                .collect();
            doc.canvas.objects.push(obj(serde_json::json!({
                "type": "drawing", "id": format!("d{i}"), "x": 40.0 + col * 70.0, "y": page * step + 60.0 + line * 52.0, "z": 2,
                "item": { "kind": "stroke", "points": pts, "width": 2.0, "color": "#222222" }
            })));
        }
        for i in 0..120u32 {
            let page = (i / 15) as f64;
            doc.canvas.objects.push(obj(serde_json::json!({
                "type": "text", "id": format!("t{i}"), "x": 420.0, "y": page * step + 40.0 + (i % 15) as f64 * 70.0, "z": 3, "width": 320.0,
                "blocks": [{ "kind": "p", "runs": [{ "text": format!("Text window {i}: the free-body diagram of the beam.") }] }]
            })));
        }
        save_note_streaming(&path, &mut doc, &HashSet::new()).unwrap();
        println!("paged perf note: {}", path.display());
    }

    #[test]
    fn a_damaged_entry_is_found_before_it_replaces_the_note() {
        let dir = std::env::temp_dir().join(format!("ow_verify_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("v.zip");
        {
            let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
            zip.start_file("media/a.png", SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
            zip.write_all(&vec![7u8; 4096]).unwrap();
            zip.finish().unwrap();
        }
        verify_zip(&path).unwrap();
        let mut bytes = fs::read(&path).unwrap();
        bytes[100] ^= 0xff; // inside the stored data
        fs::write(&path, bytes).unwrap();
        assert!(verify_zip(&path).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn backups_are_spaced_out() {
        let p = std::env::temp_dir().join(format!("ow_bak_due_{}.note", uuid::Uuid::new_v4()));
        assert!(backup_due(&p));
        assert!(!backup_due(&p));
    }

    #[test]
    fn note_paths_accept_notp_and_sync_paged_marker() {
        assert!(is_note_path(Path::new("a/foo.note")));
        assert!(is_note_path(Path::new("a/foo.NOTE")));
        assert!(is_note_path(Path::new("a/foo.notp")));
        assert!(is_note_path(Path::new("a/foo.NOTP")));
        assert!(!is_note_path(Path::new("a/foo.pdf")));
        assert!(is_paged_path(Path::new("a/foo.notp")));
        assert!(!is_paged_path(Path::new("a/foo.note")));

        let mut note = NoteFile::new_empty();
        sync_paged_marker(Path::new("a/foo.notp"), &mut note.doc);
        assert_eq!(note.doc.canvas.extra["paged"]["count"], 1);
        sync_paged_marker(Path::new("a/foo.note"), &mut note.doc);
        assert!(!note.doc.canvas.extra.contains_key("paged"));

        // Negative coordinates shift into page bounds and compute enough pages.
        note.doc.canvas.objects.push(CanvasObject::File(FileObject {
            id: "f1".into(),
            x: -100.0,
            y: -50.0,
            z: 1,
            media: "media/a.bin".into(),
            name: "a.bin".into(),
            size: 10,
            width: 200.0,
            height: 60.0,
            collapsed: false,
            locked: false,
            extra: Default::default(),
        }));
        note.doc.canvas.objects.push(CanvasObject::File(FileObject {
            id: "f2".into(),
            x: 10.0,
            y: 1300.0,
            z: 2,
            media: "media/b.bin".into(),
            name: "b.bin".into(),
            size: 10,
            width: 200.0,
            height: 60.0,
            collapsed: false,
            locked: false,
            extra: Default::default(),
        }));
        sync_paged_marker(Path::new("a/bar.notp"), &mut note.doc);
        assert!(note.doc.canvas.extra["paged"]["count"].as_u64().unwrap() >= 2);
        for o in &note.doc.canvas.objects {
            let (x, y, _, _) = o.bbox();
            assert!(x >= 0.0 && y >= 0.0, "expected non-negative bbox, got ({x}, {y})");
        }
    }
}
