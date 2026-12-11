// The failing log in a pane: ↩ on a failing run splits a pane right of the
// tab running `work log <run> --job <job>`: a header, the run's URL, then
// each failed step, gh's columns stripped, setup folded, opened at the first
// error, in less. Read-only. gh has a 30 s timeout; the IDs come from the row.
use serde_json::{json, Value};

use rexmods::sys::{run, Opts};
use rexmods::util::s;

use crate::act::{failed, stale, Answer};
use crate::rows::{age, cut_middle, now_s};

pub const LABEL: &str = "rex-mods-log";
const KEEP: usize = 400;
const SETUP: [&str; 5] = ["Set up job", "Initialize containers", "Complete job", "Post ", "Pre "];

/// Seconds since the epoch of 2026-12-11T12:34:56Z.
pub fn iso_secs(t: &str) -> Option<u64> {
    let (d, rest) = t.split_once('T')?;
    let mut dp = d.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, day) = (dp.next()??, dp.next()??, dp.next()??);
    let mut tp = rest.trim_end_matches('Z').split(':').map(|x| x.split('.').next().and_then(|v| v.parse::<i64>().ok()));
    let (h, mi, se) = (tp.next()??, tp.next()??, tp.next()??);
    // days from civil (Howard Hinnant)
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + h * 3600 + mi * 60 + se).ok()
}

/// One failed step: its job, its name and its lines (gh's columns stripped).
#[derive(Debug, PartialEq)]
pub struct Step {
    pub job: String,
    pub name: String,
    pub lines: Vec<String>,
}

/// gh run view --log-failed: `job<TAB>step<TAB>timestamp text`.
pub fn parse(raw: &str) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::new();
    for l in raw.lines() {
        let mut p = l.splitn(3, '\t');
        let (Some(job), Some(step), Some(text)) = (p.next(), p.next(), p.next()) else { continue };
        // The timestamp: 2026-12-11T09:14:02.1234567Z then a space.
        let body = match text.split_once(' ') {
            Some((ts, rest)) if ts.len() >= 20 && ts.as_bytes().get(4) == Some(&b'-') && ts.ends_with('Z') => rest,
            _ => text,
        };
        let body = body.trim_start_matches('\u{feff}');
        match out.last_mut() {
            Some(last) if last.job == job && last.name == step => last.lines.push(body.to_string()),
            _ => out.push(Step { job: job.to_string(), name: step.to_string(), lines: vec![body.to_string()] }),
        }
    }
    out
}

fn is_setup(name: &str) -> bool {
    SETUP.iter().any(|p| name.starts_with(p))
}

/// The text of the pane, and the 1-based line of the first error (where less
/// opens).
pub fn render(header: &str, url: &str, steps: &[Step], width: usize) -> (String, Option<usize>) {
    let mut out: Vec<String> = vec![header.to_string(), url.to_string(), "─".repeat(width.min(78))];
    let setup: usize = steps.iter().filter(|s| is_setup(&s.name)).map(|s| s.lines.len()).sum();
    if setup > 0 {
        out.push(format!("(setup folded: {setup} lines)"));
    }
    let mut first_error = None;
    for st in steps.iter().filter(|s| !is_setup(&s.name)) {
        out.push(String::new());
        out.push(format!("▸ {}", cut_middle(&st.name, width.saturating_sub(4).max(10))));
        let cut = st.lines.len().saturating_sub(KEEP);
        if cut > 0 {
            out.push(format!("  … {cut} earlier lines cut"));
        }
        for l in &st.lines[cut..] {
            if first_error.is_none() && l.to_lowercase().contains("error") {
                first_error = Some(out.len() + 1);
            }
            out.push(format!("  {l}"));
        }
        out.push(String::new());
        out.push("─".repeat(width.min(78)));
    }
    (out.join("\n"), first_error)
}

fn flag(args: &[String], k: &str) -> Option<String> {
    args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned()
}

fn gh(args: &[&str]) -> (i32, String, String) {
    let r = run("gh", args, Opts::timeout(30_000));
    let err = if r.timed_out { "gh run view timed out after 30 s".to_string() } else { r.last_err_line() };
    (r.code, r.stdout, err)
}

fn digits(x: &str) -> bool {
    !x.is_empty() && x.len() <= 20 && x.chars().all(|c| c.is_ascii_digit())
}

/// What the pane shows for a run now: a message for each state, or the log.
pub fn view(run_id: &str, job: Option<&str>, repo: &str, name: &str, pr: &str, width: usize, now: u64) -> (String, Option<usize>, bool) {
    let url = format!("https://github.com/{repo}/actions/runs/{run_id}");
    let (code, meta, err) = gh(&["run", "view", run_id, "-R", repo, "--json", "status,conclusion,updatedAt,url"]);
    if code != 0 {
        return (format!("{name} ✕\n\nGitHub didn't answer: {err}.\n\nr again · q close"), None, true);
    }
    let m: Value = serde_json::from_str(&meta).unwrap_or(Value::Null);
    let ago = s(&m, "updatedAt").and_then(iso_secs).map(|t| format!("{} ago", age(now.saturating_sub(t)))).unwrap_or_default();
    let head = format!(
        "{name} ✕  {} · run {run_id}{}",
        if pr.is_empty() { String::new() } else { format!("#{pr}") },
        if ago.is_empty() { String::new() } else { format!(" · {ago}") }
    );
    let head = head.replace("  · ", "  ").replace("✕   ", "✕  ");
    let url = s(&m, "url").unwrap_or(&url).to_string();
    if s(&m, "status").is_some_and(|x| x != "completed") {
        return (format!("{head}\n{url}\n\nThis run was started again and is still going.\n\nr again · q close"), None, true);
    }
    let mut a: Vec<&str> = vec!["run", "view", run_id, "-R", repo, "--log-failed"];
    if let Some(j) = job {
        a.extend(["--job", j]);
    }
    let (code, log, err) = gh(&a);
    if code != 0 || log.trim().is_empty() {
        let why =
            if code != 0 { format!("GitHub didn't answer: {err}.") } else { "No log for this run (expired after 90 days, or it was cancelled).".to_string() };
        return (format!("{head}\n{url}\n\n{why}\n\nr again · q close"), None, true);
    }
    let (text, at) = render(&head, &url, &parse(&log), width);
    (text, at, false)
}

/// work log <run> [--job J] --repo owner/name [--name N] [--pr N]
pub fn main(args: &[String]) -> i32 {
    let (Some(run_id), Some(repo)) = (args.first().filter(|r| digits(r)), flag(args, "--repo")) else {
        eprintln!("work log <run> [--job J] --repo owner/name");
        return 2;
    };
    let job = flag(args, "--job").filter(|j| digits(j));
    let (name, pr) = (flag(args, "--name").unwrap_or_default(), flag(args, "--pr").unwrap_or_default());
    let tty = std::io::IsTerminal::is_terminal(&std::io::stdout());
    if !tty {
        let (t, _, _) = view(run_id, job.as_deref(), &repo, &name, &pr, 80, now_s());
        println!("{t}");
        return 0;
    }
    loop {
        println!("\x1b[2J\x1b[H{name} ◌  fetching the failed steps from GitHub…");
        let (t, at, retry) = view(run_id, job.as_deref(), &repo, &name, &pr, 80, now_s());
        let file = format!("{}/work-log-{}.txt", std::env::temp_dir().to_string_lossy(), std::process::id());
        if std::fs::write(&file, &t).is_err() {
            return 1;
        }
        let start = at.map(|n| format!("+{n}g"));
        let mut cmd = std::process::Command::new("less");
        cmd.arg("-R");
        if let Some(s) = &start {
            cmd.arg(s);
        }
        let ok = cmd.arg(&file).status().is_ok_and(|s| s.success());
        let _ = std::fs::remove_file(&file);
        // less shows the retry hint too: r runs it again, anything else closes.
        if !(retry && ok && ask_again()) {
            return 0;
        }
    }
}

fn ask_again() -> bool {
    use std::io::Read;
    let _ = run("sh", &["-c", "stty raw -echo </dev/tty"], Opts::timeout(1000));
    let mut b = [0u8; 1];
    let again = std::io::stdin().read(&mut b).is_ok_and(|n| n == 1) && b[0] == b'r';
    let _ = run("sh", &["-c", "stty sane </dev/tty"], Opts::timeout(1000));
    again
}

pub fn act(a: &Value, client: &Value) -> Answer {
    let (Some(run_id), Some(repo)) =
        (s(a, "run").filter(|r| digits(r)), s(a, "repo").filter(|r| r.chars().all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c)) && r.contains('/')))
    else {
        return stale("This run row is out of date; ⌘E again");
    };
    let t = &a["target"];
    let remote = client.get("remote").and_then(Value::as_bool).unwrap_or(false);
    let me = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "work".into());
    let mut argv: Vec<String> = vec![me, "log".into(), run_id.into(), "--repo".into(), repo.into()];
    if let Some(j) = s(a, "job").filter(|j| digits(j)) {
        argv.extend(["--job".into(), j.into()]);
    }
    argv.extend(["--name".into(), s(a, "name").unwrap_or("run").chars().take(60).collect()]);
    if let Some(n) = s(a, "pr").filter(|n| digits(n)) {
        argv.extend(["--pr".into(), n.into()]);
    }
    // The next log replaces the last one (as the reader does).
    match crate::agents::pane(t, LABEL, true, remote, &argv) {
        Ok(_) => (json!({ "ok": true, "notice": "Opened the log" }), 0),
        Err(e) => failed(e),
    }
}

#[cfg(test)]
mod tests;
