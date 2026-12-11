// rxo: what the Open… palette lists for a terminal, and opening a pick. Run rxo help.
mod base;
mod editor;
mod format;
mod list;
mod paths;
mod re;
mod screen;

use serde_json::{json, Map, Value};

use rexmods::open::{client_of, Client};
use rexmods::rexcli::rex_bin;
use rexmods::sys::{now_ms, run, set_deadline, Error, Opts, Res};

const HELP: &str = "rxo: changed files, markdown and paths on screen, for a terminal's folder

  rxo list [path] [--cwd D] [--session S --block B] [--screen-file F] [--client C]
      every view in one answer: { root, name, base, editor, remote, device, counts, items };
      the screen is the block's (rex capture) or the file's text; remote: the client
      is on another device (device: its name), where picks open
  rxo open <path> [--line N] [--col N] [--kind changed|markdown|screen] [--client C] [--session S --block B]
      markdown: the default app (macOS open); else the configured editor at
      the line, else the default app. A client on another machine gets rex open,
      run in --block (the app downloads the file through it); if it refuses
      (or rex open fails), the file opens in less in a pane beside --block,
      zoomed for another device.

  --json   JSON output (errors too: {\"error\": ...})";

const FLAGS: [&str; 2] = ["json", "help"];
const VALUED: [&str; 10] = ["cwd", "session", "block", "screen-file", "line", "col", "kind", "client", "branch", "lock"];

struct Args {
    cmd: Option<String>,
    pos: Vec<String>,
    f: Map<String, Value>,
}

impl Args {
    fn get(&self, k: &str) -> Option<&str> {
        self.f.get(k).and_then(Value::as_str)
    }
}

fn parse_args(argv: &[String]) -> Res<Args> {
    let cmd = argv.first().cloned();
    let rest = argv.get(1..).unwrap_or(&[]);
    let (mut pos, mut f) = (Vec::new(), Map::new());
    let mut i = 0;
    while i < rest.len() {
        let a = &rest[i];
        if !a.starts_with("--") || a == "--" {
            pos.push(a.clone());
            i += 1;
            continue;
        }
        let body = &a[2..];
        let (name, inline) = match body.find('=') {
            Some(e) => (&body[..e], Some(body[e + 1..].to_string())),
            None => (body, None),
        };
        if VALUED.contains(&name) {
            let v = match inline {
                Some(v) => v,
                None => {
                    i += 1;
                    rest.get(i).cloned().ok_or_else(|| Error::wt(format!("--{name} needs a value")))?
                }
            };
            f.insert(name.into(), json!(v));
        } else if FLAGS.contains(&name) {
            f.insert(name.into(), json!(true));
        } else {
            return Err(Error::wt(format!("Unknown option --{name} (rxo help)")));
        }
        i += 1;
    }
    Ok(Args { cmd, pos, f })
}

/// The block's screen and scrollback; "" when rex can't give it.
fn capture(session: &str, block: &str) -> String {
    let r = run(&rex_bin(), &["capture", "-s", session, "-b", block, "--unwrap"], Opts::timeout(4000));
    if r.code == 0 {
        r.stdout
    } else {
        String::new()
    }
}

fn num(v: Option<&str>, name: &str) -> Res<Option<u64>> {
    let Some(v) = v else { return Ok(None) };
    let t = v.trim();
    // Number(v): "" is 0, "1e2" is 100; it must be a whole number from 1.
    let n: f64 = if t.is_empty() { 0.0 } else { t.parse().unwrap_or(f64::NAN) };
    if !(n.fract() == 0.0 && n >= 1.0 && n.is_finite()) {
        return Err(Error::wt(format!("--{name} takes a line number")));
    }
    Ok(Some(n as u64))
}

fn cwd() -> String {
    std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

enum Out {
    Help,
    Json(&'static str, Value),
}

fn main_(argv: &[String]) -> Res<Out> {
    let a = parse_args(argv)?;
    let cmd = a.cmd.as_deref();
    // A time budget (see sys::run): no git or rex call outlives it, so the
    // palette action stays under Rex's 30 s.
    match cmd {
        Some("list") => set_deadline(now_ms() + 7500),
        Some("open") => set_deadline(now_ms() + 10_000),
        _ => {}
    }
    match cmd {
        Some("list") => {
            let dir = paths::resolve1(a.get("cwd").or(a.pos.first().map(String::as_str)).unwrap_or(&cwd()));
            let screen = if let Some(file) = a.get("screen-file") {
                std::fs::read(file).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| Error::plain(format!("{e}, open '{file}'")))?
            } else if let (Some(s), Some(b)) = (a.get("session").filter(|s| !s.is_empty()), a.get("block").filter(|b| !b.is_empty())) {
                capture(s, b)
            } else {
                String::new()
            };
            let client = a.get("client").filter(|c| !c.is_empty());
            let (mut out, c) = rexmods::sys::join2(|| list::list_all(&dir, &screen), || if client.is_some() { client_of(client) } else { Client::here() });
            out.insert("remote".into(), json!(c.is_remote()));
            out.insert("device".into(), json!(c.name));
            Ok(Out::Json("list", Value::Object(out)))
        }
        Some("open") => {
            let Some(p) = a.pos.first() else { return Err(Error::wt("Name a file to open")) };
            let path = paths::resolve1(p);
            let out = editor::open_file(editor::OpenFile {
                path: &path,
                line: num(a.get("line"), "line")?,
                col: num(a.get("col"), "col")?,
                kind: a.get("kind"),
                client: a.get("client"),
                session: a.get("session"),
                block: a.get("block"),
            })?;
            Ok(Out::Json("open", out))
        }
        Some("base-refresh") => {
            // Detached by list (base.rs): asks gh what the palette won't wait for.
            let top = paths::resolve1(a.get("cwd").unwrap_or(""));
            let out = base::refresh_base(&top, a.get("branch").unwrap_or(""));
            if let Some(lock) = a.get("lock") {
                let _ = std::fs::remove_file(lock);
            }
            Ok(Out::Json("base-refresh", out))
        }
        None | Some("help") | Some("--help") => Ok(Out::Help),
        Some(other) => Err(Error::wt(format!("Unknown command {other} (rxo help)"))),
    }
}

fn human(cmd: &str, out: &Value) -> String {
    match cmd {
        "list" => {
            let lines: Vec<String> = out["items"]
                .as_array()
                .map(|a| a.as_slice())
                .unwrap_or(&[])
                .iter()
                .map(|i| {
                    let kind = i["kind"].as_str().unwrap_or("");
                    let line = i.get("line").and_then(Value::as_u64).filter(|l| *l > 0).map(|l| format!(":{l}")).unwrap_or_default();
                    let detail = i.get("detail").and_then(Value::as_str).filter(|d| !d.is_empty()).map(|d| format!("  [{d}]")).unwrap_or_default();
                    format!("{kind:<8} {}{line}{detail}", i["path"].as_str().unwrap_or(""))
                })
                .collect();
            if lines.is_empty() {
                "Nothing to open".into()
            } else {
                lines.join("\n")
            }
        }
        "open" => {
            let ed = out.get("editor").and_then(Value::as_str).filter(|e| !e.is_empty());
            let tail = match ed {
                Some(e) => format!(" in {e}"),
                None if out["how"] == "pane" => " in a pane".into(),
                None => String::new(),
            };
            format!("Opened {}{tail}", out["path"].as_str().unwrap_or(""))
        }
        _ => out.to_string(),
    }
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let json = argv.iter().any(|a| a == "--json");
    rexmods::sys::raise_nofile();
    rexmods::sys::guard("rxo", json, None);
    match main_(&argv) {
        Ok(Out::Help) => println!("{HELP}"),
        Ok(Out::Json(cmd, out)) => println!("{}", if json { out.to_string() } else { human(cmd, &out) }),
        Err(e) => {
            if json {
                println!("{}", json!({ "error": e.message }));
            } else {
                eprintln!("{}", e.message);
            }
            std::process::exit(if e.wt { e.code } else { 1 });
        }
    }
}
