fn main() {
    println!("cargo:rerun-if-changed=tauri.conf.json");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/32x32.png");
    println!("cargo:rerun-if-changed=icons/128x128.png");
    println!("cargo:rerun-if-changed=icons/128x128@2x.png");
    println!("cargo:rerun-if-changed=../dist/print.html");

    // Stage the CLI binary so tauri_build can validate it and NSIS bundles it.
    // During `tauri build`, `beforeBuildCommand` runs `cargo build --release --bin paperlike`
    // first, so target/release/paperlike.exe is already built when this script runs in the
    // subsequent main-binary build and gets copied into resources/.
    // For `cargo check`, neither exists yet; a zero-byte placeholder satisfies tauri_build.
    //
    // Everything staged here is also watched (tauri_build lists the resources), so a file is
    // only written when it differs. Rewriting an identical one would make the next build, and
    // `tauri dev`'s file watcher, think something changed and start over, for ever.
    let res = std::path::Path::new("resources");
    std::fs::create_dir_all(res).ok();
    let staged = res.join("paperlike.exe");
    let release = std::path::Path::new("target/release/paperlike.exe");
    if release.exists() {
        copy_if_different(release, &staged);
    } else if !staged.exists() {
        let _ = std::fs::write(&staged, b"");
    }

    // The print page paperlike-render serves to headless Chrome (render_export.rs) ships beside
    // the exe as `print\`. It is the built frontend, which `tauri build` makes before this runs.
    // Without a build yet (cargo check), an empty folder satisfies tauri_build.
    let print = res.join("print");
    let dist = std::path::Path::new("../dist");
    if dist.join("print.html").is_file() {
        sync_dir(dist, &print);
    } else if !print.exists() {
        std::fs::create_dir_all(&print).ok();
        let _ = std::fs::write(print.join(".gitkeep"), b"");
    }

    tauri_build::build()
}

fn copy_if_different(from: &std::path::Path, to: &std::path::Path) {
    if let (Ok(a), Ok(b)) = (std::fs::read(from), std::fs::read(to)) {
        if a == b {
            return;
        }
    }
    let _ = std::fs::copy(from, to);
}

/// Makes `to` match `from`: changed files are copied, files only in `to` are removed.
fn sync_dir(from: &std::path::Path, to: &std::path::Path) {
    let _ = std::fs::create_dir_all(to);
    let mut wanted = std::collections::HashSet::new();
    if let Ok(entries) = std::fs::read_dir(from) {
        for entry in entries.flatten() {
            let target = to.join(entry.file_name());
            wanted.insert(entry.file_name());
            match entry.file_type() {
                Ok(t) if t.is_dir() => sync_dir(&entry.path(), &target),
                Ok(_) => copy_if_different(&entry.path(), &target),
                Err(_) => {}
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(to) {
        for entry in entries.flatten() {
            if !wanted.contains(&entry.file_name()) && entry.file_name() != ".gitkeep" {
                let p = entry.path();
                let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
            }
        }
    }
}
