// Pure rules for quick-links (no I/O): a PR's facts, the tab label, the
// palette's links. Ported from herdr-mods quick-links (extras.js, main.js)
// for Rex, which has tab labels and palettes instead of pane headers and
// hover cards.
use std::collections::HashSet;

use serde_json::{json, Map, Value};

use rexmods::ci::{ci_summary, conclusion_or_state, latest_checks, name_or_context};
use rexmods::done::{issue_done_words, pr_done};
use rexmods::linear::no_key_words;
use rexmods::util::{as_arr, encode_uri_component, is_js_space, js_len, js_slice_to, s, truthy};

use crate::url;

const FAILED: [&str; 5] = ["FAILURE", "TIMED_OUT", "ACTION_REQUIRED", "ERROR", "STARTUP_FAILURE"]; // as ci
const RUNNING: [&str; 6] = ["PENDING", "EXPECTED", "QUEUED", "IN_PROGRESS", "WAITING", "REQUESTED"];

/// A JS template's text of a value: undefined, null, a string, a number.
pub fn tpl(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(v) => rexmods::util::js_string(v),
    }
}

/// v[key], None when missing or null (JS `?.` then `??`).
pub fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key).filter(|x| !x.is_null())
}

fn join_truthy(parts: &[String], sep: &str) -> String {
    parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(sep)
}

#[derive(Debug, Clone)]
pub struct FailedCheck {
    pub name: Value,
    pub url: Option<String>,
    pub run: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Facts {
    pub total: usize,
    pub failed: Vec<FailedCheck>,
    pub pending: usize,
    #[cfg_attr(not(test), allow(dead_code))] // what the JS returned; the tests read it
    pub passed: usize,
    pub runs: Vec<String>,
}

fn run_id(url: &str) -> Option<String> {
    const RUNS: &str = "/actions/runs/";
    // The first occurrence followed by digits (a later one may still match).
    let mut from = 0;
    loop {
        let i = from + url[from..].find(RUNS)?;
        let d: String = url[i + RUNS.len()..].chars().take_while(char::is_ascii_digit).collect();
        if !d.is_empty() {
            return Some(d);
        }
        from = i + 1;
    }
}

/// The checks, the latest run of each name: counts, the failing ones (name,
/// link, Actions run ID) and the run IDs to re-run.
pub fn check_facts(rollup: &Value) -> Facts {
    let checks = latest_checks(rollup);
    let state = |c: &Value| {
        if conclusion_or_state(c).is_some_and(|x| FAILED.contains(&x)) {
            "failed"
        } else if if s(c, "__typename") == Some("CheckRun") { s(c, "status") != Some("COMPLETED") } else { s(c, "state").is_some_and(|x| RUNNING.contains(&x)) }
        {
            "pending"
        } else {
            "passed"
        }
    };
    let failed: Vec<FailedCheck> = checks
        .iter()
        .filter(|c| state(c) == "failed")
        .map(|c| {
            let url = s(c, "detailsUrl").or_else(|| s(c, "targetUrl")).map(String::from);
            let run = url.as_deref().and_then(run_id);
            FailedCheck { name: name_or_context(c), url, run }
        })
        .collect();
    let pending = checks.iter().filter(|c| state(c) == "pending").count();
    let mut runs: Vec<String> = Vec::new();
    for r in failed.iter().filter_map(|f| f.run.clone()) {
        if !runs.contains(&r) {
            runs.push(r);
        }
    }
    Facts { total: checks.len(), passed: checks.len() - failed.len() - pending, failed, pending, runs }
}

fn rollup(pr: &Value) -> &Value {
    pr.get("statusCheckRollup").unwrap_or(&Value::Null)
}

/// A PR's words: "#1221 ✓ approved", "#1221 ✕ 1/14 changes", "#1221 draft ◌ 6/14",
/// "merged", "closed" (number left out with number: false).
pub fn pr_words(pr: Option<&Value>, number: bool) -> String {
    let Some(pr) = pr.filter(|p| truthy(Some(p))) else { return String::new() };
    match s(pr, "state") {
        Some("MERGED") => return "merged".into(),
        Some("CLOSED") => return "closed".into(),
        _ => {}
    }
    let c = check_facts(rollup(pr));
    let ci = if c.total == 0 {
        String::new()
    } else if !c.failed.is_empty() {
        format!("✕ {}/{}", c.failed.len(), c.total)
    } else if c.pending > 0 {
        format!("◌ {}/{}", c.total - c.pending, c.total)
    } else {
        "✓".into()
    };
    let review = match s(pr, "decision") {
        Some("APPROVED") => "approved",
        Some("CHANGES_REQUESTED") => "changes",
        _ => "",
    };
    join_truthy(
        &[
            if number { format!("#{}", tpl(pr.get("number"))) } else { String::new() },
            if truthy(pr.get("isDraft")) { "draft".into() } else { String::new() },
            ci,
            review.into(),
        ],
        " ",
    )
}

fn count(g: &Value, k: &str) -> Option<String> {
    let v = g.get(k)?;
    if !truthy(Some(v)) {
        return None;
    }
    Some(tpl(Some(v)))
}

/// "↑2 ↓1 ±3", each only when non-zero.
pub fn git_words(g: Option<&Value>) -> String {
    let Some(g) = g.filter(|g| truthy(Some(g))) else { return String::new() };
    join_truthy(
        &[
            count(g, "ahead").map(|n| format!("↑{n}")).unwrap_or_default(),
            count(g, "behind").map(|n| format!("↓{n}")).unwrap_or_default(),
            count(g, "dirty").map(|n| format!("±{n}")).unwrap_or_default(),
        ],
        " ",
    )
}

pub const NAME_MAX: usize = 16;
const OLD_NAME_MAX: usize = 28; // labels before the name was clipped shorter are still ours
const BRANCH_MAX: usize = 24;

pub fn clip(s: &str, n: usize) -> String {
    if js_len(s) > n {
        format!("{}…", js_slice_to(s, n - 1))
    } else {
        s.to_string()
    }
}

/// JS `s.split(" · ", 2)` of a name holding " · ": its first two parts.
fn two_parts(s: &str) -> Option<(String, String)> {
    if !s.contains(" · ") {
        return None;
    }
    let mut it = s.split(" · ");
    Some((it.next().unwrap_or("").to_string(), it.next().unwrap_or("").to_string()))
}

/// The tab label for a status (see status): "MOSS-438 · #1221 ✓ approved · ↑2 ±3".
/// No PR: the Linear issue's status, or the project's. Done (a merged or
/// closed PR, a done Linear issue: shared done, worded as Cmd-W words it),
/// with nothing left to commit or push in a linked worktree: "· clean up".
pub fn label_text(st: &Value) -> Option<String> {
    let name = s(st, "name").filter(|n| !n.is_empty())?;
    let pr = get(st, "pr");
    let over = pr_done(pr.and_then(|p| s(p, "state")));
    let issue_words = issue_done_words(get(st, "linear"), true);
    let issue_prs = st.get("issuePrs").map(as_arr).unwrap_or(&[]);
    let state = if pr.is_some_and(|p| truthy(Some(p))) {
        pr_words(pr, true)
    } else if !issue_prs.is_empty() {
        issue_prs
            .iter()
            .map(|p| format!("{}{}", get(p, "short").map(|x| tpl(Some(x))).unwrap_or_default(), pr_words(Some(p), true)))
            .collect::<Vec<_>>()
            .join(" ")
    } else if !issue_words.is_empty() {
        issue_words.clone()
    } else if let Some(x) = get(st, "linear").and_then(|l| s(l, "state")).filter(|x| !x.is_empty()) {
        x.to_string()
    } else if let Some(x) = get(st, "project").and_then(|l| s(l, "state")).filter(|x| !x.is_empty()) {
        x.to_string()
    } else {
        String::new()
    };
    // Past an open PR, an issue that's done or cancelled (Duplicate) still shows.
    let issue_note = if !over && !issue_words.is_empty() && state != issue_words { issue_words.clone() } else { String::new() };
    // An open PR keeps the work going, whatever the issue says.
    let g = get(st, "git");
    let clean = !g.is_some_and(|g| truthy(g.get("dirty"))) && !g.is_some_and(|g| truthy(g.get("ahead")));
    let has_pr = pr.is_some_and(|p| truthy(Some(p)));
    let clean_up = if truthy(st.get("linked")) && (over || (!issue_words.is_empty() && !has_pr)) && clean { "clean up".to_string() } else { String::new() };
    // A project's words ("flight · checkout redesign") are short already; the
    // state goes before them ("flight · #904 ◌ 6/14 · checkout redesign"):
    // the iPhone shows a tab's label only to about 28 characters.
    let (prefix, words) = match two_parts(name) {
        Some((p, w)) => (Some(p), w),
        None => (None, String::new()),
    };
    let shown = match &prefix {
        Some(p) if !p.is_empty() => p.clone(),
        _ => clip(name, NAME_MAX),
    };
    let branch_note = s(st, "branchNote").filter(|b| !b.is_empty()).map(|b| clip(b, BRANCH_MAX)).unwrap_or_default();
    Some(join_truthy(&[shown, branch_note, state, issue_note, clean_up, words, git_words(g)], " · "))
}

pub struct Owner<'a> {
    pub default_label: &'a str,
    pub last_label: Option<&'a str>,
    pub name: Option<&'a str>,
    pub names: Vec<Option<&'a str>>,
}

/// Whether a tab's current label may be replaced: Rex's default ("Window
/// 4c50cb16") or none, the label rex-mods last gave it, the bare name wt gives
/// tabs, or our "<name> · …" format. Anything else is a name you typed.
/// names: other names the tab may have had (the folder, a main checkout's branch).
pub fn owned_label(current: Option<&str>, o: &Owner) -> bool {
    let c = rexmods::util::js_trim(current.unwrap_or(""));
    if c.is_empty() || c == o.default_label {
        return true;
    }
    if o.last_label.is_some_and(|l| !l.is_empty() && c == l) {
        return true;
    }
    let all = std::iter::once(o.name).chain(o.names.iter().copied()).flatten().filter(|n| !n.is_empty());
    for n in all {
        let mut shorts: Vec<String> = Vec::new();
        for x in [n.to_string(), clip(n, NAME_MAX), clip(n, OLD_NAME_MAX)] {
            if !shorts.contains(&x) {
                shorts.push(x);
            }
        }
        for short in shorts {
            if c == short || c.starts_with(&format!("{short} · ")) {
                return true;
            }
        }
        // A project's words after the state: "flight · #904 ◌ 6/14 · checkout redesign".
        if let Some((prefix, words)) = two_parts(n) {
            if !prefix.is_empty() && c.starts_with(&format!("{prefix} · ")) && c.split(" · ").any(|p| p == words) {
                return true;
            }
        }
    }
    false
}

// Branches PRs merge into (status has the same list for lookups).
pub const BASES: [&str; 6] = ["main", "master", "dev", "develop", "staging", "production"];

fn last_index_of(chars: &[char], what: char, from: isize) -> isize {
    let from = from.clamp(0, chars.len() as isize - 1);
    let mut i = from;
    while i >= 0 {
        if chars[i as usize] == what {
            return i;
        }
        i -= 1;
    }
    -1
}

/// A stacked PR's base, short: what's left once the part it shares with the
/// head is gone, from the word where they differ
/// (…-slice-4-payment-step against …-slice-1-cart-summary-card: slice-4-payment-step).
pub fn short_base(base: &str, head: &str) -> String {
    let b: Vec<char> = base.chars().collect();
    let h: Vec<char> = head.chars().collect();
    let mut i = 0;
    while i < b.len() && i < h.len() && b[i] == h[i] {
        i += 1;
    }
    if b.is_empty() {
        return String::new();
    }
    let from = i as isize - 2;
    let cut = last_index_of(&b, '-', from).max(last_index_of(&b, '/', from));
    let out: String = if cut > 0 && i > 0 { b[cut as usize + 1..].iter().collect() } else { base.to_string() };
    clip(&out, 48)
}

// No review decision (a base that requires none, a flight): what the
// reviews say: "changes requested by @x", "approved by @y", "1 review
// requested", "commented by @x".
fn review_words(pr: &Value) -> String {
    let r = pr.get("reviews").map(as_arr).unwrap_or(&[]);
    let who = |state: &str, words: &str| -> String {
        match r.iter().find(|x| s(x, "state") == Some(state)) {
            None => String::new(),
            Some(x) => match x.get("by") {
                Some(by) if truthy(Some(by)) => format!("{words} by @{}", tpl(Some(by))),
                _ => words.to_string(),
            },
        }
    };
    let a = who("CHANGES_REQUESTED", "changes requested");
    if !a.is_empty() {
        return a;
    }
    let a = who("APPROVED", "approved");
    if !a.is_empty() {
        return a;
    }
    if truthy(pr.get("requested")) {
        let n = tpl(pr.get("requested"));
        return format!("{n} review{} requested", if n == "1" { "" } else { "s" });
    }
    who("COMMENTED", "commented")
}

/// A PR's state in words, for the Links row: "draft · CI 1/15 failing",
/// "CI passing · no review yet · → slice-4-payment-step".
pub fn pr_status(pr: Option<&Value>, head: &str) -> String {
    let Some(pr) = pr.filter(|p| truthy(Some(p))) else { return String::new() };
    match s(pr, "state") {
        Some("MERGED") => return "merged".into(),
        Some("CLOSED") => return "closed".into(),
        _ => {}
    }
    let c = check_facts(rollup(pr));
    let ci = if c.total == 0 {
        String::new()
    } else if !c.failed.is_empty() {
        format!("CI {}/{} failing", c.failed.len(), c.total)
    } else if c.pending > 0 {
        format!("CI {}/{} running", c.total - c.pending, c.total)
    } else {
        "CI passing".into()
    };
    let draft = truthy(pr.get("isDraft"));
    let review = match s(pr, "decision") {
        Some("APPROVED") => "approved".to_string(),
        Some("CHANGES_REQUESTED") => "changes requested".to_string(),
        d => {
            let w = review_words(pr);
            if !w.is_empty() {
                w
            } else if d == Some("REVIEW_REQUIRED") && !draft {
                "no review yet".into()
            } else {
                String::new()
            }
        }
    };
    let base = match s(pr, "base").filter(|b| !b.is_empty()) {
        Some(b) if !BASES.contains(&b) => format!("→ {}", short_base(b, head)),
        _ => String::new(),
    };
    join_truthy(&[if draft { "draft".into() } else { String::new() }, ci, review, base], " · ")
}

fn segs(p: &str) -> Vec<&str> {
    p.strip_prefix('/').unwrap_or(p).split('/').collect()
}

fn digits_all(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn leading_digits(s: &str) -> &str {
    let n = s.bytes().take_while(u8::is_ascii_digit).count();
    &s[..n]
}

fn linear_issue_in(p: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = p[from..].find("/issue/") {
        let start = from + i + 7;
        from = from + i + 1;
        let b = &p.as_bytes()[start..];
        if b.first().is_none_or(|c| !c.is_ascii_uppercase()) {
            continue;
        }
        let team = b.iter().take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit()).count();
        if b.get(team) != Some(&b'-') {
            continue;
        }
        let n = b[team + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        if n == 0 {
            continue;
        }
        return Some(p[start..start + team + 1 + n].to_string());
    }
    None
}

/// An on-screen URL's title by what it is: "PR #916 review", "Actions job
/// 802780472342", "release v0.9.1", "KITE-44"; else host and path.
pub fn url_title(u: &str) -> String {
    let Some(x) = url::parse(u) else { return u.to_string() };
    let p = x.pathname.trim_end_matches('/');
    let host = x.host();
    if host == "github.com" {
        let sg = segs(p);
        let owned = sg.len() >= 3 && !sg[0].is_empty() && !sg[1].is_empty();
        if owned && sg.len() >= 7 && sg[2] == "actions" && sg[3] == "runs" && digits_all(sg[4]) && sg[5] == "job" && !leading_digits(sg[6]).is_empty() {
            return format!("Actions job {}", leading_digits(sg[6]));
        }
        if owned && sg.len() >= 5 && sg[2] == "actions" && sg[3] == "runs" && !leading_digits(sg[4]).is_empty() {
            return format!("Actions run {}", leading_digits(sg[4]));
        }
        if owned && (sg.len() == 4 || sg.len() == 5) && (sg[2] == "pull" || sg[2] == "issues") && digits_all(sg[3]) {
            let tail = sg.get(4).copied();
            if tail.is_none_or(|t| matches!(t, "files" | "commits" | "checks")) {
                let what = format!("{} #{}", if sg[2] == "pull" { "PR" } else { "issue" }, sg[3]);
                let h = &x.hash;
                return if h.starts_with("#pullrequestreview-") {
                    format!("{what} review")
                } else if h.starts_with("#issuecomment") || h.starts_with("#discussion_r") {
                    format!("{what} comment")
                } else if let Some(t) = tail {
                    format!("{what} {t}")
                } else {
                    what
                };
            }
        }
        if owned && sg.len() >= 5 && sg[2] == "releases" && sg[3] == "tag" {
            let tag = sg[4..].join("/");
            if !tag.is_empty() {
                return format!("release {}", rexmods::util::decode_uri_component(&tag).unwrap_or(tag));
            }
        }
        if owned
            && sg.len() >= 4
            && sg[2] == "commit"
            && sg[3].len() >= 7
            && sg[3].as_bytes()[..7].iter().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
        {
            return format!("commit {}", &sg[3][..7]);
        }
    }
    if host == "linear.app" {
        if let Some(id) = linear_issue_in(p) {
            return id;
        }
    }
    clip(&format!("{host}{p}"), 70)
}

// API endpoints printed in errors aren't pages to open.
const API_HOSTS: [&str; 3] = ["api.github.com", "uploads.github.com", "api.linear.app"];

// A tab's label in a row ("in MOSS-438 · #912 ✕ 2/14" under a re-run),
// cut where it gets long.
const TAB_MAX: usize = 27;
pub fn tab_words(tab: Option<&str>) -> String {
    match tab.filter(|t| !t.is_empty()) {
        None => "this tab".into(),
        Some(t) if js_len(t) > TAB_MAX => format!("{}…", js_slice_to(t, TAB_MAX - 1).trim_end_matches(is_js_space)),
        Some(t) => t.to_string(),
    }
}

// The branch on GitHub once it's pushed (not a base branch), else the repo.
fn repo_url(st: &Value) -> String {
    let repo = &st["repo"];
    let base = format!("https://github.com/{}/{}", tpl(repo.get("owner")), tpl(repo.get("repo")));
    let branch = s(st, "branch").filter(|b| !b.is_empty());
    let up = get(st, "git").is_some_and(|g| truthy(g.get("upstream")));
    match branch {
        Some(b) if up && !BASES.contains(&b) => format!("{base}/tree/{}", b.split('/').map(encode_uri_component).collect::<Vec<_>>().join("/")),
        _ => base,
    }
}

pub struct LinkOpts<'a> {
    pub editor: &'a str,
    pub ports: Value,
    pub screen: Value,
    pub remote: bool,
    pub tls_ports: Vec<i64>,
    pub tab: Option<&'a str>,
}

impl Default for LinkOpts<'_> {
    fn default() -> Self {
        LinkOpts { editor: "Zed", ports: json!([]), screen: json!(""), remote: false, tls_ports: vec![], tab: None }
    }
}

fn item(pairs: &[(&str, Value)]) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert((*k).into(), v.clone());
    }
    Value::Object(m)
}

/// The screen text a links ask passed (String(text ?? "")).
pub fn screen_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        other => tpl(Some(other)),
    }
}

/// The palette's links for a status, in order. Each: { id, title, subtitle?,
/// detail?, icon, url? | action? }. action: rerun | edit. The subtitle says
/// what a row is, the detail its state. remote: the palette was opened on
/// another device (the phone): no opening a folder in the editor (that would
/// happen on the Mac); short details and the PR's and issue's titles as
/// subtitles; CI to the PR's checks page (a signed-out phone browser 404s on
/// a private repo's Actions job). tab: the tab's label, named by the row that
/// changes it. tls_ports: the tab's ports that answered a TLS handshake.
pub fn link_items(st: &Value, o: &LinkOpts) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let screen = screen_text(&o.screen);
    let extras = |out: &mut Vec<Value>| {
        let key = |u: &str| -> String {
            // ^(https?://[^/?#]+)/$ -> without the slash
            let rest = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://"));
            if let Some(r) = rest {
                if let Some(auth) = r.strip_suffix('/') {
                    if !auth.is_empty() && !auth.contains(['/', '?', '#']) {
                        return u[..u.len() - 1].to_string();
                    }
                }
            }
            u.to_string()
        };
        let mut have: HashSet<String> = out.iter().filter_map(|i| s(i, "url")).filter(|u| !u.is_empty()).map(key).collect();
        let urls: Vec<String> = screen_urls(&screen).into_iter().filter(|u| !API_HOSTS.contains(&host_of(u).as_str())).collect();
        let servers = port_items(&o.ports, &urls, &o.tls_ports);
        for it in &servers {
            let k = key(s(it, "url").unwrap_or(""));
            if !have.contains(&k) {
                out.push(it.clone());
                have.insert(k);
            }
        }
        // A dev server's own root, under any of its names (Local, Network), is its row.
        let port = |u: &str| -> Option<i64> {
            let x = url::parse(u)?;
            (x.pathname == "/" && x.search.is_empty()).then(|| x.port_number())
        };
        let served: HashSet<i64> = servers.iter().filter_map(|it| s(it, "id")).filter_map(|id| id.get(5..)?.parse().ok()).collect();
        let left: Vec<String> = urls.into_iter().filter(|u| !have.contains(&key(u)) && !port(u).is_some_and(|p| served.contains(&p))).collect();
        for (n, (title, u)) in screen_rows(&left).into_iter().enumerate() {
            if n == SCREEN_ROWS {
                break;
            }
            out.push(item(&[
                ("id", json!(format!("screen-{n}"))),
                ("subtitle", json!(u)),
                ("detail", json!("on screen")),
                ("icon", json!("globe")),
                ("title", json!(title)),
                ("url", json!(u)),
            ]));
        }
    };
    if !get(st, "root").is_some_and(|r| truthy(Some(r))) {
        extras(&mut out);
        return out;
    }
    let pr = get(st, "pr").filter(|p| truthy(Some(p)));
    let facts = pr.filter(|p| s(p, "state") == Some("OPEN")).map(|p| check_facts(rollup(p)));
    let failing = facts.filter(|f| !f.failed.is_empty());
    let names = failing.as_ref().map(|f| f.failed.iter().map(|x| tpl(Some(&x.name))).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    if let (Some(f), Some(pr)) = (&failing, pr) {
        let first = f.failed.iter().find(|x| x.url.as_deref().is_some_and(|u| u.contains("/actions/runs/"))).unwrap_or(&f.failed[0]);
        let pr_url = tpl(pr.get("url"));
        let u = if o.remote { format!("{pr_url}/checks") } else { first.url.clone().unwrap_or(pr_url) };
        out.push(item(&[
            ("id", json!("ci")),
            ("title", json!(if o.remote { "CI failing → checks" } else { "CI failing → run" })),
            ("subtitle", json!(names)),
            ("detail", json!(format!("✕ {}/{}", f.failed.len(), f.total))),
            ("icon", json!("gear")),
            ("url", json!(u)),
        ]));
    }
    let branch = s(st, "branch").unwrap_or("");
    if let Some(pr) = pr {
        let number = tpl(pr.get("number"));
        let url = pr.get("url").cloned().unwrap_or(Value::Null);
        if o.remote {
            let sub = s(pr, "title").filter(|t| !t.is_empty()).unwrap_or("Pull request");
            out.push(item(&[
                ("id", json!("pr")),
                ("title", json!(format!("PR #{number}"))),
                ("subtitle", json!(sub)),
                ("detail", json!(pr_words(Some(pr), false))),
                ("icon", json!("link")),
                ("url", url),
            ]));
        } else {
            let title = format!("#{number} {}", tpl(pr.get("title"))).trim_matches(is_js_space).to_string();
            out.push(item(&[
                ("id", json!("pr")),
                ("title", json!(title)),
                ("subtitle", json!("Pull request")),
                ("detail", json!(pr_status(Some(pr), branch))),
                ("icon", json!("link")),
                ("url", url),
            ]));
        }
    }
    let linear = get(st, "linear").filter(|l| truthy(Some(l)));
    for (i, p) in st.get("issuePrs").map(as_arr).unwrap_or(&[]).iter().enumerate() {
        let by = linear.and_then(|l| get(l, "id")).map(|x| tpl(Some(x))).unwrap_or_else(|| "its issue".into());
        out.push(item(&[
            ("id", json!(format!("issue-pr-{i}"))),
            ("title", json!(format!("{}#{} {}", tpl(p.get("repo")), tpl(p.get("number")), tpl(p.get("title"))))),
            ("subtitle", json!(format!("found by {by}"))),
            ("detail", json!(if o.remote { pr_words(Some(p), false) } else { pr_status(Some(p), "") })),
            ("icon", json!("link")),
            ("url", p.get("url").cloned().unwrap_or(Value::Null)),
        ]));
    }
    if let Some(l) = linear {
        let state = s(l, "state").filter(|x| !x.is_empty());
        let detail = match state {
            Some(stt) => {
                join_truthy(&[stt.to_string(), get(l, "due").filter(|d| truthy(Some(d))).map(|d| format!("due {}", tpl(Some(d)))).unwrap_or_default()], " · ")
            }
            None => match st.get("noKey") {
                Some(k) if truthy(Some(k)) => no_key_words(k),
                _ => "looking up…".into(),
            },
        };
        let url = l.get("url").cloned().unwrap_or(Value::Null);
        let id = l.get("id").cloned().unwrap_or(Value::Null);
        if o.remote {
            let sub = s(l, "title").filter(|t| !t.is_empty()).unwrap_or("Linear issue");
            out.push(item(&[
                ("id", json!("linear")),
                ("title", id),
                ("subtitle", json!(sub)),
                ("detail", json!(detail)),
                ("icon", json!("tag")),
                ("url", url),
            ]));
        } else {
            let title = format!("{} {}", tpl(l.get("id")), get(l, "title").map(|t| tpl(Some(t))).unwrap_or_default()).trim_matches(is_js_space).to_string();
            out.push(item(&[
                ("id", json!("linear")),
                ("title", json!(title)),
                ("subtitle", json!("Linear issue")),
                ("detail", json!(detail)),
                ("icon", json!("tag")),
                ("url", url),
            ]));
        }
    }
    // The project: the branch's (flight/<slug>), else the issue's.
    let project = match get(st, "project") {
        Some(p) => Some(p.clone()),
        None => linear
            .filter(|l| truthy(l.get("project")))
            .map(|l| json!({ "title": l.get("project"), "url": l.get("projectUrl"), "state": l.get("projectState"), "progress": l.get("projectProgress") })),
    };
    if let Some(p) = project.filter(|p| truthy(p.get("url"))) {
        let progress = get(&p, "progress").and_then(Value::as_f64).map(|x| format!("{}%", (x * 100.0 + 0.5).floor() as i64)).unwrap_or_default();
        let state = get(&p, "state").filter(|x| truthy(Some(x))).map(|x| tpl(Some(x))).unwrap_or_default();
        out.push(item(&[
            ("id", json!("project")),
            ("title", p.get("title").cloned().unwrap_or(Value::Null)),
            ("subtitle", json!("Linear project")),
            ("detail", json!(join_truthy(&[state, progress], " · "))),
            ("icon", json!("tag")),
            ("url", p["url"].clone()),
        ]));
    }
    if let Some(pv) = get(st, "preview").filter(|p| truthy(p.get("url"))) {
        let env = get(pv, "env").map(|e| tpl(Some(e))).unwrap_or_default();
        out.push(item(&[
            ("id", json!("preview")),
            ("title", json!("Preview")),
            ("subtitle", pv["url"].clone()),
            ("detail", json!(env)),
            ("icon", json!("globe")),
            ("url", pv["url"].clone()),
        ]));
    }
    let mine = st.get("links").map(as_arr).unwrap_or(&[]);
    for pinned in [true, false] {
        for (i, l) in mine.iter().enumerate() {
            if truthy(l.get("pin")) == pinned {
                out.push(item(&[
                    ("id", json!(format!("mine-{i}"))),
                    ("title", l.get("label").cloned().unwrap_or(Value::Null)),
                    ("subtitle", l.get("url").cloned().unwrap_or(Value::Null)),
                    ("icon", json!(if pinned { "star" } else { "globe" })),
                    ("url", l.get("url").cloned().unwrap_or(Value::Null)),
                ]));
            }
        }
    }
    if let Some(repo) = get(st, "repo").filter(|r| truthy(Some(r))) {
        let title = format!("{}/{}", tpl(repo.get("owner")), tpl(repo.get("repo")));
        if o.remote {
            let sub = if branch.is_empty() { "Repository" } else { branch };
            out.push(item(&[("id", json!("repo")), ("title", json!(title)), ("subtitle", json!(sub)), ("icon", json!("code")), ("url", json!(repo_url(st)))]));
        } else {
            let detail = get(st, "branch").map(|b| tpl(Some(b))).unwrap_or_default();
            out.push(item(&[
                ("id", json!("repo")),
                ("title", json!(title)),
                ("subtitle", json!("Repository")),
                ("detail", json!(detail)),
                ("icon", json!("code")),
                ("url", json!(repo_url(st))),
            ]));
        }
    }
    extras(&mut out);
    if let (Some(f), Some(pr)) = (&failing, pr) {
        if !f.runs.is_empty() {
            out.push(item(&[
                ("id", json!("rerun")),
                ("title", json!(format!("Re-run #{}'s failed checks", tpl(pr.get("number"))))),
                ("subtitle", json!(format!("in {} · {names}", tab_words(o.tab)))),
                ("icon", json!("terminal")),
                ("action", json!("rerun")),
            ]));
        }
    }
    if !o.remote {
        let sub = if st.get("root") == st.get("path") { st.get("root") } else { st.get("path") };
        out.push(item(&[
            ("id", json!("edit")),
            ("title", json!(format!("Open folder in {}", o.editor))),
            ("subtitle", sub.cloned().unwrap_or(Value::Null)),
            ("icon", json!("folder")),
            ("action", json!("edit")),
        ]));
    }
    out
}

// "Dev servers": the TCP ports the tab's terminals listen on (their `ports`
// replies), one row each, sorted, with the program's name. Not coding
// agents' own listeners (Claude Code's IDE port) nor ephemeral ports
// (49152 and up), which aren't pages. (Lua hands an empty list over as {}:
// anything not a list is none.)
const AGENTS: [&str; 9] = ["claude", "codex", "gemini", "opencode", "copilot", "cursor-agent", "aider", "crush", "amp"];
const EPHEMERAL: i64 = 49152;

fn base_name(p: Option<&Value>) -> String {
    let s = match p {
        None | Some(Value::Null) => String::new(),
        Some(v) => tpl(Some(v)),
    };
    let s = s.strip_prefix('-').unwrap_or(&s);
    s.rsplit('/').next().unwrap_or("").to_string()
}

fn is_agent(proc: &Value) -> bool {
    ["argv0", "invoked_path", "name", "script"].iter().any(|k| AGENTS.contains(&base_name(proc.get(*k)).as_str()))
        || s(proc, "path").is_some_and(|p| p.contains("/claude/versions/"))
}

fn is_ip(host: &str) -> bool {
    if host.starts_with('[') {
        return true;
    }
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| digits_all(p))
}

// A port's row takes the URL its screen prints for it (newest; a name over
// a bare IP), so https and the host the app wants (local.storefront.test)
// come along; else https when the port answered TLS, else http on localhost.
fn origin_for(port: i64, screen: &[String], tls_ports: &[i64]) -> String {
    let on: Vec<url::Url> = screen.iter().filter_map(|u| url::parse(u)).filter(|u| u.port_number() == port).collect();
    if let Some(pick) = on.iter().find(|u| !is_ip(&u.hostname)).or(on.first()) {
        return pick.origin();
    }
    format!("{}://localhost:{port}", if tls_ports.contains(&port) { "https" } else { "http" })
}

fn int_of(v: Option<&Value>) -> Option<i64> {
    let v = v?;
    if let Some(i) = v.as_i64() {
        return Some(i);
    }
    v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)
}

pub fn port_items(replies: &Value, screen: &[String], tls_ports: &[i64]) -> Vec<Value> {
    let mut seen: Vec<(i64, String)> = Vec::new();
    for r in as_arr(replies) {
        let procs = r.get("processes").map(as_arr).unwrap_or(&[]);
        for p in r.get("ports").map(as_arr).unwrap_or(&[]) {
            let proto = get(p, "protocol").map(|x| tpl(Some(x))).unwrap_or_else(|| "tcp".into());
            let Some(port) = int_of(p.get("port")) else { continue };
            if proto != "tcp" || seen.iter().any(|(x, _)| *x == port) || port >= EPHEMERAL {
                continue;
            }
            let proc = procs.iter().find(|x| x.get("pid").is_some() && x.get("pid") == p.get("pid"));
            if proc.is_some_and(is_agent) {
                continue;
            }
            let raw = proc.map(|x| get(x, "script").or_else(|| get(x, "argv0")).or_else(|| get(x, "name")).cloned().unwrap_or(json!(""))).unwrap_or(json!(""));
            let mut name = base_name(Some(&raw));
            for ext in [".cjs", ".mjs", ".js", ".py"] {
                if let Some(x) = name.strip_suffix(ext) {
                    name = x.to_string();
                    break;
                }
            }
            seen.push((port, name));
        }
    }
    seen.sort_by_key(|x| x.0);
    seen.into_iter()
        .map(|(port, name)| {
            let u = origin_for(port, screen, tls_ports);
            json!({ "id": format!("port-{port}"), "title": u, "subtitle": "Dev server", "detail": name, "icon": "server", "url": u })
        })
        .collect()
}

const SCREEN_MAX: usize = 20; // URLs read from the screen
const SCREEN_ROWS: usize = 8; // on-screen rows listed

/// An Actions job URL's run: "https://github.com/o/r/actions/runs/N".
fn run_of_job(u: &str) -> Option<String> {
    let rest = u.strip_prefix("https://github.com/")?;
    let sg: Vec<&str> = rest.splitn(7, '/').collect();
    if sg.len() < 6 || sg[0].is_empty() || sg[1].is_empty() || sg[2] != "actions" || sg[3] != "runs" || !digits_all(sg[4]) || sg[5] != "job" {
        return None;
    }
    if leading_digits(sg.get(6).copied().unwrap_or("")).is_empty() {
        return None;
    }
    Some(format!("https://github.com/{}/{}/actions/runs/{}", sg[0], sg[1], sg[4]))
}

/// The on-screen rows of urls (newest first): an Actions run's jobs as one
/// row of the run ("Actions run 61358984061 · 4 jobs"), each in the place of
/// its newest. -> [(title, url)].
pub fn screen_rows(urls: &[String]) -> Vec<(String, String)> {
    let mut runs: Vec<(String, usize)> = Vec::new();
    for u in urls {
        if let Some(r) = run_of_job(u) {
            match runs.iter_mut().find(|(x, _)| *x == r) {
                Some(e) => e.1 += 1,
                None => runs.push((r, 1)),
            }
        }
    }
    let mut out = Vec::new();
    let mut done: HashSet<String> = HashSet::new();
    for u in urls {
        let run = runs.iter().find(|(r, _)| u.starts_with(&format!("{r}/job/")));
        match run {
            Some((r, n)) if *n > 1 => {
                if done.contains(r) {
                    continue;
                }
                done.insert(r.clone());
                out.push((format!("Actions run {} · {n} jobs", r.rsplit('/').next().unwrap_or("")), r.clone()));
            }
            _ => out.push((url_title(u), u.clone())),
        }
    }
    out
}

fn url_char(c: char) -> bool {
    !(is_js_space(c) || "<>\"'`{}|\\^".contains(c))
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Matches of \bhttps?://[^\s<>"'`{}|\\^]+ in a line: (byte start, byte end).
fn find_urls(line: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'h' && (i == 0 || !line[..i].chars().next_back().is_some_and(is_word)) {
            let pre = if line[i..].starts_with("https://") {
                8
            } else if line[i..].starts_with("http://") {
                7
            } else {
                0
            };
            if pre > 0 {
                let rest = &line[i + pre..];
                let n: usize = rest.chars().take_while(|&c| url_char(c)).map(char::len_utf8).sum();
                if n > 0 {
                    out.push((i, i + pre + n));
                    i += pre + n;
                    continue;
                }
            }
        }
        i += line[i..].chars().next().map_or(1, char::len_utf8);
    }
    out
}

const NEAR: usize = 8; // lines either side that say how wide the text was wrapped

/// Claude Code wraps its answers itself: a URL longer than what's left of a
/// line fills the line, and its rest goes on the next ones after a newline
/// and the indentation, which Rex's unwrap can't join. Join a URL to the next
/// line's first word when (1) the URL runs to the end of its line, (2) that
/// line is as long as the longest line with words near it (it was cut at the
/// wrap width; a rule of ─ doesn't count) and (3) that word looks like a
/// URL's rest: a / ? = & # or %, or a digit in 6 or more characters (not a
/// word, not "2." starting a list) and no scheme of its own.
pub fn join_wrapped_urls(text: &str) -> String {
    let mut lines: Vec<String> = text.split('\n').map(|l| rexmods::util::js_trim_end(l).to_string()).collect();
    let len: Vec<usize> = lines.iter().map(|l| l.chars().count()).collect();
    let n = lines.len();
    let wide = |lines: &[String], i: usize| -> usize {
        let mut max = 0;
        for j in i.saturating_sub(NEAR)..=(i + NEAR).min(n - 1) {
            if lines[j].chars().any(char::is_alphanumeric) {
                max = max.max(len[j]);
            }
        }
        max
    };
    let rest = |w: &str| !w.contains("://") && (w.contains(['/', '?', '=', '&', '#', '%']) || (w.bytes().any(|b| b.is_ascii_digit()) && js_len(w) >= 6));
    for i in 0..n.saturating_sub(1) {
        let urls = find_urls(&lines[i]);
        let Some(last) = urls.last() else { continue };
        if last.1 != lines[i].len() {
            continue;
        }
        // Its line and each line its rest fills: cut at the wrap width.
        let mut j = i;
        while j < n - 1 && len[j] >= wide(&lines, j) {
            let next = lines[j + 1].clone();
            let ws: usize = next.chars().take_while(|&c| is_js_space(c)).map(char::len_utf8).sum();
            if ws == 0 || ws == next.len() || next[ws..].contains(['\r', '\u{2028}', '\u{2029}']) {
                break;
            }
            let body = &next[ws..];
            let wl: usize = body.chars().take_while(|&c| url_char(c)).map(char::len_utf8).sum();
            let word = &body[..wl];
            if word.is_empty() || !rest(word) {
                break;
            }
            lines[i].push_str(word);
            lines[j + 1] = format!("{}{}", &next[..ws], &body[wl..]);
            // The rest went on past this line too only if it took all of it.
            if !rexmods::util::js_trim(&lines[j + 1]).is_empty() {
                break;
            }
            j += 1;
        }
    }
    lines.join("\n")
}

fn strip_punct(u: &str) -> &str {
    u.trim_end_matches(['.', ',', ';', ':', '!', '?', '*'])
}

/// "On screen": http(s) URLs in a terminal's text, newest (lowest) first,
/// each once; trailing punctuation and an unbalanced ")" left off; one
/// Claude Code wrapped onto the next lines joined (join_wrapped_urls). A URL a
/// TUI cut short ("https://local.storefront.test:…") is left out: it can't open.
pub fn screen_urls(text: &str) -> Vec<String> {
    let joined = join_wrapped_urls(text);
    let mut found: Vec<String> = Vec::new();
    for line in joined.split('\n') {
        for (a, b) in find_urls(line) {
            let mut u = strip_punct(&line[a..b]).to_string();
            while (u.ends_with(')') || u.ends_with(']')) && u.chars().filter(|c| "()[]".contains(*c)).count() % 2 == 1 {
                u.pop();
                u = strip_punct(&u).to_string();
            }
            let after = u.split_once("://").map(|x| x.1).unwrap_or("");
            if js_len(&u) > 2000 || u.contains('…') || after.is_empty() || after.starts_with('/') {
                continue;
            }
            found.push(u);
        }
    }
    let mut out: Vec<String> = Vec::new();
    for u in found.into_iter().rev() {
        if !out.contains(&u) {
            out.push(u);
            if out.len() == SCREEN_MAX {
                break;
            }
        }
    }
    out
}

fn host_of(u: &str) -> String {
    url::parse(u).map(|x| x.host()).unwrap_or_default()
}

/// How long a PR lookup stays fresh: running CI changes fast, a merged or
/// closed PR not at all, a branch without a PR in between (herdr-mods' TTLs).
pub fn pr_ttl(pr: Option<&Value>) -> i64 {
    let Some(pr) = pr.filter(|p| truthy(Some(p))) else { return 2 * 60_000 };
    if s(pr, "state") != Some("OPEN") {
        return 10 * 60_000;
    }
    if ci_summary(rollup(pr)).is_some_and(|c| c.state == "pending") {
        30_000
    } else {
        60_000
    }
}

#[cfg(test)]
mod run_id_tests {
    use super::run_id;

    #[test]
    fn run_id_the_first_occurrence_with_digits_even_overlapping_and_on_a_long_url() {
        assert_eq!(run_id("https://github.com/acme/demo/actions/runs/123/job/4").as_deref(), Some("123"));
        assert_eq!(run_id("https://x/actions/runs/actions/runs/7").as_deref(), Some("7"));
        assert_eq!(run_id("https://x/actions/runs/latest"), None);
        let long = format!("https://x{}/actions/runs/9", "/actions/runs/x".repeat(100_000));
        assert_eq!(run_id(&long).as_deref(), Some("9"));
    }
}
