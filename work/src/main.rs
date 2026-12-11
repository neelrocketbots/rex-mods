// work: ⌘E for Rex. One answer per press: the fixed menu, its submenus and
// every row's typed action (work now), and acting on a row after checking
// its captured tab again (work act). Run work help.
mod act;
mod agents;
mod clean;
mod faillog;
mod find;
mod menu;
mod next;
mod rexact;
mod rows;
mod step;
mod text;

use std::io::Read;
use std::path::PathBuf;

use serde_json::{json, Value};

use rexmods::sys::{run, Opts};
use rexmods::util::{as_arr, s};

const HELP: &str = "work: ⌘E for Rex

  work now    stdin: { v, target: { session_id, window_id, block_id, label, cwd },
              client: { id, remote, device }, screen, ports, tabs }
              stdout: { v, context, target, client, views, rows }: the menu,
              its submenus (views of the same answer) and each row's action
  work text   stdin: { v, text, from, answer }: the free-text pick for text no category
              matched: { view, rows } (matches from the answer, then actions by shape)
  work find   stdin: { v, kind: files|issues, text, target, repo, client, from }: { view, rows }
  work pane   <job>: runs Ask's program in a pane and shows its answer
  work act    stdin: { v, id, action, client }: checks the row's captured tab
              (and PR head, runs) again, then acts; { ok, stale?, notice?, select? }

  Every answer is JSON. Exit: 0 done, 1 error, 2 an action this work doesn't know.";

fn read_stdin() -> String {
    let mut s = String::new();
    let _ = std::io::stdin().read_to_string(&mut s);
    s
}

/// A sibling CLI (wt, ql, rxo): next to this binary ($WORK_SIBLINGS: in
/// that folder, for tests).
pub fn sibling(name: &str) -> String {
    let dir = match std::env::var("WORK_SIBLINGS").ok().filter(|d| !d.is_empty()) {
        Some(d) => Some(PathBuf::from(d)),
        None => std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)),
    };
    dir.map(|d| d.join(name)).filter(|p| p.exists()).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| name.into())
}

/// The asking app, as the CLIs learn it from the environment (no rex call each).
pub fn client_env(client: &Value) -> Vec<(String, String)> {
    let mut env = Vec::new();
    if let (Some(id), Some(remote)) = (s(client, "id"), client.get("remote").and_then(Value::as_bool)) {
        env.push(("REX_MODS_CLIENT_ID".into(), id.to_string()));
        env.push(("REX_MODS_CLIENT_REMOTE".into(), if remote { "1" } else { "0" }.into()));
        if let Some(d) = s(client, "device") {
            env.push(("REX_MODS_CLIENT_DEVICE".into(), d.into()));
        }
    }
    env
}

/// Run a sibling CLI with --json: its answer, or None when it failed.
pub fn cli(name: &str, args: &[String], stdin: Option<&str>, env: &[(String, String)], timeout: u64) -> Option<Value> {
    let mut argv: Vec<String> = args.to_vec();
    argv.push("--json".into());
    let mut o = Opts::timeout(timeout);
    if let Some(i) = stdin {
        o = o.input(i.as_bytes());
    }
    for (k, v) in env {
        o = o.env(k, v);
    }
    let r = run(&sibling(name), &argv, o);
    if r.code != 0 {
        return None;
    }
    serde_json::from_str(&r.stdout).ok()
}

/// How long work now waits for a source it has an earlier answer for, in
/// ms ($WORK_DEADLINE_MS).
fn deadline_ms() -> u64 {
    std::env::var("WORK_DEADLINE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(200)
}

/// A slow source (ql links, rxo list): its answer when it comes within the
/// deadline; else the last answer it gave for the same key (cached, with
/// cached: true) while it carries on detached and writes the next. With no
/// earlier answer it's waited for (up to timeout). The run is `sh` writing
/// the answer to a temp file and renaming it into the cache, so it finishes
/// on its own after work has answered. stdin: written to a file the run
/// reads; cleanup: a file it removes when done.
fn source(name: &str, args: &[String], stdin: Option<&str>, env: &[(String, String)], key: &str, cleanup: Option<&str>, timeout: u64) -> Option<Value> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let dir = format!("{}/work", rexmods::config::paths().cache);
    let _ = std::fs::create_dir_all(&dir);
    prune(&dir, 7 * 24 * 3600);
    let file = format!("{dir}/{name}-{}.json", rexmods::util::sha1_hex(key.as_bytes()));
    let tag = format!("{}-{name}", std::process::id());
    let input = stdin.and_then(|i| {
        let f = format!("{dir}/{tag}.in");
        std::fs::write(&f, i).is_ok().then_some(f)
    });
    let last = || std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    const SCRIPT: &str = r#"in=$1 out=$2 tmp=$3 rm=$4; shift 4
"$@" < "${in:-/dev/null}" > "$tmp"; c=$?
rm -f "$in" "$rm"
if [ "$c" = 0 ]; then mv -f "$tmp" "$out"; else rm -f "$tmp"; fi
exit "$c""#;
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg(SCRIPT).arg("sh");
    cmd.arg(input.as_deref().unwrap_or("")).arg(&file).arg(format!("{dir}/{tag}.tmp")).arg(cleanup.unwrap_or(""));
    cmd.arg(sibling(name)).args(args).arg("--json");
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).env("PATH", rexmods::sys::full_path(None)).process_group(0);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let Ok(mut child) = cmd.spawn() else { return None };
    let had = std::path::Path::new(&file).exists();
    let wait = Duration::from_millis(if had { deadline_ms() } else { timeout });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return if st.success() { last() } else { None },
            Ok(None) if start.elapsed() < wait => std::thread::sleep(Duration::from_millis(5)),
            Ok(None) if had => {
                // Past the deadline: the last answer; the run carries on.
                return last().map(|mut v| {
                    v["cached"] = json!(true);
                    v
                });
            }
            _ => {
                let _ = child.kill();
                return None;
            }
        }
    }
}

/// Files in the folder (not its subfolders) not written for `max_age` seconds go.
fn prune(dir: &str, max_age: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let old =
            e.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() > max_age);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// wt suggest answered for a repo (not ~): there's a worktree or main checkout to ask git about.
fn context_is_worktree(suggest: &Option<Value>) -> bool {
    suggest.as_ref().is_some_and(|x| x.get("repo").is_some_and(|r| !r.is_null()))
}

fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

/// work now: ask wt, ql and rxo at once (each answers from its cache), then build.
fn now(req: &Value, inputs: bool) -> Result<Value, String> {
    if req.get("v").and_then(Value::as_i64) != Some(menu::V) {
        return Err(format!("work now speaks v{}; the request is {}", menu::V, req.get("v").map(|v| v.to_string()).unwrap_or("unversioned".into())));
    }
    let t = req.get("target").cloned().unwrap_or(json!({}));
    let cwd = s(&t, "cwd").filter(|c| !c.is_empty()).map(String::from).unwrap_or_else(home);
    let client = req.get("client").cloned().unwrap_or(json!({}));
    let env = client_env(&client);
    let with_client = |mut a: Vec<String>| {
        if let Some(c) = s(&client, "id") {
            a.push("--client".into());
            a.push(c.into());
        }
        a
    };
    // rxo reads the screen from a file (the run removes it when done).
    let screen = req.get("screen").and_then(Value::as_str).unwrap_or("");
    let file: PathBuf = std::env::temp_dir().join(format!("rex-mods-work-{}.txt", std::process::id()));
    let screen_file = std::fs::write(&file, screen).is_ok().then(|| file.to_string_lossy().into_owned());
    let extra = json!({ "ports": req.get("ports").cloned().unwrap_or(Value::Null), "screen": screen }).to_string();
    let label = s(&t, "label").unwrap_or("").to_string();
    // The answers kept for the next press: per folder and device.
    let key = format!("{cwd}\0{}", client.get("remote").and_then(Value::as_bool).unwrap_or(false));
    let mut ql_env = env.clone();
    ql_env.push(("REX_MODS_PROBE_MS".into(), "100".into()));
    let (suggest, mut links, list) = std::thread::scope(|sc| {
        let a = sc.spawn(|| cli("wt", &with_client(vec!["suggest".into(), "--cwd".into(), cwd.clone()]), None, &env, 8000));
        let b = sc.spawn(|| {
            let mut a = vec!["links".into(), cwd.clone(), "--stdin".into()];
            if !label.is_empty() {
                a.push("--tab".into());
                a.push(label.clone());
            }
            // Keyed without the label: it passes through (--tab), so the last answer
            // for this folder still stands in when the label changed.
            source("ql", &with_client(a), Some(&extra), &ql_env, &key, None, 8000)
        });
        let mut la = vec!["list".into(), "--cwd".into(), cwd.clone()];
        if let Some(f) = &screen_file {
            la.push("--screen-file".into());
            la.push(f.clone());
        }
        let d = source("rxo", &with_client(la), None, &env, &key, screen_file.as_deref(), 8000);
        (a.join().ok().flatten(), b.join().ok().flatten(), d)
    });
    // An earlier answer stood in for a slow source: the menu says loading.
    let is_cached = |x: &Option<Value>| x.as_ref().is_some_and(|v| v.get("cached") == Some(&json!(true)));
    let cached = is_cached(&links) || is_cached(&list);
    if let Some(l) = links.as_mut().filter(|l| l.get("cached") == Some(&json!(true))) {
        l["loading"] = json!(true);
    }
    // ql links answers with the folder's status too (PR head and checks, Linear, git).
    let status = links.as_ref().and_then(|l| l.get("status")).filter(|s| !s.is_null()).cloned();
    // A tab outside any repo: every known repo's worktrees, PRs and issues.
    let repos: Vec<Value> = match suggest.as_ref().filter(|x| x.get("repo").is_none_or(Value::is_null)) {
        Some(x) => {
            let roots: Vec<String> = as_arr(x.get("repos").unwrap_or(&Value::Null)).iter().filter_map(|r| s(r, "root").map(String::from)).take(8).collect();
            rexmods::sys::pool(&roots, 8, |root, _| cli("wt", &with_client(vec!["suggest".into(), "--repo".into(), root.clone()]), None, &env, 8000))
                .into_iter()
                .flatten()
                .collect()
        }
        None => vec![],
    };
    let h = home();
    // How far this worktree is behind its base: one git call, and only in a worktree tab.
    let step_facts = if context_is_worktree(&suggest) { next::extra(status.as_ref(), &cwd) } else { None };
    let mut out = menu::build(&menu::In {
        req,
        suggest: suggest.as_ref(),
        links: links.as_ref(),
        list: list.as_ref(),
        status: status.as_ref(),
        repos: &repos,
        home: &h,
        next: step_facts.as_ref(),
    });
    if cached {
        out["loading"] = json!(true);
    }
    // --inputs: what the answer was built from too (for fixtures).
    if inputs {
        out["inputs"] = json!({ "suggest": suggest, "links": links, "list": list, "status": status, "repos": repos, "home": h, "next": step_facts });
    }
    Ok(out)
}

/// work text: stdin { v, text, from, answer }: the free-text pick for text that matched no category.
fn text_cmd(r: &Value) -> Value {
    let answer = r.get("answer").cloned().unwrap_or(Value::Null);
    let dir = answer["target"]["path"].as_str().unwrap_or("").to_string();
    let on_path = |w: &str| {
        !w.is_empty() && !w.contains('/') && rexmods::sys::full_path(None).split(':').any(|d| std::fs::metadata(format!("{d}/{w}")).is_ok_and(|m| m.is_file()))
    };
    let resolve = |p: &str| -> Option<String> {
        let abs = if p.starts_with('/') { p.to_string() } else { format!("{dir}/{}", p.trim_start_matches("./")) };
        if std::fs::metadata(&abs).is_ok_and(|m| m.is_file()) {
            return Some(abs);
        }
        let ls = run("git", &["ls-files", "-co", "--exclude-standard"], Opts::timeout(2000).cwd(&dir));
        let tail = format!("/{}", p.trim_start_matches("./"));
        let mut hit = ls.stdout.lines().filter(|l| *l == p || l.ends_with(&tail));
        hit.next().map(|l| format!("{dir}/{l}"))
    };
    // One Linear request, cut short at 3 s: the pick still opens when Linear is slow.
    // Only in a repo that gets Linear (settings linear.githubOrgs).
    let owner = answer["repo"]["slug"].as_str().and_then(|s| s.split('/').next()).map(String::from);
    let issue = |key: &str| -> Option<Value> {
        if !rexmods::config::linear_for(&rexmods::config::read_settings(), owner.as_deref()) {
            return None;
        }
        rexmods::sys::set_deadline(rexmods::sys::now_ms() + 3000);
        rexmods::linear::issue_status(&[key.to_string()]).ok().and_then(|m| m.get(key).cloned()).filter(|v| !v.is_null())
    };
    let env = text::Env {
        on_path: &on_path,
        resolve: &resolve,
        claude: on_path("claude") && agents::enabled("claude"),
        codex: on_path("codex") && agents::enabled("codex"),
        issue: &issue,
    };
    text::build(&answer, r.get("text").and_then(Value::as_str).unwrap_or(""), r.get("from").and_then(Value::as_str).unwrap_or("menu"), &env)
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    rexmods::sys::guard("work", true, None);
    let cmd = argv.first().map(String::as_str).unwrap_or("");
    let parsed = || serde_json::from_str::<Value>(&read_stdin()).map_err(|e| format!("Bad JSON on stdin: {e}"));
    let (out, code) = match cmd {
        "now" => match parsed().and_then(|r| now(&r, argv.iter().any(|a| a == "--inputs"))) {
            Ok(v) => (v, 0),
            Err(e) => (json!({ "error": e }), 1),
        },
        "text" => match parsed() {
            Ok(r) => (text_cmd(&r), 0),
            Err(e) => (json!({ "error": e }), 1),
        },
        "log" => std::process::exit(faillog::main(&argv[1..])),
        "pane" => std::process::exit(agents::pane_main(argv.get(1).map(String::as_str).unwrap_or(""))),
        "find" => match parsed() {
            Ok(r) => (find::find(&r), 0),
            Err(e) => (json!({ "error": e }), 1),
        },
        "act" => match parsed() {
            Ok(r) => act::act(&r),
            Err(e) => (json!({ "ok": false, "error": e }), 1),
        },
        "" | "help" | "--help" => {
            println!("{HELP}");
            std::process::exit(0);
        }
        other => (json!({ "error": format!("Unknown command \"{other}\" (work help)") }), 1),
    };
    println!("{out}");
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::prune;

    #[test]
    fn prune_removes_only_files_older_than_the_age() {
        let d = format!("{}/work-prune-{}", std::env::temp_dir().to_string_lossy(), std::process::id());
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(format!("{d}/claude")).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(8 * 24 * 3600);
        for (name, age) in [("ql-old.json", Some(old)), ("rxo-new.json", None)] {
            let p = format!("{d}/{name}");
            std::fs::write(&p, "{}").unwrap();
            if let Some(t) = age {
                std::fs::File::options().write(true).open(&p).unwrap().set_modified(t).unwrap();
            }
        }
        prune(&d, 7 * 24 * 3600);
        assert!(!std::path::Path::new(&format!("{d}/ql-old.json")).exists());
        assert!(std::path::Path::new(&format!("{d}/rxo-new.json")).exists());
        assert!(std::path::Path::new(&format!("{d}/claude")).is_dir(), "subfolders are left to their owners");
        let _ = std::fs::remove_dir_all(&d);
    }
}
