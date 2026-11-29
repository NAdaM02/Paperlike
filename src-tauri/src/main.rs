// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // git runs the note merge driver as `<exe> merge-note …`; on an installed app the file named
    // `paperlike.exe` can be this one (the names differ only by case), so handle it here too.
    if std::env::args().nth(1).as_deref() == Some("merge-note") {
        if paperlike_app_lib::cli::run().is_err() {
            std::process::exit(1);
        }
        return;
    }
    paperlike_app_lib::run()
}
