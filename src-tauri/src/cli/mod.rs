//! `paperlike` CLI — src-tauri/src/cli/mod.rs

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};

use crate::export::ExportOptions;
use crate::state::{AppPaths, HomeItem, Settings};

// ── Argument types ────────────────────────────────────────────────────────────

#[cfg(windows)]
const AFTER_HELP: &str = "\
Examples:
  paperlike                              Open the Paperlike window at Home
  paperlike open \"Advanced Math\"         Open the first notebook or note whose name starts with this
  paperlike list                         Show everything on Home, with groups indented
  paperlike list \"Advanced Math\"         Show the notes inside a notebook
  paperlike export todo                  Export the note \"todo\" to PDF, next to the note
  paperlike export \"Mechanics 1/Week 3\"  Export a note inside a notebook
  paperlike export todo --format md      Export to Markdown instead
  paperlike export a b c                 Export several notes in one go

Names are matched against Home: first by how they start, then anywhere in the name,
ignoring case. A full path to a .note file or a notebook folder works everywhere too.

Tab completion in PowerShell: run  paperlike completion --help";

#[cfg(not(windows))]
const AFTER_HELP: &str = "\
Examples:
  paperlike                              Open the Paperlike window at Home
  paperlike open \"Advanced Math\"         Open the first notebook or note whose name starts with this
  paperlike list                         Show everything on Home, with groups indented
  paperlike list \"Advanced Math\"         Show the notes inside a notebook
  paperlike export todo                  Export the note \"todo\" to PDF, next to the note
  paperlike export \"Mechanics 1/Week 3\"  Export a note inside a notebook
  paperlike export todo --format md      Export to Markdown instead
  paperlike export a b c                 Export several notes in one go

Names are matched against Home: first by how they start, then anywhere in the name,
ignoring case. A full path to a .note file or a notebook folder works everywhere too.

Tab completion in PowerShell or zsh: run  paperlike completion --help";

#[derive(Parser)]
#[command(
    name = "paperlike",
    about = "Open, list and export your Paperlike notes from the terminal.",
    long_about = "Open, list and export your Paperlike notes from the terminal.\n\nRun without a command to open the Paperlike window.",
    after_help = AFTER_HELP,
    version,
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Format {
    /// PDF document (the default)
    Pdf,
    /// Markdown text file
    Md,
}

impl Format {
    fn as_str(self) -> &'static str {
        match self {
            Format::Pdf => "pdf",
            Format::Md => "md",
        }
    }
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Shell {
    Powershell,
    /// The default shell on macOS
    #[cfg(not(windows))]
    Zsh,
}

#[cfg(windows)]
const DEFAULT_SHELL: Shell = Shell::Powershell;
#[cfg(not(windows))]
const DEFAULT_SHELL: Shell = Shell::Zsh;

#[cfg(windows)]
const COMPLETION_HELP: &str = "Add this line to your PowerShell profile (notepad $PROFILE):\n\n  paperlike completion powershell | Out-String | Invoke-Expression\n\nThen  paperlike open Adv<Tab>  completes to names on Home.";
#[cfg(not(windows))]
const COMPLETION_HELP: &str = "PowerShell: add this line to your profile (notepad $PROFILE):\n\n  paperlike completion powershell | Out-String | Invoke-Expression\n\nzsh (macOS): add this line to ~/.zshrc, after compinit:\n\n  source <(paperlike completion zsh)\n\nThen  paperlike open Adv<Tab>  completes to names on Home.";

#[derive(Subcommand)]
enum Cmd {
    /// Open a notebook or note in the Paperlike window
    #[command(after_help = "Examples:\n  paperlike open \"Advanced Math\"\n  paperlike open adv\n  paperlike open \"C:\\Notes\\todo.note\"")]
    Open {
        /// Name on Home (start of the name is enough) or a full path
        #[arg(value_name = "NAME_OR_PATH")]
        query: String,
    },
    /// Show what's on Home, or the notes inside one notebook
    #[command(after_help = "Examples:\n  paperlike list\n  paperlike list \"Advanced Math\"")]
    List {
        /// Notebook to look inside (start of the name is enough)
        #[arg(value_name = "NOTEBOOK")]
        notebook: Option<String>,
    },
    /// Export notes to PDF or Markdown
    #[command(after_help = "Examples:\n  paperlike export todo\n  paperlike export todo --format md\n  paperlike export todo -o \"C:\\Exports\\todo.pdf\"\n  paperlike export \"Mechanics 1/Week 3\"\n  paperlike export \"Week 1\" \"Week 2\"\n\nPage numbers, the export date and the other options follow the defaults set in the app.")]
    Export {
        /// Note name ("Notebook/Note" for notes in a notebook) or a path to a .note file
        #[arg(required = true, value_name = "NOTE")]
        notes: Vec<String>,
        /// Where to write the file (only with a single note). Default: next to the note
        #[arg(short = 'o', long, value_name = "FILE")]
        output: Option<String>,
        /// File type to create
        #[arg(short = 'f', long, value_enum, default_value_t = Format::Pdf)]
        format: Format,
    },
    /// Print the script that adds Tab completion to your shell
    #[command(after_help = COMPLETION_HELP)]
    Completion {
        #[arg(value_enum, default_value_t = DEFAULT_SHELL)]
        shell: Shell,
    },
    /// Merge two versions of a note (the git merge driver for *.note; used by Sync github)
    #[command(hide = true)]
    MergeNote {
        /// The common ancestor (git's %O)
        base: String,
        /// Our version; the result is written here (git's %A)
        ours: String,
        /// Their version (git's %B)
        theirs: String,
        /// The note's path in the repository (git's %P, for messages)
        path: Option<String>,
    },
    /// Names for Tab completion (used by the completion script)
    #[command(hide = true)]
    Complete {
        command: String,
        prefix: Option<String>,
    },
}

// ── Entry point ───────────────────────────────────────────────────────────────

pub fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        None => launch_gui(None),
        Some(Cmd::Open { query }) => cmd_open(&query),
        Some(Cmd::List { notebook }) => cmd_list(notebook.as_deref()),
        Some(Cmd::Export { notes, output, format }) => cmd_export(notes, output.as_deref(), format.as_str()),
        Some(Cmd::Completion { shell: Shell::Powershell }) => {
            print!("{POWERSHELL_COMPLETION}");
            Ok(())
        }
        #[cfg(not(windows))]
        Some(Cmd::Completion { shell: Shell::Zsh }) => {
            print!("{ZSH_COMPLETION}");
            Ok(())
        }
        Some(Cmd::Complete { command, prefix }) => cmd_complete(&command, prefix.as_deref()),
        Some(Cmd::MergeNote { base, ours, theirs, path }) => cmd_merge_note(&base, &ours, &theirs, path.as_deref()),
    }
}

/// git's merge driver: 3-way merge by object id. Exit 0 with the merged note written over `ours`,
/// or an error (and `ours` untouched) when the same object changed on both sides.
fn cmd_merge_note(base: &str, ours: &str, theirs: &str, path: Option<&str>) -> Result<()> {
    use crate::note;
    let load = |p: &str| note::load_note(Path::new(p));
    let b = load(base).unwrap_or_else(|_| note::NoteFile::new_empty());
    let (o, t) = (load(ours)?, load(theirs)?);
    let merged = crate::note_merge::merge(&b, &o, &t);
    if !merged.conflicts.is_empty() {
        bail!(
            "{}: {} object(s) changed on both sides ({})",
            path.unwrap_or("note"),
            merged.conflicts.len(),
            merged.conflicts.join(", ")
        );
    }
    let mut file = merged.file;
    note::save_note(Path::new(ours), &mut file)?;
    // `ours` is git's temporary file: the backup the save made for it would never be used.
    if let Ok(bak) = crate::atomic::bak_path_for(Path::new(ours)) {
        let _ = std::fs::remove_file(bak);
    }
    Ok(())
}

/// Same behaviour as the PowerShell completer: commands first, then names on Home.
/// `paperlike complete` quotes names with spaces; zsh quotes them itself, so strip those.
#[cfg(not(windows))]
const ZSH_COMPLETION: &str = r#"_paperlike() {
  local -a items
  if (( CURRENT == 2 )); then
    items=(open list export completion)
  elif [[ ${words[2]} == (open|list|export) ]]; then
    items=("${(@f)$(paperlike complete ${words[2]} ${(Q)words[CURRENT]} 2>/dev/null)}")
    items=("${(@)items//\"/}")
  else
    return 1
  fi
  compadd -- "${items[@]}"
}
compdef _paperlike paperlike
"#;

const POWERSHELL_COMPLETION: &str = r#"Register-ArgumentCompleter -Native -CommandName paperlike, paperlike.exe -ScriptBlock {
    param($word, $ast, $cursor)
    $parts = @($ast.CommandElements | ForEach-Object { $_.ToString() })
    $word = "$word".Trim('"', "'")
    if ($parts.Count -le 1 -or ($parts.Count -eq 2 -and $word)) {
        $items = 'open', 'list', 'export', 'completion'
    } elseif ($parts[1] -in 'open', 'list', 'export') {
        $items = @(paperlike complete $parts[1] $word)
    } else {
        return
    }
    $items | Where-Object { $_.Trim('"') -like "$word*" } | ForEach-Object {
        [System.Management.Automation.CompletionResult]::new($_, $_.Trim('"'), 'ParameterValue', $_.Trim('"'))
    }
}
"#;

// ── Commands ──────────────────────────────────────────────────────────────────

/// Start or focus the GUI, optionally pre-opening a path.
///
/// macOS: the tool lives in `Paperlike.app/Contents/Resources`, so the app is the bundle
/// around it, started through Launch Services (`open -a`). A running Paperlike receives the
/// path as an open-file event, the way Finder hands it over. A development build has no
/// bundle and starts the `paperlike-app` binary beside it.
#[cfg(target_os = "macos")]
fn launch_gui(path: Option<&str>) -> Result<()> {
    let exe = std::env::current_exe().context("cannot determine current exe path")?;
    // Through a symlink such as /usr/local/bin/paperlike, find the real file first.
    let exe = exe.canonicalize().unwrap_or(exe);
    let target = path.map(|p| std::path::absolute(p).unwrap_or_else(|_| PathBuf::from(p)));
    let bundle = exe.ancestors().find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")));
    let mut cmd = match bundle {
        Some(app) => {
            let mut c = Command::new("/usr/bin/open");
            c.arg("-a").arg(app);
            c
        }
        None => Command::new(sibling_exe("paperlike-app")?),
    };
    if let Some(p) = &target {
        cmd.arg(p);
    }
    let status = cmd.status().context("Could not start Paperlike")?;
    if !status.success() {
        bail!("Paperlike didn't open ({status})");
    }
    Ok(())
}

/// Start or focus the GUI, optionally pre-opening a path.
#[cfg(not(target_os = "macos"))]
fn launch_gui(path: Option<&str>) -> Result<()> {
    let me = std::env::current_exe().context("cannot determine current exe path")?;
    let gui = gui_beside(&me)?;
    let mut cmd = Command::new(&gui);
    if let Some(p) = path {
        cmd.arg(p);
    }
    cmd.spawn()
        .with_context(|| format!("Could not start {}", gui.display()))?;
    Ok(())
}

/// Resolve a name or path and open it in the GUI.
fn cmd_open(query: &str) -> Result<()> {
    // Absolute or relative path that already exists → open directly.
    let p = Path::new(query);
    if p.exists() {
        return launch_gui(Some(query));
    }

    let paths = AppPaths::resolve();
    let home = crate::state::load_home(&paths)?;
    let items = flat_home_items(&home.items);

    let resolved = resolve_query(query, &items)
        .with_context(|| format!("no notebook or note matches '{query}' (try `paperlike list`)"))?;
    launch_gui(Some(&resolved))
}

/// Print all Home notebooks and notes.
fn cmd_list(notebook: Option<&str>) -> Result<()> {
    let paths = AppPaths::resolve();
    let home = crate::state::load_home(&paths)?;
    if let Some(q) = notebook {
        let books: Vec<(String, String)> = flat_home_items(&home.items)
            .into_iter()
            .filter(|(_, p)| Path::new(p).is_dir())
            .collect();
        let dir = resolve_query(q, &books)
            .with_context(|| format!("no notebook matches '{q}' (try `paperlike list`)"))?;
        let notes = notes_in(Path::new(&dir));
        println!("{}", path_name(&dir));
        if notes.is_empty() {
            println!("  (no notes yet)");
        }
        for n in notes {
            println!("  {}", path_stem(&n));
        }
        return Ok(());
    }
    if home.items.is_empty() {
        println!("Home is empty. Add a notebook or note in the app first.");
    } else {
        print_items(&home.items, 0);
    }
    Ok(())
}

fn print_items(items: &[HomeItem], depth: usize) {
    let indent = "  ".repeat(depth);
    for item in items {
        match item {
            HomeItem::Notebook { path } => {
                println!("{indent}[notebook] {}", path_name(path));
            }
            HomeItem::Note { path } => {
                println!("{indent}[note]     {}", path_stem(path));
            }
            HomeItem::Group { name, items: children, .. } => {
                println!("{indent}[group]    {name}/");
                print_items(children, depth + 1);
            }
        }
    }
}

/// Export notes to PDF or Markdown.
fn cmd_export(note_paths: Vec<String>, output: Option<&str>, format: &str) -> Result<()> {
    if output.is_some() && note_paths.len() > 1 {
        bail!("-o / --output can only be used with a single note");
    }

    let app_paths = AppPaths::resolve();
    let settings = crate::state::load_settings(&app_paths)?;
    // One browser serves every note of this run; it is closed when the run ends.
    let _browser = crate::render_export::ShutdownGuard;

    let home_items = crate::state::load_home(&app_paths).map(|h| all_notes(&h.items)).unwrap_or_default();
    for np in &note_paths {
        let resolved = resolve_note(np, &home_items)?;
        let note_path = Path::new(&resolved);
        let title = note_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".into());
        let dest = export_dest(note_path, output, format)?;
        let opts = make_export_opts(format, &settings);
        if format == "pdf" {
            let item = (note_path.to_path_buf(), title.clone(), None);
            match crate::render_export::try_export(&[item], &dest, &opts) {
                Ok(()) => {
                    println!("Exported: {}", dest.display());
                    continue;
                }
                Err(e) if e.to_string().contains("export cancelled") => bail!("export cancelled"),
                Err(e) => eprintln!("paperlike-render: {e:#}; using the built-in exporter"),
            }
        }
        let note = crate::note::load_note(note_path)
            .with_context(|| format!("could not load {np}"))?;
        crate::export::export_note(&note, &title, &dest, &opts)
            .with_context(|| format!("export failed for {np}"))?;
        println!("Exported: {}", dest.display());
    }
    Ok(())
}

/// Every note reachable from Home: loose notes by name, notes inside notebooks
/// both as "Notebook/Note" and by their own name.
fn all_notes(items: &[HomeItem]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut inner = Vec::new();
    for (name, path) in flat_home_items(items) {
        let p = Path::new(&path);
        if is_note_path(p) {
            out.push((name, path));
        } else if p.is_dir() {
            for stem_path in notes_in(p) {
                let stem = path_stem(&stem_path);
                inner.push((format!("{name}/{stem}"), stem_path.clone()));
                out.push((stem, stem_path));
            }
        }
    }
    out.extend(inner);
    out
}

fn notes_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| is_note_path(p))
                .map(|p| p.to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|p| p.to_ascii_lowercase());
    v
}

fn is_note_path(p: &Path) -> bool {
    crate::note::is_note_path(p)
}

/// A path to an existing file, or a note name (see `all_notes`).
fn resolve_note(query: &str, items: &[(String, String)]) -> Result<String> {
    if Path::new(query).is_file() {
        return Ok(query.to_string());
    }
    match resolve_query(&query.replace('\\', "/"), items) {
        Some(p) => Ok(p),
        None => bail!("no note matches '{query}' (try `paperlike list`)"),
    }
}

/// Print completion candidates for a subcommand and optional prefix.
fn cmd_complete(command: &str, prefix: Option<&str>) -> Result<()> {
    let prefix_lc = prefix.unwrap_or("").to_ascii_lowercase();
    let paths = AppPaths::resolve();
    let home = crate::state::load_home(&paths)?;
    let items: Vec<(String, String)> = match command {
        "open" => flat_home_items(&home.items),
        "list" => flat_home_items(&home.items).into_iter().filter(|(_, p)| Path::new(p).is_dir()).collect(),
        // Offer "Notebook/Note" names; bare note names are accepted but would crowd the list.
        "export" => {
            let all = all_notes(&home.items);
            all.iter()
                .filter(|(n, p)| n.contains('/') || !all.iter().any(|(m, q)| m.contains('/') && q == p))
                .cloned()
                .collect()
        }
        _ => return Ok(()),
    };

    for (name, _path) in &items {
        let name_lc = name.to_ascii_lowercase();
        if prefix_lc.is_empty() || name_lc.starts_with(&prefix_lc) {
            // Quote names that contain spaces.
            if name.contains(' ') {
                println!("\"{name}\"");
            } else {
                println!("{name}");
            }
        }
    }
    Ok(())
}

// ── Helpers ───────────────────────────────────────────────────────────────────

/// The Paperlike window program that belongs to `me`, this command line program.
///
/// Installed, this is `cli\paperlike.exe` and the window is `Paperlike.exe` one folder up. A
/// cargo build puts `paperlike.exe` beside `paperlike-app.exe`; Windows names ignore case, so
/// there `Paperlike.exe` is this very file, and starting it started this program again, which
/// started it again, without end.
#[cfg(any(not(target_os = "macos"), test))]
fn gui_beside(me: &Path) -> Result<PathBuf> {
    let dir = me.parent().context("exe has no parent directory")?;
    for dir in std::iter::once(dir).chain(crate::render_export::above_cli(dir)) {
        for name in ["Paperlike", "paperlike-app"] {
            let path = dir.join(format!("{name}.exe"));
            if path.is_file() && !same_file(&path, me) {
                return Ok(path);
            }
        }
    }
    bail!("the Paperlike app was not found next to {}", me.display())
}

#[cfg(any(not(target_os = "macos"), test))]
fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir_with(files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pl_cli_gui_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in files {
            std::fs::write(dir.join(f), b"").unwrap();
        }
        dir
    }

    #[test]
    fn the_window_program_is_never_this_program() {
        // Cargo build: this is paperlike.exe, the window is paperlike-app.exe.
        let dir = dir_with(&["paperlike.exe", "paperlike-app.exe"]);
        let gui = gui_beside(&dir.join("paperlike.exe")).unwrap();
        assert!(gui.to_string_lossy().ends_with("paperlike-app.exe"));
        // Nothing else beside it: an error, not this program again.
        let alone = dir_with(&["paperlike.exe"]);
        assert!(gui_beside(&alone.join("paperlike.exe")).is_err());
        // Installed layout: this is cli\paperlike.exe, the window is Paperlike.exe one folder up.
        let installed = dir_with(&["Paperlike.exe"]);
        std::fs::create_dir_all(installed.join("cli")).unwrap();
        std::fs::write(installed.join("cli").join("paperlike.exe"), b"").unwrap();
        let gui = gui_beside(&installed.join("cli").join("paperlike.exe")).unwrap();
        assert_eq!(gui, installed.join("Paperlike.exe"));
        for d in [dir, alone, installed] {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

/// Path to a sibling executable in the same directory as the running binary (macOS: the app
/// binary of a development build, which has no bundle).
#[cfg(target_os = "macos")]
fn sibling_exe(name: &str) -> Result<PathBuf> {
    let exe = std::env::current_exe().context("cannot determine current exe path")?;
    let dir = exe.parent().context("exe has no parent directory")?;
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let path = dir.join(&file);
    // A case-insensitive disk (the macOS default) would find this tool itself as "Paperlike".
    if !path.exists() || path.canonicalize().ok() == exe.canonicalize().ok() {
        bail!("{file} not found next to {}", exe.display());
    }
    Ok(path)
}

/// Flat list of `(display_name, abs_path)` from Home items (groups flattened).
fn flat_home_items(items: &[HomeItem]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    collect_home_items(items, &mut out);
    out
}

fn collect_home_items(items: &[HomeItem], out: &mut Vec<(String, String)>) {
    for item in items {
        match item {
            HomeItem::Notebook { path } => out.push((path_name(path), path.clone())),
            HomeItem::Note { path } => out.push((path_stem(path), path.clone())),
            HomeItem::Group { items: children, .. } => collect_home_items(children, out),
        }
    }
}

/// Prefix-then-contains name match (case-insensitive). Returns the abs path.
fn resolve_query(query: &str, items: &[(String, String)]) -> Option<String> {
    let q = query.to_ascii_lowercase();
    // Prefix match first for speed and predictability.
    for (name, path) in items {
        if name.to_ascii_lowercase().starts_with(&q) {
            return Some(path.clone());
        }
    }
    // Substring match fallback.
    for (name, path) in items {
        if name.to_ascii_lowercase().contains(&q) {
            return Some(path.clone());
        }
    }
    None
}

/// Default export destination: same directory as source, stem + format extension.
fn export_dest(source: &Path, output: Option<&str>, format: &str) -> Result<PathBuf> {
    if let Some(out) = output {
        return Ok(PathBuf::from(out));
    }
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let ext = if format == "md" { "md" } else { "pdf" };
    let dir = source.parent().unwrap_or(Path::new("."));
    Ok(dir.join(format!("{stem}.{ext}")))
}

/// Build ExportOptions from a format string and the user's saved defaults.
fn make_export_opts(format: &str, settings: &Settings) -> ExportOptions {
    let d = &settings.export_defaults;
    ExportOptions {
        format: format.to_string(),
        page_numbers: d.page_numbers,
        title_header: None,
        export_date: d.export_date,
        geometry_block: d.geometry_block,
    }
}

fn path_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}

fn path_stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}
