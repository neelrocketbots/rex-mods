// Running programs. Everything the CLIs run goes through run(): no shell, a
// timeout, and a PATH that also has Homebrew's and the system's folders, so
// git, gh and curl are found when Rex starts a CLI with a bare environment.
use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

const EXTRA_PATH: [&str; 6] = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"];

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// A non-empty environment variable (JS's `process.env.X || …`).
pub fn env_set(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

pub fn full_path(path: Option<&str>) -> String {
    let path = path.map(str::to_string).unwrap_or_else(|| env("PATH").unwrap_or_default());
    let mut parts: Vec<&str> = path.split(':').filter(|p| !p.is_empty()).collect();
    for p in EXTRA_PATH {
        if !parts.contains(&p) {
            parts.push(p);
        }
    }
    parts.join(":")
}

/// The run's deadline ($WT_DEADLINE, epoch ms; wt --budget and rxo set it):
/// no command outlives it, so a Rex action stays under its 30 s.
fn budgeted(timeout: u64) -> u64 {
    let deadline = env("WT_DEADLINE").and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
    if deadline > 0.0 {
        let left = deadline as i64 - now_ms();
        (timeout as i64).min(left).max(1000) as u64
    } else {
        timeout
    }
}

/// Set the run's deadline for this process and the programs it starts.
pub fn set_deadline(epoch_ms: i64) {
    std::env::set_var("WT_DEADLINE", epoch_ms.to_string());
}

#[derive(Debug, Clone, Default)]
pub struct Out {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

impl Out {
    pub fn ok(&self) -> bool {
        self.code == 0
    }
    /// The program didn't run to an answer: it couldn't start, timed out or
    /// was killed (code -1). Its exit says nothing about what was asked.
    pub fn failed(&self) -> bool {
        self.code < 0 || self.timed_out
    }
    /// The first line of stderr, else stdout ("" when both are empty).
    pub fn first_line(&self) -> String {
        let s = if self.stderr.is_empty() { &self.stdout } else { &self.stderr };
        s.trim().split('\n').next().unwrap_or("").to_string()
    }
    /// The last line of trimmed stderr.
    pub fn last_err_line(&self) -> String {
        self.stderr.trim().split('\n').next_back().unwrap_or("").to_string()
    }
    pub fn json(&self) -> Option<Value> {
        if self.code != 0 {
            return None;
        }
        serde_json::from_str(&self.stdout).ok()
    }
}

#[derive(Default)]
pub struct Opts<'a> {
    pub cwd: Option<&'a str>,
    pub timeout: u64,
    pub input: Option<&'a [u8]>,
    pub env: Vec<(String, String)>,
}

impl<'a> Opts<'a> {
    pub fn timeout(ms: u64) -> Self {
        Opts { timeout: ms, ..Default::default() }
    }
    pub fn cwd(mut self, cwd: &'a str) -> Self {
        self.cwd = Some(cwd);
        self
    }
    pub fn maybe_cwd(mut self, cwd: Option<&'a str>) -> Self {
        self.cwd = cwd;
        self
    }
    pub fn input(mut self, input: &'a [u8]) -> Self {
        self.input = Some(input);
        self
    }
    pub fn env(mut self, k: &str, v: &str) -> Self {
        self.env.push((k.into(), v.into()));
        self
    }
}

extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
    fn setsid() -> i32;
}
const SIGTERM: i32 = 15;

fn signal(pid: u32, sig: i32) {
    unsafe {
        kill(pid as i32, sig);
    }
}

/// -> { code, stdout, stderr }. Never fails: a program that can't start is
/// code -1 with the reason in stderr; a timeout is code -1, timed_out true.
pub fn run<S: AsRef<OsStr>>(cmd: &str, args: &[S], o: Opts) -> Out {
    let timeout = budgeted(if o.timeout == 0 { 30_000 } else { o.timeout });
    let mut c = Command::new(cmd);
    c.args(args);
    if let Some(cwd) = o.cwd {
        c.current_dir(cwd);
    }
    let mut path = None;
    for (k, v) in &o.env {
        if k == "PATH" {
            path = Some(v.clone());
        } else {
            c.env(k, v);
        }
    }
    c.env("PATH", full_path(path.as_deref()));
    c.stdin(if o.input.is_some() { Stdio::piped() } else { Stdio::null() });
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => {
            let msg = if e.kind() == std::io::ErrorKind::NotFound { format!("spawn {cmd} ENOENT") } else { e.to_string() };
            return Out { code: -1, stderr: msg, ..Default::default() };
        }
    };
    if let (Some(input), Some(mut stdin)) = (o.input, child.stdin.take()) {
        let data = input.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&data);
        });
    }
    let (tx, rx) = mpsc::channel::<(bool, Vec<u8>)>();
    let mut out_pipe = child.stdout.take().unwrap();
    let mut err_pipe = child.stderr.take().unwrap();
    let tx2 = tx.clone();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out_pipe.read_to_end(&mut b);
        let _ = tx.send((true, b));
    });
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = err_pipe.read_to_end(&mut b);
        let _ = tx2.send((false, b));
    });
    let start = Instant::now();
    let until = start + Duration::from_millis(timeout);
    let (mut stdout, mut stderr) = (None, None);
    let mut timed_out = false;
    let mut grace: Option<Instant> = None;
    while stdout.is_none() || stderr.is_none() {
        let limit = grace.unwrap_or(until);
        let now = Instant::now();
        if now >= limit {
            if grace.is_some() {
                break; // something still holds the pipes: give up on them
            }
            timed_out = true;
            signal(child.id(), SIGTERM);
            grace = Some(Instant::now() + Duration::from_millis(2000));
            continue;
        }
        match rx.recv_timeout(limit - now) {
            Ok((true, b)) => stdout = Some(b),
            Ok((false, b)) => stderr = Some(b),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        }
    }
    // The pipes are closed: the program has (almost always) ended.
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {
                let now = Instant::now();
                if !timed_out && now >= until {
                    timed_out = true;
                    signal(child.id(), SIGTERM);
                    grace = Some(now + Duration::from_millis(2000));
                }
                if let Some(g) = grace {
                    if now >= g {
                        let _ = child.kill();
                        break child.wait().ok();
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(_) => break None,
        }
    };
    let code = if timed_out { -1 } else { status.and_then(|s| s.code()).unwrap_or(-1) };
    Out {
        code,
        stdout: String::from_utf8_lossy(&stdout.unwrap_or_default()).into_owned(),
        stderr: String::from_utf8_lossy(&stderr.unwrap_or_default()).into_owned(),
        timed_out,
    }
}

/// git, never taking the index lock from under a running agent.
pub fn git<S: AsRef<str>>(args: &[S], cwd: &str, timeout: u64) -> Out {
    let mut a: Vec<&str> = Vec::with_capacity(args.len() + 1);
    a.push("--no-optional-locks");
    a.extend(args.iter().map(|s| s.as_ref()));
    run("git", &a, Opts::timeout(timeout).cwd(cwd))
}

/// Run f over items, at most n at once; results in order.
pub fn pool<T: Sync, R: Send>(items: &[T], n: usize, f: impl Fn(&T, usize) -> R + Sync) -> Vec<R> {
    if items.is_empty() {
        return Vec::new();
    }
    let n = n.min(items.len()).max(1);
    if n == 1 {
        return items.iter().enumerate().map(|(i, x)| f(x, i)).collect();
    }
    let next = AtomicUsize::new(0);
    let results: std::sync::Mutex<Vec<Option<R>>> = std::sync::Mutex::new((0..items.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        let work = || loop {
            let i = next.fetch_add(1, Ordering::SeqCst);
            if i >= items.len() {
                break;
            }
            let r = f(&items[i], i);
            results.lock().unwrap()[i] = Some(r);
        };
        for _ in 1..n {
            s.spawn(work);
        }
        work();
    });
    results.into_inner().unwrap().into_iter().map(|r| r.unwrap()).collect()
}

/// Two things at once: a on another thread, b on this one.
pub fn join2<A: Send, B>(a: impl FnOnce() -> A + Send, b: impl FnOnce() -> B) -> (A, B) {
    std::thread::scope(|s| {
        let ha = s.spawn(a);
        let rb = b();
        (ha.join().unwrap_or_else(|e| std::panic::resume_unwind(e)), rb)
    })
}

pub fn join3<A: Send, B: Send, C>(a: impl FnOnce() -> A + Send, b: impl FnOnce() -> B + Send, c: impl FnOnce() -> C) -> (A, B, C) {
    std::thread::scope(|s| {
        let ha = s.spawn(a);
        let hb = s.spawn(b);
        let rc = c();
        (ha.join().unwrap_or_else(|e| std::panic::resume_unwind(e)), hb.join().unwrap_or_else(|e| std::panic::resume_unwind(e)), rc)
    })
}

pub fn plural(n: i64, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// An error with an exit code: 2 means "needs a confirm" (run again with
/// --yes). wt: a WtError (its code and message are the CLI's answer); not wt:
/// an unexpected failure (exit 1).
#[derive(Debug, Clone)]
pub struct Error {
    pub message: String,
    pub code: i32,
    pub detail: Option<Value>,
    pub wt: bool,
}

impl Error {
    pub fn wt(message: impl Into<String>) -> Self {
        Error { message: message.into(), code: 1, detail: None, wt: true }
    }
    pub fn plain(message: impl Into<String>) -> Self {
        Error { message: message.into(), code: 1, detail: None, wt: false }
    }
    pub fn code(mut self, code: i32) -> Self {
        self.code = code;
        self
    }
    pub fn detail(mut self, detail: Value) -> Self {
        self.detail = Some(detail);
        self
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub type Res<T> = Result<T, Error>;

/// Start this program again, detached (its own session, no stdio), with
/// args; env vars named in drop are left out. The parent doesn't wait.
pub fn spawn_detached(args: &[String], drop: &[&str]) -> bool {
    use std::os::unix::process::CommandExt;
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return false,
    };
    let mut c = Command::new(exe);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    for d in drop {
        c.env_remove(d);
    }
    c.env("PATH", full_path(None));
    unsafe {
        c.pre_exec(|| {
            setsid();
            Ok(())
        });
    }
    c.spawn().is_ok()
}

/// Take a lock file (created, holding our pid), unless one younger than
/// stale_ms is there: taken by a run still going, or left by one that died.
pub fn take_lock(lock: &Path, stale_ms: i64) -> bool {
    let create = || std::fs::OpenOptions::new().write(true).create_new(true).open(lock);
    let mut f = match create() {
        Ok(f) => f,
        Err(_) => {
            let young = std::fs::metadata(lock)
                .and_then(|m| m.modified())
                .map(|t| now_ms() - t.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) < stale_ms);
            match young {
                Ok(true) => return false,
                Ok(false) => {
                    if std::fs::remove_file(lock).is_err() {
                        return false;
                    }
                    match create() {
                        Ok(f) => f,
                        Err(_) => return false,
                    }
                }
                Err(_) => return false,
            }
        }
    };
    let _ = f.write_all(std::process::id().to_string().as_bytes());
    true
}

/// A file's mtime in ms, or None.
pub fn mtime_ms(p: &Path) -> Option<i64> {
    let t = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    })
}

pub fn exists(p: &str) -> bool {
    Path::new(p).exists()
}

/// Parent process id.
pub fn ppid() -> u32 {
    std::os::unix::process::parent_id()
}

/// Raise the soft limit on open files to the hard one (macOS caps it at
/// OPEN_MAX), as Node does at startup: a LaunchAgent's 256 is too few for a
/// sweep's git calls at once (each holds pipes), and a call that can't start
/// is a call with no answer.
pub fn raise_nofile() {
    #[repr(C)]
    struct Rlimit {
        cur: u64,
        max: u64,
    }
    extern "C" {
        fn getrlimit(resource: i32, rlp: *mut Rlimit) -> i32;
        fn setrlimit(resource: i32, rlp: *const Rlimit) -> i32;
    }
    const RLIMIT_NOFILE: i32 = 8;
    const OPEN_MAX: u64 = 10240;
    let mut r = Rlimit { cur: 0, max: 0 };
    if unsafe { getrlimit(RLIMIT_NOFILE, &mut r) } != 0 {
        return;
    }
    let want = r.max.min(OPEN_MAX);
    if r.cur < want {
        let _ = unsafe { setrlimit(RLIMIT_NOFILE, &Rlimit { cur: want, max: r.max }) };
    }
}

/// Builds use panic=abort, so a bug would end in SIGABRT and the palette or
/// label sweep would get nothing it can read. This hook (it runs before the
/// abort) says what went wrong on stderr, then either prints `fallback` and
/// exits 0 (a safe answer, e.g. "change no labels") or exits 1 with the
/// error, as {"error"} too under --json. Writes go to the raw descriptors:
/// the panicking thread may hold the stdout lock.
pub fn guard(name: &'static str, json: bool, fallback: Option<String>) {
    std::panic::set_hook(Box::new(move |info| {
        use std::os::fd::FromRawFd;
        let raw = |fd: i32, text: &str| {
            let mut f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
            let _ = f.write_all(text.as_bytes());
        };
        let p = info.payload();
        let what = p.downcast_ref::<&str>().copied().or_else(|| p.downcast_ref::<String>().map(String::as_str)).unwrap_or("panic");
        let at = info.location().map(|l| format!(" ({}:{})", l.file(), l.line())).unwrap_or_default();
        let msg = format!("{name}: internal error: {}{at}", what.replace('\n', " "));
        raw(2, &format!("{msg}\n"));
        match &fallback {
            Some(f) => {
                raw(1, &format!("{f}\n"));
                std::process::exit(0);
            }
            None => {
                if json {
                    raw(1, &format!("{}\n", serde_json::json!({ "error": msg })));
                }
                std::process::exit(1);
            }
        }
    }));
    // The tests' way to reach the hook (no input makes these CLIs panic).
    if std::env::var_os("REX_MODS_TEST_PANIC").is_some() {
        panic!("REX_MODS_TEST_PANIC");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_path_adds_the_system_folders_once() {
        assert_eq!(full_path(Some("/x:/usr/bin")), "/x:/usr/bin:/opt/homebrew/bin:/usr/local/bin:/bin:/usr/sbin:/sbin");
    }

    #[test]
    fn run_reads_output_and_codes() {
        let r = run("sh", &["-c", "echo out; echo err >&2; exit 3"], Opts::timeout(5000));
        assert_eq!((r.code, r.stdout.as_str(), r.stderr.as_str()), (3, "out\n", "err\n"));
        let r = run("sh", &["-c", "cat"], Opts::timeout(5000).input(b"hi"));
        assert_eq!(r.stdout, "hi");
        let r = run("no-such-program-here", &[] as &[&str], Opts::timeout(5000));
        assert_eq!(r.code, -1);
    }

    #[test]
    fn run_times_out() {
        let t = Instant::now();
        let r = run("sh", &["-c", "sleep 5"], Opts::timeout(300));
        assert!(r.timed_out && r.code == -1);
        assert!(t.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn pool_keeps_order() {
        let v: Vec<usize> = (0..20).collect();
        assert_eq!(pool(&v, 4, |x, _| x * 2), (0..20).map(|x| x * 2).collect::<Vec<_>>());
    }

    #[test]
    fn plural_words() {
        assert_eq!(plural(1, "file"), "1 file");
        assert_eq!(plural(2, "file"), "2 files");
    }
}
