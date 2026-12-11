// What the Open… palette lists for a terminal's folder: its worktree's
// changed files, its markdown, and the files printed on screen. One answer
// feeds every view. Git output is read with -z, so names with spaces,
// quotes or accents stay whole.
use std::collections::{HashMap, HashSet};

use serde_json::{json, Map, Value};

use rexmods::config::{read_cache, read_settings, write_cache};
use rexmods::names::{drop_filler, linear_id, project_slug, set_teams};
use rexmods::store::read_store;
use rexmods::sys::{env_set, git, join2, now_ms, Out};

use crate::base::{decide_base, default_base_of, finish, has_ref, recorded_bases, recorded_of, Base, T};
use crate::format::{age, change_detail, icon_for};
use crate::paths::{basename, dirname};
use crate::screen::{parse_screen, resolve_screen};

/// A file's mtime in ms (with its fraction, as Node's mtimeMs), or None.
pub fn mtime(p: &str) -> Option<f64> {
    let t = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs_f64() * 1000.0,
        Err(e) => -e.duration().as_secs_f64() * 1000.0,
    })
}

fn split0(s: &str) -> Vec<&str> {
    s.split('\0').collect()
}

/// `git status --porcelain=v2 -z` -> [(path, kind)]; kind A M D R C U or ?
/// (untracked); the staged change wins over the unstaged one.
pub fn parse_status_z(text: &str) -> Vec<(String, String)> {
    let recs = split0(text);
    let mut out = Vec::new();
    let mut i = 0;
    while i < recs.len() {
        let r = recs[i];
        i += 1;
        if r.is_empty() {
            continue;
        }
        let first = r.as_bytes()[0];
        if first == b'?' {
            out.push((r.get(2..).unwrap_or("").to_string(), "?".to_string()));
            continue;
        }
        if !matches!(first, b'1' | b'2' | b'u') {
            continue;
        }
        let skip = match first {
            b'1' => 8,
            b'2' => 9,
            _ => 10,
        };
        let parts: Vec<&str> = r.split(' ').collect();
        let path = parts.get(skip..).map(|p| p.join(" ")).unwrap_or_default();
        if first == b'2' {
            i += 1; // the original path
        }
        let xy: Vec<char> = parts.get(1).unwrap_or(&"").chars().collect();
        let kind = if first == b'u' {
            'U'
        } else if xy.first().is_some_and(|c| *c != '.') {
            xy[0]
        } else {
            xy.get(1).copied().unwrap_or('?')
        };
        out.push((path, if kind == 'T' { "M".into() } else { kind.to_string() }));
    }
    out
}

fn count_field(s: &str) -> Option<u64> {
    if s == "-" {
        return Some(0);
    }
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// `git diff --numstat -z` -> path -> (added, removed), a rename by its new
/// path; binary files 0/0.
pub fn parse_numstat_z(text: &str) -> Vec<(String, (u64, u64))> {
    let recs = split0(text);
    let mut out: Vec<(String, (u64, u64))> = Vec::new();
    let mut i = 0;
    while i < recs.len() {
        let rec = recs[i];
        let mut it = rec.splitn(3, '\t');
        let (a, r, p) = (it.next(), it.next(), it.next());
        let (Some(a), Some(r), Some(p)) = (a.and_then(count_field), r.and_then(count_field), p) else {
            i += 1;
            continue;
        };
        let path = if p.is_empty() {
            i += 2;
            recs.get(i).map(|s| s.to_string())
        } else {
            Some(p.to_string())
        };
        i += 1;
        if let Some(path) = path {
            match out.iter_mut().find(|(x, _)| *x == path) {
                Some(slot) => slot.1 = (a, r),
                None => out.push((path, (a, r))),
            }
        }
    }
    out
}

fn folder(path: &str, top: Option<&str>) -> String {
    let d = dirname(path);
    if let Some(top) = top.filter(|t| !t.is_empty()) {
        if d == top {
            return String::new();
        }
        if let Some(rest) = d.strip_prefix(&format!("{top}/")) {
            return rest.to_string();
        }
    }
    if let Some(home) = env_set("HOME") {
        if d == home || d.starts_with(&format!("{home}/")) {
            return format!("~{}", &d[home.len()..]);
        }
    }
    d
}

fn item(kind: &str, prefix: &str, path: &str, top: Option<&str>) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("id".into(), json!(format!("{prefix}:{path}")));
    m.insert("kind".into(), json!(kind));
    m.insert("path".into(), json!(path));
    m.insert("title".into(), json!(basename(path)));
    m.insert("subtitle".into(), json!(folder(path, top)));
    m.insert("icon".into(), json!(icon_for(path)));
    m
}

/// A row on its way to the palette: the item and what orders it.
pub struct Row {
    pub item: Map<String, Value>,
    pub mtime: Option<f64>,
    pub rel: String,
    pub loose: bool,
    pub changed_now: bool,
}

fn newest_first(a: Option<f64>, b: Option<f64>) -> std::cmp::Ordering {
    b.unwrap_or(-1.0).partial_cmp(&a.unwrap_or(-1.0)).unwrap_or(std::cmp::Ordering::Equal)
}

fn parse_status(r: &Out) -> Vec<(String, String)> {
    if r.code == 0 {
        parse_status_z(&r.stdout)
    } else {
        vec![]
    }
}

/// The first round of git for a worktree's lists, all at once.
struct Pre {
    has_head: bool,
    status: Out,
    diff_head: Out,
    listed: Out,
    ignored: Out,
    head: Out,
    head_branch: Out,
    def: String,
    gh: Option<(String, String)>,
    recorded: Out,
}

fn prefetch(top: &str) -> Pre {
    let g = |args: &[&str]| git(args, top, T);
    std::thread::scope(|sc| {
        let status = sc.spawn(|| g(&["status", "--porcelain=v2", "-z", "--untracked-files=all"]));
        let diff_head = sc.spawn(|| g(&["diff", "--numstat", "-z", "-M", "HEAD"]));
        let listed = sc.spawn(|| g(&["ls-files", "-co", "--exclude-standard", "-z", "--", "*.md"]));
        let ignored = sc.spawn(|| g(&["ls-files", "-oi", "--exclude-standard", "-z", "--", ":(glob)docs/superpowers/**/*.md", "CLAUDE.md", "AGENTS.md"]));
        let head = sc.spawn(|| g(&["rev-parse", "HEAD"]));
        let head_branch = sc.spawn(|| g(&["symbolic-ref", "--quiet", "--short", "HEAD"]));
        let def = sc.spawn(|| default_base_of(top));
        let gh = sc.spawn(|| rexmods::github::origin_repo(top));
        let recorded = sc.spawn(|| recorded_bases(top));
        let has_head = has_ref(top, "HEAD");
        let j = |h: std::thread::ScopedJoinHandle<'_, Out>| h.join().unwrap_or_default();
        Pre {
            has_head,
            status: j(status),
            diff_head: j(diff_head),
            listed: j(listed),
            ignored: j(ignored),
            head: j(head),
            head_branch: j(head_branch),
            def: def.join().unwrap_or_default(),
            gh: gh.join().unwrap_or_default(),
            recorded: j(recorded),
        }
    })
}

/// The worktree's uncommitted files, newest first (deleted ones last), then
/// the files committed on its branch since its base (base.rs). base: run
/// alongside the status and diff, waited for only when it's needed.
/// pre: what list_all's first round of git said; branch_diff: `git diff
/// --numstat <base>...HEAD`, when there's a base to compare with.
fn changed_files(top: &str, pre: &Pre, base: Option<&Base>, branch_diff: Option<&Out>) -> Vec<Value> {
    let has_head = pre.has_head;
    // With no commit yet, the uncommitted changes are against the empty tree.
    let unborn;
    let diff = if has_head {
        &pre.diff_head
    } else {
        let empty = git(&["hash-object", "-t", "tree", "/dev/null"], top, T).stdout.trim().to_string();
        unborn = git(&["diff", "--numstat", "-z", "-M", &empty], top, T);
        &unborn
    };
    let status = parse_status(&pre.status);
    let nums: HashMap<String, (u64, u64)> = if diff.code == 0 { parse_numstat_z(&diff.stdout).into_iter().collect() } else { HashMap::new() };
    let mut seen = HashSet::new();
    let mut now: Vec<(Map<String, Value>, Option<f64>)> = status
        .into_iter()
        .map(|(rel, kind)| {
            let path = format!("{top}/{rel}");
            let (a, r) = nums.get(&rel).copied().unwrap_or((0, 0));
            seen.insert(rel);
            let deleted = kind == "D";
            let mut it = item("changed", "changed", &path, Some(top));
            it.insert("detail".into(), json!(change_detail(&kind, a, r, false)));
            if deleted {
                it.insert("deleted".into(), json!(true));
            }
            let t = if deleted { None } else { mtime(&path) };
            stamp(&mut it, t);
            (it, t)
        })
        .collect();
    now.sort_by(|a, b| newest_first(a.1, b.1));
    let mut out: Vec<Value> = now.into_iter().map(|(i, _)| Value::Object(i)).collect();
    if let (Some(_), Some(r)) = (base.filter(|b| has_head && b.r#ref.is_some() && !b.missing), branch_diff) {
        if r.code == 0 {
            let mut on: Vec<(Map<String, Value>, Option<f64>)> = parse_numstat_z(&r.stdout)
                .into_iter()
                .filter(|(rel, _)| !seen.contains(rel))
                .map(|(rel, (a, rm))| {
                    let path = format!("{top}/{rel}");
                    let t = mtime(&path);
                    let mut it = item("changed", "changed", &path, Some(top));
                    it.insert("detail".into(), json!(change_detail("", a, rm, true)));
                    if t.is_none() {
                        it.insert("deleted".into(), json!(true));
                    }
                    stamp(&mut it, t);
                    (it, t)
                })
                .collect();
            on.sort_by(|a, b| newest_first(a.1, b.1));
            out.extend(on.into_iter().map(|(i, _)| Value::Object(i)));
        }
    }
    out
}

/// A file's time on its item: at (ms) to order by, age ("3h") to show.
fn stamp(it: &mut Map<String, Value>, t: Option<f64>) {
    if let Some(t) = t.filter(|t| t.is_finite()) {
        it.insert("at".into(), json!(t as i64));
        it.insert("age".into(), json!(crate::format::age_token(t, now_ms() as f64)));
    }
}

fn skip(p: &str) -> bool {
    ["node_modules/", ".worktrees/"].iter().any(|d| p.starts_with(d) || p.contains(&format!("/{d}")))
}

/// `git log -z --format=%x01%ct --name-only` -> path -> its newest commit
/// time in ms, the first (newest) mention winning.
pub fn parse_log_times(text: &str) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = Vec::new();
    let mut have = HashSet::new();
    let mut t: Option<f64> = None;
    for tok in split0(text) {
        let tok = tok.strip_prefix('\n').unwrap_or(tok);
        if tok.is_empty() {
            continue;
        }
        if let Some(n) = tok.strip_prefix('\x01') {
            t = Some(n.trim().parse::<f64>().map(|x| x * 1000.0).unwrap_or(f64::NAN));
            continue;
        }
        if let Some(t) = t {
            if have.insert(tok.to_string()) {
                out.push((tok.to_string(), t));
            }
        }
    }
    out
}

const LOG_COMMITS: &str = "3000"; // commits read for the commit times (about 0.5 s on a large repo)
const MD_TIMES: &str = "open-md.json";
const MD_KEEP: usize = 16; // worktrees kept (about 22 KB each on a large repo)

// Every committed markdown file's last commit time, kept per worktree for its
// HEAD in open-md.json: only a new commit reads the log again. Gone folders
// are dropped.
fn commit_times(top: &str, rels: &[String], head: &Out) -> HashMap<String, f64> {
    let head = head.stdout.trim().to_string();
    let all = read_cache(MD_TIMES).filter(Value::is_object).unwrap_or(json!({}));
    if !head.is_empty() && all.get(top).and_then(|t| t.get("head")).and_then(Value::as_str) == Some(head.as_str()) {
        return all[top]
            .get("times")
            .and_then(Value::as_object)
            .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_f64()?))).collect())
            .unwrap_or_default();
    }
    let log = git(&["log", "-z", "--format=%x01%ct", "--name-only", "-n", LOG_COMMITS, "--", "*.md"], top, T);
    if log.code != 0 {
        return HashMap::new();
    }
    let mut committed: Vec<(String, f64)> = parse_log_times(&log.stdout);
    let mut have: HashSet<String> = committed.iter().map(|(k, _)| k.clone()).collect();
    // Files only a merge brought in (a conflict fix) have no commit of their
    // own: their merge's time, asked for those paths only.
    let merged: Vec<&String> = rels.iter().filter(|r| !have.contains(*r)).take(200).collect();
    if !merged.is_empty() {
        let mut args: Vec<&str> = vec!["log", "-z", "--format=%x01%ct", "--name-only", "--diff-merges=first-parent", "-n", LOG_COMMITS, "--"];
        args.extend(merged.iter().map(|s| s.as_str()));
        let r = git(&args, top, T);
        if r.code == 0 {
            for (rel, t) in parse_log_times(&r.stdout) {
                if have.insert(rel.clone()) {
                    committed.push((rel, t));
                }
            }
        }
    }
    if !head.is_empty() {
        let mut kept: Vec<(String, Value)> = all
            .as_object()
            .map(|o| o.iter().filter(|(t, _)| t.as_str() != top && std::path::Path::new(t).exists()).map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        let at = |v: &Value| v.get("at").and_then(Value::as_f64).unwrap_or(0.0);
        kept.sort_by(|a, b| at(&b.1).partial_cmp(&at(&a.1)).unwrap_or(std::cmp::Ordering::Equal));
        kept.truncate(MD_KEEP - 1);
        let mut out: Map<String, Value> = kept.into_iter().collect();
        let times: Map<String, Value> = committed.iter().map(|(k, v)| (k.clone(), num(*v))).collect();
        out.insert(top.into(), json!({ "head": head, "at": now_ms(), "times": times }));
        let _ = write_cache(MD_TIMES, &Value::Object(out), true);
    }
    committed.into_iter().collect()
}

fn num(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 9e15 {
        json!(v as i64)
    } else {
        json!(v)
    }
}

/// What this worktree is about: its issue ID (branch, else folder) and its
/// Linear project's slug words (a flight branch's, else its issue's as the
/// labels' store or wt's cache know it). Nothing is asked.
pub struct Mine {
    pub id: Option<String>,
    pub project: Option<String>,
}

pub fn words(s: &str) -> String {
    let lower = s.to_lowercase().replace('&', " and ");
    let parts: Vec<&str> = lower.split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit())).collect();
    drop_filler(&parts).join("-")
}

pub fn work_of(top: &str, branch: Option<&str>) -> Mine {
    set_teams(rexmods::linear::cached_teams().as_deref());
    let settings = read_settings();
    let id = branch.and_then(linear_id).or_else(|| linear_id(basename(top)));
    let flight = branch.and_then(|b| project_slug(b, &settings.prefixes));
    let project = flight.or_else(|| {
        let id = id.as_ref()?;
        let store = read_store();
        let from_store =
            store.get("statuses").and_then(|s| s.get(id)).and_then(|h| h.get("value")).and_then(|v| v.get("project")).and_then(Value::as_str).map(String::from);
        from_store.or_else(|| read_cache("linear-status.json").and_then(|c| c.get("map")?.get(id)?.get("project")?.as_str().map(String::from)))
    });
    Mine { id, project: project.filter(|p| !p.is_empty()).map(|p| words(&p)) }
}

fn id_in(rel: &str, id: &str) -> bool {
    let rel = rel.to_lowercase();
    let id = id.to_lowercase();
    let b = rel.as_bytes();
    let mut from = 0;
    while let Some(i) = rel[from..].find(&id) {
        let at = from + i;
        let before_ok = at == 0 || !(b[at - 1].is_ascii_lowercase() || b[at - 1].is_ascii_digit());
        let end = at + id.len();
        let after_ok = end == b.len() || !b[end].is_ascii_digit();
        if before_ok && after_ok {
            return true;
        }
        from = at + rel[at..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

fn first_read(rel: &str) -> bool {
    rel.starts_with("docs/superpowers/") || rel.starts_with("docs/flight/") || rel == "CLAUDE.md" || rel == "AGENTS.md"
}

/// The order of markdown rows: uncommitted ones (and new ignored ones, under
/// an hour old); then this work's own: docs naming its issue or project;
/// then the ones its branch changed; then plans/specs/CLAUDE.md/AGENTS.md;
/// then the rest; each newest first.
pub fn rank_markdown(rows: Vec<Row>, mine: Option<&Mine>, branch_files: &HashSet<String>, now: f64) -> Vec<Value> {
    let ours = |rel: &str| {
        let by_id = mine.and_then(|m| m.id.as_deref()).is_some_and(|id| id_in(rel, id));
        by_id
            || mine.and_then(|m| m.project.as_deref()).is_some_and(|p| {
                rel.split('/').any(|part| {
                    // By bytes: a folder like "docs/📚" has no char boundary 3 from its end.
                    let md = part.len() >= 3 && part.as_bytes()[part.len() - 3..].eq_ignore_ascii_case(b".md");
                    let stem = if md { &part[..part.len() - 3] } else { part };
                    words(stem).contains(p)
                })
            })
    };
    let rank = |r: &Row| {
        if r.loose && (r.changed_now || now - r.mtime.unwrap_or(f64::NAN) < 3_600_000.0) {
            0
        } else if ours(&r.rel) {
            1
        } else if branch_files.contains(r.item["path"].as_str().unwrap_or("")) {
            2
        } else if first_read(&r.rel) {
            3
        } else {
            4
        }
    };
    let mut ranked: Vec<(u8, Row)> = rows.into_iter().map(|r| (rank(&r), r)).collect();
    ranked.sort_by(|(ka, a), (kb, b)| ka.cmp(kb).then(newest_first(a.mtime, b.mtime)).then(a.rel.cmp(&b.rel)));
    ranked.into_iter().map(|(_, r)| Value::Object(r.item)).collect()
}

/// The worktree's markdown, unordered: tracked and untracked, plus the
/// ignored plans, specs, CLAUDE.md and AGENTS.md. A file's time is its last
/// commit when it's committed and unchanged (a checkout sets every mtime to
/// the same moment), else its mtime.
fn markdown_rows(top: &str, pre: &Pre) -> Vec<Row> {
    let now = now_ms() as f64;
    let (listed, ignored, status) = (&pre.listed, &pre.ignored, parse_status(&pre.status));
    let changed: HashSet<String> = status.into_iter().map(|(p, _)| p).collect();
    let ign: HashSet<String> =
        if ignored.code == 0 { split0(&ignored.stdout).into_iter().filter(|s| !s.is_empty()).map(String::from).collect() } else { HashSet::new() };
    let mut rels: Vec<String> = Vec::new();
    let mut have = HashSet::new();
    for r in [listed, ignored] {
        if r.code != 0 {
            continue;
        }
        for p in split0(&r.stdout) {
            if !p.is_empty() && !skip(p) && have.insert(p.to_string()) {
                rels.push(p.to_string());
            }
        }
    }
    let asked: Vec<String> = rels.iter().filter(|r| !changed.contains(*r) && !ign.contains(*r)).cloned().collect();
    let committed = commit_times(top, &asked, &pre.head);
    let mut rows = Vec::new();
    for rel in rels {
        let path = format!("{top}/{rel}");
        let Some(m) = mtime(&path) else { continue };
        let loose = changed.contains(&rel) || ign.contains(&rel);
        let t = if loose { Some(m) } else { committed.get(&rel).copied() };
        let mut it = item("markdown", "md", &path, Some(top));
        it.insert("detail".into(), json!(t.map(|t| age(t, now)).unwrap_or_default()));
        stamp(&mut it, t);
        rows.push(Row { item: it, mtime: t, changed_now: changed.contains(&rel), rel, loose });
    }
    rows
}

/// Files printed in the terminal, newest first: one row per file.
pub fn screen_files(text: &str, cwd: Option<&str>, top: Option<&str>) -> Vec<Value> {
    let home = env_set("HOME");
    resolve_screen(parse_screen(text, 500), cwd, top, home.as_deref())
        .into_iter()
        .map(|r| {
            let mut it = item("screen", "screen", &r.path, top);
            let line = r.cand.line;
            it.insert("id".into(), json!(format!("screen:{}{}", r.path, line.map(|l| format!(":{l}")).unwrap_or_default())));
            it.insert("detail".into(), json!(line.map(|l| format!(":{l}")).unwrap_or_else(|| "on screen".into())));
            if let Some(l) = line {
                it.insert("line".into(), json!(l));
            }
            if let Some(c) = r.cand.col {
                it.insert("col".into(), json!(c));
            }
            Value::Object(it)
        })
        .collect()
}

/// Everything for the palette: { root (the worktree's top, null outside a
/// repo), name, base, editor, counts, items } in view order: changed,
/// markdown, screen.
pub fn list_all(cwd: &str, screen_text: &str) -> Map<String, Value> {
    let r = if !cwd.is_empty() && mtime(cwd).is_some() { Some(git(&["rev-parse", "--show-toplevel"], cwd, T)) } else { None };
    let top = r.filter(|r| r.code == 0).map(|r| r.stdout.trim().to_string());
    let (base, changed, raw_md) = match &top {
        Some(top) => {
            let t = top.as_str();
            // Every git call the lists need, in as few rounds as they allow:
            // what doesn't depend on another answer first, all at once.
            let pre = prefetch(t);
            let branch = (pre.head_branch.code == 0).then(|| pre.head_branch.stdout.trim().to_string());
            let base = pre.has_head.then(|| {
                let recorded = recorded_of(&pre.recorded, branch.as_deref());
                decide_base(t, &pre.head_branch, pre.def.clone(), pre.gh.clone(), recorded)
            });
            // Then the base's ref (is it here, and what the branch changed
            // since it) beside the markdown's commit times.
            let ((base, branch_diff), raw_md) = join2(
                || match base {
                    Some(b) if b.r#ref.is_some() => {
                        let r = b.r#ref.clone().unwrap();
                        let (has, diff) = join2(|| has_ref(t, &r), || git(&["diff", "--numstat", "-z", "-M", &format!("{r}...HEAD")], t, T));
                        (Some(finish(b, has)), Some(diff))
                    }
                    Some(b) => (Some(finish(b, true)), None),
                    None => (None, None),
                },
                || markdown_rows(t, &pre),
            );
            let changed = changed_files(t, &pre, base.as_ref(), branch_diff.as_ref());
            (base, changed, raw_md)
        }
        None => (None, vec![], vec![]),
    };
    let branch_files: HashSet<String> = changed
        .iter()
        .filter(|c| c.get("detail").and_then(Value::as_str).is_some_and(|d| d.starts_with("committed")))
        .filter_map(|c| c.get("path").and_then(Value::as_str).map(String::from))
        .collect();
    let markdown = match &top {
        Some(t) => rank_markdown(raw_md, Some(&work_of(t, base.as_ref().and_then(|b| b.branch.as_deref()))), &branch_files, now_ms() as f64),
        None => vec![],
    };
    let screen = screen_files(screen_text, Some(cwd), top.as_deref());
    let mut out = Map::new();
    out.insert("root".into(), json!(top));
    out.insert("name".into(), json!(top.as_deref().map(basename)));
    out.insert("base".into(), base.map(|b| b.to_json()).unwrap_or(Value::Null));
    out.insert("editor".into(), json!(crate::editor::read_editor().map(|e| e.name)));
    out.insert("counts".into(), json!({ "changed": changed.len(), "markdown": markdown.len(), "screen": screen.len() }));
    let mut items = changed;
    items.extend(markdown);
    items.extend(screen);
    out.insert("items".into(), Value::Array(items));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_z_kinds_renames_and_spaces() {
        let text = "1 .M N... 100644 100644 100644 a b src/a b.js\x002 R. N... 100644 100644 100644 a b R100 new.js\x00old.js\x00? dir x/note ü.txt\x00u UU N... 1 2 3 4 a b c conflict.js\x00";
        assert_eq!(
            parse_status_z(text),
            vec![("src/a b.js".into(), "M".into()), ("new.js".into(), "R".into()), ("dir x/note ü.txt".into(), "?".into()), ("conflict.js".into(), "U".into())]
        );
    }

    #[test]
    fn rank_markdown_unicode_folders_and_names_dont_panic() {
        let row = |rel: &str, mtime: f64| Row {
            item: Map::from_iter([("path".into(), json!(format!("/r/{rel}")))]),
            mtime: Some(mtime),
            rel: rel.into(),
            loose: false,
            changed_now: false,
        };
        let rows = vec![row("docs/📚/guide.md", 3.0), row("docs/é/checkout-redesign.md", 1.0), row("📚.md", 2.0), row("a/ü.md", 4.0)];
        let mine = Mine { id: None, project: Some("checkout-redesign".into()) };
        let paths: Vec<String> = rank_markdown(rows, Some(&mine), &HashSet::new(), 0.0).iter().map(|v| v["path"].as_str().unwrap().to_string()).collect();
        assert_eq!(paths, vec!["/r/docs/é/checkout-redesign.md", "/r/a/ü.md", "/r/docs/📚/guide.md", "/r/📚.md"]);
    }

    #[test]
    fn numstat_z_counts_binaries_and_renames() {
        let text = "3\t1\ta.js\x00-\t-\timg.png\x000\t0\t\x00old.js\x00ren.js\x00";
        assert_eq!(parse_numstat_z(text), vec![("a.js".into(), (3, 1)), ("img.png".into(), (0, 0)), ("ren.js".into(), (0, 0))]);
    }

    #[test]
    fn log_times_newest_mention_wins() {
        let text = "\x01200\x00\x00a.md\x00b.md\x00\x01100\x00\x00a.md\x00c.md\x00";
        assert_eq!(parse_log_times(text), vec![("a.md".into(), 200_000.0), ("b.md".into(), 200_000.0), ("c.md".into(), 100_000.0)]);
    }

    #[test]
    fn issue_ids_in_paths() {
        assert!(id_in("docs/superpowers/plans/2026-10-15-reef-1137-lint-cleanup.md", "REEF-1137"));
        assert!(!id_in("docs/reef-11370.md", "REEF-1137"));
        assert!(!id_in("docs/xreef-1137.md", "REEF-1137"));
        assert_eq!(words("Checkout redesign: cart & payment"), "checkout-redesign-cart-payment");
    }
}
