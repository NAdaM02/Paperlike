//! Three-way merge of two versions of one `.note` (two devices), by object id. Used by
//! `paperlike merge-note` as the git merge driver for `*.note` (gitsync.rs registers it).
//!
//! - an object added on one side is kept; deleted on one side (and untouched on the other) is gone;
//! - changed on one side only: that change wins; changed on both sides, or deleted on one side
//!   and changed on the other: a conflict (the merge stops and the app's "Pick a version" card runs);
//! - media is the union of both sides.

use crate::note::{CanvasObject, NoteFile};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub struct Merged {
    pub file: NoteFile,
    /// Object ids that changed on both sides (or were deleted on one and changed on the other).
    pub conflicts: Vec<String>,
}

fn val(o: &CanvasObject) -> Value {
    serde_json::to_value(o).unwrap_or(Value::Null)
}

fn index(f: &NoteFile) -> HashMap<String, &CanvasObject> {
    f.doc.canvas.objects.iter().map(|o| (o.id().to_string(), o)).collect()
}

pub fn merge(base: &NoteFile, ours: &NoteFile, theirs: &NoteFile) -> Merged {
    let (b, o, t) = (index(base), index(ours), index(theirs));
    // Our order first, then what only they have.
    let mut ids: Vec<String> = ours.doc.canvas.objects.iter().map(|x| x.id().to_string()).collect();
    for x in &theirs.doc.canvas.objects {
        if !o.contains_key(x.id()) {
            ids.push(x.id().to_string());
        }
    }
    let mut objects: Vec<CanvasObject> = Vec::new();
    let mut conflicts = Vec::new();
    for id in ids {
        let same = |a: &CanvasObject, c: &CanvasObject| val(a) == val(c);
        match (b.get(id.as_str()), o.get(id.as_str()), t.get(id.as_str())) {
            (_, Some(mine), Some(their)) => {
                if same(mine, their) {
                    objects.push((*mine).clone());
                } else {
                    match b.get(id.as_str()) {
                        Some(base_obj) if same(base_obj, mine) => objects.push((*their).clone()),
                        Some(base_obj) if same(base_obj, their) => objects.push((*mine).clone()),
                        _ => {
                            conflicts.push(id.clone());
                            objects.push((*mine).clone());
                        }
                    }
                }
            }
            // Deleted on their side: gone unless we changed it.
            (Some(base_obj), Some(mine), None) => {
                if !same(base_obj, mine) {
                    conflicts.push(id.clone());
                    objects.push((*mine).clone());
                }
            }
            // Deleted on our side: gone unless they changed it.
            (Some(base_obj), None, Some(their)) => {
                if !same(base_obj, their) {
                    conflicts.push(id.clone());
                    objects.push((*their).clone());
                }
            }
            (None, Some(mine), None) => objects.push((*mine).clone()),
            (None, None, Some(their)) => objects.push((*their).clone()),
            _ => {}
        }
    }

    let mut doc = ours.doc.clone();
    doc.canvas.objects = objects;
    // The page paper: whichever side changed it; ours if both did.
    if ours.doc.canvas.paper == base.doc.canvas.paper {
        doc.canvas.paper = theirs.doc.canvas.paper.clone();
    }
    // Objects this version cannot read: ours, plus theirs that we do not have.
    let have: HashSet<String> = doc.canvas.unknown_objects.iter().map(|v| v.to_string()).collect();
    for v in &theirs.doc.canvas.unknown_objects {
        if !have.contains(&v.to_string()) {
            doc.canvas.unknown_objects.push(v.clone());
        }
    }
    if theirs.doc.meta.modified > doc.meta.modified {
        doc.meta.modified = theirs.doc.meta.modified;
    }
    let mut media = ours.media.clone();
    for (k, v) in &theirs.media {
        media.entry(k.clone()).or_insert_with(|| v.clone());
    }
    Merged { file: NoteFile { doc, media }, conflicts }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(id: &str, x: f64) -> CanvasObject {
        serde_json::from_value(serde_json::json!({
            "type": "text", "id": id, "x": x, "y": 0.0, "z": 1, "width": 200.0, "blocks": []
        }))
        .unwrap()
    }

    fn file(objs: Vec<CanvasObject>) -> NoteFile {
        let mut f = NoteFile::new_empty();
        f.doc.canvas.objects = objs;
        f
    }

    fn ids(m: &Merged) -> Vec<String> {
        m.file.doc.canvas.objects.iter().map(|o| o.id().to_string()).collect()
    }

    #[test]
    fn objects_added_on_either_side_are_kept() {
        let base = file(vec![text("a", 0.0)]);
        let ours = file(vec![text("a", 0.0), text("b", 1.0)]);
        let theirs = file(vec![text("a", 0.0), text("c", 2.0)]);
        let m = merge(&base, &ours, &theirs);
        assert_eq!(ids(&m), vec!["a", "b", "c"]);
        assert!(m.conflicts.is_empty());
    }

    #[test]
    fn a_deletion_wins_over_an_untouched_object_but_not_over_a_change() {
        let base = file(vec![text("a", 0.0), text("b", 0.0)]);
        // They delete a and b; we moved b.
        let ours = file(vec![text("a", 0.0), text("b", 5.0)]);
        let theirs = file(vec![]);
        let m = merge(&base, &ours, &theirs);
        assert_eq!(ids(&m), vec!["b"], "a is deleted; b was changed here, so it stays");
        assert_eq!(m.conflicts, vec!["b".to_string()]);
    }

    #[test]
    fn a_change_on_one_side_wins_and_both_changing_is_a_conflict() {
        let base = file(vec![text("a", 0.0), text("b", 0.0)]);
        let ours = file(vec![text("a", 9.0), text("b", 1.0)]);
        let theirs = file(vec![text("a", 0.0), text("b", 2.0)]);
        let m = merge(&base, &ours, &theirs);
        let x = |id: &str| m.file.doc.canvas.objects.iter().find(|o| o.id() == id).unwrap().bbox().0;
        assert_eq!(x("a"), 9.0, "only we moved a");
        assert_eq!(m.conflicts, vec!["b".to_string()], "both moved b");
        assert_eq!(x("b"), 1.0, "ours stays in the file until the conflict is settled");
        // The same change on both sides is no conflict.
        let both = merge(&base, &file(vec![text("a", 3.0), text("b", 0.0)]), &file(vec![text("a", 3.0), text("b", 0.0)]));
        assert!(both.conflicts.is_empty());
    }

    #[test]
    fn media_is_the_union_and_the_result_round_trips() {
        let base = file(vec![]);
        let mut ours = file(vec![]);
        let mut theirs = file(vec![]);
        ours.media.insert("media/aaaaaaaaaaaaaaaa.png".into(), vec![1]);
        theirs.media.insert("media/bbbbbbbbbbbbbbbb.png".into(), vec![2]);
        let mut m = merge(&base, &ours, &theirs);
        assert_eq!(m.file.media.len(), 2);
        let path = std::env::temp_dir().join(format!("pl-merge-{}.note", std::process::id()));
        crate::note::save_note(&path, &mut m.file).unwrap();
        assert!(crate::note::load_note(&path).is_ok());
        let _ = std::fs::remove_file(path);
    }
}
