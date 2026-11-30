//! What a chat site lets you choose about how it answers (its model, a thinking level, a "Think"
//! switch), read and changed in the hidden quick view. The page side is `chat/scripts/model.js`,
//! which only reads the page and says where things are; every click here is a real mouse click at
//! those places, because script clicks do not always count on these sites.

use crate::commands::{cdp, page_eval, quick_view, tokio_sleep, AppState};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::State;

const COMPOSER_JS: &str = include_str!("chat/scripts/composer.js");
const MODEL_JS: &str = include_str!("chat/scripts/model.js");

/// A candidate needs at least this score to be read as "the model picker" without opening it.
const SURE: i64 = 4;

fn js(call: &str) -> String {
    format!("(() => {{ {COMPOSER_JS} {MODEL_JS} return {call}; }})()")
}

async fn eval(view: &tauri::Webview, call: &str) -> Value {
    page_eval(view, js(call)).await.unwrap_or(Value::Null)
}

async fn pause(ms: u64) {
    tokio_sleep(Duration::from_millis(ms)).await;
}

fn at(v: &Value) -> Option<(f64, f64)> {
    Some((v["x"].as_f64()?, v["y"].as_f64()?))
}

async fn hover(view: &tauri::Webview, (x, y): (f64, f64)) {
    let _ = cdp(view, "Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x, "y": y })).await;
}

async fn click(view: &tauri::Webview, (x, y): (f64, f64)) {
    for (kind, buttons) in [("mouseMoved", 0), ("mousePressed", 1), ("mouseReleased", 0)] {
        let _ = cdp(
            view,
            "Input.dispatchMouseEvent",
            json!({ "type": kind, "x": x, "y": y, "button": "left", "buttons": buttons, "clickCount": 1 }),
        )
        .await;
    }
}

async fn escape(view: &tauri::Webview) {
    for kind in ["keyDown", "keyUp"] {
        let _ = cdp(view, "Input.dispatchKeyEvent", json!({ "type": kind, "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27 })).await;
    }
}

/// Lower-case letters and digits, single spaces: names compare the way a person reads them.
fn norm(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_alphanumeric() || c == '.' || c == '+' { c.to_lowercase().next().unwrap_or(c) } else { ' ' }).collect();
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn same(a: &str, b: &str) -> bool {
    let (a, b) = (norm(a), norm(b));
    !a.is_empty() && a == b
}

fn group_labels(g: &Value) -> Vec<String> {
    g["options"].as_array().into_iter().flatten().filter_map(|o| o["label"].as_str().map(norm)).collect()
}

fn has_option(groups: &[Value], label: &str) -> bool {
    groups.iter().any(|g| group_labels(g).iter().any(|l| *l == norm(label)))
}

/// Clicks the picker `cand`, waits for its menu, and reads it. Folded entries ("Effort", "More
/// models", a thinking level) are opened one after another, and what each holds is added as a group
/// named after it. With `want`, it stops as soon as that choice is on screen, with its submenu still
/// open. Returns `{ groups }`; the menu is left open.
async fn open_menu(view: &tauri::Webview, cand: &Value, want: Option<&str>) -> Value {
    let label = cand["label"].as_str().unwrap_or_default();
    if let Some(p) = at(cand) {
        click(view, p).await;
    }
    pause(600).await;
    let scan = eval(view, &format!("plmMenu({})", json!(label))).await;
    let mut groups: Vec<Value> = scan["groups"].as_array().cloned().unwrap_or_default();
    let mut subs: Vec<Value> = scan["subs"].as_array().cloned().unwrap_or_default();
    let mut opened: Vec<String> = Vec::new();
    for _ in 0..4 {
        if want.is_some_and(|w| has_option(&groups, w)) {
            break;
        }
        let Some(sub) = subs.iter().find(|s| !opened.contains(&s["label"].as_str().unwrap_or_default().to_string())).cloned() else { break };
        let name = sub["label"].as_str().unwrap_or_default().to_string();
        opened.push(name.clone());
        if let Some(p) = at(&sub) {
            hover(view, p).await;
            pause(250).await;
            click(view, p).await;
        }
        pause(650).await;
        let more = eval(view, &format!("plmMenu({})", json!(label))).await;
        for mut g in more["groups"].as_array().cloned().unwrap_or_default() {
            // Anything already listed (the menu's own entries) is not new.
            if group_labels(&g).iter().all(|l| has_option(&groups, l)) {
                continue;
            }
            if g["title"].as_str().unwrap_or_default().is_empty() {
                g["title"] = json!(name);
            }
            groups.push(g);
        }
        if let Some(next) = more["subs"].as_array() {
            subs = next.clone();
        }
    }
    json!({ "groups": groups })
}

async fn close_menu(view: &tauri::Webview, cand: &Value) {
    for _ in 0..3 {
        if eval(view, "plmMenuOpen()").await != json!(true) {
            return;
        }
        escape(view).await;
        pause(250).await;
    }
    // Escape did not close it: the picker button does.
    if eval(view, "plmMenuOpen()").await == json!(true) {
        if let Some(p) = at(cand) {
            click(view, p).await;
            pause(250).await;
        }
    }
}

fn options_of(menu: &Value) -> usize {
    menu["groups"].as_array().map(|g| g.iter().map(|g| g["options"].as_array().map_or(0, Vec::len)).sum()).unwrap_or(0)
}

fn candidates(st: &Value) -> Vec<Value> {
    st["candidates"].as_array().cloned().unwrap_or_default()
}

/// The picker the page shows, if one is sure enough to be named without opening it.
fn sure_label(st: &Value) -> Option<String> {
    candidates(st).iter().find(|c| c["score"].as_i64().unwrap_or(0) >= SURE).and_then(|c| c["label"].as_str().map(String::from))
}

fn toggles(st: &Value) -> Vec<Value> {
    st["toggles"].as_array().cloned().unwrap_or_default()
}

/// A short name for what is chosen now: the picker's text, or the Think switch's state.
fn summary(label: Option<String>, st: &Value) -> String {
    if let Some(l) = label {
        return l;
    }
    let t = toggles(st);
    let on: Vec<&str> = t.iter().filter(|x| x["on"] == json!(true)).filter_map(|x| x["label"].as_str()).collect();
    if !on.is_empty() {
        return on.join(" + ");
    }
    t.first().and_then(|x| x["label"].as_str()).map(|l| format!("{l} off")).unwrap_or_default()
}

/// Everything choosable: `{ ok, current, groups: [{ title, toggle, options: [{ label, desc, selected }] }], why? }`.
async fn list(view: &tauri::Webview) -> Value {
    let st = eval(view, "plmState()").await;
    if st["ok"] != json!(true) {
        return json!({ "ok": false, "current": "", "why": "no model picker found on the page" });
    }
    let mut groups: Vec<Value> = Vec::new();
    let mut label: Option<String> = None;
    for cand in candidates(&st).iter().take(3) {
        let menu = open_menu(view, cand, None).await;
        let n = options_of(&menu);
        let found = n >= 2 || (n == 1 && menu["groups"][0]["toggle"] == json!(true));
        if found {
            groups = menu["groups"].as_array().cloned().unwrap_or_default();
            label = cand["label"].as_str().map(String::from);
        }
        close_menu(view, cand).await;
        if found {
            break;
        }
    }
    // Switches that sit on the page itself (not in a menu), unless the menu listed them already.
    let mut loose: Vec<Value> = Vec::new();
    for t in toggles(&st) {
        let name = t["label"].as_str().unwrap_or_default();
        let listed = groups.iter().any(|g| g["options"].as_array().is_some_and(|o| o.iter().any(|x| same(x["label"].as_str().unwrap_or_default(), name))));
        if !listed {
            loose.push(json!({ "label": name, "desc": "", "selected": t["on"] == json!(true) }));
        }
    }
    if !loose.is_empty() {
        groups.push(json!({ "title": "", "toggle": true, "options": loose }));
    }
    if groups.is_empty() {
        return json!({ "ok": false, "current": summary(label, &st), "why": "found no choices on the page" });
    }
    let shaped: Vec<Value> = groups
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let toggle = g["toggle"] == json!(true);
            let mut title = g["title"].as_str().unwrap_or_default().to_string();
            if title.is_empty() {
                title = if toggle { "Options".into() } else if i == 0 { "Model".into() } else { "Choose".into() };
            }
            let options: Vec<Value> = g["options"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|o| json!({ "label": o["label"], "desc": o["desc"], "selected": o["selected"] }))
                .collect();
            json!({ "title": title, "toggle": toggle, "options": options })
        })
        .collect();
    // The model's name: the chosen entry of the first group of choices, else the picker's own text.
    let chosen = shaped
        .iter()
        .find(|g| g["toggle"] == json!(false))
        .and_then(|g| g["options"].as_array())
        .and_then(|o| o.iter().find(|x| x["selected"] == json!(true)))
        .and_then(|x| x["label"].as_str().map(String::from));
    json!({ "ok": true, "current": summary(label.or(chosen), &st), "groups": shaped })
}

/// Picks `label` (in the group called `group` when several have it), or flips it if it is a switch.
async fn set(view: &tauri::Webview, group: &str, label: &str) -> Value {
    let st = eval(view, "plmState()").await;
    if let Some(t) = toggles(&st).iter().find(|t| same(t["label"].as_str().unwrap_or_default(), label)) {
        if let Some(p) = at(t) {
            click(view, p).await;
            pause(500).await;
            let after = eval(view, "plmState()").await;
            return json!({ "ok": true, "current": summary(sure_label(&after), &after) });
        }
    }
    for cand in candidates(&st).iter().take(3) {
        let menu = open_menu(view, cand, Some(label)).await;
        // The submenu that holds it is open now: read where things are on screen right now.
        let live = eval(view, &format!("plmMenu({})", json!(cand["label"].as_str().unwrap_or_default()))).await;
        let mut hit: Option<Value> = None;
        for source in [&live, &menu] {
            for g in source["groups"].as_array().into_iter().flatten() {
                let t = g["title"].as_str().unwrap_or_default();
                for o in g["options"].as_array().into_iter().flatten() {
                    if same(o["label"].as_str().unwrap_or_default(), label) && (hit.is_none() || (!group.is_empty() && same(t, group))) {
                        hit = Some(o.clone());
                    }
                }
            }
            if hit.is_some() {
                break;
            }
        }
        if let Some(o) = hit {
            if let Some(p) = at(&o) {
                click(view, p).await;
                pause(700).await;
            }
            close_menu(view, cand).await;
            pause(200).await;
            let after = eval(view, "plmState()").await;
            return json!({ "ok": true, "current": summary(sure_label(&after), &after) });
        }
        close_menu(view, cand).await;
    }
    json!({ "ok": false, "why": format!("no choice called \"{label}\" on the page") })
}

/// Puts the site on the user's remembered choices (`{ model?, toggles? }`); true when it changed
/// something. Reads the page first and only touches what differs.
pub(crate) async fn apply(view: &tauri::Webview, prefs: &Value) -> bool {
    let st = eval(view, "plmState()").await;
    let mut changed = false;
    if let Some(wanted) = prefs["toggles"].as_object() {
        for (name, on) in wanted {
            let Some(want) = on.as_bool() else { continue };
            if let Some(t) = toggles(&st).iter().find(|t| same(t["label"].as_str().unwrap_or_default(), name)) {
                // An unknown state is left alone: clicking could turn it the wrong way.
                if t["on"].as_bool().is_some_and(|now| now != want) {
                    if let Some(p) = at(t) {
                        click(view, p).await;
                        pause(400).await;
                        changed = true;
                    }
                }
            }
        }
    }
    if let (Some(model), Some(now)) = (prefs["model"].as_str().filter(|m| !m.trim().is_empty()), sure_label(&st)) {
        let shown = prefs["shown"].as_str().unwrap_or_default();
        let unchanged = same(model, &now) || norm(&now).contains(&norm(model)) || same(shown, &now);
        if !unchanged && set(view, "", model).await["ok"] == json!(true) {
            changed = true;
        }
    }
    changed
}

/// The model choices of a chat site, in the hidden quick view (opened if needed).
/// `action`: "read" (what is chosen now; clicks nothing), "list" (opens the picker and lists
/// everything choosable, then closes it) or "set" (picks `label` in `group`).
#[tauri::command]
pub async fn chat_model(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    host: String,
    action: String,
    group: Option<String>,
    label: Option<String>,
) -> Result<Value, String> {
    if !matches!(host.as_str(), "claude" | "gemini" | "chatgpt") {
        return Err("unknown chat".into());
    }
    let (view, created) = quick_view(&app, &state, &host).await?;
    if created {
        pause(1500).await;
    }
    // A page that is still loading shows no picker yet, or rejects the script: look again for a while.
    let mut last = json!({ "ok": false, "current": "", "why": "the chat page is not ready" });
    for _ in 0..8 {
        let st = eval(&view, "plmState()").await;
        if st["ok"] == json!(true) {
            return Ok(match action.as_str() {
                "list" => list(&view).await,
                "set" => set(&view, group.as_deref().unwrap_or_default(), label.as_deref().unwrap_or_default()).await,
                _ => json!({ "ok": true, "current": summary(sure_label(&st), &st) }),
            });
        }
        if !st.is_null() {
            last = json!({ "ok": false, "current": "", "why": "no model picker found on the page" });
        }
        pause(800).await;
    }
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_compare_the_way_a_person_reads_them() {
        assert!(same("Sonnet 5.5", "sonnet  5.5"));
        assert!(same("Segítség a mindennapokban", "segítség a mindennapokban "));
        assert!(!same("", ""));
        assert!(!same("Sonnet 5.5", "Haiku 5.5"));
    }

    #[test]
    fn a_group_is_new_only_when_it_has_choices_not_listed_yet() {
        let models = json!({ "title": "", "options": [{ "label": "Sonnet 5.5" }, { "label": "Haiku 5.5" }] });
        let effort = json!({ "title": "", "options": [{ "label": "Low" }, { "label": "High" }] });
        let listed = vec![models.clone()];
        assert!(group_labels(&models).iter().all(|l| has_option(&listed, l)));
        assert!(!group_labels(&effort).iter().all(|l| has_option(&listed, l)));
        assert!(has_option(&listed, "haiku 5.5"));
    }

    #[test]
    fn the_summary_names_the_think_switch_when_there_is_no_picker() {
        let on = json!({ "toggles": [{ "label": "Think", "on": true }] });
        let off = json!({ "toggles": [{ "label": "Think", "on": false }] });
        assert_eq!(summary(None, &on), "Think");
        assert_eq!(summary(None, &off), "Think off");
        assert_eq!(summary(Some("Sonnet 5.5 High".into()), &on), "Sonnet 5.5 High");
    }
}
