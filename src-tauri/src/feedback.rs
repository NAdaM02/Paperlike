//! Feedback mailbox. Messages go to the Paperlike site, which mails them on.

use std::fs;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::state::AppPaths;

const SERVER: &str = "https://paperlike.duckdns.org";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct MailboxFile {
    id: String,
}

fn mailbox_path(paths: &AppPaths) -> std::path::PathBuf {
    paths.root.join("mailbox.json")
}

pub fn mailbox_id(paths: &AppPaths) -> String {
    if let Ok(s) = fs::read_to_string(mailbox_path(paths)) {
        if let Ok(m) = serde_json::from_str::<MailboxFile>(&s) {
            if !m.id.is_empty() {
                return m.id;
            }
        }
    }
    let id = Uuid::new_v4().to_string();
    let _ = paths.ensure();
    if let Ok(json) = serde_json::to_string(&MailboxFile { id: id.clone() }) {
        let _ = crate::atomic::atomic_write_string(&mailbox_path(paths), &json, false);
    }
    id
}

fn url(path: &str) -> String {
    format!("{SERVER}{path}")
}

pub fn send(paths: &AppPaths, body: &str) -> Result<serde_json::Value, String> {
    let id = mailbox_id(paths);
    let resp = ureq::post(&url("/v1/feedback"))
        .send_json(serde_json::json!({ "mailbox": id, "body": body }))
        .map_err(|e| e.to_string())?;
    resp.into_json().map_err(|e| e.to_string())
}

pub fn list(paths: &AppPaths) -> Result<serde_json::Value, String> {
    let id = mailbox_id(paths);
    let resp = ureq::get(&url(&format!("/v1/feedback?mailbox={id}")))
        .call()
        .map_err(|e| e.to_string())?;
    resp.into_json().map_err(|e| e.to_string())
}

pub fn seen(paths: &AppPaths, thread_id: &str) -> Result<(), String> {
    let id = mailbox_id(paths);
    ureq::post(&url("/v1/feedback/seen"))
        .send_json(serde_json::json!({ "mailbox": id, "thread_id": thread_id }))
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn reply(paths: &AppPaths, thread_id: &str, body: &str) -> Result<serde_json::Value, String> {
    let id = mailbox_id(paths);
    let resp = ureq::post(&url("/v1/feedback/reply"))
        .send_json(serde_json::json!({ "mailbox": id, "thread_id": thread_id, "body": body }))
        .map_err(|e| e.to_string())?;
    resp.into_json().map_err(|e| e.to_string())
}

/// Settings as they may be sent: nothing that names a folder, a file, an account or a secret.
pub(crate) fn redact(value: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(k, _)| {
                    let k = k.to_lowercase();
                    !["dir", "path", "root", "folder", "email", "mail", "token", "password", "secret", "key", "url", "user"].iter().any(|w| k.contains(w))
                })
                .map(|(k, v)| (k.clone(), redact(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(redact).collect()),
        other => other.clone(),
    }
}

/// What "Include technical details" adds to a message, shown to the user before anything is sent:
/// versions, the system, the settings with folders and accounts left out, and the Study log's last
/// lines (what failed and where, never page text or notes).
pub fn details(paths: &AppPaths, app_version: &str, webview: &str) -> String {
    let settings = crate::state::load_settings(paths)
        .ok()
        .and_then(|s| serde_json::to_value(s).ok())
        .map(|v| serde_json::to_string_pretty(&redact(&v)).unwrap_or_default())
        .unwrap_or_default();
    let log = std::fs::read_to_string(crate::state::cache_dir("gnb").join("log.txt")).unwrap_or_default();
    let lines: Vec<&str> = log.lines().collect();
    let tail = lines[lines.len().saturating_sub(100)..].join("\n");
    let (system, engine) = if cfg!(target_os = "macos") { ("macOS", "WebKit") } else { ("Windows", "WebView2") };
    format!(
        "Paperlike {app_version}\n{system} ({}), {engine} {webview}\n\nSettings (folders and accounts left out):\n{settings}\n\nStudy log, last lines:\n{}",
        std::env::consts::ARCH,
        if tail.is_empty() { "(none)".to_string() } else { tail }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_drops_folders_accounts_and_secrets_at_any_depth() {
        let v = serde_json::json!({
            "theme": "dark", "autosave": true,
            "git_sync_dir": "C:\\Users\\me\\TUM", "checklist_path": "C:\\x.md", "license_key": "abc", "user_email": "me@x.org",
            "export_defaults": { "page_numbers": true, "last_export_dir": "C:\\out" },
            "list": [{ "name": "a", "token": "t" }]
        });
        let r = redact(&v);
        assert_eq!(r["theme"], "dark");
        assert_eq!(r["export_defaults"], serde_json::json!({ "page_numbers": true }));
        assert_eq!(r["list"], serde_json::json!([{ "name": "a" }]));
        let text = r.to_string();
        for leak in ["TUM", "x.md", "abc", "me@x.org", "C:\\\\out"] {
            assert!(!text.contains(leak), "{leak} leaked: {text}");
        }
    }
}
