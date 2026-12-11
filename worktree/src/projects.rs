// The palette's Projects source: worktrees (and your issues without one)
// grouped by Linear project, from what the caches know (nothing here waits
// on the network). A worktree's project comes from its issue (the ID in its
// branch, else its folder name: your open issues, else the statuses wt
// refresh keeps) or from a `flight/<slug>` branch (the project lookups wt
// refresh keeps). Not known yet: under "No project", marked "looking up".
use serde_json::{json, Map, Value};

use rexmods::config::{read_cache, write_cache};
use rexmods::names::{linear_id, project_slug};
use rexmods::sys::{now_ms, plural};
use rexmods::util::{days_from_civil, local_date, s, weekday_short};

use crate::parse::{js_round, project_branch, slug_words, Wt};

pub const PROJECTS: &str = "linear-projects.json";

/// " · ends Fri" when target ("YYYY-MM-DD") is today or within 14 days, else "".
pub fn ends_label(target: Option<&str>, now: i64) -> String {
    let Some(t) = target else { return String::new() };
    let b = t.as_bytes();
    let ok = b.len() == 10 && b[4] == b'-' && b[7] == b'-' && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    if !ok {
        return String::new();
    }
    let (y, m, d) = (t[0..4].parse::<i64>().unwrap(), t[5..7].parse::<i64>().unwrap(), t[8..10].parse::<i64>().unwrap());
    // new Date(y, m - 1, d): out-of-range days roll over, as JS does.
    let day = days_from_civil(y, 1, 1) + month_offset(y, m) + d - 1;
    let (ty, tm, td) = local_date(now);
    let days = day - days_from_civil(ty, tm, td);
    if !(0..=14).contains(&days) {
        return String::new();
    }
    let (wy, wm, wd) = rexmods::util::civil_from_days(day);
    format!(" · ends {}", weekday_short(wy, wm, wd))
}

fn month_offset(y: i64, m: i64) -> i64 {
    let y2 = y + (m - 1).div_euclid(12);
    let m2 = (m - 1).rem_euclid(12) + 1;
    days_from_civil(y2, m2, 1) - days_from_civil(y, 1, 1)
}

/// A project: { key, name, url, target, state, progress }.
fn project(name: &Value, url: &Value, target: &Value, state: &Value, progress: &Value) -> Value {
    let n = |v: &Value| if v.is_null() { Value::Null } else { v.clone() };
    json!({ "key": slug_words(name.as_str().unwrap_or("")), "name": name, "url": n(url), "target": n(target), "state": n(state), "progress": n(progress) })
}

fn g<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(&Value::Null)
}

fn from_issue(i: &Value) -> Value {
    project(g(i, "project"), g(i, "projectUrl"), g(i, "projectTarget"), g(i, "projectState"), g(i, "projectProgress"))
}

/// "In Development · 24%": a project's Linear status and progress.
pub fn project_words(p: &Value) -> String {
    [
        s(p, "state").unwrap_or("").to_string(),
        match p.get("progress").and_then(Value::as_f64) {
            Some(x) => format!("{}%", js_round(x * 100.0)),
            None => String::new(),
        },
    ]
    .into_iter()
    .filter(|x| !x.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

pub const LOOKING_UP: &str = "project: looking up";

pub struct Known<'a> {
    pub issues: &'a [Value],
    pub linear_status: &'a Map<String, Value>,
    pub projects: &'a Map<String, Value>,
    pub prefixes: &'a [String],
    pub no_key: bool,
}

/// A worktree's project (or None) and whether it's still being looked up.
pub fn project_of(branch: Option<&str>, label: &str, c: &Known) -> (Option<Value>, bool) {
    let id = branch.and_then(linear_id).or_else(|| linear_id(label));
    if let Some(id) = id {
        let mine = c.issues.iter().find(|i| s(i, "id") == Some(id.as_str()));
        // null in linearStatus: Linear said there's no such issue.
        if c.linear_status.get(&id) == Some(&Value::Null) && mine.is_none() {
            return (None, false);
        }
        let issue = mine.or_else(|| c.linear_status.get(&id));
        // A status cached before projects were kept has no project field: ask again.
        let Some(issue) = issue.filter(|i| rexmods::util::truthy(Some(i)) && i.get("project").is_some()) else { return (None, !c.no_key) };
        return (if rexmods::util::truthy(issue.get("project")) { Some(from_issue(issue)) } else { None }, false);
    }
    let Some(slug) = branch.and_then(|b| project_slug(b, c.prefixes)) else { return (None, false) };
    let Some(p) = c.projects.get(&slug) else { return (None, !c.no_key) };
    if rexmods::util::truthy(Some(p)) {
        (Some(project(g(p, "title"), g(p, "url"), g(p, "target"), g(p, "state"), g(p, "progress"))), false)
    } else {
        (None, false)
    }
}

struct Group {
    key: String,
    name: Value,
    url: Value,
    target: Value,
    state: Value,
    progress: Value,
    wts: Vec<Value>,
    rows: Vec<Value>,
    issue_rows: Vec<Value>,
    /// The worktree on this project's own flight branch: { path, label, branch }.
    flight: Option<Value>,
    /// Your open issues in it.
    issues: usize,
}

impl Group {
    fn of(p: &Value) -> Group {
        Group {
            key: s(p, "key").unwrap_or("").into(),
            name: g(p, "name").clone(),
            url: g(p, "url").clone(),
            target: g(p, "target").clone(),
            state: g(p, "state").clone(),
            progress: g(p, "progress").clone(),
            wts: vec![],
            rows: vec![],
            issue_rows: vec![],
            flight: None,
            issues: 0,
        }
    }
    fn fill(&mut self, p: &Value) {
        for (slot, k) in [(&mut self.url, "url"), (&mut self.target, "target"), (&mut self.state, "state"), (&mut self.progress, "progress")] {
            if slot.is_null() {
                *slot = g(p, k).clone();
            }
        }
    }
}

pub struct RowsIn<'a> {
    pub worktrees: &'a [Wt],
    pub items: &'a [Value],
    pub known: Known<'a>,
    /// origin's branches as remote-tracking refs here ("origin/flight/x"), asked only when a listed project has no worktree.
    pub remote: &'a dyn Fn() -> Vec<String>,
    /// The repo's default base ("origin/main"), asked only when a new branch would start from it.
    pub base: &'a dyn Fn() -> String,
    pub now: i64,
}

/// The Projects view's rows and each project's own view, from paletteItems'
/// rows: { items, views: { [key]: { name, title, url, worktrees, items } }, count }.
/// Projects in the order of their newest worktree, then those with only issues.
pub fn project_rows(a: RowsIn) -> Value {
    let mut groups: Vec<Group> = Vec::new();
    let mut none = Group::of(&json!({ "key": "none", "name": "No project" }));
    let by_id: std::collections::HashMap<&str, &Value> = a.items.iter().filter_map(|i| s(i, "id").map(|id| (id, i))).collect();
    fn group<'g>(groups: &'g mut Vec<Group>, p: &Value) -> &'g mut Group {
        let key = s(p, "key").unwrap_or("");
        match groups.iter().position(|x| x.key == key) {
            Some(i) => {
                groups[i].fill(p);
                &mut groups[i]
            }
            None => {
                groups.push(Group::of(p));
                groups.last_mut().unwrap()
            }
        }
    }
    for w in a.worktrees {
        let Some(row) = by_id.get(format!("wt:{}", w.path).as_str()) else { continue };
        let (p, pending) = project_of(w.branch.as_deref(), &w.label, &a.known);
        let gr = match &p {
            Some(p) => group(&mut groups, p),
            None => &mut none,
        };
        let mut entry = json!({ "label": w.label, "path": w.path });
        if row.get("done").is_some_and(|d| rexmods::util::truthy(Some(d))) {
            entry["done"] = json!(true);
        }
        if gr.flight.is_none() && w.branch.as_deref().and_then(|b| project_slug(b, a.known.prefixes)).is_some() {
            gr.flight = Some(json!({ "path": w.path, "label": w.label, "branch": w.branch }));
        }
        gr.wts.push(entry);
        if pending {
            // Its project not known yet: say so (not a bare "…").
            let d = s(row, "detail").unwrap_or("");
            let d = d.strip_suffix(" · …").or_else(|| d.strip_suffix('…').filter(|x| x.is_empty())).unwrap_or(d);
            let mut r = (*row).clone();
            r["detail"] = json!([d, LOOKING_UP].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · "));
            gr.rows.push(r);
        } else {
            gr.rows.push((*row).clone());
        }
    }
    for i in a.known.issues {
        let Some(row) = s(i, "id").and_then(|id| by_id.get(format!("issue:{id}").as_str())) else { continue };
        if rexmods::util::truthy(i.get("project")) {
            group(&mut groups, &from_issue(i)).issue_rows.push((*row).clone());
        }
    }
    // Your open issues per project (those with a worktree have no row, and a
    // typed text hides rows: the count doesn't depend on either).
    let mut held: Vec<Group> = Vec::new();
    for i in a.known.issues.iter().filter(|i| rexmods::util::truthy(i.get("project"))) {
        let p = from_issue(i);
        let key = s(&p, "key").unwrap_or("");
        match groups.iter_mut().chain(held.iter_mut()).find(|g| g.key == key) {
            Some(g) => {
                g.issues += 1;
                g.fill(&p);
            }
            None => {
                let mut g = Group::of(&p);
                g.issues = 1;
                held.push(g);
            }
        }
    }
    // The projects ⌘E lists: those with one of your open issues or a worktree
    // on their own flight branch, not the finished ones.
    let mut remote: Option<Vec<String>> = None;
    let mut list: Vec<Value> = Vec::new();
    for gr in groups.iter().chain(&held) {
        if (gr.issues == 0 && gr.flight.is_none()) || finished(gr.state.as_str().unwrap_or("")) {
            continue;
        }
        let mut p =
            json!({ "key": gr.key, "name": gr.name, "url": gr.url, "state": gr.state, "progress": gr.progress, "issues": gr.issues, "worktree": gr.flight });
        if gr.flight.is_none() {
            let have = remote.get_or_insert_with(|| (a.remote)());
            let prefixes: Vec<&str> = if a.known.prefixes.is_empty() { vec!["flight/"] } else { a.known.prefixes.iter().map(String::as_str).collect() };
            let name = rexmods::util::js_string(&gr.name);
            match project_branch(&name, have, &prefixes, rexmods::repo::REMOTE) {
                Some(b) => {
                    p["branch"] = json!(b.strip_prefix(&format!("{}/", rexmods::repo::REMOTE)).unwrap_or(&b));
                    p["tracks"] = json!(true);
                }
                None => {
                    p["branch"] = json!(format!("{}{}", prefixes[0], gr.key));
                    p["tracks"] = json!(false);
                    p["base"] = json!((a.base)());
                }
            }
        }
        list.push(p);
    }
    let mut items: Vec<Value> = Vec::new();
    let mut views = Map::new();
    let count = groups.len();
    let mut add = |gr: &Group, icon: &str| {
        let rows: Vec<Value> = gr.rows.iter().chain(gr.issue_rows.iter()).cloned().collect();
        let size =
            if !gr.wts.is_empty() || gr.issue_rows.is_empty() { plural(gr.wts.len() as i64, "worktree") } else { plural(gr.issue_rows.len() as i64, "issue") };
        let pj = json!({ "state": gr.state, "progress": gr.progress });
        let name = rexmods::util::js_string(&gr.name);
        items.push(json!({ "id": format!("tab:proj:{}", gr.key), "kind": "project", "title": gr.name, "subtitle": project_words(&pj),
            "detail": format!("{size}{}", ends_label(gr.target.as_str(), a.now)), "icon": icon }));
        items.extend(rows.iter().cloned());
        views.insert(
            gr.key.clone(),
            json!({ "name": gr.name, "title": format!("{name} · {size}"), "url": gr.url, "worktrees": if gr.key == "none" { vec![] } else { gr.wts.clone() }, "items": rows }),
        );
    };
    for gr in &groups {
        add(gr, "tag");
    }
    if !none.rows.is_empty() {
        add(&none, "folder");
    }
    json!({ "items": items, "views": views, "count": count, "list": list })
}

/// A project Linear has finished or cancelled.
fn finished(state: &str) -> bool {
    matches!(state, "Completed" | "Canceled" | "Cancelled")
}

/// For wt refresh: the projects that worktrees' flight branches name, kept
/// (with misses) so the palette can group them without asking.
pub fn refresh_projects(branches: &[String], prefixes: &[String]) {
    let mut slugs: Vec<String> = Vec::new();
    for b in branches {
        if let Some(sl) = project_slug(b, prefixes) {
            if !slugs.contains(&sl) {
                slugs.push(sl);
            }
        }
    }
    if slugs.is_empty() {
        return;
    }
    if let Ok(found) = rexmods::linear::project_status(&slugs) {
        let mut map = read_cache(PROJECTS).and_then(|c| c.get("map").and_then(Value::as_object).cloned()).unwrap_or_default();
        for (k, v) in found {
            map.insert(k, v);
        }
        let _ = write_cache(PROJECTS, &json!({ "at": now_ms(), "map": map }), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{ids, palette_items, pr_badge, pr_detail, prs_to_show, worktree_detail, DetailOpts, Main, PaletteIn};
    use rexmods::ci::ci_summary;
    use rexmods::util::{days_from_civil, parse_iso_ms};

    fn m(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    struct P {
        worktrees: Vec<Wt>,
        main: Option<Main>,
        issues: Vec<Value>,
        prs: Vec<Value>,
        text: String,
        cwd: Option<String>,
        pr_state: Map<String, Value>,
        linear_status: Map<String, Value>,
        dirty: Map<String, Value>,
        ends: Map<String, Value>,
        state_known: bool,
        linear: bool,
        now: i64,
        compact: bool,
    }

    impl Default for P {
        fn default() -> Self {
            P {
                worktrees: vec![],
                main: None,
                issues: vec![],
                prs: vec![],
                text: String::new(),
                cwd: None,
                pr_state: Map::new(),
                linear_status: Map::new(),
                dirty: Map::new(),
                ends: Map::new(),
                state_known: true,
                linear: true,
                now: 0,
                compact: false,
            }
        }
    }

    fn run(p: &P) -> (Vec<Value>, Value) {
        let out = palette_items(PaletteIn {
            worktrees: &p.worktrees,
            main: p.main.as_ref(),
            issues: &p.issues,
            prs: &p.prs,
            text: &p.text,
            cwd: p.cwd.as_deref(),
            pr_state: &p.pr_state,
            linear_status: &p.linear_status,
            dirty: &p.dirty,
            ends: &p.ends,
            state_known: p.state_known,
            linear: p.linear,
            now: p.now,
            compact: p.compact,
        });
        (out.items, out.counts)
    }

    fn by<'a>(items: &'a [Value], id: &str) -> &'a Value {
        items.iter().find(|i| i["id"] == id).unwrap()
    }

    fn check(name: &str, conclusion: &str) -> Value {
        json!({ "__typename": "CheckRun", "name": name, "status": "COMPLETED", "conclusion": conclusion })
    }

    fn wts() -> Vec<Wt> {
        vec![
            Wt::new("/r/.worktrees/KITE-44", Some("KITE-44"), "KITE-44"),
            Wt::new("/r/.worktrees/web", Some("feat/KITE-43/web"), "web"),
            Wt::new("/r/.worktrees/pr-7", Some("feature/pr-7"), "pr-7"),
            Wt::new("/r/.worktrees/fix-x", Some("fix-x"), "fix-x"),
        ]
    }
    fn issues() -> Vec<Value> {
        vec![
            json!({ "id": "KITE-44", "title": "Summary card", "state": "In Review" }),
            json!({ "id": "KITE-43", "title": "Web part", "state": "In Progress" }),
            json!({ "id": "KITE-50", "title": "Not started", "state": "Todo" }),
        ]
    }
    fn prs() -> Vec<Value> {
        vec![
            json!({ "number": 7, "title": "PR seven", "headRefName": "feature/pr-7", "isDraft": false }),
            json!({ "number": 8, "title": "PR eight", "headRefName": "feature/eight", "isDraft": true }),
        ]
    }

    fn with_teams<R>(f: impl FnOnce() -> R) -> R {
        let _g = crate::tests_lock();
        rexmods::names::set_teams(Some(&["KITE", "MOSS", "REEF", "CON", "DUNE"].map(String::from)));
        let r = f();
        rexmods::names::set_teams(None);
        r
    }
    fn no_teams<R>(f: impl FnOnce() -> R) -> R {
        let _g = crate::tests_lock();
        rexmods::names::set_teams(None);
        f()
    }

    #[test]
    fn ci_summary_counts_failing_checks_out_of_all() {
        let s = ci_summary(&json!([check("a", "FAILURE"), check("b", "SUCCESS"), check("c", "FAILURE")])).unwrap();
        assert_eq!((s.state, s.failed.len(), s.total), ("failing", 2, 3));
        assert_eq!(ci_summary(&json!([check("a", "SUCCESS")])).unwrap().total, 1);
    }

    #[test]
    fn pr_badge_number_with_ci_glyph_or_merged_closed_draft() {
        let b = |v: Value| pr_badge(Some(&v), true);
        assert_eq!(b(json!({ "number": 1221, "state": "open", "ci": { "state": "passing", "total": 4, "failed": 0 } })), "#1221 ✓");
        assert_eq!(b(json!({ "number": 1221, "state": "open", "ci": { "state": "failing", "total": 5, "failed": 2 } })), "#1221 ✕ 2/5");
        assert_eq!(b(json!({ "number": 1221, "state": "open", "ci": { "state": "pending", "total": 3, "failed": 0 } })), "#1221 ◌");
        assert_eq!(b(json!({ "number": 1221, "state": "open", "ci": null })), "#1221");
        assert_eq!(b(json!({ "number": 1221, "state": "draft", "ci": { "state": "passing", "total": 1, "failed": 0 } })), "#1221 draft ✓");
        assert_eq!(b(json!({ "number": 9, "state": "merged" })), "#9 merged");
        assert_eq!(b(json!({ "number": 9, "state": "closed" })), "#9 closed");
        assert_eq!(pr_badge(None, true), "");
    }

    #[test]
    fn worktree_detail_here_linear_status_pr_changes_only_the_known_parts() {
        let pr = json!({ "number": 1221, "state": "open", "ci": { "state": "passing", "total": 2, "failed": 0 } });
        assert_eq!(
            worktree_detail(DetailOpts { here: true, status: Some("In Review".into()), pr: Some(&pr), dirty: Some(3), ..Default::default() }),
            "here · In Review · #1221 ✓ · ±3"
        );
        assert_eq!(worktree_detail(DetailOpts { dirty: Some(0), ..Default::default() }), "");
        assert_eq!(worktree_detail(DetailOpts::default()), "");
        let merged = json!({ "number": 7, "state": "merged" });
        assert_eq!(worktree_detail(DetailOpts { pr: Some(&merged), dirty: Some(1), ..Default::default() }), "#7 merged · ±1");
        assert_eq!(worktree_detail(DetailOpts { here: true, pending: true, ..Default::default() }), "here · …");
        assert_eq!(worktree_detail(DetailOpts { pending: true, ..Default::default() }), "…");
    }

    #[test]
    fn palette_items_worktrees_first_with_merged_info_then_only_the_issues_and_prs_without_one() {
        no_teams(|| {
            let p = P {
                worktrees: wts(),
                issues: issues(),
                prs: prs(),
                cwd: Some("/r/.worktrees/web/src".into()),
                pr_state: m(json!({ "feature/pr-7": { "number": 7, "state": "open", "ci": { "state": "failing", "total": 3, "failed": 1 } } })),
                dirty: m(json!({ "/r/.worktrees/KITE-44": 3, "/r/.worktrees/web": 0, "/r/.worktrees/pr-7": 0, "/r/.worktrees/fix-x": 0 })),
                ..Default::default()
            };
            let (items, counts) = run(&p);
            assert_eq!(
                ids(&items),
                vec!["wt:/r/.worktrees/KITE-44", "wt:/r/.worktrees/web", "wt:/r/.worktrees/pr-7", "wt:/r/.worktrees/fix-x", "issue:KITE-50", "pr:8"]
            );
            assert_eq!(counts, json!({ "worktree": 4, "issue": 1, "pr": 1 }));
            assert_eq!(by(&items, "wt:/r/.worktrees/KITE-44")["subtitle"], "Summary card");
            assert_eq!(by(&items, "wt:/r/.worktrees/KITE-44")["detail"], "In Review · ±3");
            assert_eq!(
                (by(&items, "wt:/r/.worktrees/web")["title"].clone(), by(&items, "wt:/r/.worktrees/web")["subtitle"].clone()),
                (json!("KITE-43"), json!("Web part"))
            );
            assert_eq!(by(&items, "wt:/r/.worktrees/web")["detail"], "here · In Progress");
            assert_eq!(by(&items, "wt:/r/.worktrees/pr-7")["detail"], "#7 ✕ 1/3");
            assert_eq!(by(&items, "wt:/r/.worktrees/fix-x")["detail"], "");
            assert_eq!(by(&items, "pr:8")["detail"], "draft", "no age known");
            assert_eq!(by(&items, "issue:KITE-50")["detail"], "Todo");
            assert!(items.iter().all(|i| ["worktree", "issue", "pr", "new"].contains(&i["kind"].as_str().unwrap())));
        });
    }

    #[test]
    fn palette_items_an_open_pr_from_the_pr_list_counts_when_theres_no_pr_state_cached() {
        no_teams(|| {
            let clean: Map<String, Value> = wts().iter().map(|w| (w.path.clone(), json!(0))).collect();
            let p = P {
                worktrees: wts(),
                prs: prs(),
                cwd: Some("/elsewhere".into()),
                linear_status: m(json!({ "KITE-43": { "state": "Done", "title": "Web part" } })),
                dirty: clean,
                ..Default::default()
            };
            let (items, _) = run(&p);
            assert_eq!(by(&items, "wt:/r/.worktrees/pr-7")["detail"], "#7");
            assert_eq!(by(&items, "wt:/r/.worktrees/web")["detail"], "Done");
            assert_eq!(by(&items, "wt:/r/.worktrees/KITE-44")["subtitle"], "");
        });
    }

    #[test]
    fn palette_items_typed_text_filters_and_adds_the_new_branch_row_last() {
        no_teams(|| {
            let p = P { worktrees: wts(), issues: issues(), prs: prs(), text: "kite".into(), cwd: Some("/".into()), ..Default::default() };
            assert_eq!(ids(&run(&p).0), vec!["wt:/r/.worktrees/KITE-44", "wt:/r/.worktrees/web", "issue:KITE-50", "new:kite"]);
        });
    }

    #[test]
    fn palette_items_a_worktree_on_a_long_branch_is_its_issue_id_with_the_issues_title() {
        with_teams(|| {
            let w = Wt::new("/web/.worktrees/KITE-44", Some("feature/checkout-redesign-cart-and-payment-slice-1-cart-summary-card"), "KITE-44");
            let p = P {
                worktrees: vec![w.clone()],
                linear_status: m(json!({ "KITE-44": { "state": "In Review", "type": "started", "title": "Slice 1 · storefront: Cart summary card" } })),
                dirty: m(json!({ (w.path.clone()): 0 })),
                ..Default::default()
            };
            let (items, _) = run(&p);
            assert_eq!((items[0]["title"].clone(), items[0]["subtitle"].clone()), (json!("KITE-44"), json!("Slice 1 · storefront: Cart summary card")));
            let plain = P {
                worktrees: vec![Wt::new("/web/.worktrees/http-client-bump", Some("other/checkout-redesign-http-client-4"), "http-client-bump")],
                ..Default::default()
            };
            let (items, _) = run(&plain);
            assert_eq!((items[0]["title"].clone(), items[0]["subtitle"].clone()), (json!("http-client-bump"), json!("other/checkout-redesign-http-client-4")));
        });
    }

    fn wl(label: &str, branch: Option<&str>) -> Wt {
        Wt::new(&format!("/web/.worktrees/{label}"), Some(branch.unwrap_or(label)), label)
    }

    #[test]
    fn palette_items_finished_worktrees_say_so_and_go_last_the_main_checkout_is_a_row() {
        with_teams(|| {
            let list = vec![
                wl("MOSS-444", None),
                wl("http-client-bump", Some("other/checkout-redesign-http-client-4")),
                wl("search-spike", None),
                wl("dark-mode", None),
                wl("KITE-44", None),
            ];
            let mut dirty: Map<String, Value> = list.iter().map(|w| (w.path.clone(), json!(0))).collect();
            dirty.insert("/web".into(), json!(1));
            let p = P {
                worktrees: list,
                main: Some(Main { path: "/web".into(), name: "storefront".into(), branch: Some("master".into()) }),
                cwd: Some("/web/src".into()),
                dirty,
                linear_status: m(
                    json!({ "MOSS-444": { "state": "Duplicate", "type": "duplicate", "title": "Comment upload" }, "KITE-44": { "state": "In Review", "type": "started", "title": "Card" } }),
                ),
                pr_state: m(json!({ "other/checkout-redesign-http-client-4": { "number": 959, "state": "closed" } })),
                ends: m(json!({ "/web/.worktrees/search-spike": { "untouched": true }, "/web/.worktrees/dark-mode": { "merged": "main" } })),
                ..Default::default()
            };
            let (items, _) = run(&p);
            let rows: Vec<(Value, Value)> = items.iter().map(|i| (i["title"].clone(), i["detail"].clone())).collect();
            let want: Vec<(Value, Value)> = [
                ("search-spike", "no commits"),
                ("KITE-44", "In Review"),
                ("storefront", "here · ±1"),
                ("MOSS-444", "Duplicate · clean up"),
                ("http-client-bump", "#959 closed · clean up"),
                ("dark-mode", "merged into main · clean up"),
            ]
            .iter()
            .map(|(a, b)| (json!(a), json!(b)))
            .collect();
            assert_eq!(rows, want);
            assert_eq!(items[2]["id"], "wt:/web");
            assert_eq!(items[2]["subtitle"], "main checkout · master");
            let done: Vec<Value> = items.iter().filter(|i| i.get("done").is_some()).map(|i| i["title"].clone()).collect();
            assert_eq!(done, vec![json!("MOSS-444"), json!("http-client-bump"), json!("dark-mode")]);
        });
    }

    #[test]
    fn palette_items_done_in_the_labels_words() {
        with_teams(|| {
            let list = vec![
                wl("KITE-47", Some("feature/checkout-redesign-cart-and-payment-slice-4-payment-step")),
                wl("KITE-45", Some("feature/checkout-redesign-cart-and-payment-slice-2-address-form")),
                wl("DUNE-360", None),
                wl("MOSS-444", None),
            ];
            let dirty: Map<String, Value> = list.iter().zip([2, 0, 0, 3]).map(|(w, n)| (w.path.clone(), json!(n))).collect();
            let mut pr_state = Map::new();
            pr_state.insert(list[0].branch.clone().unwrap(), json!({ "number": 961, "state": "merged" }));
            pr_state.insert(list[1].branch.clone().unwrap(), json!({ "number": 957, "state": "merged" }));
            let p = P {
                worktrees: list,
                dirty,
                linear_status: m(
                    json!({ "KITE-47": { "state": "In Review", "type": "started", "title": "Slice 4" }, "KITE-45": { "state": "In Review", "type": "started", "title": "Slice 2" },
                    "DUNE-360": { "state": "Accepted", "type": "completed", "title": "Checkout: Guest Checkout as Payment Fallback" }, "MOSS-444": { "state": "Duplicate", "type": "duplicate", "title": "Comment upload" } }),
                ),
                pr_state,
                ..Default::default()
            };
            let (items, _) = run(&p);
            let rows: Vec<(String, String)> = items.iter().map(|i| (i["title"].as_str().unwrap().into(), i["detail"].as_str().unwrap().into())).collect();
            assert_eq!(
                rows,
                vec![
                    ("KITE-47".into(), "#961 merged · ±2".into()),
                    ("KITE-45".into(), "#957 merged · clean up".into()),
                    ("DUNE-360".into(), "done in Linear (Accepted) · clean up".into()),
                    ("MOSS-444".into(), "Duplicate · ±3".into()),
                ]
            );
            assert!(items.iter().all(|i| i["done"] == true));
        });
    }

    #[test]
    fn palette_items_no_linear_in_a_repo_outside_linear_github_orgs() {
        no_teams(|| {
            let p = P {
                worktrees: vec![Wt::new("/m/.worktrees/x", Some("MOSS-438"), "x")],
                linear: false,
                issues: vec![json!({ "id": "MOSS-438", "title": "T", "state": "Todo" })],
                ..Default::default()
            };
            assert_eq!(run(&p).0[0]["title"], "x");
        });
    }

    fn gh() -> Vec<Value> {
        vec![
            json!({ "number": 988, "author": "dana-p", "bot": false, "headRefName": "feature/kit-339-cancel-subscription-warning", "createdAt": "2026-12-10T06:10:00Z", "isDraft": false, "review": true }),
            json!({ "number": 986, "author": "alex-dev", "bot": false, "headRefName": "fix/cart-firefox", "createdAt": "2026-12-10T03:00:00Z", "isDraft": true, "mine": true }),
            json!({ "number": 978, "author": "app/github-actions", "bot": true, "headRefName": "other/socket-fix-71421687603-1", "createdAt": "2026-12-10T05:00:00Z", "review": true }),
            json!({ "number": 909, "author": "app/dependabot", "bot": true, "headRefName": "dependabot/npm_and_yarn/master/acme/ui-1.5.9", "createdAt": "2026-12-08T00:00:00Z", "review": true }),
            json!({ "number": 871, "author": "app/github-actions", "bot": true, "headRefName": "master", "createdAt": "2026-12-05T00:00:00Z", "review": true }),
            json!({ "number": 977, "author": "kai-b", "bot": false, "headRefName": "hotfix/lark-338", "createdAt": "2026-12-09T00:00:00Z" }),
            json!({ "number": 845, "author": "dana-p", "bot": false, "headRefName": "flight/product-reviews-phase-1", "createdAt": "2026-11-20T00:00:00Z", "review": true }),
        ]
    }

    #[test]
    fn prs_to_show_yours_and_review_requests_no_bots_newest_first_detail_has_author_and_age() {
        let now = parse_iso_ms("2026-12-10T09:10:00Z").unwrap();
        let shown = prs_to_show(&gh());
        assert_eq!(shown.iter().map(|p| p["number"].as_i64().unwrap()).collect::<Vec<_>>(), vec![988, 986, 845]);
        assert_eq!(pr_detail(&shown[0], now, false), "review · @dana-p · 3h");
        assert_eq!(pr_detail(&shown[1], now, false), "6h · draft");
        assert_eq!(pr_detail(&shown[2], now, false), "review · @dana-p · 20d");
    }

    // ---- Projects ----

    /// Thu 10 Dec 2026, about noon (local date Dec 10 in any zone within ±11 h).
    fn now() -> i64 {
        days_from_civil(2026, 12, 10) * 86_400_000 + 12 * 3_600_000
    }
    fn kite() -> Value {
        json!({ "project": "Checkout redesign: cart & payment", "projectUrl": "https://linear.app/acme/project/checkout-redesign-cart-and-payment-abc123def456",
            "projectTarget": "2026-12-11", "projectState": "In Development", "projectProgress": 0.24 })
    }
    fn pwts() -> Vec<Wt> {
        vec![
            Wt::new("/r/.worktrees/KITE-44", Some("KITE-44"), "KITE-44"),
            Wt::new("/r/.worktrees/fix-x", Some("fix-x"), "fix-x"),
            Wt::new("/r/.worktrees/KITE-43", Some("KITE-43"), "KITE-43"),
            Wt::new("/r/.worktrees/MOSS-1", Some("MOSS-1"), "MOSS-1"),
            Wt::new("/r/.worktrees/checkout-redesign", Some("flight/checkout-redesign-cart-and-payment"), "checkout-redesign"),
            Wt::new("/r/.worktrees/MOSS-2", Some("MOSS-2"), "MOSS-2"),
        ]
    }
    fn pissues() -> Vec<Value> {
        let k = kite();
        vec![
            rexmods::util::merge(&json!({ "id": "KITE-44", "title": "Payment options UI", "state": "In Progress" }), &k),
            rexmods::util::merge(&json!({ "id": "KITE-50", "title": "Not started", "state": "Todo" }), &k),
            json!({ "id": "MOSS-1", "title": "Tooltip", "state": "Todo", "project": "Loyalty points & rewards", "projectUrl": null, "projectTarget": "2027-02-01" }),
            json!({ "id": "MOSS-9", "title": "Loose", "state": "Todo", "project": null }),
        ]
    }
    fn plinear() -> Map<String, Value> {
        m(json!({ "KITE-43": rexmods::util::merge(&json!({ "state": "In Review", "title": "Fallback when card declined" }), &kite()) }))
    }
    fn pprojects() -> Map<String, Value> {
        m(
            json!({ "checkout-redesign-cart-and-payment": { "title": "Checkout redesign: cart & payment", "url": kite()["projectUrl"], "target": "2026-12-11" } }),
        )
    }
    fn prefixes() -> Vec<String> {
        vec!["flight/".into()]
    }

    fn items_for(text: &str, linear_status: &Map<String, Value>, dirty: Map<String, Value>, state_known: bool) -> Vec<Value> {
        let p = P {
            worktrees: pwts(),
            issues: pissues(),
            text: text.into(),
            cwd: Some("/".into()),
            linear_status: linear_status.clone(),
            dirty,
            state_known,
            ..Default::default()
        };
        run(&p).0
    }

    fn rows_for(items: &[Value], linear_status: &Map<String, Value>, no_key: bool) -> Value {
        let (wts, iss, pj, pf) = (pwts(), pissues(), pprojects(), prefixes());
        project_rows(RowsIn {
            worktrees: &wts,
            items,
            known: Known { issues: &iss, linear_status, projects: &pj, prefixes: &pf, no_key },
            remote: &Vec::new,
            base: &|| "origin/main".to_string(),
            now: now(),
        })
    }

    fn projects_out() -> Value {
        let mut dirty: Map<String, Value> = pwts().iter().map(|w| (w.path.clone(), json!(0))).collect();
        dirty.insert("/r/.worktrees/MOSS-2".into(), json!(2));
        let items = items_for("", &plinear(), dirty, true);
        rows_for(&items, &plinear(), false)
    }

    #[test]
    fn project_of_your_issues_then_statuses_then_flight_projects_unknown_is_pending() {
        no_teams(|| {
            let (iss, lin, pj, pf) = (pissues(), plinear(), pprojects(), prefixes());
            let c = Known { issues: &iss, linear_status: &lin, projects: &pj, prefixes: &pf, no_key: false };
            assert_eq!(
                project_of(Some("KITE-44"), "KITE-44", &c).0.unwrap(),
                json!({ "key": "checkout-redesign-cart-payment", "name": kite()["project"], "url": kite()["projectUrl"], "target": "2026-12-11", "state": "In Development", "progress": 0.24 })
            );
            assert_eq!(project_of(Some("KITE-43"), "KITE-43", &c).0.unwrap()["name"], kite()["project"]);
            assert_eq!(project_of(Some("flight/checkout-redesign-cart-and-payment"), "checkout-redesign", &c).0.unwrap()["name"], kite()["project"]);
            assert_eq!(project_of(Some("MOSS-9"), "MOSS-9", &c), (None, false));
            assert_eq!(project_of(Some("fix-x"), "fix-x", &c), (None, false));
            assert_eq!(project_of(Some("MOSS-2"), "MOSS-2", &c), (None, true));
            let old = m(json!({ "X-1": { "state": "Todo", "title": "old" } }));
            assert!(project_of(Some("X-1"), "X-1", &Known { linear_status: &old, ..c_ref(&c) }).1);
            assert!(project_of(Some("flight/other"), "other", &c).1);
            let other = m(json!({ "other": null }));
            assert!(!project_of(Some("flight/other"), "other", &Known { projects: &other, ..c_ref(&c) }).1);
            assert!(!project_of(Some("MOSS-2"), "MOSS-2", &Known { no_key: true, ..c_ref(&c) }).1);
            let mut gone = plinear();
            gone.insert("MOSS-2".into(), Value::Null);
            assert_eq!(project_of(Some("MOSS-2"), "MOSS-2", &Known { linear_status: &gone, ..c_ref(&c) }), (None, false));
            assert_eq!(project_of(Some("feat/x"), "KITE-44", &c).0.unwrap()["name"], kite()["project"]);
        });
    }

    fn c_ref<'a>(c: &Known<'a>) -> Known<'a> {
        Known { issues: c.issues, linear_status: c.linear_status, projects: c.projects, prefixes: c.prefixes, no_key: c.no_key }
    }

    #[test]
    fn ends_label_the_weekday_when_the_target_date_is_within_14_days() {
        assert_eq!(ends_label(Some("2026-12-11"), now()), " · ends Fri");
        assert_eq!(ends_label(Some("2026-12-10"), now()), " · ends Thu");
        assert_eq!(ends_label(Some("2026-12-24"), now()), " · ends Thu");
        assert_eq!(ends_label(Some("2026-12-25"), now()), "");
        assert_eq!(ends_label(Some("2026-12-09"), now()), "");
        assert_eq!(ends_label(None, now()), "");
    }

    #[test]
    fn project_rows_a_header_per_project_then_its_worktrees_then_issues_no_project_last() {
        no_teams(|| {
            let out = projects_out();
            assert_eq!(out["count"], 2);
            let rows: Vec<(Value, Value, Value)> =
                out["items"].as_array().unwrap().iter().map(|i| (i["id"].clone(), i["title"].clone(), i["detail"].clone())).collect();
            let k = kite()["project"].clone();
            let want: Vec<(Value, Value, Value)> = vec![
                (json!("tab:proj:checkout-redesign-cart-payment"), k, json!("3 worktrees · ends Fri")),
                (json!("wt:/r/.worktrees/KITE-44"), json!("KITE-44"), json!("In Progress")),
                (json!("wt:/r/.worktrees/KITE-43"), json!("KITE-43"), json!("In Review")),
                (json!("wt:/r/.worktrees/checkout-redesign"), json!("checkout-redesign"), json!("")),
                (json!("issue:KITE-50"), json!("KITE-50"), json!("Todo")),
                (json!("tab:proj:loyalty-points-rewards"), json!("Loyalty points & rewards"), json!("1 worktree")),
                (json!("wt:/r/.worktrees/MOSS-1"), json!("MOSS-1"), json!("Todo")),
                (json!("tab:proj:none"), json!("No project"), json!("2 worktrees")),
                (json!("wt:/r/.worktrees/fix-x"), json!("fix-x"), json!("")),
                (json!("wt:/r/.worktrees/MOSS-2"), json!("MOSS-2"), json!("±2 · project: looking up")),
            ];
            assert_eq!(rows, want);
            let icons: Vec<Value> = out["items"].as_array().unwrap().iter().filter(|i| i["kind"] == "project").map(|i| i["icon"].clone()).collect();
            assert_eq!(icons, vec![json!("tag"), json!("tag"), json!("folder")]);
            assert!(!out["items"].as_array().unwrap().iter().any(|i| i["id"] == "issue:MOSS-9"));
        });
    }

    #[test]
    fn project_rows_each_projects_view_title_url_worktrees_and_rows() {
        no_teams(|| {
            let out = projects_out();
            let v = &out["views"]["checkout-redesign-cart-payment"];
            assert_eq!(v["title"], format!("{} · 3 worktrees", kite()["project"].as_str().unwrap()));
            assert_eq!(v["url"], kite()["projectUrl"]);
            assert_eq!(
                v["worktrees"],
                json!([{ "label": "KITE-44", "path": "/r/.worktrees/KITE-44" }, { "label": "KITE-43", "path": "/r/.worktrees/KITE-43" }, { "label": "checkout-redesign", "path": "/r/.worktrees/checkout-redesign" }])
            );
            assert_eq!(
                ids(v["items"].as_array().unwrap()),
                vec!["wt:/r/.worktrees/KITE-44", "wt:/r/.worktrees/KITE-43", "wt:/r/.worktrees/checkout-redesign", "issue:KITE-50"]
            );
            let none = &out["views"]["none"];
            assert_eq!((none["title"].clone(), none["url"].clone(), none["worktrees"].clone()), (json!("No project · 2 worktrees"), Value::Null, json!([])));
        });
    }

    #[test]
    fn project_rows_a_finished_worktree_is_marked_done_for_open_all() {
        no_teams(|| {
            let mut plin = plinear();
            plin["KITE-43"]["state"] = json!("Done");
            plin["KITE-43"]["type"] = json!("completed");
            let dirty: Map<String, Value> = pwts().iter().map(|w| (w.path.clone(), json!(0))).collect();
            let items = items_for("", &plin, dirty, true);
            let out = rows_for(&items, &plin, false);
            let v: Vec<(Value, bool)> = out["views"]["checkout-redesign-cart-payment"]["worktrees"]
                .as_array()
                .unwrap()
                .iter()
                .map(|w| (w["label"].clone(), w["done"] == true))
                .collect();
            assert_eq!(v, vec![(json!("KITE-44"), false), (json!("KITE-43"), true), (json!("checkout-redesign"), false)]);
        });
    }

    #[test]
    fn project_rows_nothing_to_group_no_rows_typed_text_narrows_them() {
        no_teams(|| {
            let e = Map::new();
            assert_eq!(
                project_rows(RowsIn {
                    worktrees: &[],
                    items: &[],
                    known: Known { issues: &[], linear_status: &e, projects: &e, prefixes: &[], no_key: false },
                    remote: &Vec::new,
                    base: &|| "origin/main".to_string(),
                    now: now()
                }),
                json!({ "items": [], "views": {}, "count": 0, "list": [] })
            );
            let items = items_for("KITE-43", &plinear(), Map::new(), true);
            let out = rows_for(&items, &plinear(), false);
            assert_eq!(ids(out["items"].as_array().unwrap()), vec!["tab:proj:checkout-redesign-cart-payment", "wt:/r/.worktrees/KITE-43"]);
        });
    }

    #[test]
    fn project_rows_a_row_waiting_on_its_counts_and_its_project_says_its_looking_up_once() {
        no_teams(|| {
            let items = items_for("", &plinear(), Map::new(), false);
            let out = rows_for(&items, &plinear(), false);
            assert_eq!(out["items"].as_array().unwrap().iter().find(|i| i["id"] == "wt:/r/.worktrees/MOSS-2").unwrap()["detail"], "project: looking up");
        });
    }

    fn list_for(remote: &[String], issues: &[Value], wts: &[Wt]) -> Vec<Value> {
        let (pj, pf, e) = (pprojects(), prefixes(), Map::new());
        let items = run(&P { worktrees: wts.to_vec(), issues: issues.to_vec(), cwd: Some("/".into()), ..Default::default() }).0;
        let out = project_rows(RowsIn {
            worktrees: wts,
            items: &items,
            known: Known { issues, linear_status: &e, projects: &pj, prefixes: &pf, no_key: false },
            remote: &|| remote.to_vec(),
            base: &|| "origin/main".to_string(),
            now: now(),
        });
        out["list"].as_array().unwrap().clone()
    }

    #[test]
    fn the_list_has_projects_holding_your_issues_and_projects_with_a_flight_worktree() {
        no_teams(|| {
            let list = list_for(&[], &pissues(), &pwts());
            let names: Vec<&str> = list.iter().map(|p| p["name"].as_str().unwrap()).collect();
            assert_eq!(names, ["Checkout redesign: cart & payment", "Loyalty points & rewards"], "not No project, not an issue-less project");
            let c = &list[0];
            assert_eq!(c["key"], "checkout-redesign-cart-payment");
            assert_eq!(c["issues"], 2, "your open issues in it: KITE-44, KITE-50");
            assert_eq!(
                c["worktree"],
                json!({ "path": "/r/.worktrees/checkout-redesign", "label": "checkout-redesign", "branch": "flight/checkout-redesign-cart-and-payment" })
            );
            assert_eq!(c["progress"], 0.24);
            // Issue worktrees don't make a project's worktree: only its flight branch does.
            let l = &list[1];
            assert_eq!((l["issues"].clone(), l["worktree"].clone()), (json!(1), Value::Null));
        });
    }

    #[test]
    fn an_issue_row_names_its_project() {
        no_teams(|| {
            let items = items_for("", &plinear(), Map::new(), true);
            assert_eq!(by(&items, "issue:KITE-50")["project"], "Checkout redesign: cart & payment");
            assert_eq!(by(&items, "issue:MOSS-9")["project"], Value::Null);
        });
    }

    #[test]
    fn a_project_with_a_flight_worktree_is_listed_without_an_issue_of_yours() {
        no_teams(|| {
            let list = list_for(&[], &[], &pwts());
            assert_eq!(list.len(), 1);
            assert_eq!(list[0]["issues"], 0);
            assert_eq!(list[0]["name"], "Checkout redesign: cart & payment");
        });
    }

    #[test]
    fn finished_and_cancelled_projects_are_not_listed() {
        no_teams(|| {
            for state in ["Completed", "Canceled", "Cancelled"] {
                let mut iss = pissues();
                for i in iss.iter_mut().filter(|i| i["project"] == "Loyalty points & rewards") {
                    i["projectState"] = json!(state);
                }
                let list = list_for(&[], &iss, &[]);
                assert!(!list.iter().any(|p| p["key"] == "loyalty-points-rewards"), "{state}");
            }
            let list = list_for(&[], &pissues(), &[]);
            assert!(list.iter().any(|p| p["key"] == "loyalty-points-rewards"));
        });
    }

    #[test]
    fn a_project_without_a_worktree_says_its_branch_and_whether_origin_has_it() {
        no_teams(|| {
            let new = list_for(&["origin/master".into(), "origin/flight/other".into()], &pissues(), &[]);
            let l = new.iter().find(|p| p["key"] == "loyalty-points-rewards").unwrap();
            assert_eq!(
                (l["branch"].clone(), l["tracks"].clone(), l["base"].clone()),
                (json!("flight/loyalty-points-rewards"), json!(false), json!("origin/main"))
            );
            // Origin's own spelling (filler words) wins.
            let has = list_for(&["origin/flight/loyalty-points-and-rewards".into()], &pissues(), &[]);
            let l = has.iter().find(|p| p["key"] == "loyalty-points-rewards").unwrap();
            assert_eq!((l["branch"].clone(), l["tracks"].clone()), (json!("flight/loyalty-points-and-rewards"), json!(true)));
        });
    }

    #[test]
    fn project_rows_a_project_row_says_its_linear_status_and_progress() {
        no_teams(|| {
            let out = projects_out();
            assert_eq!(
                out["items"].as_array().unwrap().iter().find(|i| i["id"] == "tab:proj:checkout-redesign-cart-payment").unwrap()["subtitle"],
                "In Development · 24%"
            );
        });
    }

    #[test]
    fn palette_items_worktrees_whose_counts_or_pr_arent_cached_yet_say_so() {
        no_teams(|| {
            let cold = P { worktrees: wts(), cwd: Some("/elsewhere".into()), state_known: false, ..Default::default() };
            let (items, _) = run(&cold);
            assert!(items.iter().filter(|i| i["kind"] == "worktree").all(|i| i["detail"].as_str().unwrap().ends_with('…')));
            let warm = P {
                worktrees: wts(),
                cwd: Some("/elsewhere".into()),
                dirty: m(json!({ "/r/.worktrees/KITE-44": 2, "/r/.worktrees/web": 0, "/r/.worktrees/pr-7": 0 })),
                ..Default::default()
            };
            let (items, _) = run(&warm);
            assert_eq!(by(&items, "wt:/r/.worktrees/KITE-44")["detail"], "±2");
            assert_eq!(by(&items, "wt:/r/.worktrees/web")["detail"], "");
            assert_eq!(by(&items, "wt:/r/.worktrees/fix-x")["detail"], "…", "added since the last refresh");
        });
    }

    #[test]
    fn palette_items_compact_short_details_for_the_phone_the_pr_number_in_the_subtitle() {
        with_teams(|| {
            let list = vec![
                wl("KITE-47", Some("feature/checkout-redesign-cart-and-payment-slice-4-payment-step")),
                wl("KITE-45", None),
                wl("DUNE-360", None),
                wl("KITE-44", None),
            ];
            let dirty: Map<String, Value> = list.iter().zip([2, 0, 0, 0]).map(|(w, n)| (w.path.clone(), json!(n))).collect();
            let mut pr_state = m(
                json!({ "KITE-45": { "number": 957, "state": "merged" }, "KITE-44": { "number": 904, "state": "draft", "ci": { "state": "failing", "failed": 1, "total": 15 } } }),
            );
            pr_state.insert(list[0].branch.clone().unwrap(), json!({ "number": 961, "state": "merged" }));
            let base = |compact: bool| P {
                worktrees: list.clone(),
                cwd: Some("/web/.worktrees/KITE-44".into()),
                dirty: dirty.clone(),
                linear_status: m(
                    json!({ "KITE-47": { "state": "In Review", "type": "started", "title": "Slice 4 · payment step" }, "KITE-45": { "state": "In Review", "type": "started", "title": "Slice 2 · address form" },
                    "DUNE-360": { "state": "Accepted", "type": "completed", "title": "Guest checkout" }, "KITE-44": { "state": "In Progress", "type": "started", "title": "Slice 1 · cart summary card" } }),
                ),
                pr_state: pr_state.clone(),
                prs: vec![
                    json!({ "number": 1000, "title": "feat(checkout): saved cards", "headRefName": "saved-cards", "author": "maya-k", "review": true, "createdAt": "2026-12-10T05:00:00Z" }),
                    json!({ "number": 998, "title": "fix(cart): rounding", "headRefName": "cart-rounding", "author": "alex", "mine": true, "isDraft": true, "createdAt": "2026-12-08T10:00:00Z" }),
                ],
                now: parse_iso_ms("2026-12-10T10:00:00Z").unwrap(),
                compact,
                ..Default::default()
            };
            let rows = |compact: bool| -> Vec<[String; 3]> {
                run(&base(compact)).0.iter().map(|i| [0, 1, 2].map(|k| i[["title", "subtitle", "detail"][k]].as_str().unwrap().to_string())).collect()
            };
            let want: Vec<[String; 3]> = [
                ["KITE-44", "#904 · Slice 1 · cart summary card", "here · In Progress · draft ✕ 1/15"],
                ["KITE-47", "#961 · Slice 4 · payment step", "merged · ±2"],
                ["KITE-45", "#957 · Slice 2 · address form", "merged · clean up"],
                ["DUNE-360", "Guest checkout", "done · clean up"],
                ["#1000", "feat(checkout): saved cards · @maya-k", "review · 5h"],
                ["#998", "fix(cart): rounding", "2d · draft"],
            ]
            .iter()
            .map(|r| r.map(String::from))
            .collect();
            assert_eq!(rows(true), want);
            let mac: Vec<String> = rows(false).into_iter().map(|r| r[2].clone()).collect();
            assert_eq!(
                mac,
                vec![
                    "here · In Progress · #904 draft ✕ 1/15",
                    "#961 merged · ±2",
                    "#957 merged · clean up",
                    "done in Linear (Accepted) · clean up",
                    "review · @maya-k · 5h",
                    "2d · draft"
                ],
                "the Mac as before"
            );
        });
    }
}
