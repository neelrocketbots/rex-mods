// Unit tests of ql's rules (from quick-links/test/format.test.mjs, the
// checkFacts half of shared/test/ci.test.mjs) and of opening a link for the
// app that asked (shared/test/open.test.mjs): rex, open and ps are fakes,
// the "tty" is a file, so nothing reaches a real screen, clipboard or phone.
use serde_json::{json, Value};

use rexmods::config::{editor_of, Settings};
use rexmods::store::pack_pr;
use rexmods::util::merge;

use crate::format::*;
use crate::labels::plan_labels;
use crate::status::{assemble, name_of, GitFacts};

fn run(name: &str, conclusion: Option<&str>, status: &str) -> Value {
    json!({ "__typename": "CheckRun", "name": name, "status": status, "conclusion": conclusion,
        "detailsUrl": format!("https://github.com/acme/demo/actions/runs/1{}/job/2", name.len()), "completedAt": "2026-12-10T00:00:00Z" })
}
fn ok(name: &str) -> Value {
    run(name, Some("SUCCESS"), "COMPLETED")
}
fn bad(name: &str) -> Value {
    run(name, Some("FAILURE"), "COMPLETED")
}
fn pr(over: Value) -> Value {
    merge(
        &json!({ "number": 1221, "url": "https://github.com/acme/demo/pull/1221", "state": "OPEN", "isDraft": false, "title": "Summary card", "decision": null, "statusCheckRollup": [] }),
        &over,
    )
}
fn green() -> Value {
    json!([ok("lint"), ok("test")])
}
fn st(over: Value) -> Value {
    merge(
        &json!({ "path": "/r/.worktrees/MOSS-438", "root": "/r/.worktrees/MOSS-438", "linked": true, "name": "MOSS-438", "branch": "MOSS-438",
            "repo": { "owner": "acme", "repo": "demo" }, "git": { "ahead": 0, "behind": 0, "dirty": 0 }, "pr": null, "issuePrs": [], "linear": null,
            "project": null, "preview": null, "links": [] }),
        &over,
    )
}
fn label(s: Value) -> String {
    label_text(&s).unwrap_or_default()
}
fn links(s: &Value, o: LinkOpts) -> Vec<Value> {
    link_items(s, &o)
}
fn ids(items: &[Value]) -> Vec<String> {
    items.iter().map(|i| i["id"].as_str().unwrap().to_string()).collect()
}
fn by_id(items: Vec<Value>) -> std::collections::BTreeMap<String, Value> {
    items.into_iter().map(|i| (i["id"].as_str().unwrap().to_string(), i)).collect()
}
fn owner<'a>(name: &'a str, names: &[&'a str]) -> Owner<'a> {
    Owner { default_label: "", last_label: None, name: Some(name), names: names.iter().map(|n| Some(*n)).collect() }
}
fn outside() -> Value {
    json!({ "path": "/tmp/x", "root": null })
}
fn data(f: &str) -> String {
    std::fs::read_to_string(format!("{}/quick-links/test/data/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
fn shared_data(f: &str) -> String {
    std::fs::read_to_string(format!("{}/shared/test/data/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
fn running_rollup() -> Value {
    serde_json::from_str::<Value>(&shared_data("rollup-running.json")).unwrap()["statusCheckRollup"].clone()
}

#[test]
fn pr_words_ci_glyph_review_draft_merged_closed() {
    assert_eq!(pr_words(Some(&pr(json!({ "statusCheckRollup": green(), "decision": "APPROVED" }))), true), "#1221 ✓ approved");
    let mut fourteen = vec![bad("a")];
    fourteen.extend((0..13).map(|i| ok(&format!("ok{i}"))));
    assert_eq!(pr_words(Some(&pr(json!({ "statusCheckRollup": fourteen, "decision": "CHANGES_REQUESTED" }))), true), "#1221 ✕ 1/14 changes");
    let mut running: Vec<Value> = (0..6).map(|i| ok(&format!("ok{i}"))).collect();
    running.extend((0..8).map(|i| run(&format!("w{i}"), None, "IN_PROGRESS")));
    assert_eq!(pr_words(Some(&pr(json!({ "statusCheckRollup": running, "isDraft": true }))), true), "#1221 draft ◌ 6/14");
    assert_eq!(pr_words(Some(&pr(json!({ "state": "MERGED" }))), true), "merged");
    assert_eq!(pr_words(Some(&pr(json!({ "state": "CLOSED" }))), true), "closed");
    assert_eq!(pr_words(Some(&pr(json!({}))), true), "#1221");
    assert_eq!(pr_words(None, true), "");
}

#[test]
fn a_reruns_later_result_wins_over_the_failure_it_replaced() {
    let f = check_facts(&json!([
        merge(&bad("test"), &json!({ "completedAt": "2026-12-10T00:00:00Z" })),
        merge(&ok("test"), &json!({ "completedAt": "2026-12-10T01:00:00Z" }))
    ]));
    assert_eq!((f.total, f.failed.len(), f.passed), (1, 0, 1));
}

#[test]
fn git_words_only_the_non_zero_counts() {
    assert_eq!(git_words(Some(&json!({ "ahead": 2, "behind": 1, "dirty": 3 }))), "↑2 ↓1 ±3");
    assert_eq!(git_words(Some(&json!({ "ahead": 0, "behind": 0, "dirty": 3 }))), "±3");
    assert_eq!(git_words(Some(&json!({ "ahead": 0, "behind": 0, "dirty": 0 }))), "");
}

#[test]
fn label_text_the_specs_table() {
    assert_eq!(
        label(st(json!({ "pr": pr(json!({ "statusCheckRollup": green(), "decision": "APPROVED" })), "git": { "ahead": 2, "behind": 0, "dirty": 3 } }))),
        "MOSS-438 · #1221 ✓ approved · ↑2 ±3"
    );
    assert_eq!(label(st(json!({ "pr": pr(json!({ "statusCheckRollup": [bad("x")] })) }))), "MOSS-438 · #1221 ✕ 1/1");
    assert_eq!(label(st(json!({ "pr": pr(json!({ "state": "MERGED" })) }))), "MOSS-438 · merged · clean up");
    assert_eq!(
        label(st(json!({ "pr": pr(json!({ "state": "MERGED" })), "git": { "ahead": 0, "behind": 0, "dirty": 2 } }))),
        "MOSS-438 · merged · ±2",
        "changes left: no clean up yet"
    );
    assert_eq!(
        label(st(json!({ "pr": pr(json!({ "state": "MERGED" })), "linked": false, "name": "feature/x" }))),
        "feature/x · merged",
        "a main checkout isn't cleaned up"
    );
    assert_eq!(label(st(json!({ "linear": { "id": "MOSS-438", "state": "In Progress" } }))), "MOSS-438 · In Progress");
    assert_eq!(label(st(json!({ "project": { "title": "Cart polish", "state": "In Progress" }, "name": "cart-polish" }))), "cart-polish · In Progress");
    assert_eq!(label(st(json!({}))), "MOSS-438");
    assert_eq!(
        label(st(json!({ "name": "loyalty-points-and-rewards-improvements", "git": { "ahead": 0, "behind": 30, "dirty": 0 } }))),
        "loyalty-points-… · ↓30",
        "a long folder leaves room for the state"
    );
    assert_eq!(
        label(st(json!({ "issuePrs": [merge(&pr(json!({ "number": 88, "statusCheckRollup": green() })), &json!({ "short": "api" }))] }))),
        "MOSS-438 · api#88 ✓"
    );
}

#[test]
fn label_text_a_main_checkout_is_the_repo_with_its_branch_only_off_the_default_branch() {
    let main = json!({ "linked": false, "root": "/Users/me/Dev/rex-mods", "name": "rex-mods", "branch": "main" });
    assert_eq!(label(merge(&st(main.clone()), &json!({ "git": { "ahead": 0, "behind": 0, "dirty": 8 } }))), "rex-mods · ±8");
    assert_eq!(label(merge(&st(main.clone()), &json!({ "name": "storefront", "branch": "master" }))), "storefront");
    assert_eq!(
        label(merge(
            &st(main),
            &json!({ "name": "helmr", "branch": "fix/signed-runner-launcher", "branchNote": "fix/signed-runner-launcher", "git": { "ahead": 0, "behind": 0, "dirty": 7 } })
        )),
        "helmr · fix/signed-runner-launc… · ±7"
    );
}

#[test]
fn label_text_a_cancelled_or_done_issue_shows_next_to_its_open_pr() {
    let p = pr(json!({ "statusCheckRollup": green() }));
    assert_eq!(label(st(json!({ "pr": p, "linear": { "id": "MOSS-444", "state": "Duplicate", "type": "duplicate" } }))), "MOSS-438 · #1221 ✓ · Duplicate");
    assert_eq!(label(st(json!({ "pr": p, "linear": { "id": "MOSS-438", "state": "In Review", "type": "started" } }))), "MOSS-438 · #1221 ✓");
}

#[test]
fn owned_label_labels_the_old_rules_gave_are_still_ours() {
    assert!(owned_label(Some("checkout-redesign-cart-and-… · #849 draft ✕ 1/15"), &owner("checkout-redesign-cart-and-payment", &[])));
    assert!(owned_label(Some("main · ±8"), &owner("rex-mods", &["main"])));
    assert!(owned_label(Some("master"), &owner("storefront", &["master"])));
    assert!(!owned_label(Some("rex"), &owner("rex-mods", &["main"])), "a name you typed");
}

#[test]
fn owned_label_rexs_default_ours_wts_bare_name_never_a_typed_name() {
    let ctx = Owner { default_label: "Window 4c50cb16", last_label: Some("MOSS-438 · #1221 ◌ 2/5"), name: Some("MOSS-438"), names: vec![] };
    for l in ["", "Window 4c50cb16", "MOSS-438 · #1221 ◌ 2/5", "MOSS-438", "MOSS-438 · merged"] {
        assert!(owned_label(Some(l), &ctx), "{l}");
    }
    for l in ["my tests", "MOSS-438 notes", "Window 11111111", "server"] {
        assert!(!owned_label(Some(l), &ctx), "{l}");
    }
}

#[test]
fn plan_labels_only_changes_only_owned_tabs_only_repos() {
    let tab = |n: u32, label: &str| json!({ "session_id": "s", "window_id": format!("window:aaaa-0000000{n}"), "label": label });
    let tabs = vec![tab(1, "Window 00000001"), tab(2, "my tab"), tab(3, "Window 00000003"), tab(4, "MOSS-438 · ±1"), tab(5, "MOSS-438")];
    let s = st(json!({ "git": { "ahead": 0, "behind": 0, "dirty": 1 } }));
    let set = plan_labels(&tabs, &[Some(st(json!({}))), Some(st(json!({}))), None, Some(s.clone()), Some(s)], &json!({}), &[]);
    let got: Vec<(String, String)> =
        set.iter().map(|x| (x["window_id"].as_str().unwrap().chars().last().unwrap().to_string(), x["label"].as_str().unwrap().to_string())).collect();
    assert_eq!(got, vec![("1".into(), "MOSS-438".into()), ("5".into(), "MOSS-438 · ±1".into())]);
}

#[test]
fn link_items_failing_ci_first_then_pr_linear_preview_links_repo_rerun_editor() {
    let s = st(
        json!({ "pr": pr(json!({ "statusCheckRollup": [bad("test")] })), "linear": { "id": "MOSS-438", "title": "Card", "state": "In Review", "url": "https://linear.app/a/issue/MOSS-438" },
        "preview": { "url": "https://pr-1221.example.dev", "env": "preview" },
        "links": [{ "label": "Logs", "url": "https://logs/x", "pin": false }, { "label": "Staging", "url": "https://staging/x", "pin": true }] }),
    );
    let items = links(&s, LinkOpts::default());
    assert_eq!(ids(&items), ["ci", "pr", "linear", "preview", "mine-1", "mine-0", "repo", "rerun", "edit"]);
    assert!(items[0]["url"].as_str().unwrap().contains("actions/runs"));
    assert_eq!(items.iter().find(|i| i["id"] == "edit").unwrap()["title"], "Open folder in Zed");
    assert_eq!(ids(&links(&st(json!({ "pr": pr(json!({ "statusCheckRollup": green() })) })), LinkOpts::default())), ["pr", "repo", "edit"]);
}

#[test]
fn pr_ttl_running_30s_open_1min_done_10min_none_2min() {
    assert_eq!(pr_ttl(Some(&pr(json!({ "statusCheckRollup": [run("x", None, "IN_PROGRESS")] })))), 30_000);
    assert_eq!(pr_ttl(Some(&pr(json!({ "statusCheckRollup": green() })))), 60_000);
    assert_eq!(pr_ttl(Some(&pr(json!({ "state": "MERGED" })))), 600_000);
    assert_eq!(pr_ttl(None), 120_000);
}

#[test]
fn pack_pr_keeps_what_counting_needs() {
    let p = pack_pr(
        &json!({ "number": 3, "url": "u", "state": "OPEN", "isDraft": false, "title": "t", "reviewDecision": "", "statusCheckRollup": [merge(&ok("a"), &json!({ "extra": 1 }))] }),
    );
    assert_eq!(p["decision"], Value::Null);
    assert!(p["statusCheckRollup"][0].get("extra").is_none());
}

fn facts(root: &str, common: &str, linked: bool, branch: &str) -> GitFacts {
    GitFacts {
        root: root.into(),
        common: common.into(),
        linked,
        branch: Some(branch.into()),
        ahead: 0,
        behind: 0,
        dirty: Some(0),
        upstream: false,
        origin: Some("https://github.com/acme/demo.git".into()),
        default_branch: None,
    }
}
fn settings(orgs: &[&str]) -> Settings {
    Settings {
        workspace: Some("acme".into()),
        orgs: orgs.iter().map(|o| o.to_string()).collect(),
        prefixes: vec!["flight/".into()],
        issue_states: vec![],
        editor: editor_of(None),
        links: json!({}),
        source: None,
    }
}

#[test]
fn name_of_worktrees_folder_other_linked_worktree_main_checkouts_repo() {
    assert_eq!(name_of(&facts("/r/.worktrees/MOSS-504/web", "/r/.git", true, "x")), "MOSS-504/web");
    assert_eq!(name_of(&facts("/elsewhere/wt1", "/r/.git", true, "x")), "wt1");
    assert_eq!(name_of(&facts("/r", "/r/.git", false, "feature/x")), "r");
}

// A PR looked up long ago still shows while it's looked up again: stale is
// served, never dropped (the label mustn't lose "#12 ✓" to a pending refresh).
#[test]
fn an_expired_pr_still_shows_while_its_refresh_is_pending() {
    let g = facts("/r/.worktrees/MOSS-438", "/r/.git", true, "MOSS-438");
    let now = 1_000_000_000_000;
    let pr = pack_pr(&json!({ "number": 12, "state": "OPEN", "url": "https://github.com/acme/demo/pull/12", "statusCheckRollup": [ok("test")] }));
    let store = json!({ "prs": { "acme/demo#MOSS-438": { "value": pr, "at": now - 2 * 86_400_000 } } });
    let (st, jobs) = assemble("/p", &g, &store, &settings(&["acme"]), true, now);
    assert!(jobs.iter().any(|j| j["kind"] == "pr"), "asked again");
    assert_eq!(label_text(&st).as_deref(), Some("MOSS-438 · #12 ✓"));
}

#[test]
fn assemble_on_screen_short_ttls_background_every_5_min_base_branches_never() {
    let g = facts("/r/.worktrees/MOSS-438", "/r/.git", true, "feature/MOSS-438-card");
    let set = settings(&["acme"]);
    let now = 1_000_000_000;
    let store = json!({ "prs": { "acme/demo#feature/MOSS-438-card": { "value": null, "at": now - 3 * 60_000 } } });
    let kinds = |r: (Value, Vec<Value>)| {
        let mut k: Vec<String> = r.1.iter().map(|j| j["kind"].as_str().unwrap().to_string()).collect();
        k.sort();
        k
    };
    assert_eq!(kinds(assemble("/p", &g, &store, &set, true, now)), ["issuePrs", "pr", "status"]);
    assert_eq!(kinds(assemble("/p", &g, &store, &set, false, now)), ["status"], "PR asked 3 min ago: fresh enough in the background");
    let master = GitFacts { branch: Some("master".into()), ..g.clone() };
    assert!(kinds(assemble("/p", &master, &store, &set, true, now)).is_empty());
    assert_eq!(kinds(assemble("/p", &g, &store, &settings(&["other"]), true, now)), ["pr"], "no Linear for other owners");
    assert_eq!(assemble("/p", &g, &json!({}), &set, true, now).0["linear"]["url"], "https://linear.app/acme/issue/MOSS-438");
    // A lowercase look-alike in the branch loses to the issue the folder is named after.
    let v = GitFacts { root: "/r/.worktrees/KITE-44".into(), branch: Some("feature/checkout-redesign-slice-1-cart-card".into()), ..g.clone() };
    assert_eq!(assemble("/p", &v, &json!({}), &set, true, now).0["linear"]["id"], "KITE-44");
    let reef = GitFacts { root: "/r/.worktrees/reef-1138-x".into(), branch: Some("hotfix/reef-1138-x".into()), ..g.clone() };
    assert_eq!(assemble("/p", &reef, &json!({}), &set, true, now).0["linear"]["id"], "REEF-1138");
    // A long folder whose branch names an issue goes by the issue (a short tab).
    let long = GitFacts { root: "/r/.worktrees/summary-card-improvements".into(), ..g.clone() };
    let s = assemble("/p", &long, &json!({}), &set, true, now).0;
    assert_eq!((s["name"].as_str(), s["folder"].as_str()), (Some("MOSS-438"), Some("summary-card-improvements")));
    // A main checkout: the repo, and its branch when it isn't the default one.
    let main = GitFacts { root: "/r".into(), linked: false, default_branch: Some("master".into()), ..g.clone() };
    let s = assemble("/p", &GitFacts { branch: Some("master".into()), ..main.clone() }, &json!({}), &set, false, now).0;
    assert_eq!((s["name"].clone(), s["branchNote"].clone()), (json!("r"), Value::Null));
    let s = assemble("/p", &GitFacts { branch: Some("fix/x".into()), ..main }, &json!({}), &set, false, now).0;
    assert_eq!((s["name"].clone(), s["branchNote"].clone()), (json!("r"), json!("fix/x")));
}

#[test]
fn port_items_one_row_per_port_localhost_process_name_as_detail() {
    let replies = json!([
        { "status": "ok", "ports": [{ "port": 5173, "address": "::1", "protocol": "tcp", "pid": 10 }, { "port": 5173, "address": "127.0.0.1", "protocol": "tcp", "pid": 10 }],
          "processes": [{ "pid": 10, "user_id": 501, "name": "node", "argv0": "node", "script": "/r/node_modules/vite/bin/vite.js" }] },
        { "status": "partial", "ports": [{ "port": 3000, "address": "0.0.0.0", "protocol": "tcp" }, { "port": 9, "address": "::", "protocol": "udp" }], "processes": [] },
        null,
    ]);
    let items = port_items(&replies, &[], &[]);
    let got: Vec<Value> = items.iter().map(|i| json!([i["title"], i["url"], i["detail"]])).collect();
    assert_eq!(got, vec![json!(["http://localhost:3000", "http://localhost:3000", ""]), json!(["http://localhost:5173", "http://localhost:5173", "vite"])]);
    assert_eq!(items[0]["subtitle"], "Dev server");
    assert!(port_items(&json!([{ "ports": {}, "processes": {} }]), &[], &[]).is_empty(), "Lua's empty lists arrive as {{}}");
    assert!(port_items(&json!({}), &[], &[]).is_empty());
}

#[test]
fn screen_urls_newest_first_deduped_trailing_punctuation_off() {
    let text = [
        "see https://github.com/acme/demo/pull/12.",
        "(docs: https://example.dev/a_(b)) and http://localhost:3000/x,",
        "again https://github.com/acme/demo/pull/12",
        "not a url: ftp://x example.com",
    ]
    .join("\n");
    assert_eq!(screen_urls(&text), ["https://github.com/acme/demo/pull/12", "http://localhost:3000/x", "https://example.dev/a_(b)"]);
    assert_eq!(screen_urls(&format!("{} https://a.dev/{}", "x".repeat(10), "y".repeat(3000))).len(), 0, "absurdly long: skipped");
    assert_eq!(screen_urls(&(0..40).map(|i| format!("https://h{i}.dev")).collect::<Vec<_>>().join(" ")).len(), 20);
}

#[test]
fn link_items_dev_servers_and_on_screen_urls_after_the_repo_a_url_listed_once() {
    let s = st(json!({ "pr": pr(json!({ "statusCheckRollup": green() })) }));
    let items = links(
        &s,
        LinkOpts {
            ports: json!([{ "ports": [{ "port": 3000, "protocol": "tcp", "address": "::" }], "processes": [] }]),
            screen: json!("open https://github.com/acme/demo/pull/1221 or https://logs.dev/x"),
            ..Default::default()
        },
    );
    assert_eq!(ids(&items), ["pr", "repo", "port-3000", "screen-0", "edit"]);
    let row = items.iter().find(|i| i["id"] == "screen-0").unwrap();
    assert_eq!(json!([row["title"], row["subtitle"], row["detail"]]), json!(["logs.dev/x", "https://logs.dev/x", "on screen"]));
}

#[test]
fn link_items_outside_a_repo_only_dev_servers_and_on_screen_urls() {
    let items = links(
        &outside(),
        LinkOpts {
            ports: json!([{ "ports": [{ "port": 8080, "protocol": "tcp", "address": "::" }], "processes": [] }]),
            screen: json!("https://a.dev"),
            ..Default::default()
        },
    );
    assert_eq!(ids(&items), ["port-8080", "screen-0"]);
}

#[test]
fn port_items_claude_codes_own_listener_isnt_a_dev_server() {
    let claude = json!({ "status": "ok", "ports": [{ "port": 63820, "address": "127.0.0.1", "protocol": "tcp", "first_seen_at": "2026-12-10T07:59:35Z", "pid": 16450 }],
        "processes": [{ "pid": 16450, "user_id": 502, "user": "me", "name": "2.1.341", "path": "/Users/me/.local/share/claude/versions/2.1.341",
            "invoked_path": "/Users/me/.local/bin/claude", "argv0": "claude", "cwd": "/Users/me/Dev/web/.worktrees/KITE-44" }] });
    let vite = json!({ "status": "ok", "ports": [{ "port": 5173, "address": "::1", "protocol": "tcp", "pid": 10 }],
        "processes": [{ "pid": 10, "name": "node", "argv0": "node", "script": "/r/node_modules/vite/bin/vite.js" }] });
    let other = json!({ "status": "ok", "ports": [{ "port": 61327, "address": "127.0.0.1", "protocol": "tcp", "pid": 11 }], "processes": [{ "pid": 11, "name": "node", "argv0": "node" }] });
    let titles: Vec<Value> = port_items(&json!([claude, vite, other]), &[], &[]).iter().map(|i| i["title"].clone()).collect();
    assert_eq!(titles, vec![json!("http://localhost:5173")], "agents and ephemeral ports left out");
}

#[test]
fn on_screen_urls_titled_by_kind_url_as_subtitle_api_endpoints_left_out() {
    let screen = [
        "https://github.com/acme/web/actions/runs/61358984636/job/802780472342",
        "https://github.com/acme/web/pull/916#pullrequestreview-1000000001",
        "Post \"https://api.github.com/graphql\": dial tcp 20.205.243.168:443: connect: operation timed out",
        "https://github.com/acme/rex/releases/tag/v0.9.1",
        "https://example.dev/docs/start?x=1",
    ]
    .join("\n");
    let rows: Vec<Value> =
        links(&outside(), LinkOpts { screen: json!(screen), ..Default::default() }).iter().map(|r| json!([r["title"], r["subtitle"], r["detail"]])).collect();
    assert_eq!(
        rows,
        vec![
            json!(["example.dev/docs/start", "https://example.dev/docs/start?x=1", "on screen"]),
            json!(["release v0.9.1", "https://github.com/acme/rex/releases/tag/v0.9.1", "on screen"]),
            json!(["PR #916 review", "https://github.com/acme/web/pull/916#pullrequestreview-1000000001", "on screen"]),
            json!(["Actions job 802780472342", "https://github.com/acme/web/actions/runs/61358984636/job/802780472342", "on screen"]),
        ]
    );
    assert_eq!(url_title("https://github.com/acme/web/pull/5"), "PR #5");
    assert_eq!(url_title("https://github.com/acme/web/issues/9#issuecomment-1"), "issue #9 comment");
    assert_eq!(url_title("https://linear.app/acme/issue/KITE-44/slice-1"), "KITE-44");
}

fn is_running_detail(s: &str) -> bool {
    // ^CI \d+/\d+ running · no review yet · → slice-4-payment-step$
    let Some(rest) = s.strip_prefix("CI ") else { return false };
    let Some((counts, tail)) = rest.split_once(' ') else { return false };
    let Some((a, b)) = counts.split_once('/') else { return false };
    !a.is_empty() && !b.is_empty() && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit()) && tail == "running · no review yet · → slice-4-payment-step"
}

#[test]
fn the_pr_rows_status_is_in_its_detail_ci_review_and_the_base_when_stacked() {
    let head = "feature/checkout-redesign-cart-and-payment-slice-1-cart-summary-card";
    let p = pr(
        json!({ "number": 962, "title": "feat(settings): cart summary card (KITE-44)", "statusCheckRollup": running_rollup(), "decision": "REVIEW_REQUIRED",
        "base": "feature/checkout-redesign-cart-and-payment-slice-4-payment-step" }),
    );
    assert!(is_running_detail(&pr_status(Some(&p), head)), "{}", pr_status(Some(&p), head));
    let mut fifteen = vec![bad("a")];
    fifteen.extend((0..14).map(|i| ok(&format!("p{i}"))));
    assert_eq!(pr_status(Some(&pr(json!({ "isDraft": true, "statusCheckRollup": fifteen, "base": "master" }))), ""), "draft · CI 1/15 failing");
    assert_eq!(pr_status(Some(&pr(json!({ "statusCheckRollup": green(), "decision": "APPROVED", "base": "master" }))), ""), "CI passing · approved");
    assert_eq!(short_base("flight/checkout-redesign-cart-and-payment", head), "flight/checkout-redesign-cart-and-payment");
    let items = links(&st(json!({ "branch": head, "pr": p })), LinkOpts::default());
    let row = items.iter().find(|i| i["id"] == "pr").unwrap();
    assert_eq!(row["subtitle"], "Pull request");
    assert_eq!(row["detail"], json!(pr_status(Some(&p), head)));
}

#[test]
fn links_issue_project_row_linear_not_looked_up_yet_failing_ci_not_a_server_icon() {
    let s = st(json!({ "linear": { "id": "KITE-44", "title": "Card", "state": "In Review", "url": "https://linear.app/a/issue/KITE-44",
        "project": "Checkout redesign: cart & payment", "projectUrl": "https://linear.app/a/project/kite-1", "projectState": "In Development", "projectProgress": 0.24 },
        "pr": pr(json!({ "statusCheckRollup": [bad("x")] })) }));
    let by = by_id(links(&s, LinkOpts::default()));
    assert_eq!(json!([by["linear"]["subtitle"], by["linear"]["detail"]]), json!(["Linear issue", "In Review"]));
    assert_eq!(
        json!([by["project"]["title"], by["project"]["subtitle"], by["project"]["detail"], by["project"]["url"]]),
        json!(["Checkout redesign: cart & payment", "Linear project", "In Development · 24%", "https://linear.app/a/project/kite-1"])
    );
    assert_ne!(by["ci"]["icon"], "server");
    let bare = by_id(links(&st(json!({ "linear": { "id": "KITE-44", "url": "u" } })), LinkOpts::default()));
    assert_eq!(bare["linear"]["detail"], "looking up…");
    let no_key = by_id(links(&st(json!({ "linear": { "id": "KITE-44", "url": "u" }, "noKey": true })), LinkOpts::default()));
    assert_eq!(no_key["linear"]["detail"], "no Linear API key (see README)");
}

#[test]
fn links_from_another_device_no_open_folder_in_the_editor() {
    assert!(!links(&st(json!({})), LinkOpts { remote: true, ..Default::default() }).iter().any(|i| i["id"] == "edit"));
    assert!(links(&st(json!({})), LinkOpts::default()).iter().any(|i| i["id"] == "edit"));
}

#[test]
fn label_text_done_short_duplicate_closed_then_clean_up() {
    let dune = json!({ "id": "DUNE-360", "state": "Accepted", "type": "completed" });
    assert_eq!(label(st(json!({ "name": "DUNE-360", "linear": dune }))), "DUNE-360 · done · clean up");
    assert_eq!(
        label(st(json!({ "name": "MOSS-444", "linear": { "id": "MOSS-444", "state": "Duplicate", "type": "duplicate" } }))),
        "MOSS-444 · Duplicate · clean up"
    );
    assert_eq!(label(st(json!({ "name": "http-client-bump", "pr": pr(json!({ "number": 959, "state": "CLOSED" })) }))), "http-client-bump · closed · clean up");
    // A merged PR: no Linear state beside it, and changes left mean no clean up yet.
    assert_eq!(
        label(st(
            json!({ "name": "KITE-47", "pr": pr(json!({ "number": 961, "state": "MERGED" })), "linear": { "id": "KITE-47", "state": "In Review", "type": "started" },
            "git": { "ahead": 0, "behind": 0, "dirty": 2 } })
        )),
        "KITE-47 · merged · ±2"
    );
    assert_eq!(label(st(json!({ "name": "DUNE-360", "linear": dune, "git": { "ahead": 1, "behind": 0, "dirty": 0 } }))), "DUNE-360 · done · ↑1");
    // Next to an open PR, a done issue still shows, in the same words.
    assert_eq!(label(st(json!({ "pr": pr(json!({ "statusCheckRollup": green() })), "linear": dune }))), "MOSS-438 · #1221 ✓ · done");
    // A main checkout is never cleaned up.
    assert_eq!(label(st(json!({ "linked": false, "name": "x", "linear": dune }))), "x · done");
}

#[test]
fn assemble_a_long_flight_worktree_goes_by_its_projects_words() {
    let set = settings(&["acme"]);
    let g = |folder: &str, branch: &str| GitFacts {
        origin: Some("git@github.com:acme/storefront.git".into()),
        ..facts(&format!("/w/.worktrees/{folder}"), "/w/.git", true, branch)
    };
    let name = |folder: &str, branch: &str| assemble("/p", &g(folder, branch), &json!({}), &set, false, 1).0["name"].as_str().unwrap().to_string();
    assert_eq!(name("checkout-redesign-cart-and-payment", "flight/checkout-redesign-cart-and-payment"), "flight · checkout redesign");
    assert_eq!(name("loyalty-points-and-rewards-improvements", "flight/loyalty-points-rewards-improvements"), "flight · loyalty points");
    // A short folder stays as it is; a long one without a project drops filler words before it's clipped.
    assert_eq!(name("checkout", "flight/checkout-redesign-cart-and-payment"), "checkout");
    assert_eq!(name("fix-the-login-of-the-app-for-ios", "fix-the-login-of-the-app-for-ios"), "fix-login-app-ios");
    let s = assemble("/p", &g("checkout-redesign-cart-and-payment", "flight/checkout-redesign-cart-and-payment"), &json!({}), &set, false, 1).0;
    // The state before the project's words: the iPhone shows a tab's label
    // only to about 28 characters ("flight · checkout redesign · #9…" lost it).
    assert_eq!(
        label(merge(&s, &json!({ "pr": pr(json!({ "number": 849, "isDraft": true, "statusCheckRollup": [bad("x")] })) }))),
        "flight · #849 draft ✕ 1/1 · checkout redesign"
    );
    assert_eq!(label(merge(&s, &json!({ "git": { "ahead": 1, "behind": 0, "dirty": 2 } }))), "flight · checkout redesign · ↑1 ±2", "no state: as before");
    // Labels in either order are ours to replace.
    let n = s["name"].as_str().unwrap();
    for l in ["flight · checkout redesign · #849 draft ✕ 1/15", "flight · #849 draft ✕ 1/15 · checkout redesign"] {
        assert!(owned_label(Some(l), &owner(n, &[])), "{l}");
    }
    assert!(!owned_label(Some("flight · my notes"), &owner(n, &[])), "a name you typed");
    // The label it had before is still ours to replace.
    let tabs = vec![json!({ "session_id": "s", "window_id": "w", "label": "checkout-redesi… · #849 draft ✕ 1/15", "cwd": "/p" })];
    assert_eq!(plan_labels(&tabs, &[Some(s.clone())], &json!({}), &[]).len(), 1);
}

// Real captures (quick-links/test/data): a vite 8 with https on a throwaway
// Rex server; the master tab's `gh pr checks 962`.
fn vite() -> Value {
    serde_json::from_str(&data("ports-vite-https.json")).unwrap()
}
fn claude() -> Value {
    serde_json::from_str(&data("ports-claude.json")).unwrap()
}

#[test]
fn a_dev_servers_row_takes_the_url_its_screen_shows_for_its_port() {
    let items = links(&outside(), LinkOpts { ports: json!([vite(), claude()]), screen: json!(data("screen-vite-https.txt")), ..Default::default() });
    let got: Vec<Value> = items.iter().map(|i| json!([i["title"], i["subtitle"], i["detail"], i["url"]])).collect();
    assert_eq!(
        got,
        vec![json!(["https://localhost:18080", "Dev server", "vite", "https://localhost:18080"])],
        "the on-screen Local/Network lines aren't rows of their own"
    );
    // storefront prints its own host; that's the one to open.
    let mut v = vite();
    v["ports"] = json!([merge(&v["ports"][0], &json!({ "port": 8080 }))]);
    let rio = links(
        &outside(),
        LinkOpts {
            ports: json!([v]),
            screen: json!("The server is up at https://local.storefront.test:8080/\nexport RECORD_BASE_URL='https://local.storefront.test:8080'; rm -rf x"),
            ..Default::default()
        },
    );
    let got: Vec<Value> = rio.iter().map(|i| json!([i["title"], i["url"]])).collect();
    assert_eq!(got, vec![json!(["https://local.storefront.test:8080", "https://local.storefront.test:8080"])]);
    // A page on it is still its own row.
    let page = links(
        &outside(),
        LinkOpts { ports: json!([vite()]), screen: json!("https://localhost:18080/\nsee https://localhost:18080/inbox/12"), ..Default::default() },
    );
    let titles: Vec<Value> = page.iter().map(|i| i["title"].clone()).collect();
    assert_eq!(titles, vec![json!("https://localhost:18080"), json!("localhost:18080/inbox/12")]);
}

#[test]
fn a_dev_server_not_on_screen_https_when_its_port_answers_tls_else_http() {
    let https = links(&outside(), LinkOpts { ports: json!([vite()]), screen: json!(""), tls_ports: vec![18080], ..Default::default() });
    assert_eq!(https.iter().map(|i| i["url"].clone()).collect::<Vec<_>>(), vec![json!("https://localhost:18080")]);
    let http = links(&outside(), LinkOpts { ports: json!([vite()]), screen: json!(""), ..Default::default() });
    assert_eq!(http.iter().map(|i| i["url"].clone()).collect::<Vec<_>>(), vec![json!("http://localhost:18080")]);
}

#[test]
fn on_screen_urls_clipped_ones_left_out_an_actions_runs_jobs_one_row_eight_at_most() {
    let rows = links(&outside(), LinkOpts { screen: json!(data("screen-gh-pr-checks.txt")), ..Default::default() });
    let got: Vec<Value> = rows.iter().map(|r| json!([r["title"], r["url"]])).collect();
    assert_eq!(
        got,
        vec![
            json!(["Actions job 802780469993", "https://github.com/acme/storefront/actions/runs/61358984073/job/802780469993"]),
            json!(["Actions job 802780472122", "https://github.com/acme/storefront/actions/runs/61358984550/job/802780472122"]),
            json!(["Actions job 802780452109", "https://github.com/acme/storefront/actions/runs/61358978442/job/802780452109"]),
            json!(["Actions run 61358984061 · 4 jobs", "https://github.com/acme/storefront/actions/runs/61358984061"]),
            json!(["deps.example.dev", "https://deps.example.dev"]),
            json!([
                "deps.example.dev/dashboard/org/acme/sbom/1f2e3d4c-5b6a-4789-a012-3456…",
                "https://deps.example.dev/dashboard/org/acme/sbom/1f2e3d4c-5b6a-4789-a012-3456789abcde"
            ]),
            json!(["Actions job 802780472342", "https://github.com/acme/storefront/actions/runs/61358984636/job/802780472342"]),
        ]
    );
    // Claude's TUI cuts long lines with "…": such a URL would open a broken page.
    let clipped = links(
        &outside(),
        LinkOpts { screen: json!("  ⎿  export X='https://local.storefront.test:…\nrm -rf '/private/tmp/claude-502/s/22…"), ..Default::default() },
    );
    assert!(clipped.is_empty());
    let many = (0..12).map(|i| format!("https://example.dev/page/{i}")).collect::<Vec<_>>().join("\n");
    assert_eq!(links(&outside(), LinkOpts { screen: json!(many), ..Default::default() }).len(), 8);
}

#[test]
fn the_pr_rows_review_words_when_theres_no_review_decision() {
    let real: Value = serde_json::from_str::<Value>(&data("reviews-962-849.json")).unwrap()["data"]["repository"].clone();
    let p962 = pack_pr(&merge(
        &json!({ "number": 962, "state": "OPEN", "baseRefName": "flight/checkout-redesign-cart-and-payment", "statusCheckRollup": green() }),
        &real["a"],
    ));
    assert_eq!(
        json!([p962["requested"], p962["reviews"]]),
        json!([1, [{ "state": "COMMENTED", "by": "chatgpt-codex-connector" }]]),
        "a dismissed review is no review"
    );
    let head = "feature/checkout-redesign-cart-and-payment-slice-1-cart-summary-card";
    assert_eq!(pr_status(Some(&p962), head), "CI passing · 1 review requested · → flight/checkout-redesign-cart-and-payment");
    // #849: a draft, REVIEW_REQUIRED, nothing asked yet.
    let p849 = pack_pr(&merge(&json!({ "number": 849, "state": "OPEN", "isDraft": true, "baseRefName": "master", "statusCheckRollup": green() }), &real["b"]));
    assert_eq!(pr_status(Some(&p849), ""), "draft · CI passing");
    let words = |reviews: Value, requested: i64| {
        pr_status(Some(&merge(&pr(json!({ "statusCheckRollup": green(), "base": "master" })), &json!({ "reviews": reviews, "requested": requested }))), "")
    };
    assert_eq!(words(json!([{ "state": "COMMENTED", "by": "x" }]), 0), "CI passing · commented by @x");
    assert_eq!(words(json!([{ "state": "COMMENTED", "by": "x" }, { "state": "APPROVED", "by": "y" }]), 0), "CI passing · approved by @y");
    assert_eq!(words(json!([{ "state": "CHANGES_REQUESTED", "by": "z" }, { "state": "APPROVED", "by": "y" }]), 0), "CI passing · changes requested by @z");
    assert_eq!(words(json!([]), 2), "CI passing · 2 reviews requested");
    // The `gh pr view --json` shape (latestReviews, reviewRequests as lists) packs the same.
    let viewed = pack_pr(
        &json!({ "number": 1, "state": "OPEN", "latestReviews": [{ "state": "APPROVED", "author": { "login": "y" } }], "reviewRequests": [{ "login": "a" }, { "slug": "t" }] }),
    );
    assert_eq!(json!([viewed["requested"], viewed["reviews"]]), json!([2, [{ "state": "APPROVED", "by": "y" }]]));
}

#[test]
fn links_from_another_device_ci_failing_opens_the_prs_checks_page() {
    let s = st(json!({ "pr": pr(json!({ "statusCheckRollup": [bad("test")] })) }));
    let phone = by_id(links(&s, LinkOpts { remote: true, ..Default::default() }))["ci"].clone();
    assert_eq!(json!([phone["title"], phone["url"]]), json!(["CI failing → checks", "https://github.com/acme/demo/pull/1221/checks"]));
    let mac = by_id(links(&s, LinkOpts::default()))["ci"].clone();
    assert_eq!(
        json!([mac["title"], mac["url"]]),
        json!(["CI failing → run", "https://github.com/acme/demo/actions/runs/14/job/2"]),
        "the Mac keeps the job's log"
    );
}

#[test]
fn the_repo_row_opens_the_branch_once_its_pushed() {
    let url = |over: Value| by_id(links(&st(over), LinkOpts::default()))["repo"]["url"].clone();
    assert_eq!(
        url(json!({ "branch": "feat/MOSS-438-card", "git": { "ahead": 0, "behind": 0, "dirty": 0, "upstream": true } })),
        "https://github.com/acme/demo/tree/feat/MOSS-438-card"
    );
    assert_eq!(
        url(json!({ "branch": "MOSS-438", "git": { "ahead": 1, "behind": 0, "dirty": 0, "upstream": false } })),
        "https://github.com/acme/demo",
        "not pushed: the repo"
    );
    assert_eq!(url(json!({ "branch": "master", "git": { "upstream": true } })), "https://github.com/acme/demo", "a base branch: the repo");
}

#[test]
fn links_from_another_device_short_details_titles_in_the_subtitle() {
    let s = st(json!({ "pr": pr(json!({ "isDraft": true, "title": "Checkout redesign: summary card", "statusCheckRollup": [bad("test"), ok("lint")] })),
        "linear": { "id": "MOSS-438", "title": "Cart summary card", "state": "In Review", "url": "https://linear.app/a/issue/MOSS-438" },
        "branch": "feat/MOSS-438-cart-summary-card" }));
    let by = by_id(links(&s, LinkOpts { remote: true, ..Default::default() }));
    assert_eq!(json!([by["pr"]["title"], by["pr"]["subtitle"], by["pr"]["detail"]]), json!(["PR #1221", "Checkout redesign: summary card", "draft ✕ 1/2"]));
    assert_eq!(json!([by["linear"]["title"], by["linear"]["subtitle"], by["linear"]["detail"]]), json!(["MOSS-438", "Cart summary card", "In Review"]));
    assert_eq!(by["repo"]["subtitle"], "feat/MOSS-438-cart-summary-card");
    assert!(by["repo"].get("detail").is_none());
    let mac = by_id(links(&s, LinkOpts::default()));
    assert_eq!(json!([mac["pr"]["title"], mac["pr"]["subtitle"]]), json!(["#1221 Checkout redesign: summary card", "Pull request"]), "the Mac as before");
}

#[test]
fn rows_that_change_a_tab_name_it_rerun() {
    let s = st(json!({ "pr": pr(json!({ "statusCheckRollup": [bad("test"), bad("lint")] })) }));
    let by = by_id(links(&s, LinkOpts { tab: Some("MOSS-438 · #1221 ✕ 2/2"), ..Default::default() }));
    assert_eq!(json!([by["rerun"]["title"], by["rerun"]["subtitle"]]), json!(["Re-run #1221's failed checks", "in MOSS-438 · #1221 ✕ 2/2 · test, lint"]));
    let long = by_id(links(&s, LinkOpts { tab: Some("flight · checkout redesign · #904 draft ◌ 6/14"), ..Default::default() }));
    assert_eq!(long["rerun"]["subtitle"], "in flight · checkout redesign… · test, lint");
    assert_eq!(by_id(links(&s, LinkOpts::default()))["rerun"]["subtitle"], "in this tab · test, lint", "tab unknown");
}

#[test]
fn screen_urls_a_url_claude_code_wrapped_onto_the_next_lines_is_one_url() {
    assert_eq!(
        screen_urls(&data("screen-claude-wrapped.txt")),
        [
            "https://storefront-preview.example.dev/checkout/summary?session=7f3a9c2e41b8&step=payment&debug=1",
            "https://github.com/acme/storefront/pull/915#pullrequestreview-3141592653",
            "https://github.com/user-attachments/assets/7c3e5a10-2f4b-4d8e-9a61-0b5c2d7e8f93",
        ]
    );
}

#[test]
fn screen_urls_nothing_joined_that_isnt_a_urls_rest() {
    // Not the longest line around: the URL ended there.
    let short = [
        "  The checks for #912 are at a page that lists them all:",
        "  https://github.com/acme/storefront/pull/912",
        "    3/4 passed so far, the rest are queued.",
    ]
    .join("\n");
    assert_eq!(screen_urls(&short), ["https://github.com/acme/storefront/pull/912"]);
    // A full line, but the next one starts with words or a list item.
    let words = ["  - Logs: https://logs.example.dev/run/7", "    committed with the rest of it, as asked", "  - 2. then https://example.dev/a"].join("\n");
    assert_eq!(screen_urls(&words), ["https://example.dev/a", "https://logs.example.dev/run/7"]);
    let item = ["  Preview at https://pr-912.storefront.example.dev/cart", "  - KITE-44 is next"].join("\n");
    assert_eq!(screen_urls(&item), ["https://pr-912.storefront.example.dev/cart"]);
    // gh pr checks: URLs at the ends of long lines, names on the next ones.
    let gh = screen_urls(&data("screen-gh-pr-checks.txt"));
    let job_end = |u: &str| u.rsplit_once("/job/").is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    assert!(gh.iter().all(|u| job_end(u) || u.contains("deps.example.dev")), "{}", gh.join("\n"));
}

// From shared/test/ci.test.mjs: a check re-running (completedAt 0001-01-01)
// is the latest run, not its finished one from before.
#[test]
fn a_rerunning_check_is_pending_and_its_pr_looked_up_again_sooner() {
    let rollup = running_rollup();
    let f = check_facts(&rollup);
    assert_eq!((f.pending, f.failed.len()), (1, 0));
    let p = json!({ "number": 962, "state": "OPEN", "isDraft": false, "statusCheckRollup": rollup });
    let w = pr_words(Some(&p), true);
    let rest = w.strip_prefix("#962 ◌ ").unwrap_or("");
    assert!(rest.split_once('/').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && a.bytes().chain(b.bytes()).all(|c| c.is_ascii_digit())), "{w}");
    assert_eq!(pr_ttl(Some(&p)), 30_000, "running CI is looked up again sooner");
}

// ---- Opening a link for the app that asked (shared/test/open.test.mjs) ----

mod open {
    use std::sync::{Mutex, MutexGuard};

    use rexmods::open::{at_of, client_of, copy_to_terminal, open_for, At, Client, Opened};
    use serde_json::json;

    static ENV: Mutex<()> = Mutex::new(());
    // Real: rex client ls --json (the Mac app; the iPhone with the fields it showed), and a block's process reply.
    const MAC: &str = "client:01a25ef6-ca09-7e8e-a6d4-d4d0194ccc0e";
    const PHONE: &str = "client:01a25f10-77c1-7e2b-9a51-3f0e6ba6b62c";
    const URL: &str = "https://github.com/acme/storefront/pull/962";

    struct Env {
        d: String,
        saved: Vec<(&'static str, Option<String>)>,
        _g: MutexGuard<'static, ()>,
    }

    impl Drop for Env {
        fn drop(&mut self) {
            for (k, v) in &self.saved {
                match v {
                    Some(v) => std::env::set_var(k, v),
                    None => std::env::remove_var(k),
                }
            }
            let _ = std::fs::remove_dir_all(&self.d);
        }
    }

    impl Env {
        fn new() -> Env {
            let g = ENV.lock().unwrap_or_else(|e| e.into_inner());
            static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let d = std::env::temp_dir().canonicalize().unwrap().join(format!("ql-open-{}-{n}", std::process::id())).to_string_lossy().into_owned();
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(format!("{d}/bin")).unwrap();
            std::fs::create_dir_all(format!("{d}/dev")).unwrap();
            let data = format!("{}/shared/test/data", env!("CARGO_MANIFEST_DIR"));
            std::fs::copy(format!("{data}/clients.json"), format!("{d}/clients.json")).unwrap();
            std::fs::copy(format!("{data}/process-less.json"), format!("{d}/process.json")).unwrap();
            let mut e = Env { d: d.clone(), saved: vec![], _g: g };
            for k in [
                "PATH",
                "REX_BIN",
                "REX_BIN_DIR",
                "REX_MODS_DEV",
                "REX_BLOCK",
                "REX_SESSION",
                "WT_DEADLINE",
                "REX_MODS_HOME",
                "REX_MODS_CACHE",
                "REX_MODS_STATE",
            ] {
                e.saved.push((k, std::env::var(k).ok()));
            }
            for (k, sub) in [("REX_MODS_HOME", "home"), ("REX_MODS_CACHE", "cache"), ("REX_MODS_STATE", "state")] {
                std::env::set_var(k, format!("{d}/{sub}"));
            }
            std::env::set_var("PATH", format!("{d}/bin:/usr/bin:/bin"));
            std::env::set_var("REX_BIN", format!("{d}/bin/rex"));
            std::env::set_var("REX_MODS_DEV", format!("{d}/dev")); // where ttys012 is
            for k in ["REX_BIN_DIR", "REX_BLOCK", "REX_SESSION", "WT_DEADLINE"] {
                std::env::remove_var(k); // not the terminal these tests run in
            }
            e.logger("open", "");
            e.logger("ps", "echo ttys012; "); // ps -o tty= -p <pid>
            e
        }
        fn fake(&self, name: &str, script: &str) {
            use std::os::unix::fs::PermissionsExt;
            let p = format!("{}/bin/{name}", self.d);
            std::fs::write(&p, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        fn logger(&self, name: &str, out: &str) {
            let d = &self.d;
            self.fake(name, &format!("printf '%s|' \"$@\" >> \"{d}/{name}.log\"; echo >> \"{d}/{name}.log\"; {out}exit 0"));
        }
        /// rex: client ls answers from the fixture (or fails); block call process too; open exits `opens`.
        fn rex(&self, clients: bool, opens: i32) {
            let d = &self.d;
            let ls = if clients { format!("cat \"{d}/clients.json\"; exit 0") } else { "echo 'connection refused' >&2; exit 1".into() };
            let refuse = if opens != 0 { "echo 'client refused to open the URL' >&2; " } else { "" };
            self.fake(
                "rex",
                &format!(
                    "case \"$*\" in\n  \"client ls --json\") {ls};;\n  *\"block call\"*process) cat \"{d}/process.json\"; exit 0;;\nesac\nprintf '%s|' \"$@\" >> \"{d}/rex.log\"; echo >> \"{d}/rex.log\"\necho \"${{REX_BLOCK:-}}\" >> \"{d}/rex-block.log\"\n{refuse}exit {opens}"
                ),
            );
        }
        fn log(&self, name: &str) -> Vec<String> {
            std::fs::read_to_string(format!("{}/{name}.log", self.d)).map(|t| t.trim().split('\n').map(String::from).collect()).unwrap_or_default()
        }
        fn copied(&self) -> Option<String> {
            std::fs::read_to_string(format!("{}/dev/ttys012", self.d)).ok()
        }
    }

    fn at() -> At {
        at_of(Some("session:01a25e51-9b68-731c-ba16-deb9bcecfa6f"), Some("block:01a25e51-9b6c-7f40-b0c4-1a6d2d1e9f3e")).unwrap()
    }
    fn copied(device: Option<&str>) -> Opened {
        Opened { how: "copied", device: device.map(String::from), why: Some(json!("client refused to open the URL")) }
    }
    fn how(h: &'static str) -> Opened {
        Opened { how: h, device: None, why: None }
    }

    #[test]
    fn client_of_where_the_client_is_and_what_its_called() {
        let e = Env::new();
        e.rex(true, 0);
        assert_eq!(client_of(Some(MAC)), Client { remote: Some(false), name: Some("Alex’s MacBook Pro".into()) });
        assert_eq!(client_of(Some(PHONE)), Client { remote: Some(true), name: Some("Alex’s iPhone".into()) });
        assert_eq!(client_of(Some("client:gone")), Client { remote: None, name: None }, "not listed: unknown");
        assert_eq!(client_of(None), Client { remote: Some(false), name: None }, "a script: this Mac");
        e.rex(false, 0);
        assert_eq!(client_of(Some(PHONE)), Client { remote: None, name: None }, "no answer: unknown");
    }

    #[test]
    fn the_mac_macos_open_never_rex_open_or_the_clipboard() {
        let e = Env::new();
        e.rex(true, 0);
        assert_eq!(open_for(URL, Some(MAC), None, Some(&at())).unwrap(), how("default"));
        assert_eq!(e.log("open"), [format!("{URL}|")]);
        assert!(e.log("rex").is_empty());
        assert_eq!(e.copied(), None);
    }

    #[test]
    fn the_phone_rex_open_and_when_it_refuses_the_link_goes_on_its_clipboard() {
        let e = Env::new();
        e.rex(true, 0);
        assert_eq!(open_for(URL, Some(PHONE), None, Some(&at())).unwrap(), how("rex"));
        assert_eq!(e.log("rex"), [format!("-C|{PHONE}|open|{URL}|")]);
        e.rex(true, 1);
        assert_eq!(open_for(URL, Some(PHONE), None, Some(&at())).unwrap(), copied(Some("Alex’s iPhone")));
        assert_eq!(e.copied(), Some(format!("\x1b]52;c;{}\x07", rexmods::util::base64(URL.as_bytes()))));
        assert!(e.log("open").is_empty(), "never on the Mac");
        assert_eq!(e.log("ps"), ["-o|tty=|-p|3447|"], "the foreground program's tty (real process reply: less)");
    }

    #[test]
    fn a_client_lookup_that_fails_never_opens_on_the_mac() {
        let e = Env::new();
        e.rex(false, 0);
        assert_eq!(open_for(URL, Some(PHONE), None, Some(&at())).unwrap(), how("rex"));
        assert!(e.log("open").is_empty());
        e.rex(false, 1);
        assert_eq!(open_for(URL, Some(PHONE), None, Some(&at())).unwrap(), copied(None));
        assert!(e.log("open").is_empty());
        assert!(e.copied().is_some());
    }

    #[test]
    fn nowhere_to_copy_to_the_refusal_is_the_error() {
        let e = Env::new();
        e.rex(true, 1);
        let m = open_for(URL, Some(PHONE), None, None).unwrap_err().message;
        assert!(m.starts_with("Couldn't open ") && m.contains("client refused"), "{m}");
        let m = open_for("/tmp/a.md", Some(PHONE), None, Some(&at())).unwrap_err().message;
        assert!(m.starts_with("Couldn't open a.md"), "{m}");
        assert_eq!(e.copied(), None);
    }

    #[test]
    fn copy_to_terminal_no_tty_for_the_terminal_is_an_error() {
        let e = Env::new();
        e.rex(true, 0);
        e.logger("ps", "echo '??'; ");
        assert!(copy_to_terminal(&at(), "x").unwrap_err().message.contains("no terminal to copy through"));
    }

    // The iPhone downloads a file through a terminal: rex open finds it from REX_BLOCK.
    #[test]
    fn rex_open_runs_in_the_asking_terminal_for_files_and_urls_alike() {
        let e = Env::new();
        e.rex(true, 0);
        open_for("/tmp/plan.md", Some(PHONE), None, Some(&at())).unwrap();
        open_for(URL, Some(PHONE), None, Some(&at())).unwrap();
        assert_eq!(e.log("rex"), [format!("-C|{PHONE}|open|/tmp/plan.md|"), format!("-C|{PHONE}|open|{URL}|")]);
        let b = at().block;
        assert_eq!(e.log("rex-block"), [b.clone(), b]);
    }

    // A lookup that fails (gh down, a rate limit, an answer with errors and no
    // data) keeps the last good PR: the store only takes real answers.
    #[test]
    fn a_failed_pr_lookup_keeps_the_last_good_value() {
        let e = Env::new();
        let key = "acme/storefront#MOSS-438";
        let good = json!({ "number": 12, "state": "OPEN" });
        rexmods::store::save_answers(&serde_json::Map::from_iter([("prs".to_string(), json!({ key: good }))]), &serde_json::Map::new(), Some(1));
        let jobs = [json!({ "kind": "pr", "key": key, "repo": "acme/storefront", "branch": "MOSS-438" })];
        let kept = || rexmods::store::read_store()["prs"][key]["value"].clone();
        for (why, gh) in [
            ("gh fails", "echo 'API rate limit exceeded' >&2; exit 1"),
            ("errors, no data", "echo '{\"data\":null,\"errors\":[{\"type\":\"RATE_LIMITED\"}]}'"),
            ("the field failed", "echo '{\"data\":{\"repository\":{\"b0\":null}},\"errors\":[{\"path\":[\"repository\",\"b0\"]}]}'"),
        ] {
            e.fake("gh", gh);
            crate::lookup::refresh(&jobs);
            assert_eq!(kept(), good, "{why}");
        }
        // A real answer (no PR on the branch any more) does replace it.
        e.fake("gh", "echo '{\"data\":{\"repository\":{\"b0\":{\"nodes\":[]}}}}'");
        crate::lookup::refresh(&jobs);
        assert_eq!(kept(), serde_json::Value::Null);
    }
}

// ---- the label dot

fn pr_state(state: &str, decision: Value, conclusion: &str, head: &str) -> Value {
    st(json!({ "pr": { "number": 912, "state": state, "head": head, "decision": decision, "isDraft": false,
        "statusCheckRollup": [{ "__typename": "CheckRun", "name": "lint", "status": "COMPLETED", "conclusion": conclusion }] } }))
}
fn tab(label: &str) -> Value {
    json!({ "session_id": "s", "window_id": "window:aaaa-00000001", "label": label })
}
const WID: &str = "window:aaaa-00000001";

#[test]
fn what_wants_you_is_failing_changes_requested_ready_or_merged_once_per_head() {
    use crate::labels::state_key;
    assert_eq!(state_key(&pr_state("OPEN", json!(null), "FAILURE", "aaa")), ("failing", "failing:aaa".into()));
    assert_eq!(state_key(&pr_state("OPEN", json!("CHANGES_REQUESTED"), "SUCCESS", "bbb")), ("review", "review:bbb".into()));
    assert_eq!(state_key(&pr_state("OPEN", json!("APPROVED"), "SUCCESS", "ccc")), ("ready", "ready:ccc".into()));
    assert_eq!(state_key(&pr_state("OPEN", json!("APPROVED"), "FAILURE", "ccc")).0, "failing", "failing comes first");
    assert_eq!(state_key(&pr_state("MERGED", json!(null), "SUCCESS", "ddd")), ("merged", "merged".into()));
    assert_eq!(state_key(&pr_state("OPEN", json!(null), "SUCCESS", "eee")).0, "", "green and waiting for review: nothing");
    assert_eq!(state_key(&st(json!({}))).0, "", "no PR");
}

#[test]
fn a_dot_is_set_on_a_change_never_on_first_sight_and_cleared_where_you_are() {
    use crate::labels::{dot_patches, notify_of};
    let on = notify_of(&json!({}));
    let tabs = vec![tab("MOSS-438")];
    let failing = vec![Some(pr_state("OPEN", json!(null), "FAILURE", "aaa"))];
    let green = vec![Some(pr_state("OPEN", json!(null), "SUCCESS", "bbb"))];
    // First sight (nothing known): the state is recorded, no dot.
    let p = dot_patches(&tabs, &failing, &json!({}), &[], &on);
    assert_eq!(p[WID], json!({ "notified": "failing:aaa", "dot": false }));
    // It was green, now failing: a dot.
    let known = json!({ WID: { "notified": "", "dot": false } });
    assert_eq!(dot_patches(&tabs, &failing, &known, &[], &on)[WID], json!({ "notified": "failing:aaa", "dot": true }));
    // The same state again: nothing to patch (the dot stays as it is).
    let known = json!({ WID: { "notified": "failing:aaa", "dot": true } });
    assert!(dot_patches(&tabs, &failing, &known, &[], &on).is_empty());
    // On the tab: the dot goes, even though nothing changed; and a change there never sets one.
    assert_eq!(dot_patches(&tabs, &failing, &known, &[WID.to_string()], &on)[WID], json!({ "notified": "failing:aaa", "dot": false }));
    let quiet = json!({ WID: { "notified": "", "dot": false } });
    assert_eq!(dot_patches(&tabs, &failing, &quiet, &[WID.to_string()], &on)[WID]["dot"], false);
    // Green again: it was failing, and green isn't an event: the dot stays until you look.
    assert_eq!(dot_patches(&tabs, &green, &known, &[], &on)[WID], json!({ "notified": "", "dot": true }));
    // A new head failing again is a new event.
    let again = vec![Some(pr_state("OPEN", json!(null), "FAILURE", "zzz"))];
    assert_eq!(dot_patches(&tabs, &again, &known, &[], &on)[WID]["notified"], "failing:zzz");
    // Off: no dots, and the ones there are cleared.
    let off = notify_of(&json!({ "notify": false }));
    assert_eq!(dot_patches(&tabs, &failing, &quiet, &[], &off)[WID], json!({ "notified": "failing:aaa", "dot": false }));
    assert_eq!(dot_patches(&tabs, &failing, &known, &[], &off)[WID]["dot"], false);
}

#[test]
fn notify_reads_the_config_and_an_event_can_be_turned_off() {
    use crate::labels::{notify_of, Notify};
    assert_eq!(notify_of(&json!({})), Some(Notify { failing: true, review: true, ready: true, merged: true }));
    assert_eq!(notify_of(&json!({ "notify": false })), None);
    assert_eq!(notify_of(&json!({ "notify": { "label": false } })), None);
    assert_eq!(notify_of(&json!({ "notify": { "events": { "merged": false } } })), Some(Notify { failing: true, review: true, ready: true, merged: false }));
    // A turned-off event sets no dot.
    let on = notify_of(&json!({ "notify": { "events": { "failing": false } } }));
    let known = json!({ WID: { "notified": "", "dot": false } });
    let p = crate::labels::dot_patches(&[tab("MOSS-438")], &[Some(pr_state("OPEN", json!(null), "FAILURE", "aaa"))], &known, &[], &on);
    assert_eq!(p[WID]["dot"], false);
}

#[test]
fn the_dot_leads_the_label_and_a_dotted_label_is_still_ours() {
    let s = st(json!({ "git": { "ahead": 0, "behind": 0, "dirty": 1 } }));
    let known = json!({});
    // Wanted: the dot in front of the usual text.
    let set = plan_labels(&[tab("MOSS-438 · ±1 ")], &[Some(s.clone())], &known, &[WID.to_string()]);
    assert_eq!(set[0]["label"], "● MOSS-438 · ±1");
    // Already there: nothing to set.
    assert!(plan_labels(&[tab("● MOSS-438 · ±1")], &[Some(s.clone())], &known, &[WID.to_string()]).is_empty());
    // The dot is cleared by setting the plain label, since a dotted label is still ours.
    let set = plan_labels(&[tab("● MOSS-438 · ±1")], &[Some(s.clone())], &known, &[]);
    assert_eq!(set[0]["label"], "MOSS-438 · ±1");
    // A name you typed doesn't get a dot.
    assert!(plan_labels(&[tab("my tab")], &[Some(s)], &known, &[WID.to_string()]).is_empty());
}
