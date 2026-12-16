//! Keeps the user's clipboard across a step that has to go through it: reading a Gemini Notebook
//! answer uses the page's own Copy button (it gives the best Markdown), which replaces whatever the
//! user had copied. `save` takes a copy of every format that is plain memory, `restore` puts them
//! back. Handle-only formats (GDI bitmaps, metafiles, palettes, owner-drawn, private) are skipped;
//! a bitmap still comes back through its DIB forms, which Windows lists alongside it.

/// The clipboard as it was: each format id with its bytes.
pub(crate) struct Saved(#[allow(dead_code)] Vec<(u32, Vec<u8>)>);

#[cfg(windows)]
fn open() -> bool {
    use windows::Win32::System::DataExchange::OpenClipboard;
    // Another program may hold the clipboard for a moment.
    for _ in 0..10 {
        if unsafe { OpenClipboard(None) }.is_ok() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    false
}

/// Formats whose data is a handle to something other than plain memory.
#[cfg(windows)]
fn handle_only(fmt: u32) -> bool {
    // CF_BITMAP, CF_METAFILEPICT, CF_PALETTE, CF_ENHMETAFILE, CF_OWNERDISPLAY, CF_DSPBITMAP,
    // CF_DSPMETAFILEPICT, CF_DSPENHMETAFILE, then the private and GDI-object ranges.
    matches!(fmt, 2 | 3 | 9 | 14 | 0x80 | 0x82 | 0x83 | 0x8E) || (0x200..=0x3FF).contains(&fmt)
}

#[cfg(windows)]
pub(crate) fn save() -> Option<Saved> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{CloseClipboard, EnumClipboardFormats, GetClipboardData};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    if !open() {
        return None;
    }
    let mut out = Vec::new();
    unsafe {
        let mut fmt = 0;
        loop {
            fmt = EnumClipboardFormats(fmt);
            if fmt == 0 {
                break;
            }
            if handle_only(fmt) {
                continue;
            }
            let Ok(h) = GetClipboardData(fmt) else { continue };
            let g = HGLOBAL(h.0);
            let size = GlobalSize(g);
            let p = GlobalLock(g);
            if p.is_null() {
                continue;
            }
            out.push((fmt, std::slice::from_raw_parts(p as *const u8, size).to_vec()));
            let _ = GlobalUnlock(g);
        }
        let _ = CloseClipboard();
    }
    Some(Saved(out))
}

#[cfg(windows)]
pub(crate) fn restore(saved: Saved) {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    if !open() {
        return;
    }
    unsafe {
        if EmptyClipboard().is_err() {
            let _ = CloseClipboard();
            return;
        }
        for (fmt, bytes) in saved.0 {
            let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) else { continue };
            let p = GlobalLock(g);
            if p.is_null() {
                let _ = GlobalFree(Some(g));
                continue;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p as *mut u8, bytes.len());
            let _ = GlobalUnlock(g);
            // On success the clipboard owns the memory; otherwise it is ours to free.
            if SetClipboardData(fmt, Some(HANDLE(g.0))).is_err() {
                let _ = GlobalFree(Some(g));
            }
        }
        let _ = CloseClipboard();
    }
}

#[cfg(not(windows))]
pub(crate) fn save() -> Option<Saved> {
    None
}

#[cfg(not(windows))]
pub(crate) fn restore(_: Saved) {}
