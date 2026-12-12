//! Sync github: keeps the notes folder in step with its git remote — specs/app-state.md
//!
//! The same steps as the `sync` command line script: stage everything, commit a
//! snapshot, fetch, merge the remote branch and push. It runs only on startup, on
//! shutdown, and about two minutes after an edited note was closed and not reopened.
//! A merge conflict pauses the sync until the user picks a side for each file.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::state::{self, AppPaths};

/// How long a closed note waits before its changes are synced.
const CLOSE_DELAY: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Serialize, Default)]
pub struct Conflict {
    /// Absolute path of the conflicted file.
    pub path: String,
    /// Path inside the repository, with forward slashes.
    pub name: String,
    /// Last local and remote commit times of the file (RFC 3339), when known.
    pub mine: Option<String>,
    pub theirs: Option<String>,
    pub is_note: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct SyncStatus {
    /// off | idle | syncing | ok | error | conflict
    pub state: String,
    /// Error kind for the UI copy: no-git, folder-missing, not-repo, no-remote, detached,
    /// auth, offline, rejected, stage, commit, merge, other.
    pub code: String,
    /// Last line git printed, for the tooltip.
    pub detail: String,
    /// When the last sync finished (RFC 3339).
    pub at: Option<String>,
    pub conflicts: Vec<Conflict>,
}

#[derive(Default)]
struct Tracker {
    open: HashSet<String>,
    edited: HashSet<String>,
    pending: HashMap<String, u64>,
}

static APP: OnceLock<AppHandle> = OnceLock::new();
static RUN: Mutex<()> = Mutex::new(());
static AGAIN: AtomicBool = AtomicBool::new(false);
static TOKEN: AtomicU64 = AtomicU64::new(1);

fn tracker() -> &'static Mutex<Tracker> {
    static T: OnceLock<Mutex<Tracker>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(Tracker::default()))
}

fn status_cell() -> &'static Mutex<SyncStatus> {
    static S: OnceLock<Mutex<SyncStatus>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(SyncStatus { state: "idle".into(), ..Default::default() }))
}

fn key(path: &str) -> String {
    path.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// git prints paths with forward slashes. Windows wants backslashes; macOS keeps them.
fn native_sep(path: &str) -> String {
    if cfg!(windows) {
        path.replace('/', "\\")
    } else {
        path.to_string()
    }
}

/// The folder to sync, when the setting is on.
fn folder() -> Option<PathBuf> {
    let settings = state::load_settings(&AppPaths::resolve()).ok()?;
    if !settings.git_sync {
        return None;
    }
    let dir = settings.git_sync_dir?;
    let dir = dir.trim();
    if dir.is_empty() {
        None
    } else {
        Some(PathBuf::from(dir))
    }
}

fn inside(path: &str, dir: &Path) -> bool {
    let root = key(&dir.to_string_lossy());
    let p = key(path);
    p == root || p.starts_with(&format!("{root}\\"))
}

fn publish(status: SyncStatus) {
    if let Ok(mut cur) = status_cell().lock() {
        *cur = status.clone();
    }
    if let Some(app) = APP.get() {
        let _ = app.emit("git-sync", &status);
    }
}

fn changed(paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    if let Some(app) = APP.get() {
        let _ = app.emit("git-sync-changed", &paths);
    }
}

/* ── git ── */

struct Fail {
    code: &'static str,
    detail: String,
}

fn fail(code: &'static str, detail: impl Into<String>) -> Fail {
    Fail { code, detail: last_line(&detail.into()) }
}

fn last_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty() && !l.starts_with("hint:"))
        .unwrap_or("")
        .chars()
        .take(300)
        .collect()
}

struct Out {
    ok: bool,
    stdout: String,
    stderr: String,
}

impl Out {
    fn text(&self) -> String {
        format!("{}\n{}", self.stdout, self.stderr)
    }
    fn lines(&self) -> Vec<String> {
        self.stdout.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()
    }
}

fn git(dir: &Path, args: &[&str]) -> Result<Out, Fail> {
    let mut cmd = Command::new("git");
    cmd.args(["-c", "core.quotepath=false", "-c", "advice.detachedHead=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    match cmd.output() {
        Ok(o) => Ok(Out {
            ok: o.status.success(),
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(fail("no-git", "")),
        Err(e) => Err(fail("other", e.to_string())),
    }
}

/// Sort a failed fetch or push into the cases the UI explains.
fn network_fail(out: &Out) -> Fail {
    let text = out.text();
    let low = text.to_lowercase();
    let code = if ["could not resolve host", "failed to connect", "could not connect", "timed out", "network is unreachable", "connection refused", "connection was reset", "unable to access"]
        .iter()
        .any(|w| low.contains(w))
        && !low.contains("403")
    {
        "offline"
    } else if ["authentication failed", "could not read username", "could not read password", "permission denied", "terminal prompts disabled", "403", "401", "access denied", "repository not found"]
        .iter()
        .any(|w| low.contains(w))
    {
        "auth"
    } else if low.contains("gh001") || low.contains("file size limit") {
        "too-big"
    } else if low.contains("rejected") || low.contains("non-fast-forward") {
        "rejected"
    } else {
        "other"
    };
    fail(code, text)
}

struct Repo {
    root: PathBuf,
}

impl Repo {
    fn open(dir: &Path) -> Result<Repo, Fail> {
        if !dir.is_dir() {
            return Err(fail("folder-missing", dir.to_string_lossy()));
        }
        let out = git(dir, &["rev-parse", "--show-toplevel"])?;
        if !out.ok {
            return Err(fail("not-repo", out.text()));
        }
        let top = out.stdout.trim();
        let repo = Repo { root: PathBuf::from(native_sep(top)) };
        #[cfg(target_os = "macos")]
        repo.exclude_finder_files();
        Ok(repo)
    }
    /// Finder drops `.DS_Store` into folders it shows, and a notebook cover becomes an
    /// `Icon\r` file. Both are kept out of commits through the clone's own exclude file,
    /// which is never pushed, so a repository shared with Windows stays clean.
    #[cfg(target_os = "macos")]
    fn exclude_finder_files(&self) {
        /// `[\r]`: a bare carriage return at the end of a line could be read as a line ending.
        const PATTERNS: [&str; 2] = [".DS_Store", "Icon[\r]"];
        let rel = self.first(&["rev-parse", "--git-path", "info/exclude"]);
        if rel.is_empty() {
            return;
        }
        let file = self.root.join(rel);
        let current = std::fs::read_to_string(&file).unwrap_or_default();
        let missing: Vec<&str> = PATTERNS.into_iter().filter(|p| !current.lines().any(|l| l == *p)).collect();
        if missing.is_empty() {
            return;
        }
        let mut next = current;
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        for p in missing {
            next.push_str(p);
            next.push('\n');
        }
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&file, next);
    }
    fn run(&self, args: &[&str]) -> Result<Out, Fail> {
        git(&self.root, args)
    }
    fn ok(&self, args: &[&str]) -> bool {
        self.run(args).map(|o| o.ok).unwrap_or(false)
    }
    fn first(&self, args: &[&str]) -> String {
        self.run(args).ok().filter(|o| o.ok).and_then(|o| o.lines().into_iter().next()).unwrap_or_default()
    }
    fn remote(&self) -> Result<String, Fail> {
        let remotes = self.run(&["remote"])?.lines();
        if remotes.iter().any(|r| r == "origin") {
            return Ok("origin".into());
        }
        remotes.into_iter().next().ok_or_else(|| fail("no-remote", ""))
    }
    fn abs(&self, name: &str) -> String {
        self.root.join(native_sep(name)).to_string_lossy().into_owned()
    }
    fn unmerged(&self) -> Vec<String> {
        self.run(&["diff", "--name-only", "--diff-filter=U"]).map(|o| o.lines()).unwrap_or_default()
    }
    fn merging(&self) -> bool {
        self.ok(&["rev-parse", "-q", "--verify", "MERGE_HEAD"])
    }
    fn conflicts(&self, names: &[String]) -> Vec<Conflict> {
        names
            .iter()
            .map(|name| {
                let when = |rev: &str| {
                    let t = self.first(&["log", "-1", "--format=%cI", rev, "--", name]);
                    (!t.is_empty()).then_some(t)
                };
                Conflict {
                    path: self.abs(name),
                    name: name.clone(),
                    mine: when("HEAD"),
                    theirs: when("MERGE_HEAD"),
                    is_note: crate::note::is_note_path(Path::new(name)),
                }
            })
            .collect()
    }
}

enum Outcome {
    Done { warning: String },
    Conflict(Vec<Conflict>),
}

/// GitHub warns at 50 MB and rejects around 100 MB. Files at or above the skip
/// line are left unstaged so a sync can still push everything else.
const WARN_BYTES: u64 = 50 * 1024 * 1024;
const SKIP_BYTES: u64 = 95 * 1024 * 1024;

struct HugeFiles {
    warning: String,
    skip: Vec<String>,
}

fn status_path(line: &str) -> Option<String> {
    if line.len() < 4 {
        return None;
    }
    let xy = &line[..2];
    if xy.contains('D') {
        return None;
    }
    let mut path = line[3..].trim().to_string();
    if let Some((_, renamed)) = path.split_once(" -> ") {
        path = renamed.to_string();
    }
    if path.len() >= 2 && path.starts_with('"') && path.ends_with('"') {
        path = path[1..path.len() - 1].replace("\\\"", "\"");
    }
    if path.is_empty() {
        None
    } else {
        Some(path.replace('\\', "/"))
    }
}

fn huge_files(repo: &Repo) -> HugeFiles {
    let Ok(out) = repo.run(&["status", "--porcelain", "--untracked-files=all"]) else {
        return HugeFiles { warning: String::new(), skip: Vec::new() };
    };
    if !out.ok {
        return HugeFiles { warning: String::new(), skip: Vec::new() };
    }
    let mut warnings = Vec::new();
    let mut skip = Vec::new();
    for line in out.stdout.lines() {
        let Some(rel) = status_path(line) else { continue };
        let abs = PathBuf::from(repo.abs(&rel));
        let Ok(meta) = std::fs::metadata(&abs) else { continue };
        if !meta.is_file() {
            continue;
        }
        let len = meta.len();
        if len < WARN_BYTES {
            continue;
        }
        let name = abs.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or(rel.clone());
        let mb = len / (1024 * 1024);
        if len >= SKIP_BYTES {
            warnings.push(format!("{name} is {mb} MB, so it was left out of this sync. Split the note or remove a PDF."));
            skip.push(rel);
        } else {
            warnings.push(format!("{name} is {mb} MB. GitHub warns above 50 MB."));
        }
    }
    HugeFiles { warning: warnings.join(" "), skip }
}

/// Lines Paperlike keeps in the repository's `.gitignore`. Atomic saves write a
/// sibling `.tmp` for a moment; a sync at that moment must not commit it.
const IGNORE_START: &str = "# >>> Paperlike (managed)";
const IGNORE_END: &str = "# <<< Paperlike";
const IGNORE_LINES: &str = "*.tmp
*.pdf.part";

/// `existing` with Paperlike's block added or brought up to date; None when it already is.
fn with_ignore_block(existing: &str) -> Option<String> {
    with_managed_block(existing, IGNORE_LINES)
}

// The PDF copies are made again on every device, so two versions of one never need a choice.
const ATTR_LINES: &str = "*.note merge=paperlike
*.notp merge=paperlike
_PDF/** merge=ours";

fn with_managed_block(existing: &str, lines: &str) -> Option<String> {
    let block = format!("{IGNORE_START}\n{lines}\n{IGNORE_END}\n");
    let next = match (existing.find(IGNORE_START), existing.find(IGNORE_END)) {
        (Some(s), Some(e)) if e > s => {
            let after = existing[e..].find('\n').map_or(existing.len(), |n| e + n + 1);
            format!("{}{block}{}", &existing[..s], &existing[after..])
        }
        _ if existing.is_empty() => block,
        _ if existing.ends_with('\n') => format!("{existing}{block}"),
        _ => format!("{existing}\n{block}"),
    };
    (next != existing).then_some(next)
}

/// Keep the managed `.gitignore` block, and untrack temp files an earlier sync committed.
fn keep_repo_clean(repo: &Repo) {
    let path = repo.root.join(".gitignore");
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    if let Some(next) = with_ignore_block(&existing) {
        let _ = crate::atomic::atomic_write_string(&path, &next, false);
    }
    // Two devices' versions of a note merge by object (note_merge.rs) instead of stopping at once.
    let attrs = repo.root.join(".gitattributes");
    let existing = std::fs::read_to_string(&attrs).unwrap_or_default();
    if let Some(next) = with_managed_block(&existing, ATTR_LINES) {
        let _ = crate::atomic::atomic_write_string(&attrs, &next, false);
    }
    let _ = repo.run(&["config", "merge.ours.driver", "true"]);
    if let Some(exe) = merge_exe() {
        let driver = format!("\"{}\" merge-note %O %A %B %P", exe.to_string_lossy().replace('\\', "/"));
        let _ = repo.run(&["config", "merge.paperlike.name", "Paperlike note merge"]);
        let _ = repo.run(&["config", "merge.paperlike.driver", &driver]);
    }
    let tracked = repo.run(&["ls-files", "--", "*.tmp"]).map(|o| o.lines()).unwrap_or_default();
    if !tracked.is_empty() {
        let mut args = vec!["rm", "--cached", "-q", "--"];
        args.extend(tracked.iter().map(String::as_str));
        let _ = repo.run(&args);
    }
}

/// The command line program that merges notes: `paperlike.exe` beside the app (on macOS, the
/// `paperlike` tool beside the app's binary in Paperlike.app/Contents/MacOS). Without it (a test
/// binary, a build that has no command line program) no merge driver is registered.
fn merge_exe() -> Option<PathBuf> {
    #[cfg(windows)]
    let cli = std::env::current_exe().ok()?.with_file_name("paperlike.exe");
    // macOS: the `paperlike` tool sits beside the app's binary in Paperlike.app/Contents/MacOS.
    #[cfg(not(windows))]
    let cli = std::env::current_exe().ok()?.with_file_name("paperlike");
    let deps = if cfg!(windows) { "\\deps\\" } else { "/deps/" };
    // Not the stale copies cargo leaves in `deps`.
    (cli.is_file() && !cli.to_string_lossy().contains(deps)).then_some(cli)
}

fn sync_once(dir: &Path) -> Result<Outcome, Fail> {
    let repo = Repo::open(dir)?;
    let remote = repo.remote()?;

    // A conflict from an earlier run waits for the user. Once every file is
    // decided the merge commit is made here and the sync carries on.
    if repo.merging() {
        let left = repo.unmerged();
        if !left.is_empty() {
            return Ok(Outcome::Conflict(repo.conflicts(&left)));
        }
        let _ = repo.run(&["add", "-A"])?;
        let out = repo.run(&["commit", "--no-edit"])?;
        if !out.ok {
            return Err(fail("commit", out.text()));
        }
    }

    let has_commits = repo.ok(&["rev-parse", "--verify", "HEAD"]);
    let branch = if has_commits {
        let b = repo.first(&["rev-parse", "--abbrev-ref", "HEAD"]);
        if b.is_empty() || b == "HEAD" {
            return Err(fail("detached", ""));
        }
        b
    } else {
        let head = repo.first(&["symbolic-ref", "--short", "HEAD"]);
        if head.is_empty() {
            let _ = repo.run(&["symbolic-ref", "HEAD", "refs/heads/main"])?;
            "main".to_string()
        } else {
            head
        }
    };

    // Not in a fresh clone: a commit made before the remote's history is pulled
    // would make the two histories unrelated.
    if has_commits {
        keep_repo_clean(&repo);
    }
    let huge = huge_files(&repo);
    let warning = huge.warning;
    let out = if huge.skip.is_empty() {
        repo.run(&["add", "-A"])?
    } else {
        let mut args = vec!["add".to_string(), "-A".into(), "--".into(), ".".into()];
        for rel in &huge.skip {
            args.push(format!(":!{rel}"));
        }
        let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
        repo.run(&borrowed)?
    };
    if !out.ok {
        return Err(fail("stage", out.text()));
    }
    // Only staged changes count: a nested repository shows in status but cannot be committed here.
    let staged = repo.run(&["diff", "--cached", "--name-only"])?.lines();
    if !staged.is_empty() {
        let msg = chrono::Local::now().format("%Y. %m. %d. - %H:%M").to_string();
        let out = repo.run(&["commit", "-m", &msg])?;
        if !out.ok {
            return Err(fail("commit", out.text()));
        }
    }

    let out = repo.run(&["fetch", &remote])?;
    if !out.ok {
        return Err(network_fail(&out));
    }

    let remote_ref = format!("{remote}/{branch}");
    let on_remote = repo.ok(&["rev-parse", "--quiet", "--verify", &remote_ref]);
    if !repo.ok(&["rev-parse", "--verify", "HEAD"]) {
        // A fresh clone of a remote that had no commits yet, or an empty folder.
        if on_remote {
            let out = repo.run(&["merge", "--quiet", &remote_ref])?;
            if !out.ok {
                return Err(fail("merge", out.text()));
            }
            let names = repo.run(&["ls-files"]).map(|o| o.lines()).unwrap_or_default();
            changed(names.iter().map(|n| repo.abs(n)).collect());
        }
        return Ok(Outcome::Done { warning });
    }
    if !on_remote {
        let out = repo.run(&["push", "-u", &remote, &branch])?;
        return if out.ok { Ok(Outcome::Done { warning }) } else { Err(network_fail(&out)) };
    }

    let count = |range: &str| repo.first(&["rev-list", "--count", range]).parse::<u64>().unwrap_or(0);
    let behind = count(&format!("HEAD..{remote_ref}"));
    if behind > 0 {
        let before = repo.first(&["rev-parse", "HEAD"]);
        let out = repo.run(&["merge", "--no-edit", "--quiet", &remote_ref])?;
        if !out.ok {
            let left = repo.unmerged();
            if left.is_empty() {
                return Err(fail("merge", out.text()));
            }
            // Text files would now hold conflict markers the app cannot read.
            // Show the local version until the user decides; both sides stay in git.
            for name in &left {
                let _ = repo.run(&["checkout", "--ours", "--", name]);
            }
            return Ok(Outcome::Conflict(repo.conflicts(&left)));
        }
        let names = repo
            .run(&["diff", "--name-only", &before, "HEAD"])
            .map(|o| o.lines())
            .unwrap_or_default();
        changed(names.iter().map(|n| repo.abs(n)).collect());
    }
    if count(&format!("{remote_ref}..HEAD")) > 0 {
        let out = repo.run(&["push", &remote, &branch])?;
        if !out.ok {
            return Err(network_fail(&out));
        }
    }
    Ok(Outcome::Done { warning })
}

/// Run one sync now (or queue one more after the running one). Blocks until done.
pub fn sync_now() -> SyncStatus {
    let Some(dir) = folder() else {
        let s = SyncStatus { state: "off".into(), ..Default::default() };
        publish(s.clone());
        return s;
    };
    let Ok(_guard) = RUN.try_lock() else {
        AGAIN.store(true, Ordering::SeqCst);
        // Wait for the running sync so a shutdown never leaves before it ends.
        let _wait = RUN.lock();
        return current();
    };
    loop {
        AGAIN.store(false, Ordering::SeqCst);
        let mut s = current();
        s.state = "syncing".into();
        publish(s);
        let status = match sync_once(&dir) {
            Ok(Outcome::Done { warning }) => SyncStatus {
                state: "ok".into(),
                detail: warning,
                at: Some(chrono::Local::now().to_rfc3339()),
                ..Default::default()
            },
            Ok(Outcome::Conflict(conflicts)) => SyncStatus {
                state: "conflict".into(),
                at: current().at,
                conflicts,
                ..Default::default()
            },
            Err(f) => SyncStatus {
                state: "error".into(),
                code: f.code.into(),
                detail: f.detail,
                at: current().at,
                conflicts: Vec::new(),
            },
        };
        let stop = status.state == "conflict";
        publish(status);
        if stop || !AGAIN.load(Ordering::SeqCst) {
            break;
        }
    }
    current()
}

fn current() -> SyncStatus {
    status_cell().lock().map(|s| s.clone()).unwrap_or_default()
}

fn sync_later() {
    std::thread::spawn(|| {
        let _ = sync_now();
    });
}

/* ── triggers ── */

pub fn install(app: &AppHandle) {
    let _ = APP.set(app.clone());
    if folder().is_some() {
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(1500));
            let _ = sync_now();
        });
    } else {
        publish(SyncStatus { state: "off".into(), ..Default::default() });
    }
}

/// A note this size or more is mentioned once per session while sync is on: GitHub warns above 50 MB.
fn warn_if_big(path: &str) {
    static TOLD: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    let Some(dir) = folder() else { return };
    if !inside(path, &dir) {
        return;
    }
    let Ok(len) = std::fs::metadata(path).map(|m| m.len()) else { return };
    if len < WARN_BYTES {
        return;
    }
    let told = TOLD.get_or_init(Default::default);
    if !told.lock().map(|mut t| t.insert(key(path))).unwrap_or(false) {
        return;
    }
    if let Some(app) = APP.get() {
        use tauri::Emitter;
        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let _ = app.emit("git-big-note", serde_json::json!({ "name": name, "mb": len / (1024 * 1024) }));
    }
}

/// A note was written by the app.
pub fn note_saved(path: &str) {
    if crate::state::is_scratch(Path::new(path)) {
        return;
    }
    warn_if_big(path);
    let k = key(path);
    let closed = match tracker().lock() {
        Ok(mut t) => {
            t.edited.insert(k.clone());
            !t.open.contains(&k)
        }
        Err(_) => false,
    };
    // Saved while not open (a last save after closing, or a note written elsewhere).
    if closed {
        schedule(path);
    }
}

pub fn note_renamed(old: &str, new: &str) {
    if crate::state::is_scratch(Path::new(old)) {
        if !crate::state::is_scratch(Path::new(new)) {
            note_saved(new);
        }
        return;
    }
    // The old name's PDF copy goes now; the new name's copy is made when it next closes.
    if let (Ok(s), Some(dir)) = (state::load_settings(&AppPaths::resolve()), folder()) {
        if s.pdf_copies && inside(old, &dir) {
            crate::pdf_copies::forget(&dir, Path::new(old));
        }
    }
    if let Ok(mut t) = tracker().lock() {
        t.edited.remove(&key(old));
        t.edited.insert(key(new));
    }
}

/// A deleted note cannot be reopened, so its wait starts now.
pub fn note_deleted(path: &str) {
    if crate::state::is_scratch(Path::new(path)) {
        return;
    }
    if let Ok(mut t) = tracker().lock() {
        t.edited.insert(key(path));
        t.open.remove(&key(path));
    }
    schedule(path);
}

fn schedule(path: &str) {
    let k = key(path);
    let Some(dir) = folder() else {
        if let Ok(mut t) = tracker().lock() {
            t.edited.remove(&k);
        }
        return;
    };
    let token = TOKEN.fetch_add(1, Ordering::SeqCst);
    {
        let Ok(mut t) = tracker().lock() else { return };
        if !t.edited.remove(&k) {
            return;
        }
        if !inside(path, &dir) {
            return;
        }
        t.pending.insert(k.clone(), token);
    }
    let k_path = path.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(CLOSE_DELAY);
        let due = tracker()
            .lock()
            .map(|mut t| {
                if t.pending.get(&k) == Some(&token) && !t.open.contains(&k) {
                    t.pending.remove(&k);
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if due {
            copy_pdf(&k_path);
            let _ = sync_now();
        }
    });
}

/// With "Keep PDFs of my notes" on, the note's PDF copy in the synced folder is brought up to date
/// (or removed, when the note is gone) just before the sync that carries it. Never fails the sync.
fn copy_pdf(path: &str) {
    let Ok(settings) = state::load_settings(&AppPaths::resolve()) else { return };
    if !settings.pdf_copies {
        return;
    }
    let Some(dir) = folder() else { return };
    if !inside(path, &dir) || path.to_lowercase().ends_with(".notebook_data") {
        return;
    }
    if let Err(e) = crate::pdf_copies::update(&dir, Path::new(path), settings.pdf_copies_slides) {
        publish_warning(&format!("PDF copy of {} failed: {e}", Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
    }
}

fn publish_warning(text: &str) {
    let mut s = current();
    s.detail = text.to_string();
    publish(s);
}

#[tauri::command]
pub fn git_sync_note_opened(path: String) {
    if let Ok(mut t) = tracker().lock() {
        let k = key(&path);
        t.pending.remove(&k);
        t.open.insert(k);
    }
}

#[tauri::command]
pub fn git_sync_note_closed(path: String) {
    if let Ok(mut t) = tracker().lock() {
        t.open.remove(&key(&path));
    }
    schedule(&path);
}

#[tauri::command]
pub fn git_sync_status() -> SyncStatus {
    if folder().is_none() {
        return SyncStatus { state: "off".into(), ..Default::default() };
    }
    let mut s = current();
    if s.state == "off" {
        s.state = "idle".into();
        publish(s.clone());
    }
    s
}

/// After GitHub refused a push for a file over its size limit: takes the unpushed commits back
/// (their changes stay), un-stages the files that are too big, and syncs again. The big file is
/// left out from then on, as the guard before every sync does for files at 95 MB and up.
#[tauri::command]
pub async fn git_sync_undo_big() -> Result<SyncStatus, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let dir = folder().ok_or("Sync github is off.")?;
        let repo = Repo::open(&dir).map_err(|f| f.detail)?;
        undo_unpushed_big(&repo)?;
        Ok(sync_now())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn undo_unpushed_big(repo: &Repo) -> Result<(), String> {
    if !repo.ok(&["rev-parse", "-q", "--verify", "@{u}"]) {
        return Err("There is no remote branch to go back to.".into());
    }
    let out = repo.run(&["reset", "--soft", "@{u}"]).map_err(|f| f.detail)?;
    if !out.ok {
        return Err(out.text());
    }
    let staged = repo.run(&["diff", "--cached", "--name-only"]).map(|o| o.lines()).unwrap_or_default();
    let big: Vec<String> = staged
        .into_iter()
        .filter(|rel| std::fs::metadata(repo.abs(rel)).map(|m| m.is_file() && m.len() >= SKIP_BYTES).unwrap_or(false))
        .collect();
    if !big.is_empty() {
        let mut args = vec!["reset", "-q", "--"];
        args.extend(big.iter().map(String::as_str));
        let _ = repo.run(&args);
    }
    Ok(())
}

/// Settings › Sync now.
#[tauri::command]
pub async fn git_sync_run() -> SyncStatus {
    tauri::async_runtime::spawn_blocking(sync_now).await.unwrap_or_default()
}

/// Shutdown: one last sync before the window goes away.
#[tauri::command]
pub async fn git_sync_on_exit() -> SyncStatus {
    if let Ok(mut t) = tracker().lock() {
        t.pending.clear();
    }
    tauri::async_runtime::spawn_blocking(sync_now).await.unwrap_or_default()
}

#[derive(Debug, Clone, Serialize)]
pub struct FolderCheck {
    /// Empty when the folder can be synced, else an error code like `SyncStatus::code`.
    pub code: String,
    pub detail: String,
    /// Remote URL, shown under the folder.
    pub remote: String,
}

/// Checks a picked folder without changing anything.
#[tauri::command]
pub async fn git_sync_check(folder: String) -> FolderCheck {
    tauri::async_runtime::spawn_blocking(move || {
        let check = || -> Result<String, Fail> {
            let repo = Repo::open(Path::new(&folder))?;
            let remote = repo.remote()?;
            Ok(repo.first(&["remote", "get-url", &remote]))
        };
        match check() {
            Ok(remote) => FolderCheck { code: String::new(), detail: String::new(), remote },
            Err(f) => FolderCheck { code: f.code.into(), detail: f.detail, remote: String::new() },
        }
    })
    .await
    .unwrap_or(FolderCheck { code: "other".into(), detail: String::new(), remote: String::new() })
}

/// Settle one conflicted file. `keep` is "mine" or "theirs". Nothing is thrown away:
/// both versions stay in the git history, and unsynced edits made to the file
/// after the conflict appeared are kept as a copy beside it before "theirs" replaces it.
#[tauri::command]
pub async fn git_sync_resolve(path: String, keep: String) -> Result<SyncStatus, String> {
    tauri::async_runtime::spawn_blocking(move || resolve(&path, &keep))
        .await
        .map_err(|e| e.to_string())?
}

fn resolve(path: &str, keep: &str) -> Result<SyncStatus, String> {
    let dir = folder().ok_or("Sync github is off.")?;
    let left = resolve_in(&dir, path, keep)?;
    if left.is_empty() {
        // Every file is decided: finish the merge and push.
        sync_later();
        let mut s = current();
        s.state = "syncing".into();
        s.conflicts.clear();
        publish(s.clone());
        return Ok(s);
    }
    let mut s = current();
    s.conflicts = left;
    publish(s.clone());
    Ok(s)
}

/// Settles one file and returns the conflicts still open.
fn resolve_in(dir: &Path, path: &str, keep: &str) -> Result<Vec<Conflict>, String> {
    let repo = Repo::open(dir).map_err(|f| f.detail)?;
    let name = repo
        .unmerged()
        .into_iter()
        .find(|n| key(&repo.abs(n)) == key(path))
        .ok_or("This file has no conflict anymore.")?;
    let file = PathBuf::from(repo.abs(&name));
    let run = |args: &[&str]| -> Result<(), String> {
        let out = repo.run(args).map_err(|f| f.detail)?;
        if out.ok {
            Ok(())
        } else {
            Err(last_line(&out.text()))
        }
    };
    match keep {
        "mine" => {
            if file.exists() {
                run(&["add", "--", &name])?;
            } else {
                run(&["rm", "--quiet", "--", &name])?;
            }
        }
        "theirs" => {
            if file.exists() {
                let now = repo.first(&["hash-object", "--", &name]);
                let ours = repo.first(&["rev-parse", &format!(":2:{name}")]);
                if !now.is_empty() && now != ours {
                    keep_copy(&file)?;
                }
            }
            if repo.ok(&["cat-file", "-e", &format!(":3:{name}")]) {
                run(&["checkout", "--theirs", "--", &name])?;
                run(&["add", "--", &name])?;
            } else {
                run(&["rm", "--quiet", "--", &name])?;
            }
            changed(vec![repo.abs(&name)]);
        }
        _ => return Err("Unknown choice.".into()),
    }
    Ok(repo.conflicts(&repo.unmerged()))
}

/// Copy `file` to "<name> (my edits).<ext>" next to it, numbering when taken.
fn keep_copy(file: &Path) -> Result<(), String> {
    let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = file.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let parent = file.parent().ok_or("No folder.")?;
    for n in 1..1000 {
        let suffix = if n == 1 { " (my edits)".to_string() } else { format!(" (my edits {n})") };
        let target = parent.join(format!("{stem}{suffix}{ext}"));
        if !target.exists() {
            std::fs::copy(file, &target).map_err(|e| e.to_string())?;
            return Ok(());
        }
    }
    Err("Could not keep a copy of your edits.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// macOS: Finder's `.DS_Store` and a folder's `Icon\r` never reach a commit; notes do.
    #[cfg(target_os = "macos")]
    #[test]
    fn finder_files_stay_out_of_commits() {
        let base = std::env::temp_dir().join(format!("pl-gitsync-finder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let sh = |dir: &Path, args: &[&str]| {
            let out = git(dir, args).ok().unwrap();
            assert!(out.ok, "git {args:?}: {}", out.text());
            out
        };
        let remote = base.join("remote.git");
        sh(&base, &["init", "--bare", "-q", remote.to_str().unwrap()]);
        let a = base.join("a");
        sh(&base, &["clone", "-q", remote.to_str().unwrap(), a.to_str().unwrap()]);
        sh(&a, &["config", "user.name", "Test"]);
        sh(&a, &["config", "user.email", "test@example.com"]);
        std::fs::create_dir_all(a.join("Math")).unwrap();
        std::fs::write(a.join("Math").join("a.note"), b"note").unwrap();
        std::fs::write(a.join(".DS_Store"), b"finder").unwrap();
        std::fs::write(a.join("Math").join(".DS_Store"), b"finder").unwrap();
        std::fs::write(a.join("Math").join("Icon\r"), b"").unwrap();
        assert!(matches!(sync_once(&a), Ok(Outcome::Done { .. })));
        let tracked = sh(&a, &["ls-files"]).lines();
        assert_eq!(tracked, vec!["Math/a.note".to_string()], "only the note is committed");
        // Running again doesn't repeat the exclude lines.
        assert!(matches!(sync_once(&a), Ok(Outcome::Done { .. })));
        let exclude = std::fs::read_to_string(a.join(".git/info/exclude")).unwrap();
        assert_eq!(exclude.lines().filter(|l| *l == ".DS_Store").count(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn status_path_skips_deletions_and_keeps_the_new_name() {
        assert_eq!(status_path(" M Math/week.note").as_deref(), Some("Math/week.note"));
        assert_eq!(status_path("?? new.note").as_deref(), Some("new.note"));
        assert_eq!(status_path(" D gone.note"), None);
        assert_eq!(status_path("R  old.note -> new.note").as_deref(), Some("new.note"));
    }

    #[test]
    fn inside_folder() {
        let dir = Path::new("C:\\Notes");
        assert!(inside("c:/notes/Math/a.note", dir));
        assert!(!inside("C:\\Notes2\\a.note", dir));
    }

    /// GitHub refused a huge file: the unpushed commit is taken back, the big file is un-staged
    /// and everything else stays staged for the next sync.
    #[test]
    fn undoing_a_commit_with_a_huge_file_keeps_the_rest() {
        let base = std::env::temp_dir().join(format!("pl-gitsync-big-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let sh = |dir: &Path, args: &[&str]| {
            let out = git(dir, args).ok().unwrap();
            assert!(out.ok, "git {args:?}: {}", out.text());
        };
        let remote = base.join("remote.git");
        sh(&base, &["init", "--bare", "-q", remote.to_str().unwrap()]);
        let a = base.join("a");
        sh(&base, &["clone", "-q", remote.to_str().unwrap(), a.to_str().unwrap()]);
        sh(&a, &["config", "user.name", "Test"]);
        sh(&a, &["config", "user.email", "test@example.com"]);
        std::fs::write(a.join("first.note"), "one").unwrap();
        assert!(matches!(sync_once(&a), Ok(Outcome::Done { .. })));

        std::fs::write(a.join("small.note"), "two").unwrap();
        let big = std::fs::File::create(a.join("huge.note")).unwrap();
        big.set_len(SKIP_BYTES + 1024).unwrap();
        drop(big);
        sh(&a, &["add", "-A"]);
        sh(&a, &["commit", "-q", "-m", "with a huge file"]);

        let repo = Repo::open(&a).ok().unwrap();
        undo_unpushed_big(&repo).unwrap();
        let staged = repo.run(&["diff", "--cached", "--name-only"]).ok().unwrap().lines();
        assert!(staged.iter().any(|f| f == "small.note"), "{staged:?}");
        assert!(!staged.iter().any(|f| f == "huge.note"), "{staged:?}");
        // The next sync pushes the rest and leaves the huge file out.
        assert!(matches!(sync_once(&a), Ok(Outcome::Done { .. })));
        let tracked = repo.run(&["ls-files"]).ok().unwrap().lines();
        assert!(tracked.iter().any(|f| f == "small.note") && !tracked.iter().any(|f| f == "huge.note"), "{tracked:?}");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A real round trip through a bare remote and two clones, including conflicts.
    #[test]
    fn syncs_and_settles_conflicts() {
        let base = std::env::temp_dir().join(format!("pl-gitsync-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let sh = |dir: &Path, args: &[&str]| {
            let out = git(dir, args).ok().unwrap();
            assert!(out.ok, "git {args:?}: {}", out.text());
        };
        let remote = base.join("remote.git");
        sh(&base, &["init", "--bare", "-q", remote.to_str().unwrap()]);
        let a = base.join("a");
        let b = base.join("b");
        for dir in [&a, &b] {
            sh(&base, &["clone", "-q", remote.to_str().unwrap(), dir.to_str().unwrap()]);
            sh(dir, &["config", "user.name", "Test"]);
            sh(dir, &["config", "user.email", "test@example.com"]);
        }
        let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
        let done = |dir: &Path| matches!(sync_once(dir), Ok(Outcome::Done { .. }));

        // First push from A; B starts as an empty clone and pulls it.
        std::fs::create_dir_all(a.join("Math")).unwrap();
        std::fs::write(a.join("Math").join("w1.note"), "base").unwrap();
        assert!(done(&a));
        assert!(done(&a)); // nothing to do
        assert!(done(&b));
        assert_eq!(read(b.join("Math").join("w1.note")), "base");

        // A temp file an older build committed is untracked; new ones are ignored.
        std::fs::write(b.join("Math").join(".notebook_data.tmp"), "half").unwrap();
        sh(&b, &["add", "-f", "Math/.notebook_data.tmp"]);
        sh(&b, &["commit", "-q", "-m", "stray"]);
        std::fs::write(b.join("Math").join("w1.note.tmp"), "half").unwrap();
        assert!(done(&b));
        assert!(done(&a));
        let tracked = git(&a, &["ls-files"]).ok().unwrap().lines();
        assert!(tracked.iter().any(|f| f == ".gitignore"));
        assert!(!tracked.iter().any(|f| f.ends_with(".tmp")), "{tracked:?}");

        // Both sides edit the same note.
        std::fs::write(a.join("Math").join("w1.note"), "mine").unwrap();
        std::fs::write(b.join("Math").join("w1.note"), "theirs").unwrap();
        assert!(done(&b));
        let Ok(Outcome::Conflict(list)) = sync_once(&a) else { panic!("expected a conflict") };
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Math/w1.note");
        assert!(list[0].is_note && list[0].mine.is_some() && list[0].theirs.is_some());
        // The working file is the local version, never conflict markers.
        assert_eq!(read(a.join("Math").join("w1.note")), "mine");
        // Still waiting on the next run.
        assert!(matches!(sync_once(&a), Ok(Outcome::Conflict(_))));

        // Edited again while waiting, then "keep theirs": the new edits survive as a copy.
        std::fs::write(a.join("Math").join("w1.note"), "mine, later").unwrap();
        let left = resolve_in(&a, &list[0].path, "theirs").unwrap();
        assert!(left.is_empty());
        assert_eq!(read(a.join("Math").join("w1.note")), "theirs");
        assert_eq!(read(a.join("Math").join("w1 (my edits).note")), "mine, later");
        assert!(done(&a));
        assert!(done(&b));
        assert_eq!(read(b.join("Math").join("w1 (my edits).note")), "mine, later");

        // Second conflict, "keep mine".
        std::fs::write(a.join("Math").join("w1.note"), "mine 2").unwrap();
        std::fs::write(b.join("Math").join("w1.note"), "theirs 2").unwrap();
        assert!(done(&b));
        let Ok(Outcome::Conflict(list)) = sync_once(&a) else { panic!("expected a conflict") };
        assert!(resolve_in(&a, &list[0].path, "mine").unwrap().is_empty());
        assert!(done(&a));
        assert!(done(&b));
        assert_eq!(read(b.join("Math").join("w1.note")), "mine 2");

        // Errors the UI explains.
        let plain = base.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert!(matches!(sync_once(&plain), Err(Fail { code: "not-repo", .. })));
        let lonely = base.join("lonely");
        sh(&base, &["init", "-q", lonely.to_str().unwrap()]);
        assert!(matches!(sync_once(&lonely), Err(Fail { code: "no-remote", .. })));
        assert!(matches!(sync_once(&base.join("missing")), Err(Fail { code: "folder-missing", .. })));

        // Git marks pack files read-only; clear that so the folder can be removed.
        fn writable(p: &Path) {
            if let Ok(entries) = std::fs::read_dir(p) {
                for e in entries.flatten() {
                    let path = e.path();
                    if path.is_dir() {
                        writable(&path);
                    } else if let Ok(meta) = std::fs::metadata(&path) {
                        let mut perm = meta.permissions();
                        #[allow(clippy::permissions_set_readonly_false)]
                        perm.set_readonly(false);
                        let _ = std::fs::set_permissions(&path, perm);
                    }
                }
            }
        }
        writable(&base);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn ignore_block_is_added_once_and_keeps_user_lines() {
        let block = format!("{IGNORE_START}\n{IGNORE_LINES}\n{IGNORE_END}\n");
        assert_eq!(with_ignore_block("").as_deref(), Some(block.as_str()));
        let user = "Past Exams\n*.7z";
        let added = with_ignore_block(user).unwrap();
        assert_eq!(added, format!("Past Exams\n*.7z\n{block}"));
        assert_eq!(with_ignore_block(&added), None);
        // An older block is replaced in place; lines after it stay.
        let old = format!("a\n{IGNORE_START}\nold\n{IGNORE_END}\nb\n");
        assert_eq!(with_ignore_block(&old).unwrap(), format!("a\n{block}b\n"));
    }

    #[test]
    fn sorts_network_failures() {
        let out = |e: &str| Out { ok: false, stdout: String::new(), stderr: e.into() };
        assert_eq!(network_fail(&out("fatal: unable to access 'https://github.com/x/': Could not resolve host: github.com")).code, "offline");
        assert_eq!(network_fail(&out("fatal: Authentication failed for 'https://github.com/x/'")).code, "auth");
        assert_eq!(network_fail(&out(" ! [rejected] main -> main (fetch first)")).code, "rejected");
    }

    #[test]
    fn gitattributes_and_conflict_checks_cover_notp() {
        assert!(ATTR_LINES.contains("*.notp merge=paperlike"));
        assert!(crate::note::is_note_path(Path::new("Math/Week 1.notp")));
        assert!(crate::note::is_note_path(Path::new("Math/Week 1.NOTP")));
    }
}
