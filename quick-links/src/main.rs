// ql: quick-links for Rex. The tab labels' text, the Links palette's items,
// re-running failed checks. Lookups come from a cache that a detached
// `ql refresh` keeps (one at a time), so nothing here waits on the network.
mod format;
mod labels;
mod lookup;
mod probe;

/// How long the TLS probe of a tab's dev servers may take, in ms
/// ($REX_MODS_PROBE_MS; work asks for less: its first view can't wait).
fn probe_ms() -> u64 {
    std::env::var("REX_MODS_PROBE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(300)
}
mod status;
#[cfg(test)]
mod tests;
mod url;

use std::io::Read;

use serde_json::{json, Value};

use rexmods::config::read_settings;
use rexmods::open::{at_of, client_of, copied_words, open_for, Client};
use rexmods::store::forget;
use rexmods::sys::{now_ms, run, Opts};
use rexmods::tabs::{prune_tabs, read_tabs, update_tabs};
use rexmods::util::{as_arr, pretty, s, truthy};

use format::{check_facts, label_text, link_items, port_items, screen_text, screen_urls, tpl, LinkOpts};
use status::{statuses, Entry};

const HELP: &str = r#"ql: quick-links for Rex

  ql status [path]            repo, branch, ↑↓±, PR + CI + review, Linear, project, preview, links
  ql label [path]             the tab label: MOSS-438 · #1221 ✓ approved · ↑2 ±3
  ql labels                   (stdin: [{session_id, window_id, label, cwd, live}], or { tabs, alive: [window IDs], active: [window IDs you're on] }) the labels to set
  ql links [path] [--tab LABEL] [--client C] [--stdin]
                              the Links palette's items (stdin: {ports, screen} of the tab);
                              remote: asked from another device (device: its name)
  ql rerun [path]             re-run the PR's failed checks
  ql edit [path]              open the folder in your editor
  ql open URL [--client C] [--session S --block B]
                              open a URL: macOS open here, rex open in an app on another device;
                              when that app refuses, copy it to the clipboard through the terminal

  --json   JSON output (errors too: {"error": ...})
Exit: 0 done, 1 error."#;

// --window: still accepted (a Rex that loaded an older quick-links.lua passes it).
const VALUED: [&str; 7] = ["window", "session", "block", "client", "jobs", "lock", "tab"];
const FLAGS: [&str; 4] = ["json", "help", "quiet", "stdin"];

struct Args {
    cmd: Option<String>,
    pos: Vec<String>,
    vals: Vec<(String, String)>,
    flags: Vec<String>,
}

impl Args {
    fn get(&self, k: &str) -> Option<&str> {
        self.vals.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    fn has(&self, k: &str) -> bool {
        self.flags.iter().any(|f| f == k)
    }
}

type Res<T> = Result<T, String>;

fn parse_args(argv: &[String]) -> Res<Args> {
    let mut a = Args { cmd: argv.first().cloned(), pos: vec![], vals: vec![], flags: vec![] };
    let rest = argv.get(1..).unwrap_or(&[]);
    let mut i = 0;
    while i < rest.len() {
        let x = &rest[i];
        i += 1;
        let Some(body) = x.strip_prefix("--").filter(|_| x != "--") else {
            a.pos.push(x.clone());
            continue;
        };
        let (name, inline) = match body.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (body, None),
        };
        if VALUED.contains(&name) {
            let v = match inline {
                Some(v) => v,
                None => {
                    let v = rest.get(i).cloned().ok_or_else(|| format!("--{name} needs a value"))?;
                    i += 1;
                    v
                }
            };
            a.vals.push((name.into(), v));
        } else if FLAGS.contains(&name) {
            a.flags.push(name.into());
        } else {
            return Err(format!("Unknown option --{name} (ql help)"));
        }
    }
    Ok(a)
}

fn read_stdin() -> String {
    let mut s = String::new();
    let _ = std::io::stdin().read_to_string(&mut s);
    s
}

fn parse_json(text: &str, empty: &str) -> Res<Value> {
    serde_json::from_str(if text.trim().is_empty() { empty } else { text }).map_err(|e| format!("Bad JSON: {e}"))
}

fn cwd() -> String {
    std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| ".".into())
}

/// One folder's status, kicking off a refresh of what's due.
fn one(path: &str) -> Res<Value> {
    let r = statuses(&[Entry { path: Some(path.into()), live: true }], now_ms()).remove(0);
    if r.unread {
        return Err(format!("git didn't answer for {path} (try again)"));
    }
    let s = r.st.ok_or_else(|| format!("{path} isn't in a git repo"))?;
    lookup::start_refresh(&r.jobs);
    Ok(s)
}

/// What a command answers: out for --json, text otherwise.
struct Answer {
    out: Option<Value>,
    text: String,
}

fn answer(out: Value, text: impl Into<String>) -> Res<Answer> {
    Ok(Answer { out: Some(out), text: text.into() })
}

fn port_of(u: &str) -> Option<i64> {
    url::parse(u).map(|x| x.port_number())
}

fn main_cmd(argv: &[String]) -> Res<Answer> {
    let a = parse_args(argv)?;
    let cmd = a.cmd.as_deref().unwrap_or("");
    if cmd.is_empty() || cmd == "help" || a.has("help") {
        return Ok(Answer { out: None, text: HELP.into() });
    }
    let path = || a.pos.first().cloned().unwrap_or_else(cwd);
    match cmd {
        "status" => {
            let s = one(&path())?;
            let text = pretty(&s);
            answer(s, text)
        }
        "label" => {
            let s = one(&path())?;
            let l = label_text(&s);
            answer(json!({ "label": l }), l.unwrap_or_default())
        }
        "labels" => {
            // stdin: the tabs, or { tabs, alive } from a sweep of every
            // session (alive: all its window IDs; tabs.json forgets the others).
            let input = parse_json(&read_stdin(), "[]")?;
            let tabs: Vec<Value> = match &input {
                Value::Array(t) => t.clone(),
                other => other.get("tabs").map(as_arr).unwrap_or(&[]).to_vec(),
            };
            if let Some(alive) = input.get("alive").and_then(Value::as_array) {
                prune_tabs(&alive.iter().map(|x| tpl(Some(x))).collect::<Vec<_>>());
            }
            let entries: Vec<Entry> = tabs.iter().map(|t| Entry { path: s(t, "cwd").map(String::from), live: truthy(t.get("live")) }).collect();
            let results = statuses(&entries, now_ms());
            let jobs: Vec<Value> = results.iter().flat_map(|r| r.jobs.clone()).collect();
            // Tabs git didn't answer for keep their labels (no status: no change).
            let unread = results.iter().filter(|r| r.unread).count();
            // A sweep that got nothing from git asks the updater to wait longer.
            let backoff = status::next_backoff(input.get("backoff").and_then(Value::as_u64).unwrap_or(0), unread == 0);
            let sts: Vec<Option<Value>> = results.into_iter().map(|r| r.st).collect();
            let known = read_tabs();
            // The label dot: what changed to something that wants you, set here, cleared on the tab you're on.
            let active: Vec<String> = input.get("active").map(as_arr).unwrap_or(&[]).iter().map(|x| tpl(Some(x))).collect();
            let notify = labels::notify_of(&rexmods::config::read_json(&rexmods::config::paths().config).unwrap_or(json!({})));
            let mut patches = labels::dot_patches(&tabs, &sts, &known, &active, &notify);
            let dots: Vec<String> = tabs
                .iter()
                .map(|t| tpl(t.get("window_id")))
                .filter(|w| patches.get(w).and_then(|p| p.get("dot")).or_else(|| known.get(w).and_then(|k| k.get("dot"))).is_some_and(|d| truthy(Some(d))))
                .collect();
            let set = labels::plan_labels(&tabs, &sts, &known, &dots);
            for x in &set {
                let wid = tpl(x.get("window_id"));
                let owner = known.get(&wid).and_then(|k| k.get("owner")).filter(|o| !o.is_null()).cloned().unwrap_or(json!("quick-links"));
                let base = x["label"].as_str().map(|l| l.strip_prefix(labels::DOT).unwrap_or(l)).unwrap_or("");
                let mut p = patches.get(&wid).cloned().unwrap_or(json!({}));
                p["lastLabel"] = json!(base);
                p["owner"] = owner;
                patches.insert(wid, p);
            }
            if !patches.is_empty() {
                update_tabs(&patches);
            }
            let refreshing = lookup::start_refresh(&jobs);
            let text = set.iter().map(|x| format!("{} {}", tpl(x.get("window_id")), tpl(x.get("label")))).collect::<Vec<_>>().join("\n");
            answer(json!({ "set": set, "jobs": jobs.len(), "refreshing": refreshing, "unread": unread, "backoff": backoff }), text)
        }
        "backoff" => {
            // ql backoff PREV clean|unclean: the rule, for a sweep that never got an answer.
            let prev = a.pos.first().and_then(|p| p.parse().ok()).unwrap_or(0);
            let next = status::next_backoff(prev, a.pos.get(1).map(String::as_str) == Some("clean"));
            answer(json!({ "backoff": next }), next.to_string())
        }
        "links" => {
            // --stdin: { ports: [ports replies of the tab's terminals], screen: "the focused terminal's text" }.
            let extra = if a.has("stdin") { parse_json(&read_stdin(), "{}")? } else { json!({}) };
            let p = path();
            let r = statuses(&[Entry { path: Some(p.clone()), live: true }], now_ms()).remove(0);
            let st = r.st;
            lookup::start_refresh(&r.jobs);
            // Asked from another device (the phone): nothing that only happens on this Mac.
            let c = match a.get("client").filter(|c| !c.is_empty()) {
                Some(cl) => client_of(Some(cl)),
                None => Client::here(),
            };
            let remote = c.is_remote();
            let ports = extra.get("ports").cloned().unwrap_or(Value::Null);
            let screen = extra.get("screen").cloned().unwrap_or(Value::Null);
            // Dev servers the screen doesn't name a URL for: https if they answer TLS.
            let shown = screen_urls(&screen_text(&screen));
            let unnamed: Vec<i64> = port_items(&ports, &[], &[])
                .iter()
                .filter_map(|it| s(it, "id").and_then(|id| id.get(5..)?.parse().ok()))
                .filter(|p| !shown.iter().any(|u| port_of(u) == Some(*p)))
                .collect();
            let tls = if unnamed.is_empty() { vec![] } else { probe::tls_ports(&unnamed, probe_ms()) };
            let editor = read_settings().editor.name;
            let fallback = json!({ "path": p, "root": null });
            let items = link_items(st.as_ref().unwrap_or(&fallback), &LinkOpts { editor: &editor, ports, screen, remote, tls_ports: tls, tab: a.get("tab") });
            if items.is_empty() {
                return Err("Nothing to open here: not a repo, no dev servers or links on screen".into());
            }
            let text = items
                .iter()
                .map(|i| {
                    let title = tpl(i.get("title"));
                    match i.get("url").filter(|u| truthy(Some(u))) {
                        Some(u) if tpl(Some(u)) != title => format!("{title}  {}", tpl(Some(u))),
                        _ => title,
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            let g = |k: &str| st.as_ref().and_then(|x| x.get(k)).cloned().unwrap_or(Value::Null);
            let loading = st.as_ref().is_some_and(|x| truthy(x.get("loading")));
            // status: the facts behind the rows (PR head and checks, Linear, git), for ⌘E.
            answer(
                json!({ "name": g("name"), "root": g("root"), "path": p, "loading": loading, "remote": remote, "device": c.name, "items": items, "status": st }),
                text,
            )
        }
        "rerun" => {
            let s = one(&path())?;
            let pr = &s["pr"];
            let runs = if pr.get("state").and_then(Value::as_str) == Some("OPEN") {
                check_facts(pr.get("statusCheckRollup").unwrap_or(&Value::Null)).runs
            } else {
                vec![]
            };
            if runs.is_empty() {
                return Err("No failed GitHub Actions runs to re-run".into());
            }
            let slug = format!("{}/{}", tpl(s["repo"].get("owner")), tpl(s["repo"].get("repo")));
            let repo = pr.get("repo").filter(|r| !r.is_null()).map(|r| tpl(Some(r))).unwrap_or_else(|| slug.clone());
            let mut errors = Vec::new();
            for id in &runs {
                let r = run("gh", &["run", "rerun", id, "--failed", "-R", &repo], Opts::timeout(30_000));
                if r.code != 0 {
                    let e = r.stderr.trim();
                    errors.push(if e.is_empty() { format!("gh run rerun {id} failed") } else { e.to_string() });
                }
            }
            forget("prs", &format!("{slug}#{}", tpl(s.get("branch"))));
            if !errors.is_empty() {
                return Err(errors.join("; "));
            }
            let n = runs.len();
            answer(json!({ "rerun": runs }), format!("Re-running {n} failed run{}", if n == 1 { "" } else { "s" }))
        }
        "edit" => {
            let p = path();
            let ed = read_settings().editor;
            let mut tries: Vec<(String, Vec<String>)> = Vec::new();
            if let Some(c) = ed.command.as_ref().filter(|c| !c.is_empty()) {
                tries.push((c[0].clone(), c[1..].iter().map(|x| x.replace("{path}", &p)).collect()));
            }
            if let Some(cli) = ed.cli.as_ref().filter(|c| !c.is_empty()) {
                tries.push((cli.clone(), vec![p.clone()]));
            }
            if let Some(app) = ed.app.as_ref().filter(|c| !c.is_empty()) {
                tries.push(("open".into(), vec!["-a".into(), app.clone(), p.clone()]));
            }
            for (c, args) in &tries {
                if run(c, args, Opts::timeout(15_000)).code == 0 {
                    return answer(json!({ "opened": p, "editor": ed.name }), format!("Opened in {}", ed.name));
                }
            }
            Err(format!("Couldn't open {p} in {}", ed.name))
        }
        "open" => {
            let url = a.pos.first().filter(|u| !u.is_empty()).ok_or("ql open needs a URL")?;
            let at = at_of(a.get("session"), a.get("block"));
            let r = open_for(url, a.get("client"), None, at.as_ref()).map_err(|e| e.message)?;
            let mut out = json!({ "opened": url });
            if let Some(o) = r.to_json().as_object() {
                for (k, v) in o {
                    out[k] = v.clone();
                }
            }
            let notice = (r.how == "copied").then(|| copied_words(r.device.as_deref()));
            if let Some(n) = &notice {
                out["notice"] = json!(n);
            }
            let text = notice.unwrap_or_else(|| format!("Opened {url}"));
            answer(out, text)
        }
        "refresh" => {
            let done = (|| -> Res<()> {
                let jobs = parse_json(a.get("jobs").unwrap_or("[]"), "[]")?;
                lookup::refresh(as_arr(&jobs));
                // What was asked for meanwhile (a few rounds at most).
                for _ in 0..5 {
                    let more = lookup::take_queue();
                    if more.is_empty() {
                        break;
                    }
                    lookup::refresh(&more);
                }
                Ok(())
            })();
            if let Some(lock) = a.get("lock") {
                let _ = std::fs::remove_file(lock);
            }
            done?;
            answer(json!({ "ok": true }), "")
        }
        _ => Err(format!("Unknown command \"{cmd}\" (ql help)")),
    }
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let json = argv.iter().any(|a| a == "--json");
    // The label paths have a safe answer: change nothing.
    let fallback = match argv.first().map(String::as_str) {
        Some("labels") if json => Some(json!({ "set": [], "jobs": 0, "refreshing": false, "unread": 0 }).to_string()),
        Some("label") => Some(if json { json!({ "label": null }).to_string() } else { String::new() }),
        _ => None,
    };
    rexmods::sys::raise_nofile();
    rexmods::sys::guard("ql", json, fallback);
    // Which branch words are Linear issue IDs: the workspace's teams, when cached.
    rexmods::names::set_teams(rexmods::linear::cached_teams().as_deref());
    match main_cmd(&argv) {
        Ok(r) => {
            if json {
                println!("{}", r.out.unwrap_or(json!({})));
            } else if !r.text.is_empty() {
                println!("{}", r.text);
            }
            std::process::exit(0);
        }
        Err(e) => {
            if json {
                println!("{}", json!({ "error": e }));
            } else {
                eprintln!("ql: {e}");
            }
            std::process::exit(1);
        }
    }
}
