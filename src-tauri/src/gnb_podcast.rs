//! The podcast half of the Gemini Notebook pane: wait for a finished Audio Overview, then catch
//! its download (audio only) into the media store. The page knowledge is in `notebook_page.js`.

use crate::gnotebook::{call, click, drive, pane, pause, show_tab};
use serde_json::{json, Value};

/// Titles of the audio overviews already listed, so a new one can be told apart.
#[tauri::command]
pub async fn gnb_audio_titles(app: tauri::AppHandle) -> Result<Vec<String>, String> {
    let _pane = drive("looking at Studio")?;
    let view = pane(&app)?;
    show_tab(&view, "studio").await?;
    let items = call(&view, "audioItems()").await?;
    Ok(titles(&items))
}

fn titles(items: &Value) -> Vec<String> {
    items.as_array().map(|a| a.iter().filter_map(|i| i["title"].as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn ready_titles(items: &Value) -> Vec<String> {
    items
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|i| {
                    let t = i["title"].as_str().filter(|t| !t.is_empty())?;
                    (i["ready"] == json!(true)).then(|| t.to_string())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Finished Audio Overviews, so one can be added to a note without generating another.
#[tauri::command]
pub async fn gnb_audio_ready(app: tauri::AppHandle) -> Result<Vec<String>, String> {
    let _pane = drive("looking at Studio")?;
    let view = pane(&app)?;
    show_tab(&view, "studio").await?;
    Ok(ready_titles(&call(&view, "audioItems()").await?))
}

/// The title of a finished overview that was not in `known`, if there is one now.
fn new_ready(items: &Value, known: &[String]) -> Option<String> {
    items.as_array()?.iter().find_map(|i| {
        let t = i["title"].as_str()?;
        (i["ready"] == json!(true) && !known.iter().any(|k| k == t)).then(|| t.to_string())
    })
}

#[tauri::command]
pub async fn gnb_podcast_ready(app: tauri::AppHandle, known: Vec<String>) -> Result<Option<String>, String> {
    let _pane = drive("looking at Studio")?;
    let view = pane(&app)?;
    show_tab(&view, "studio").await?;
    Ok(new_ready(&call(&view, "audioItems()").await?, &known))
}

/// Downloads the overview called `title` through its menu. The file arrives as a `gnb-download` event.
#[tauri::command]
pub async fn gnb_podcast_download(app: tauri::AppHandle, title: String) -> Result<(), String> {
    let _pane = drive("downloading an overview")?;
    let view = pane(&app)?;
    show_tab(&view, "studio").await?;
    let close = call(&view, "closeDialog()").await?;
    if close["x"].is_number() {
        click(&view, &close).await?;
        pause(300).await;
    }
    dl::hook(&view, &app)?;
    let items = call(&view, "audioItems()").await?;
    let more = items
        .as_array()
        .and_then(|a| a.iter().find(|i| i["title"].as_str() == Some(title.as_str())))
        .map(|i| i["more"].clone())
        .ok_or("The audio overview is no longer listed.")?;
    click(&view, &more).await?;
    pause(500).await;
    let item = call(&view, "menuDownload()").await?;
    click(&view, &item).await.map_err(|_| "Couldn't find Download in the menu.".to_string())
}

#[cfg(windows)]
mod dl {
    //! Catches the pane's downloads: audio goes into the media store, anything else is left alone.
    use super::*;
    use crate::state;
    use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
    use tauri::Emitter;

    /// The browser the hook is on, so a pane that was closed and opened again gets a new one.
    static HOOKED: AtomicIsize = AtomicIsize::new(0);
    const EXTS: [&str; 7] = [".mp3", ".m4a", ".wav", ".ogg", ".aac", ".flac", ".opus"];

    fn emit(app: &tauri::AppHandle, stored: Option<(String, crate::media::MediaInfo)>, name: &str, error: &str) {
        let (key, mime, size) = stored.map_or((String::new(), String::new(), 0), |(k, i)| (k, i.mime, i.size));
        let _ = app.emit("gnb-download", json!({ "key": key, "mime": mime, "size": size, "name": name, "error": error }));
    }

    pub fn hook(view: &tauri::Webview, app: &tauri::AppHandle) -> Result<(), String> {
        let app = app.clone();
        view.with_webview(move |pw| unsafe {
            use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_4;
            use webview2_com::DownloadStartingEventHandler;
            use windows::core::Interface;
            let Ok(core) = pw.controller().CoreWebView2() else { return };
            let id = core.as_raw() as isize;
            if HOOKED.load(Ordering::Acquire) == id {
                return;
            }
            let Ok(core4) = core.cast::<ICoreWebView2_4>() else { return };
            let mut token = 0i64;
            let added = core4.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(move |_wv, args| {
                    if let Some(args) = args {
                        let _ = on_download(&app, &args);
                    }
                    Ok(())
                })),
                &mut token,
            );
            if added.is_ok() {
                HOOKED.store(id, Ordering::Release);
            }
        })
        .map_err(|e| e.to_string())
    }

    unsafe fn on_download(
        app: &tauri::AppHandle,
        args: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadStartingEventArgs,
    ) -> Result<(), String> {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
        };
        use webview2_com::{take_pwstr, StateChangedEventHandler};
        use windows::core::{HSTRING, PWSTR};

        let op = args.DownloadOperation().map_err(|e| e.to_string())?;
        let mut mime_pw = PWSTR::null();
        let mime = if op.MimeType(&mut mime_pw).is_ok() && !mime_pw.is_null() { take_pwstr(mime_pw).to_ascii_lowercase() } else { String::new() };
        let mut path_pw = PWSTR::null();
        let suggested = if args.ResultFilePath(&mut path_pw).is_ok() && !path_pw.is_null() { take_pwstr(path_pw) } else { String::new() };
        let raw = std::path::Path::new(&suggested).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let lower = raw.to_ascii_lowercase();
        if !(mime.starts_with("audio/") || mime.contains("mp4") || EXTS.iter().any(|e| lower.ends_with(e))) {
            return Ok(());
        }
        let dir = state::cache_dir("downloads");
        if std::fs::create_dir_all(&dir).is_err() {
            let _ = args.SetCancel(true);
            emit(app, None, &raw, "Could not prepare the download.");
            return Ok(());
        }
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let name = if raw.is_empty() { "audio-overview.m4a".to_string() } else { raw };
        let safe: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
        let dest = dir.join(format!("{}-{}", SEQ.fetch_add(1, Ordering::Relaxed), safe));
        let plain = dest.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        if args.SetResultFilePath(&HSTRING::from(plain)).is_err() {
            let _ = args.SetCancel(true);
            emit(app, None, &name, "Could not choose a file name.");
            return Ok(());
        }
        let _ = args.SetHandled(true);
        let (app2, dest2, name2) = (app.clone(), dest.clone(), name.clone());
        let mut token = 0i64;
        op.add_StateChanged(
            &StateChangedEventHandler::create(Box::new(move |download, _| {
                let Some(download) = download else { return Ok(()) };
                let mut st = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
                if unsafe { download.State(&mut st) }.is_err() || st == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                    return Ok(());
                }
                if st != COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                    let _ = std::fs::remove_file(&dest2);
                    emit(&app2, None, &name2, "The download did not finish.");
                    return Ok(());
                }
                match crate::media::import_path(&dest2) {
                    Ok(stored) => emit(&app2, Some(stored), &name2, ""),
                    Err(e) => emit(&app2, None, &name2, &e.to_string()),
                }
                let _ = std::fs::remove_file(&dest2);
                Ok(())
            })),
            &mut token,
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(not(windows))]
mod dl {
    pub fn hook(_: &tauri::Webview, _: &tauri::AppHandle) -> Result<(), String> {
        Err("Downloads are only supported on Windows.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_only_a_new_finished_overview() {
        let items = json!([
            { "title": "New", "ready": false },
            { "title": "Old", "ready": true },
            { "title": "Newer", "ready": true }
        ]);
        assert_eq!(new_ready(&items, &["Old".to_string()]), Some("Newer".to_string()));
        assert_eq!(new_ready(&items, &["Old".to_string(), "Newer".to_string()]), None);
        assert_eq!(titles(&items), vec!["New", "Old", "Newer"]);
        assert_eq!(ready_titles(&items), vec!["Old", "Newer"]);
        assert!(ready_titles(&json!([{ "title": "", "ready": true }, { "title": "Soon", "ready": false }])).is_empty());
    }
}
