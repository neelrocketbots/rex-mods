// ⌘E's answer, pure: from the request (the tab, the asking app, its
// screen) and what wt suggest, ql links, ql status and rxo list answered,
// the top level (categories only: Worktrees…, Files…, PR #912… or PRs…,
// Issues…, Open in <editor>, Links…, Copy…; on the phone Other tab… last),
// each category's panel as a view of the same answer, and every row's
// typed action. Rows follow the grammar in rows.rs: the title is the thing,
// the subtitle one context, the detail one token, within the Mac's or the
// phone's budget. Mac and phone wording are both decided here; the Lua
// only shows and dispatches.
use std::collections::HashSet;

use serde_json::{json, Map, Value};

use rexmods::ci::{conclusion_or_state, is_bad, latest_checks, name_or_context};
use rexmods::util::{as_arr, js_string, s, truthy};

use crate::rows::{self, bare_name, cut_end, cut_middle, cut_start, display_names, len, state_word, token, Budget, TOP_DETAIL};

pub const V: i64 = 1;
/// File rows at most (on screen, changed, markdown): a branch touching
/// thousands of files still answers at once; the counts stay true.
const MAX_FILES: (usize, usize, usize) = (50, 200, 100);
/// The repo guides Files… keeps after the branch's own files.
const GUIDES: [&str; 3] = ["README", "AGENTS", "CLAUDE"];

/// Everything the answer is built from.
pub struct In<'a> {
    pub req: &'a Value,
    pub suggest: Option<&'a Value>,
    pub links: Option<&'a Value>,
    pub list: Option<&'a Value>,
    pub status: Option<&'a Value>,
    /// In a non-repo tab: wt suggest of every known repo.
    pub repos: &'a [Value],
    pub home: &'a str,
    /// What the next step also needs: { base, behind } (git, this worktree).
    pub next: Option<&'a Value>,
}

struct Rows {
    by: Map<String, Value>,
    b: Budget,
}

impl Rows {
    /// A row, once per ID. Every field is kept within the budget here too,
    /// so nothing over it can reach Rex.
    fn add(&mut self, id: &str, title: &str, subtitle: &str, detail: &str, icon: &str, action: Value) -> String {
        self.put(id, title, subtitle, detail, self.b.detail, icon, action)
    }

    /// A category at the top: a title and one live detail, no subtitle.
    fn top(&mut self, id: &str, title: &str, detail: &str, icon: &str, action: Value) -> String {
        self.put(id, title, "", detail, TOP_DETAIL, icon, action)
    }

    #[allow(clippy::too_many_arguments)]
    fn put(&mut self, id: &str, title: &str, subtitle: &str, detail: &str, room: usize, icon: &str, action: Value) -> String {
        if !self.by.contains_key(id) {
            let mut r = json!({ "title": cut_end(title, self.b.title), "icon": icon, "action": action });
            if !subtitle.is_empty() && subtitle != title {
                r["subtitle"] = json!(cut_end(subtitle, self.b.subtitle));
            }
            if !detail.is_empty() {
                r["detail"] = json!(if room == self.b.detail { token(detail, self.b) } else { cut_end(detail, room) });
            }
            self.by.insert(id.to_string(), r);
        }
        id.to_string()
    }
}

fn st<'a>(v: Option<&'a Value>, k: &str) -> &'a str {
    v.and_then(|v| s(v, k)).unwrap_or("")
}

fn basename(p: &str) -> &str {
    let t = p.trim_end_matches('/');
    t.rsplit('/').next().unwrap_or(t)
}

fn rel<'a>(p: &'a str, root: &str) -> &'a str {
    p.strip_prefix(root).map(|r| r.trim_start_matches('/')).filter(|r| !r.is_empty()).unwrap_or(p)
}

/// ~ for the home folder in what's shown.
fn tilde(p: &str, home: &str) -> String {
    if !home.is_empty() && (p == home || p.starts_with(&format!("{home}/"))) {
        format!("~{}", &p[home.len()..])
    } else {
        p.to_string()
    }
}

/// A URL as a subtitle: no scheme, cut at its start ("…/acme/storefront/pull/912").
fn url_words(url: &str, b: Budget) -> String {
    let u = url.split_once("://").map(|(_, r)| r).unwrap_or(url).trim_end_matches('/');
    cut_start(u, b.subtitle)
}

/// A category's detail: a count, then the one state that needs you
/// ("48 · 2 edited", "1 to start" when it's all of them).
fn count_words(n: usize, k: usize, word: &str) -> String {
    let out = if k == 0 || word.is_empty() {
        n.to_string()
    } else if k == n {
        format!("{k} {word}")
    } else {
        format!("{n} · {k} {word}")
    };
    // Too long: the state that needs you, without the count.
    if len(&out) > TOP_DETAIL && k > 0 {
        return cut_end(&format!("{k} {word}"), TOP_DETAIL);
    }
    cut_end(&out, TOP_DETAIL)
}

/// Issues…'s detail with projects: "3 projects", "3 proj · 4 iss" (the words
/// the top level's width allows).
fn count_issues_detail(projects: usize, issues: usize) -> String {
    if projects == 0 {
        return issues.to_string();
    }
    let (full, short) = if issues == 0 {
        (format!("{projects} project{}", if projects == 1 { "" } else { "s" }), format!("{projects} proj"))
    } else {
        (
            format!("{projects} project{} · {issues} issue{}", if projects == 1 { "" } else { "s" }, if issues == 1 { "" } else { "s" }),
            format!("{projects} proj · {issues} iss"),
        )
    };
    if len(&full) <= TOP_DETAIL {
        return full;
    }
    cut_end(&short, TOP_DETAIL)
}

/// A PR's checks: the failing ones (name, link, Actions run ID), how many
/// run still, how many in all.
pub struct Checks {
    pub failed: Vec<(String, Option<String>, Option<i64>)>,
    pub pending: usize,
    pub total: usize,
}

/// Approved by someone (a review says so), for a PR whose decision isn't set.
pub fn approved(p: &Value) -> bool {
    as_arr(p.get("reviews").unwrap_or(&Value::Null)).iter().any(|r| s(r, "state") == Some("APPROVED"))
}

/// The job ID of an Actions URL (.../runs/7781/job/90210).
pub fn job_id(url: &str) -> Option<String> {
    let at = url.find("/job/")? + "/job/".len();
    Some(url[at..].split(|c: char| !c.is_ascii_digit()).next()?.to_string()).filter(|j| !j.is_empty())
}

pub fn run_id(url: &str) -> Option<i64> {
    let at = url.find("/actions/runs/")? + "/actions/runs/".len();
    url[at..].split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

pub fn checks(pr: &Value) -> Checks {
    let list = latest_checks(pr.get("statusCheckRollup").unwrap_or(&Value::Null));
    let mut failed = Vec::new();
    let mut pending = 0;
    for c in &list {
        if is_bad(conclusion_or_state(c)) {
            let url = s(c, "detailsUrl").or_else(|| s(c, "targetUrl")).map(String::from);
            let run = url.as_deref().and_then(run_id);
            failed.push((js_string(&name_or_context(c)), url, run));
        } else if if s(c, "__typename") == Some("CheckRun") {
            s(c, "status") != Some("COMPLETED")
        } else {
            matches!(s(c, "state"), Some("PENDING") | Some("EXPECTED"))
        } {
            pending += 1;
        }
    }
    Checks { failed, pending, total: list.len() }
}

/// The failed checks' run IDs, once each, in order.
pub fn run_ids(c: &Checks) -> Vec<i64> {
    let mut out = Vec::new();
    for r in c.failed.iter().filter_map(|f| f.2) {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

/// "✕ 2/14", "◌ 6/14", "✓" (no checks: "").
fn ci_words(c: &Checks) -> String {
    if c.total == 0 {
        String::new()
    } else if !c.failed.is_empty() {
        format!("✕ {}/{}", c.failed.len(), c.total)
    } else if c.pending > 0 {
        format!("◌ {}/{}", c.total - c.pending, c.total)
    } else {
        "✓".into()
    }
}

/// A worktree's CI at a glance: ✕ failing, ◌ running, ✓ passing.
fn glyph(pr: &Value) -> &'static str {
    match pr.get("ci").and_then(|c| s(c, "state")) {
        Some("failing") => "✕",
        Some("pending") => "◌",
        Some("passing") => "✓",
        _ => "",
    }
}

/// What opening a file does (shared with the free-text pick's Find).
#[allow(clippy::too_many_arguments)]
pub fn file_action(p: &str, kind: &str, line: Option<i64>, col: Option<i64>, short: &str, phone: bool, target: &Value) -> Value {
    let shown = basename(p);
    let confirm = |title: String, sub: String| if phone { json!({ "title": title, "subtitle": sub }) } else { Value::Null };
    let with = |mut a: Value, c: Value| {
        if !c.is_null() {
            a["confirm"] = c;
        }
        a
    };
    if p.ends_with(".md") || p.ends_with(".markdown") {
        with(
            json!({ "type": "view_md", "mutates": true, "path": p, "target": target }),
            confirm(format!("View {shown}?"), format!("in a pane in {short}, or the phone's viewer")),
        )
    } else {
        let mut a = with(
            json!({ "type": "open_file", "mutates": true, "path": p, "kind": kind, "target": target }),
            confirm(format!("Open {shown}?"), format!("on the phone, or in a pane in {short}")),
        );
        if let Some(l) = line {
            a["line"] = json!(l);
        }
        if let Some(c) = col {
            a["col"] = json!(c);
        }
        a
    }
}

/// A worktree's PR as one token: "✕ 2/14" where the budget takes it, else
/// the glyph alone.
fn ci_token(pr: &Value, b: Budget) -> String {
    let g = glyph(pr);
    let ci = pr.get("ci").filter(|c| !c.is_null());
    let n = |k: &str| ci.and_then(|c| c.get(k)).and_then(Value::as_i64);
    if let ("✕", Some(f), Some(t)) = (g, n("failed"), n("total")) {
        let full = format!("✕ {f}/{t}");
        if len(&full) <= b.detail {
            return full;
        }
    }
    g.to_string()
}

/// An uncommitted file's state from rxo's detail ("uncommitted · new",
/// "uncommitted · M +4", "uncommitted · D −8").
fn change_word(detail: &str) -> &'static str {
    let rest = detail.strip_prefix("uncommitted · ").unwrap_or("");
    match rest.split_whitespace().next() {
        Some("new") | Some("A") => "new",
        Some("D") => "deleted",
        _ => "edited",
    }
}

/// A file's age token: rxo's age, else the one in its detail ("6d ago").
fn age_of(it: &Value) -> String {
    match s(it, "age") {
        Some(a) => a.to_string(),
        None => {
            let d = st(Some(it), "detail");
            if d == "being edited" {
                "now".into()
            } else {
                d.strip_suffix(" ago").unwrap_or("").to_string()
            }
        }
    }
}

/// One PR of the PR… / PRs… list.
struct Pr {
    id: String,
    n: String,
    title: String,
    url: String,
    review: bool,
    draft: bool,
    author: String,
    tree: String,
    ci: String,
    failing: bool,
}

pub fn build(i: &In) -> Value {
    let req = i.req;
    let t = req.get("target").cloned().unwrap_or(json!({}));
    let client = req.get("client").cloned().unwrap_or(json!({}));
    let first = |k: &str| [i.links, i.list].iter().flatten().find_map(|x| x.get(k).filter(|v| !v.is_null()).cloned());
    let phone = match client.get("remote").and_then(Value::as_bool) {
        Some(r) => r,
        None => first("remote").and_then(|v| v.as_bool()).unwrap_or(false),
    };
    let b = rows::budget(phone);
    let device = s(&client, "device").map(String::from).or_else(|| first("device").and_then(|v| v.as_str().map(String::from)));
    let cwd = st(Some(&t), "cwd").to_string();
    let repo = i.suggest.and_then(|x| x.get("repo")).filter(|r| !r.is_null());
    let items: Vec<&Value> = i.suggest.map(|x| as_arr(x.get("items").unwrap_or(&Value::Null)).iter().collect()).unwrap_or_default();
    let here = items.iter().find(|x| truthy(x.get("here"))).copied();
    let context = match (repo, here) {
        (None, _) => "other",
        (Some(_), Some(h)) if !truthy(h.get("main")) => "worktree",
        _ => "main",
    };
    let root = st(repo, "root").to_string();
    let slug = st(repo, "slug").to_string();
    let path = here.and_then(|h| s(h, "path")).map(String::from).unwrap_or_else(|| if root.is_empty() { cwd.clone() } else { root.clone() });
    let branch = here.and_then(|h| s(h, "branch")).map(String::from).or_else(|| i.status.and_then(|x| s(x, "branch")).map(String::from)).unwrap_or_default();
    // The tab's name: its label's first part, else the worktree's, else the folder's.
    let label = st(Some(&t), "label");
    let short = match label.split(" · ").next().filter(|x| !x.is_empty()) {
        Some(x) => x.to_string(),
        None => match (context, here) {
            ("other", _) => {
                if cwd == i.home || cwd.is_empty() {
                    "~".into()
                } else {
                    basename(&cwd).to_string()
                }
            }
            (_, Some(h)) => st(Some(h), "title").to_string(),
            _ => basename(&path).to_string(),
        },
    };
    let editor = i
        .list
        .and_then(|l| s(l, "editor"))
        .map(String::from)
        .or_else(|| {
            i.links.and_then(|l| {
                as_arr(l.get("items").unwrap_or(&Value::Null))
                    .iter()
                    .find(|x| s(x, "id") == Some("edit"))
                    .and_then(|x| s(x, "title"))
                    .and_then(|t| t.strip_prefix("Open folder in "))
                    .map(String::from)
            })
        })
        .unwrap_or_else(|| "editor".into());
    // Every acting row carries the tab it was made for; work act checks it again.
    let target = json!({ "session_id": t.get("session_id"), "window_id": t.get("window_id"), "block_id": t.get("block_id"), "path": path, "branch": branch, "label": short });
    let confirm = |title: String, sub: String| if phone { json!({ "title": title, "subtitle": sub }) } else { Value::Null };
    let with = |mut a: Value, c: Value| {
        if !c.is_null() {
            a["confirm"] = c;
        }
        a
    };
    // Tabs that exist anywhere, by their label's first part (a worktree's folder).
    let tabs: Vec<&Value> = as_arr(req.get("tabs").unwrap_or(&Value::Null)).iter().collect();
    let has_tab = |title: &str| tabs.iter().any(|x| st(Some(x), "label").split(" · ").next() == Some(title));

    let mut rows = Rows { by: Map::new(), b };
    let mut views = Map::new();
    // The back row ends every panel: the tab's name, "back · .." (typed
    // ".." or "back" finds it). A sub-panel's goes back to its panel.
    let back_row = |rows: &mut Rows, to: &str| -> String {
        let id = if to == "menu" { "nav:back".to_string() } else { format!("nav:back:{to}") };
        rows.add(&id, &cut_middle(&short, b.title), "back · ..", "", "terminal", json!({ "type": "back", "view": to }))
    };
    let panel = |rows: &mut Rows, views: &mut Map<String, Value>, key: &str, title: &str, placeholder: &str, confirm: &str, mut ids: Vec<String>, to: &str| {
        if ids.is_empty() {
            return;
        }
        ids.push(back_row(rows, to));
        views.insert(key.into(), json!({ "title": title, "placeholder": placeholder, "confirm": confirm, "rows": ids }));
    };

    // ---- the repos the rows come from: this one, or (in ~) every known one
    let suggests: Vec<&Value> = if context == "other" { i.repos.iter().collect() } else { i.suggest.into_iter().collect() };
    let many_repos = suggests.len() > 1;

    // ---- Worktrees…: one row per worktree, the main checkout after the
    // live ones, then what creates (a project's missing tabs, a PR checked
    // out), then Done…
    let mut live: Vec<String> = Vec::new();
    let mut mains: Vec<String> = Vec::new();
    let mut plus: Vec<String> = Vec::new();
    let mut done: Vec<String> = Vec::new();
    let mut done_first = String::new();
    let mut n_merged = 0;
    let (mut failing, mut dirty) = (0, 0);
    // In ~: what waits for you, in order (0 failing, 1 asked, 2 ready), and the merged ones.
    // Each is shown there and not in Worktrees…/Done… (one home).
    let mut need: Vec<(u8, String)> = Vec::new();
    let mut merged_rows: Vec<String> = Vec::new();
    let mut merged_kept: Vec<String> = Vec::new();
    let mut merged_repos: Vec<(String, String, usize)> = Vec::new();
    for sg in &suggests {
        let r = sg.get("repo").cloned().unwrap_or(Value::Null);
        let rroot = st(Some(&r), "root").to_string();
        let rname = st(Some(&r), "name").to_string();
        for w in as_arr(sg.get("items").unwrap_or(&Value::Null)).iter().filter(|x| s(x, "kind") == Some("worktree")) {
            if truthy(w.get("here")) {
                continue;
            }
            let title = st(Some(w), "title");
            let wpath = st(Some(w), "path");
            let main = truthy(w.get("main"));
            let pr = w.get("pr").filter(|p| !p.is_null());
            let d = w.get("dirty").and_then(Value::as_i64).unwrap_or(0);
            let tab = has_tab(title);
            let mut names: Vec<String> = vec![if main { rname.clone() } else { title.to_string() }];
            for k in ["branch", "issue"] {
                if let Some(n) = s(w, k).filter(|n| !names.iter().any(|x| x == n)) {
                    names.push(n.to_string());
                }
            }
            let action = with(
                json!({ "type": "wt_open", "mutates": true, "repo_root": rroot, "path": wpath, "label": title, "names": names, "target": target }),
                confirm(
                    format!("{} {title}?", if tab { "Go to" } else { "Open tab" }),
                    if tab { format!("switches to its tab in {rname}") } else { format!("opens a tab in {rname}") },
                ),
            );
            if context == "other" && !main {
                let pstate = pr.and_then(|p| s(p, "state"));
                let ci_state = pr.and_then(|p| p.get("ci")).and_then(|c| s(c, "state"));
                let decision = pr.and_then(|p| s(p, "decision"));
                let open = matches!(pstate, Some("open") | Some("draft"));
                if truthy(w.get("done")) {
                    if pstate == Some("merged") {
                        // What keeps it (as the last refresh saw it): uncommitted
                        // files or commits its PR doesn't have. Those stay, say why,
                        // and ↩ goes to them; the rest can go (each checked again).
                        let lost = w.get("unpushed").and_then(Value::as_i64).unwrap_or(0);
                        let why = if d > 0 {
                            Some(format!("{d} uncommitted file{}", if d == 1 { "" } else { "s" }))
                        } else if lost > 0 {
                            Some(format!("{lost} unpushed commit{}", if lost == 1 { "" } else { "s" }))
                        } else {
                            None
                        };
                        let id = format!("merged:{wpath}");
                        match why {
                            Some(why) => merged_kept.push(rows.add(
                                &id,
                                &cut_middle(title, b.title),
                                &cut_end(&format!("{why} · stays"), b.subtitle),
                                "kept",
                                "branch",
                                action,
                            )),
                            None => {
                                merged_rows.push(rows.add(
                                    &id,
                                    &cut_middle(title, b.title),
                                    &cut_end(format!("{} · {rname}", st(Some(w), "subtitle")).trim_start_matches(" · "), b.subtitle),
                                    "merged",
                                    "clock",
                                    json!({ "type": "wt_remove", "mutates": true, "two_step": true, "repo_root": rroot, "path": wpath, "label": title, "target": target }),
                                ));
                                match merged_repos.iter_mut().find(|m| m.1 == rroot) {
                                    Some(m) => m.2 += 1,
                                    None => merged_repos.push((rname.clone(), rroot.clone(), 1)),
                                }
                            }
                        }
                        continue;
                    }
                } else {
                    let (rank, sub, word) = if open && ci_state == Some("failing") {
                        let n = pr.and_then(|p| p.get("ci")).and_then(|c| c["failed"].as_u64()).unwrap_or(0);
                        (Some(0u8), format!("{n} check{} failing in {rname}", if n == 1 { "" } else { "s" }), "✕")
                    } else if open && decision == Some("CHANGES_REQUESTED") {
                        (Some(1), format!("changes requested in {rname}"), "asked")
                    } else if pstate == Some("open") && decision == Some("APPROVED") && ci_state == Some("passing") {
                        (Some(2), format!("approved and green in {rname}"), "ready")
                    } else {
                        (None, String::new(), "")
                    };
                    if let Some(rank) = rank {
                        need.push((rank, rows.add(&format!("need:{wpath}"), &cut_middle(title, b.title), &cut_end(&sub, b.subtitle), word, "branch", action)));
                        continue;
                    }
                }
            }
            if truthy(w.get("done")) {
                let state = match pr.and_then(|p| s(p, "state")) {
                    Some("merged") => "merged",
                    Some("closed") => "closed",
                    _ => "empty",
                };
                if state == "merged" {
                    n_merged += 1;
                }
                if done_first.is_empty() {
                    done_first = format!("{title} {}", st(Some(w), "subtitle")).trim().to_string();
                }
                done.push(rows.add(&format!("wt:{wpath}"), &cut_middle(title, b.title), st(Some(w), "subtitle"), state, "clock", action));
                continue;
            }
            let ci = pr.map(glyph).unwrap_or("");
            if ci == "✕" {
                failing += 1;
            }
            if d > 0 {
                dirty += 1;
            }
            let detail = if !ci.is_empty() {
                ci.to_string()
            } else if d > 0 {
                format!("±{d}")
            } else if pr.and_then(|p| s(p, "state")) == Some("draft") {
                "draft".into()
            } else {
                String::new()
            };
            let sub = if many_repos {
                rname.clone()
            } else if main {
                "main checkout".into()
            } else {
                st(Some(w), "subtitle").to_string()
            };
            let id = rows.add(&format!("wt:{wpath}"), &cut_middle(if main { &rname } else { title }, b.title), &sub, &detail, "branch", action);
            if main {
                mains.push(id);
            } else {
                live.push(id);
            }
        }
        // A project's worktrees without a tab: one row opens them all.
        if let Some(views_p) = sg.get("projects").and_then(|p| p.get("views")).and_then(Value::as_object) {
            for (key, pv) in views_p {
                let missing: Vec<&Value> =
                    as_arr(pv.get("worktrees").unwrap_or(&Value::Null)).iter().filter(|w| !truthy(w.get("done")) && !has_tab(st(Some(w), "label"))).collect();
                let name = st(Some(pv), "name");
                if missing.len() > 1 {
                    let labels: Vec<String> = missing.iter().map(|w| st(Some(w), "label").to_string()).collect();
                    plus.push(rows.add(
                        &format!("openall:{key}"),
                        name,
                        &format!("{} tabs: {}", labels.len(), labels.join(", ")),
                        &labels.len().to_string(),
                        "plus",
                        with(
                            json!({ "type": "open_all", "mutates": true, "repo_root": rroot, "project": key, "paths": missing.iter().map(|w| w.get("path").cloned().unwrap_or(Value::Null)).collect::<Vec<_>>(), "labels": labels, "target": target }),
                            confirm(format!("Open {} tabs?", labels.len()), format!("{name}: {}", labels.join(", "))),
                        ),
                    ));
                }
            }
        }
        // PRs without a worktree: checked out from here only, review requests first.
        let rslug = st(Some(&r), "slug").to_string();
        let heads: Vec<&str> = as_arr(sg.get("items").unwrap_or(&Value::Null)).iter().filter_map(|x| s(x, "branch")).collect();
        let mut prs: Vec<&Value> = as_arr(sg.get("prs").unwrap_or(&Value::Null)).iter().filter(|p| !heads.contains(&st(Some(p), "head"))).collect();
        prs.sort_by_key(|p| !truthy(p.get("review")));
        for p in prs {
            let n = js_string(p.get("number").unwrap_or(&Value::Null));
            let review = truthy(p.get("review"));
            let who = if review { format!("{} · check out", st(Some(p), "author")) } else { "check out".into() };
            plus.push(rows.add(
                &format!("checkout:{rslug}#{n}"),
                &format!("#{n} {}", st(Some(p), "title")),
                &who,
                if review {
                    "review"
                } else if truthy(p.get("draft")) {
                    "draft"
                } else {
                    ""
                },
                "plus",
                with(
                    json!({ "type": "wt_create", "mutates": true, "repo_root": rroot, "choice": format!("#{n}"), "pr": p.get("number"), "head_sha": p.get("headSha"), "target": target }),
                    confirm(format!("Check out #{n} in {short}'s repo?"), format!("a new worktree in {}", basename(&rroot))),
                ),
            ));
        }
    }
    let n_trees = live.len() + mains.len();
    let mut wt_ids: Vec<String> = live.iter().chain(&mains).chain(&plus).cloned().collect();
    if !done.is_empty() {
        let n_done = done.len();
        // Clean up merged: wt's dry run first, then what would go is confirmed (Mac and phone).
        if n_merged > 0 && !many_repos && context != "other" {
            let root = suggests.first().and_then(|x| x.get("repo")).map(|r| st(Some(r), "root").to_string()).unwrap_or_default();
            done.push(rows.add(
                "done:cleanup",
                "Clean up merged",
                &cut_end("remove their worktrees, branches and tabs", b.subtitle),
                &n_merged.to_string(),
                "terminal",
                json!({ "type": "wt_cleanup", "mutates": true, "two_step": true, "repo_root": root, "target": target }),
            ));
        }
        panel(&mut rows, &mut views, "done", &format!("Done · {short}"), "Filter done worktrees", "Go", done, "worktrees");
        wt_ids.push(rows.add("menu:done", "Done…", &done_first, &n_done.to_string(), "clock", json!({ "type": "view", "view": "done" })));
    }
    // A count and the one worktree state that needs you (failing > dirty);
    // a review request is not a worktree's state.
    let wt_detail = if failing > 0 { count_words(n_trees, failing, "failing") } else { count_words(n_trees, dirty, "dirty") };
    let wt_any = !wt_ids.is_empty();
    // ---- Needs you… (in ~): failing, changes requested, ready, then Merged…
    need.sort_by_key(|n| n.0);
    let needs_cat: Option<String> = if need.is_empty() && merged_rows.is_empty() && merged_kept.is_empty() {
        None
    } else {
        let mut ids: Vec<String> = need.iter().map(|n| n.1.clone()).collect();
        if !merged_rows.is_empty() || !merged_kept.is_empty() {
            let n = merged_rows.len();
            let kept = merged_kept.len();
            let mut m_ids: Vec<String> = Vec::new();
            for (rname, rroot, k) in &merged_repos {
                m_ids.push(rows.add(
                    &format!("merged:all:{rroot}"),
                    &if merged_repos.len() > 1 { format!("All merged · {rname}") } else { "All merged".to_string() },
                    &cut_end("remove the worktrees, branches and tabs", b.subtitle),
                    &k.to_string(),
                    "terminal",
                    json!({ "type": "wt_cleanup", "mutates": true, "two_step": true, "repo_root": rroot, "target": target }),
                ));
            }
            m_ids.extend(merged_rows.iter().cloned());
            m_ids.extend(merged_kept.iter().cloned());
            panel(&mut rows, &mut views, "merged", "Merged · ~", "Filter merged worktrees", "Remove", m_ids, "needs");
            let sub = match (n, kept) {
                (0, k) => format!("{k} with work left in {}", if k == 1 { "it" } else { "them" }),
                (n, 0) => format!("{n} worktree{} with nothing left in {}", if n == 1 { "" } else { "s" }, if n == 1 { "it" } else { "them" }),
                (n, k) => format!("{n} with nothing left in {} · {k} kept", if n == 1 { "it" } else { "them" }),
            };
            ids.push(rows.add("menu:merged", "Merged…", &cut_end(&sub, b.subtitle), &n.to_string(), "clock", json!({ "type": "view", "view": "merged" })));
        }
        let total = need.len() + merged_rows.len() + merged_kept.len();
        let count_of = |k: u8| need.iter().filter(|n| n.0 == k).count();
        let detail = if count_of(0) > 0 {
            count_words(total, count_of(0), "failing")
        } else if count_of(1) > 0 {
            count_words(total, count_of(1), "asked")
        } else if count_of(2) > 0 {
            count_words(total, count_of(2), "ready")
        } else {
            count_words(total, merged_rows.len() + merged_kept.len(), "merged")
        };
        panel(&mut rows, &mut views, "needs", "Needs you · ~", "Filter worktrees", "Go", ids, "menu");
        Some(rows.top("menu:needs", "Needs you…", &detail, "person", json!({ "type": "view", "view": "needs" })))
    };
    panel(&mut rows, &mut views, "worktrees", &format!("Worktrees · {short}"), "Filter worktrees", "Go", wt_ids, "menu");

    // ---- Files…: what changed (uncommitted first), what's on screen, the
    // docs and files the branch touched by when they changed, the repo
    // guides, then Older docs…. With nothing changed: the docs, newest first.
    let list_items: Vec<&Value> = i.list.map(|l| as_arr(l.get("items").unwrap_or(&Value::Null)).iter().collect()).unwrap_or_default();
    let of_kind = |k: &str| -> Vec<&Value> { list_items.iter().filter(|x| s(x, "kind") == Some(k)).copied().collect() };
    let screen_files: Vec<&Value> = of_kind("screen").into_iter().take(MAX_FILES.0).collect();
    let changed_all = of_kind("changed");
    let changed: Vec<&Value> = changed_all.iter().take(MAX_FILES.1).copied().collect();
    let mut markdown = of_kind("markdown");
    // Each path's shown name, among every file the panel may show.
    let mut rels: Vec<String> = Vec::new();
    for it in screen_files.iter().chain(&changed).chain(&markdown) {
        let r = rel(st(Some(it), "path"), &path).to_string();
        if !rels.contains(&r) {
            rels.push(r);
        }
    }
    let names: std::collections::HashMap<String, (String, String)> = rels.iter().cloned().zip(display_names(&rels)).collect();
    let home_name = if context == "other" { short.clone() } else { basename(&path).to_string() };
    let file_row = |rows: &mut Rows, it: &Value, detail: &str| -> String {
        let p = st(Some(it), "path");
        let line = it.get("line").and_then(Value::as_i64);
        let col = it.get("col").and_then(Value::as_i64);
        let at = match (line, col) {
            (Some(l), Some(c)) => format!(":{l}:{c}"),
            (Some(l), None) => format!(":{l}"),
            _ => String::new(),
        };
        let r = rel(p, &path);
        let (name, folder) = names.get(r).cloned().unwrap_or_else(|| (bare_name(basename(p)), String::new()));
        let md = p.ends_with(".md") || p.ends_with(".markdown");
        let id = if md { format!("md:{p}") } else { format!("file:{p}{at}") };
        let title = match line {
            Some(l) if !md => cut_middle(&format!("{name}:{l}"), b.title),
            _ => cut_middle(&name, b.title),
        };
        let sub = if folder.is_empty() {
            if r == p {
                cut_start(&tilde(rexmods_dirname(p), i.home), b.subtitle)
            } else {
                home_name.clone()
            }
        } else {
            cut_start(&folder, b.subtitle)
        };
        let action = file_action(p, st(Some(it), "kind"), line, col, &short, phone, &target);
        rows.add(&id, &title, &sub, detail, if md { "document" } else { "code" }, action)
    };
    let mut files: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |files: &mut Vec<String>, id: String| {
        if seen.insert(id.clone()) {
            files.push(id);
        }
    };
    let uncommitted: Vec<&Value> = changed.iter().filter(|c| st(Some(c), "detail").starts_with("uncommitted")).copied().collect();
    let committed: Vec<&Value> = changed.iter().filter(|c| !st(Some(c), "detail").starts_with("uncommitted")).copied().collect();
    let mut old_docs: Vec<String> = Vec::new();
    // Newest first (rxo's order where it gave no time).
    let at = |it: &Value| it.get("at").and_then(Value::as_i64).unwrap_or(i64::MIN);
    let files_detail = if !changed.is_empty() {
        for it in &uncommitted {
            let id = file_row(&mut rows, it, change_word(st(Some(it), "detail")));
            push(&mut files, id);
        }
        for it in &screen_files {
            let id = file_row(&mut rows, it, "screen");
            // Built from the screen: left out of what the ideas are made from.
            if let Some(r) = rows.by.get_mut(&id) {
                r["volatile"] = json!(true);
            }
            push(&mut files, id);
        }
        let md = |it: &Value| st(Some(it), "path").ends_with(".md");
        for it in committed.iter().filter(|x| md(x)).chain(committed.iter().filter(|x| !md(x))) {
            let id = file_row(&mut rows, it, &age_of(it));
            push(&mut files, id);
        }
        let guide = |it: &Value| {
            let p = st(Some(it), "path");
            GUIDES.contains(&bare_name(basename(p)).as_str()) && !rel(p, &path).contains('/')
        };
        markdown.sort_by_key(|m| std::cmp::Reverse(at(m)));
        for it in markdown.iter().filter(|m| guide(m)) {
            let id = file_row(&mut rows, it, &age_of(it));
            push(&mut files, id);
        }
        for it in markdown.iter().filter(|m| !guide(m)).take(MAX_FILES.2) {
            let id = if st(Some(it), "path").ends_with(".md") { format!("md:{}", st(Some(it), "path")) } else { String::new() };
            if !id.is_empty() && files.contains(&id) {
                continue;
            }
            old_docs.push(file_row(&mut rows, it, &age_of(it)));
        }
        count_words(changed_all.len(), uncommitted.len(), "edited")
    } else {
        for it in &screen_files {
            let id = file_row(&mut rows, it, "screen");
            // Built from the screen: left out of what the ideas are made from.
            if let Some(r) = rows.by.get_mut(&id) {
                r["volatile"] = json!(true);
            }
            push(&mut files, id);
        }
        markdown.sort_by_key(|m| std::cmp::Reverse(at(m)));
        for it in markdown.iter().take(MAX_FILES.2) {
            let id = file_row(&mut rows, it, &age_of(it));
            push(&mut files, id);
        }
        if markdown.is_empty() {
            count_words(screen_files.len(), 0, "")
        } else if screen_files.is_empty() {
            format!("{} docs", markdown.len())
        } else {
            count_words(screen_files.len() + markdown.len(), screen_files.len(), "on screen")
        }
    };
    if !old_docs.is_empty() {
        let n = old_docs.len();
        panel(&mut rows, &mut views, "docs", &format!("Older docs · {short}"), "Filter docs", "Open", old_docs, "files");
        files.push(rows.add("menu:docs", "Older docs…", "", &n.to_string(), "clock", json!({ "type": "view", "view": "docs" })));
    }
    let files_any = !files.is_empty();
    panel(&mut rows, &mut views, "files", &format!("Files · {short}"), "Filter files", "Open", files, "menu");

    // ---- PR #912… (this tab's PR first, preselected; its failing runs,
    // Re-run failed, Checks, then the other PRs) or PRs…
    let pr = i.status.and_then(|x| x.get("pr")).filter(|p| !p.is_null() && s(p, "state") == Some("OPEN"));
    let nx = crate::next::of(i.status, i.next);
    let wt_root = suggests.first().and_then(|x| x.get("repo")).map(|r| st(Some(r), "root").to_string()).unwrap_or_default();
    let wt_label = i.status.map(|x| st(Some(x), "name").to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| short.clone());
    let step_title =
        i.status.and_then(|x| x.get("linear")).filter(|l| !l.is_null()).map(|l| format!("{} {}", st(Some(l), "id"), st(Some(l), "title")).trim().to_string());
    let step_branch = i.status.map(|x| st(Some(x), "branch").to_string()).unwrap_or_default();
    let mut step_detail: Option<String> = None;
    let mut own: Option<(String, String)> = None; // (its key, the category's detail)
    let mut pr_ids: Vec<String> = Vec::new();
    let mut runs_for_copy: Vec<(String, String)> = Vec::new();
    let mut own_url = String::new();
    let mut own_title = String::new();
    if let Some(p) = pr {
        let n = js_string(p.get("number").unwrap_or(&Value::Null));
        let title = st(Some(p), "title");
        let url = st(Some(p), "url").to_string();
        let pslug = s(p, "repo").map(String::from).unwrap_or_else(|| slug.clone());
        let c = checks(p);
        let words = if nx == crate::next::Next::Ready { "ready".to_string() } else { ci_words(&c) };
        let approvers: Vec<String> = as_arr(p.get("reviews").unwrap_or(&Value::Null))
            .iter()
            .filter(|r| s(r, "state") == Some("APPROVED"))
            .filter_map(|r| r.get("author").and_then(|a| s(a, "login")).or_else(|| s(r, "author")).map(String::from))
            .collect();
        let reviews = as_arr(p.get("reviews").unwrap_or(&Value::Null)).len();
        let sub = match s(p, "decision") {
            Some("APPROVED") if !approvers.is_empty() => format!("approved by {}", approvers.join(", ")),
            Some("APPROVED") => "approved".into(),
            Some("CHANGES_REQUESTED") => "changes requested".into(),
            _ if reviews > 0 => format!("{reviews} review{}", if reviews == 1 { "" } else { "s" }),
            _ => format!("→ {}", st(Some(p), "base")),
        };
        own_url = url.clone();
        own_title = format!("#{n} {title}");
        pr_ids.push(rows.add(&format!("pr:{pslug}#{n}"), &own_title, &sub, &words, "link", json!({ "type": "open_url", "url": url, "target": target })));
        // Step 3: behind the base (state 2, a failing check, comes first: its run row is the step).
        if let crate::next::Next::Sync { behind, base } = &nx {
            pr_ids.push(rows.add(
                "next:sync",
                &cut_middle(&format!("{base} → {wt_label}"), b.title),
                &cut_end(&format!("merge {behind} commit{} · you confirm", if *behind == 1 { "" } else { "s" }), b.subtitle),
                &cut_end(&format!("↓{behind}"), b.detail),
                "terminal",
                json!({ "type": "wt_sync", "mutates": true, "two_step": true, "repo_root": wt_root, "path": path, "label": wt_label, "branch": step_branch, "base": base, "target": target }),
            ));
        }
        let mut seen_runs: Vec<String> = Vec::new();
        for (name, u, _) in &c.failed {
            let Some(u) = u else { continue };
            if seen_runs.contains(u) {
                continue;
            }
            seen_runs.push(u.clone());
            runs_for_copy.push((name.clone(), u.clone()));
            pr_ids.push(rows.add(
                &format!("run:{pslug}#{n}:{name}"),
                &cut_middle(name, b.title),
                "failing run",
                "✕",
                "gear",
                // ↩ opens the failed steps' log in a pane (the browser stays on Checks and Copy…).
                match run_id(u) {
                    Some(run) => json!({ "type": "log_failed", "mutates": true, "repo": pslug, "run": run.to_string(), "job": job_id(u), "name": name, "pr": n.to_string(), "url": u, "target": target }),
                    None => json!({ "type": "open_url", "url": u, "target": target }),
                },
            ));
        }
        let runs = run_ids(&c);
        if !runs.is_empty() {
            let names: Vec<String> = c.failed.iter().map(|f| f.0.clone()).collect();
            // Re-run changes CI for everyone: it asks first, on the Mac too.
            pr_ids.push(rows.add(
                &format!("rerun:{pslug}#{n}"),
                "Re-run failed",
                &names.join(", "),
                "",
                "terminal",
                json!({ "type": "rerun", "mutates": true, "repo": pslug, "pr": p.get("number"), "head_sha": p.get("head"), "run_ids": runs, "target": target,
                    "confirm": { "title": format!("Re-run {} in {short}?", names.join(", ")), "subtitle": format!("in {short} · #{n}'s failed checks"), "always": true } }),
            ));
        }
        if c.total > 0 {
            pr_ids.push(rows.add(
                &format!("checks:{pslug}#{n}"),
                "Checks",
                &format!("{} of {} passed", c.total - c.failed.len() - c.pending, c.total),
                // The checks' own state (✓), never "ready", which reads as ready to merge.
                &ci_words(&c),
                "gear",
                json!({ "type": "open_url", "url": format!("{url}/checks"), "target": target }),
            ));
        }
        step_detail = crate::next::detail(&nx).filter(|_| matches!(nx, crate::next::Next::Sync { .. } | crate::next::Next::Ready));
        own = Some((format!("{pslug}#{n}"), step_detail.clone().unwrap_or(words)));
    }
    // No open PR: step 1 (merged and clean) or step 5 (ahead, no PR) is row 1 of PRs….
    if own.is_none() {
        match &nx {
            crate::next::Next::Create { ahead, base } => {
                pr_ids.push(rows.add(
                    "next:create",
                    &cut_middle(&wt_label, b.title),
                    &cut_end(&format!("a draft PR into {base} · pushes {ahead} commit{}", if *ahead == 1 { "" } else { "s" }), b.subtitle),
                    "new",
                    "plus",
                    json!({ "type": "pr_create", "mutates": true, "two_step": true, "repo_root": wt_root, "path": path, "label": wt_label, "branch": step_branch, "base": base,
                        "slug": slug, "title": step_title.clone().unwrap_or_else(|| step_branch.clone()),
                        "issue_url": i.status.and_then(|x| x.get("linear")).and_then(|l| s(l, "url")), "target": target }),
                ));
                step_detail = crate::next::detail(&nx);
            }
            crate::next::Next::Remove => {
                pr_ids.push(rows.add(
                    "next:remove",
                    &cut_middle(&wt_label, b.title),
                    &cut_end("remove this worktree · you confirm", b.subtitle),
                    "done",
                    "terminal",
                    json!({ "type": "wt_remove", "mutates": true, "two_step": true, "repo_root": wt_root, "path": path, "label": wt_label, "target": target }),
                ));
                step_detail = crate::next::detail(&nx);
            }
            _ => {}
        }
    }
    // The other PRs, one row each, review requests first.
    let mut prs: Vec<Pr> = Vec::new();
    for sg in &suggests {
        let rslug = st(sg.get("repo"), "slug").to_string();
        let trees: Vec<&Value> = as_arr(sg.get("items").unwrap_or(&Value::Null)).iter().filter(|x| s(x, "kind") == Some("worktree")).collect();
        let tree_of =
            |n: &str| trees.iter().find(|w| w.get("pr").filter(|p| !p.is_null()).is_some_and(|p| js_string(p.get("number").unwrap_or(&Value::Null)) == n));
        let mut add = |n: String, title: String, url: String, review: bool, draft: bool, author: String| {
            let key = format!("{rslug}#{n}");
            if own.as_ref().is_some_and(|o| o.0 == key) || prs.iter().any(|x| x.id == format!("pr:{key}")) {
                return;
            }
            let w = tree_of(&n);
            prs.push(Pr {
                id: format!("pr:{key}"),
                n,
                title,
                url,
                review,
                draft,
                author,
                tree: w.map(|w| st(Some(w), "title").to_string()).unwrap_or_default(),
                ci: w.and_then(|w| w.get("pr")).map(|p| ci_token(p, b)).unwrap_or_default(),
                failing: w.and_then(|w| w.get("pr")).map(glyph) == Some("✕"),
            });
        };
        for p in as_arr(sg.get("prs").unwrap_or(&Value::Null)) {
            let n = js_string(p.get("number").unwrap_or(&Value::Null));
            let url = s(p, "url").map(String::from).unwrap_or_else(|| format!("https://github.com/{rslug}/pull/{n}"));
            let author = if truthy(p.get("mine")) { "yours".to_string() } else { st(Some(p), "author").to_string() };
            add(n, st(Some(p), "title").to_string(), url, truthy(p.get("review")), truthy(p.get("draft")), author);
        }
        for w in &trees {
            let Some(p) = w.get("pr").filter(|p| !p.is_null()) else { continue };
            if !matches!(s(p, "state"), Some("open") | Some("draft")) {
                continue;
            }
            let n = js_string(p.get("number").unwrap_or(&Value::Null));
            add(
                n.clone(),
                st(Some(w), "subtitle").to_string(),
                format!("https://github.com/{rslug}/pull/{n}"),
                false,
                s(p, "state") == Some("draft"),
                String::new(),
            );
        }
    }
    prs.sort_by_key(|p| !p.review);
    let n_review = prs.iter().filter(|p| p.review).count();
    for p in &prs {
        let sub = if p.review || p.tree.is_empty() { p.author.clone() } else { p.tree.clone() };
        // One token: what asks for you, then what fails, then a draft, then its CI.
        let detail = if p.review {
            "review".to_string()
        } else if p.failing {
            p.ci.clone()
        } else if p.draft {
            "draft".into()
        } else {
            p.ci.clone()
        };
        pr_ids.push(rows.add(&p.id, &format!("#{} {}", p.n, p.title), &sub, &detail, "link", json!({ "type": "open_url", "url": p.url, "target": target })));
    }
    let pr_cat: Option<String> = match &own {
        Some((key, words)) => {
            let n = key.rsplit_once('#').map(|x| x.1).unwrap_or("");
            panel(&mut rows, &mut views, "pr", &format!("PR #{n} · {short}"), "Filter checks and PRs", "Open", pr_ids, "menu");
            Some(rows.top("menu:pr", &format!("PR #{n}…"), words, "link", json!({ "type": "view", "view": "pr" })))
        }
        None if !prs.is_empty() || step_detail.is_some() => {
            panel(&mut rows, &mut views, "prs", &format!("PRs · {short}"), "Filter PRs", "Open", pr_ids, "menu");
            let detail = step_detail.clone().unwrap_or_else(|| count_words(prs.len(), n_review, "review"));
            Some(rows.top("menu:prs", "PRs…", &detail, "link", json!({ "type": "view", "view": "prs" })))
        }
        None => None,
    };

    // ---- Issues…: the projects first (↩ goes to the project's worktree, or
    // creates it), then issues to start (↩ creates the worktree), then this
    // tab's (↩ opens Linear)
    let mut proj_ids: Vec<String> = Vec::new();
    for sg in &suggests {
        let rroot = st(sg.get("repo"), "root").to_string();
        let rname = basename(&rroot).to_string();
        let list = sg.get("projects").and_then(|p| p.get("list")).unwrap_or(&Value::Null);
        for p in as_arr(list) {
            let (key, name) = (st(Some(p), "key"), st(Some(p), "name"));
            let n = p.get("issues").and_then(Value::as_u64).unwrap_or(0);
            let progress = p.get("progress").and_then(Value::as_f64).map(|x| format!("{}%", (x * 100.0).round() as i64)).unwrap_or_default();
            let wt = p.get("worktree").filter(|w| w.is_object());
            let (state, action, detail) = match wt {
                Some(w) => {
                    let (label, wpath) = (st(Some(w), "label"), st(Some(w), "path"));
                    let tab = has_tab(label);
                    let mut names = vec![name.to_string(), key.to_string(), label.to_string()];
                    names.extend(s(w, "branch").map(String::from));
                    let action = with(
                        json!({ "type": "wt_open", "mutates": true, "repo_root": rroot, "path": wpath, "label": label, "names": names, "target": target }),
                        confirm(
                            format!("{} {label}?", if tab { "Go to" } else { "Open tab" }),
                            if tab { format!("switches to its tab in {rname}") } else { format!("opens a tab in {rname}") },
                        ),
                    );
                    (
                        if tab {
                            "tab open"
                        } else if phone {
                            "no tab"
                        } else {
                            "worktree, no tab"
                        },
                        action,
                        progress,
                    )
                }
                None => {
                    let branch = st(Some(p), "branch");
                    if branch.is_empty() {
                        continue;
                    }
                    let folder = branch.rsplit('/').next().unwrap_or(branch);
                    let tracks = truthy(p.get("tracks"));
                    // Where the branch comes from, as long as the row allows.
                    let base = s(p, "base").filter(|x| !x.is_empty()).unwrap_or("origin/main");
                    let options = if tracks {
                        vec![format!("{branch} · from origin's branch"), "from origin's branch".to_string()]
                    } else {
                        vec![format!("new {branch} from {base}"), format!("new branch from {base}")]
                    };
                    let sub = options.iter().find(|o| len(o) <= b.subtitle).cloned().unwrap_or_else(|| cut_end(&options[1], b.subtitle));
                    let action = json!({ "type": "wt_create", "mutates": true, "repo_root": rroot, "choice": branch, "project": key, "tracks": tracks,
                        "names": [name, key], "target": target,
                        "confirm": { "title": format!("Create worktree {folder}?"), "subtitle": sub, "always": true } });
                    ("no worktree yet", action, "new".to_string())
                }
            };
            let state = if phone { state.replace("no worktree yet", "no worktree") } else { state.to_string() };
            let issues = |of_your: bool| match n {
                0 => String::new(),
                1 => " · 1 issue".to_string(),
                n if of_your => format!(" · {n} of your issues"),
                n => format!(" · {n} issues"),
            };
            let head = if phone { String::new() } else { "project · ".to_string() };
            let mut sub = format!("{head}{state}{}", issues(!phone));
            if len(&sub) > b.subtitle {
                sub = format!("{head}{state}{}", issues(false));
            }
            let id = if many_repos { format!("project:{rname}:{key}") } else { format!("project:{key}") };
            proj_ids.push(rows.add(&id, name, &sub, &detail, "package", action));
        }
    }
    let n_proj = proj_ids.len();
    let mut is_ids: Vec<String> = Vec::new();
    let mut seen_issues: Vec<String> = Vec::new();
    for sg in &suggests {
        let rroot = st(sg.get("repo"), "root").to_string();
        let rname = basename(&rroot).to_string();
        for it in as_arr(sg.get("items").unwrap_or(&Value::Null)).iter().filter(|x| s(x, "kind") == Some("issue")) {
            let key = st(Some(it), "title").to_string();
            if seen_issues.contains(&key) {
                continue;
            }
            seen_issues.push(key.clone());
            is_ids.push(rows.add(
                &format!("start:{key}"),
                &format!("{key} {}", st(Some(it), "subtitle")),
                &{
                    let project = st(Some(it), "project");
                    // The phone's row is short: the project is the context.
                    let word = if project.is_empty() {
                        "to start".to_string()
                    } else if phone {
                        project.to_string()
                    } else {
                        format!("to start · {project}")
                    };
                    if many_repos {
                        format!("{rname} · {word}")
                    } else {
                        word
                    }
                },
                &state_word(st(Some(it), "detail")),
                "plus",
                with(
                    json!({ "type": "wt_create", "mutates": true, "repo_root": rroot, "choice": key, "target": target }),
                    confirm(format!("Start {key}?"), format!("creates a worktree in {rname}")),
                ),
            ));
        }
    }
    let to_start = is_ids.len();
    let lin = i.status.and_then(|x| x.get("linear")).filter(|l| !l.is_null() && s(l, "id").is_some());
    let mut lin_url = String::new();
    if let Some(l) = lin {
        let id = st(Some(l), "id");
        if let Some(u) = s(l, "url") {
            lin_url = u.to_string();
            is_ids.push(rows.add(
                &format!("issue:{id}"),
                &format!("{id} {}", st(Some(l), "title")),
                "this tab",
                &state_word(st(Some(l), "state")),
                "tag",
                json!({ "type": "open_url", "url": u, "target": target }),
            ));
        }
    }
    let n_issues = is_ids.len();
    let issues_any = n_issues > 0 || n_proj > 0;
    let issues_detail = if n_proj > 0 { count_issues_detail(n_proj, n_issues) } else { count_words(n_issues, to_start, "to start") };
    is_ids.splice(0..0, proj_ids);
    let issues_hint = if n_proj > 0 { "Filter projects and issues" } else { "Filter issues" };
    panel(&mut rows, &mut views, "issues", &format!("Issues · {short}"), issues_hint, "Go", is_ids, "menu");

    // ---- Links… (not the PR, its runs or this tab's issue: those have
    // their own homes) and Copy… (every link, the PR and runs too)
    let link_items: Vec<&Value> = i.links.map(|l| as_arr(l.get("items").unwrap_or(&Value::Null)).iter().collect()).unwrap_or_default();
    let mut li_ids: Vec<String> = Vec::new();
    // (key, title, url, token): the token only tells the PR and a failing run from the rest.
    let mut copy: Vec<(String, String, String, String)> = Vec::new();
    let mut screen_urls: std::collections::HashSet<String> = std::collections::HashSet::new();
    if !own_url.is_empty() {
        copy.push(("pr".into(), own_title.clone(), own_url.clone(), "PR".into()));
    }
    for (name, u) in &runs_for_copy {
        copy.push((format!("run:{name}"), name.clone(), u.clone(), "✕".into()));
    }
    if !lin_url.is_empty() {
        let l = lin.unwrap();
        copy.push(("issue".into(), st(Some(l), "id").to_string(), lin_url.clone(), String::new()));
    }
    for it in &link_items {
        let qid = st(Some(it), "id");
        let Some(url) = s(it, "url") else { continue };
        if matches!(qid, "edit" | "rerun" | "pr" | "ci") || (qid == "linear" && !lin_url.is_empty()) || runs_for_copy.iter().any(|r| r.1 == url) {
            continue;
        }
        let raw = st(Some(it), "title");
        let (title, sub, detail) = match qid {
            "preview" => ("preview".to_string(), url_words(url, b), String::new()),
            "repo" => (raw.to_string(), "GitHub repo".to_string(), String::new()),
            "project" => (raw.to_string(), "Linear project".to_string(), st(Some(it), "detail").rsplit(" · ").next().unwrap_or("").to_string()),
            "linear" => (raw.to_string(), "Linear issue".to_string(), state_word(st(Some(it), "detail"))),
            _ => {
                let sub = st(Some(it), "subtitle");
                (raw.to_string(), if sub == url { url_words(url, b) } else { sub.to_string() }, String::new())
            }
        };
        let icon = st(Some(it), "icon");
        // Built from the screen: never in the ideas' input; to Ask and Do only with the screen.
        if qid.starts_with("screen-") {
            screen_urls.insert(url.to_string());
        }
        li_ids.push(rows.add(
            &format!("link:{qid}"),
            &title,
            &sub,
            &detail,
            if icon.is_empty() { "globe" } else { icon },
            json!({ "type": "open_url", "url": url, "target": target }),
        ));
        if !copy.iter().any(|c| c.2 == url) {
            copy.push((qid.to_string(), title, url.to_string(), String::new()));
        }
    }
    for id in &li_ids {
        if let Some(r) = rows.by.get_mut(id).filter(|r| screen_urls.contains(s(&r["action"], "url").unwrap_or(""))) {
            r["volatile"] = json!(true);
        }
    }
    let n_links = li_ids.len();
    panel(&mut rows, &mut views, "links", &format!("Links · {short}"), "Filter links", "Open", li_ids, "menu");
    let mut cp_ids: Vec<String> = Vec::new();
    for (key, title, url, tok) in &copy {
        cp_ids.push(rows.add(
            &format!("copy:{key}"),
            title,
            &url_words(url, b),
            tok,
            "link",
            json!({ "type": "copy_url", "url": url, "what": title, "target": target }),
        ));
    }
    for id in &cp_ids {
        if let Some(r) = rows.by.get_mut(id).filter(|r| screen_urls.contains(s(&r["action"], "url").unwrap_or(""))) {
            r["volatile"] = json!(true);
        }
    }
    let n_copy = cp_ids.len();
    panel(&mut rows, &mut views, "copy", &format!("Copy · {short}"), "Filter links", "Copy", cp_ids, "menu");

    // ---- Open in <editor>: this folder at once; in ~ a list of worktrees
    let mut ed_row: Option<String> = None;
    if !phone {
        if context == "other" {
            let mut ed_ids = Vec::new();
            for sg in &suggests {
                for w in as_arr(sg.get("items").unwrap_or(&Value::Null)).iter().filter(|x| s(x, "kind") == Some("worktree") && !truthy(x.get("done"))) {
                    let p = st(Some(w), "path");
                    ed_ids.push(rows.add(
                        &format!("edit:{p}"),
                        &cut_middle(st(Some(w), "title"), b.title),
                        &cut_start(&tilde(p, i.home), b.subtitle),
                        "",
                        "code",
                        json!({ "type": "edit_folder", "path": p, "target": target }),
                    ));
                }
            }
            if !ed_ids.is_empty() {
                let n = ed_ids.len();
                panel(&mut rows, &mut views, "editor", &format!("{editor} · ~"), "Filter folders", "Open", ed_ids, "menu");
                ed_row = Some(rows.top("menu:editor", &format!("Open in {editor}…"), &n.to_string(), "code", json!({ "type": "view", "view": "editor" })));
            }
        } else {
            ed_row = Some(rows.top(
                &format!("edit:{path}"),
                &format!("Open in {editor}"),
                "",
                "code",
                json!({ "type": "edit_folder", "path": path, "target": target }),
            ));
        }
    }

    // ---- the top level: categories in a fixed order; an empty one is hidden
    let mut menu: Vec<String> = Vec::new();
    menu.extend(needs_cat);
    let cat =
        |rows: &mut Rows, id: &str, title: &str, detail: &str, icon: &str, v: &str| rows.top(id, title, detail, icon, json!({ "type": "view", "view": v }));
    if wt_any {
        menu.push(cat(&mut rows, "menu:worktrees", "Worktrees…", &wt_detail, "branch", "worktrees"));
    }
    if files_any {
        menu.push(cat(&mut rows, "menu:files", "Files…", &files_detail, "code", "files"));
    }
    menu.extend(pr_cat);
    if issues_any {
        menu.push(cat(&mut rows, "menu:issues", "Issues…", &issues_detail, "tag", "issues"));
    }
    menu.extend(ed_row);
    if n_links > 0 {
        menu.push(cat(&mut rows, "menu:links", "Links…", &n_links.to_string(), "globe", "links"));
    }
    if n_copy > 0 {
        menu.push(cat(&mut rows, "menu:copy", "Copy…", &n_copy.to_string(), "link", "copy"));
    }
    // The phone: Other tab… last (the rows act on the tab the header names).
    if phone && !tabs.is_empty() {
        let mut tab_ids = Vec::new();
        for x in &tabs {
            let wid = st(Some(x), "window_id");
            let l = st(Some(x), "label");
            let same = wid == st(Some(&t), "window_id");
            tab_ids.push(rows.add(
                &format!("tab:{wid}"),
                &if l.is_empty() { "(unnamed tab)".into() } else { cut_middle(l.split(" · ").next().unwrap_or(l), b.title) },
                st(Some(x), "session"),
                if same { "now" } else { "" },
                "terminal",
                json!({ "type": "target_tab", "session_id": x.get("session_id"), "window_id": x.get("window_id"), "block_id": x.get("block_id") }),
            ));
        }
        let n = tab_ids.len();
        panel(&mut rows, &mut views, "tabs", "Other tab", "Filter tabs", "Pick", tab_ids, "menu");
        menu.push(rows.top("nav:pick-tab", "Other tab…", &n.to_string(), "terminal", json!({ "type": "view", "view": "tabs" })));
    }
    let loading = [i.links, i.suggest].iter().flatten().any(|x| {
        truthy(x.get("loading"))
            && x.get("loading").is_some_and(|l| l.as_bool() == Some(true) || l.as_object().is_some_and(|o| o.values().any(|v| v.as_bool() == Some(true))))
    });
    let placeholder = if phone { "Category, or find or ask" } else { "Category, or type to find or ask" };
    views.insert(
        "menu".into(),
        json!({ "title": if loading { format!("{short} · loading") } else { short.clone() }, "placeholder": placeholder, "confirm": "Go", "rows": menu }),
    );
    // Only the rows a view lists.
    let listed: HashSet<String> = views.values().flat_map(|v| as_arr(v.get("rows").unwrap_or(&Value::Null)).iter().map(js_string)).collect();
    rows.by.retain(|k, _| listed.contains(k));
    debug_assert!(rows.by.values().all(|r| len(&js_string(&r["title"])) <= b.title));

    json!({
        "v": V,
        "context": context,
        "target": { "session_id": t.get("session_id"), "window_id": t.get("window_id"), "block_id": t.get("block_id"),
            "label": label, "short": short, "cwd": cwd, "path": path, "repo_root": if root.is_empty() { Value::Null } else { json!(root) }, "branch": branch },
        "client": { "remote": phone, "device": device },
        "loading": loading,
        "repo": { "slug": slug, "name": basename(&root), "root": root, "linear": linear_base(i), "editor": editor },
        "views": views,
        "rows": rows.by,
    })
}

/// The Linear workspace's URL ("https://linear.app/acme") from any Linear link in hand.
fn linear_base(i: &In) -> Option<String> {
    let mut urls: Vec<&str> = Vec::new();
    if let Some(st_) = i.status {
        for p in [&["linear", "url"][..], &["project", "url"][..], &["linear", "projectUrl"][..]] {
            let mut v = Some(st_);
            for k in p {
                v = v.and_then(|x| x.get(*k));
            }
            urls.extend(v.and_then(Value::as_str));
        }
    }
    urls.into_iter().find_map(|u| {
        let rest = u.strip_prefix("https://linear.app/")?;
        let ws = rest.split('/').next().filter(|w| !w.is_empty())?;
        Some(format!("https://linear.app/{ws}"))
    })
}

/// A path's folder ("/a/b/c.ts" → "/a/b").
fn rexmods_dirname(p: &str) -> &str {
    p.rsplit_once('/').map(|(d, _)| if d.is_empty() { "/" } else { d }).unwrap_or("")
}

#[cfg(test)]
pub mod tests;
