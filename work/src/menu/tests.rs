// The fixtures (work/test/fixtures/*.json: a request, what wt, ql and rxo
// answered in the demo world, and the answer) and the menu's rules: the
// top level is categories only; every row keeps the grammar and its
// budget; each (thing, action) has one home; panels open on a real row.
use std::path::PathBuf;

use serde_json::Value;

use super::*;
use crate::rows::{MAC, PHONE};

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("work/test/fixtures")
}

pub fn load(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(dir().join(format!("{name}.json"))).unwrap()).unwrap()
}

pub fn answer_of(f: &Value) -> Value {
    let i = &f["inputs"];
    let repos: Vec<Value> = as_arr(&i["repos"]).to_vec();
    let opt = |k: &str| i.get(k).filter(|v| !v.is_null());
    build(&In {
        req: &f["request"],
        suggest: opt("suggest"),
        links: opt("links"),
        list: opt("list"),
        status: opt("links").and_then(|l| l.get("status")).filter(|v| !v.is_null()),
        repos: &repos,
        next: opt("next"),
        home: s(i, "home").unwrap_or(""),
    })
}

pub const ALL: [&str; 10] =
    ["worktree-mac", "worktree-phone", "green-phone", "nopr-mac", "main-mac", "main-phone", "other-mac", "other-phone", "busy-mac", "busy-phone"];

/// Each fixture's answer, exactly (UPDATE_FIXTURES=1 writes them).
#[test]
fn fixtures() {
    for name in ALL {
        let mut f = load(name);
        let got = answer_of(&f);
        if std::env::var("UPDATE_FIXTURES").is_ok() {
            f["answer"] = got;
            std::fs::write(dir().join(format!("{name}.json")), serde_json::to_string_pretty(&f).unwrap() + "\n").unwrap();
            continue;
        }
        assert_eq!(got, f["answer"], "{name}: the answer changed (UPDATE_FIXTURES=1 cargo test fixtures, then review the diff)");
    }
}

fn titles(a: &Value, view: &str) -> Vec<String> {
    as_arr(&a["views"][view]["rows"]).iter().map(|id| js_string(&a["rows"][js_string(id)]["title"])).collect()
}

fn ids(a: &Value, view: &str) -> Vec<String> {
    as_arr(&a["views"][view]["rows"]).iter().map(js_string).collect()
}

#[test]
fn the_top_level_is_categories_in_a_fixed_order() {
    let a = answer_of(&load("worktree-mac"));
    assert_eq!(titles(&a, "menu"), ["Worktrees…", "Files…", "PR #912…", "Issues…", "Open in Zed", "Links…", "Copy…"]);
    assert_eq!(a["context"], "worktree");
    assert_eq!(a["rows"]["menu:pr"]["detail"], "✕ 2/14");
    assert_eq!(a["views"]["menu"]["placeholder"], "Category, or type to find or ask");
    let ed = &a["rows"][&ids(&a, "menu")[4]];
    assert_eq!(ed["action"]["type"], "edit_folder");
    assert_eq!(titles(&answer_of(&load("main-mac")), "menu"), ["Worktrees…", "Files…", "PRs…", "Issues…", "Open in Zed", "Links…", "Copy…"]);
    let other = answer_of(&load("other-mac"));
    assert_eq!(other["context"], "other");
    assert!(titles(&other, "menu").contains(&"Open in Zed…".to_string()), "{:?}", titles(&other, "menu"));
}

#[test]
fn the_top_level_has_at_most_8_rows_and_no_subtitles() {
    for name in ALL {
        let a = answer_of(&load(name));
        let m = ids(&a, "menu");
        assert!(m.len() <= 8, "{name}: {} rows", m.len());
        for id in &m {
            let r = &a["rows"][id];
            assert!(r.get("subtitle").is_none(), "{name}: {id} has a subtitle");
            assert!(rows::len(&js_string(&r["detail"])) <= rows::TOP_DETAIL, "{name}: {id}");
        }
    }
}

/// Worktrees…'s detail: a count and the worktree state that needs you
/// (failing > dirty); review requests are not a worktree's state.
#[test]
fn the_worktrees_detail_never_counts_review_requests() {
    for name in ALL {
        let a = answer_of(&load(name));
        let d = js_string(&a["rows"]["menu:worktrees"]["detail"]);
        assert!(!d.contains("review"), "{name}: {d}");
    }
    assert_eq!(answer_of(&load("worktree-mac"))["rows"]["menu:worktrees"]["detail"], "5 · 1 dirty");
}

#[test]
fn empty_categories_are_hidden() {
    let mut f = load("main-mac");
    f["inputs"]["list"]["items"] = serde_json::json!([]);
    f["inputs"]["suggest"]["prs"] = serde_json::json!([]);
    let items: Vec<Value> = as_arr(&f["inputs"]["suggest"]["items"])
        .iter()
        .filter(|x| s(x, "kind") == Some("worktree"))
        .map(|x| {
            let mut x = x.clone();
            x["pr"] = Value::Null;
            x
        })
        .collect();
    f["inputs"]["suggest"]["items"] = Value::Array(items);
    // A project alone keeps Issues… (its rows are projects), and says so.
    let mut with_project = f.clone();
    with_project["inputs"]["suggest"]["projects"]["list"] =
        serde_json::json!([project("cart-polish", "Cart polish", 0, Value::Null, "flight/cart-polish", false, 0.1)]);
    let p = answer_of(&with_project);
    assert!(titles(&p, "menu").contains(&"Issues…".to_string()), "{:?}", titles(&p, "menu"));
    assert_eq!(p["rows"]["menu:issues"]["detail"], "1 project");
    f["inputs"]["suggest"]["projects"]["list"] = serde_json::json!([]);
    let a = answer_of(&f);
    let t = titles(&a, "menu");
    assert!(!t.iter().any(|x| x == "PRs…" || x == "Issues…" || x == "Files…"), "{t:?}");
}

#[test]
fn every_title_subtitle_and_detail_is_within_budget() {
    for name in ALL {
        let a = answer_of(&load(name));
        let b = if a["client"]["remote"] == true { PHONE } else { MAC };
        let menu: Vec<String> = ids(&a, "menu");
        for (id, r) in a["rows"].as_object().unwrap() {
            let t = js_string(&r["title"]);
            assert!(rows::len(&t) <= b.title, "{name} {id}: title {t:?}");
            if let Some(sub) = r.get("subtitle") {
                let sub = js_string(sub);
                assert!(rows::len(&sub) <= b.subtitle, "{name} {id}: subtitle {sub:?}");
                assert_ne!(sub, t, "{name} {id}: the subtitle repeats the title");
            }
            if let Some(d) = r.get("detail") {
                let d = js_string(d);
                if !menu.contains(id) {
                    assert!(rows::len(&d) <= b.detail, "{name} {id}: detail {d:?}");
                    assert!(!d.contains(" · "), "{name} {id}: two tokens in {d:?}");
                }
            }
        }
    }
}

#[test]
fn no_titles_start_with_a_verb_nor_carry_md_or_dates() {
    for name in ALL {
        let a = answer_of(&load(name));
        for (id, r) in a["rows"].as_object().unwrap() {
            let t = js_string(&r["title"]);
            if id.starts_with("menu:") || id.starts_with("edit:") || id.starts_with("rerun:") {
                continue;
            }
            for v in ["Open ", "Edit ", "View ", "Go to ", "Start ", "Check out ", "Copy "] {
                assert!(!t.starts_with(v), "{name} {id}: {t}");
            }
            assert!(!t.ends_with(".md"), "{name} {id}: {t}");
        }
    }
}

/// (thing, action): the URL a row opens or copies, the file it opens, the
/// worktree it goes to or creates.
fn home_key(r: &Value) -> Option<String> {
    let a = &r["action"];
    // A project row goes to its flight worktree's tab, which Worktrees… lists
    // too: the one place a thing has two homes, by design (the mockup's B).
    if js_string(&r["icon"]) == "package" {
        return None;
    }
    let ty = js_string(&a["type"]);
    let what = match ty.as_str() {
        "open_url" | "copy_url" => js_string(&a["url"]),
        "open_file" | "view_md" => format!("{}:{}", js_string(&a["path"]), js_string(&a["line"])),
        "wt_open" => js_string(&a["path"]),
        "wt_create" => js_string(&a["choice"]),
        _ => return None,
    };
    Some(format!("{ty} {what}"))
}

#[test]
fn no_thing_and_action_has_two_homes() {
    for name in ALL {
        let a = answer_of(&load(name));
        let mut home: std::collections::HashMap<String, String> = Default::default();
        for (v, view) in a["views"].as_object().unwrap() {
            for id in as_arr(&view["rows"]) {
                let Some(k) = home_key(&a["rows"][js_string(id)]) else { continue };
                if let Some(other) = home.insert(k.clone(), v.clone()) {
                    assert_eq!(&other, v, "{name}: {k} is in {other} and {v}");
                }
            }
        }
    }
}

#[test]
fn panels_open_on_a_real_row_and_the_back_row_is_last() {
    for name in ALL {
        let a = answer_of(&load(name));
        for (v, view) in a["views"].as_object().unwrap() {
            if v == "menu" {
                continue;
            }
            let r = ids(&a, v);
            assert!(r.len() >= 2, "{name}: {v} is empty");
            assert!(!r[0].starts_with("nav:back"), "{name}: {v} opens on the back row");
            let last = &a["rows"][r.last().unwrap()];
            assert_eq!(last["action"]["type"], "back", "{name}: {v}");
            assert_eq!(last["subtitle"], "back · ..");
            assert!(view.get("rows").is_some());
            for id in &r {
                assert!(a["rows"].get(id).is_some(), "{name}: {v} lists {id}, which has no row");
            }
        }
    }
    let a = answer_of(&load("worktree-mac"));
    assert_eq!(a["rows"]["nav:back:worktrees"]["action"]["view"], "worktrees");
}

#[test]
fn pr_panel_starts_with_the_pr_then_runs_rerun_checks_and_other_prs() {
    let a = answer_of(&load("worktree-mac"));
    let t = titles(&a, "pr");
    assert_eq!(&t[..5], ["#912 Card form validation", "lint", "typecheck", "Re-run failed", "Checks"]);
    assert_eq!(a["rows"]["pr:acme/storefront#912"]["action"]["url"], "https://github.com/acme/storefront/pull/912");
    assert!(t[5].starts_with("#920 "), "review requests first: {t:?}");
    let rerun = &a["rows"]["rerun:acme/storefront#912"]["action"];
    assert_eq!(rerun["confirm"]["always"], true, "Re-run asks on the Mac too");
    assert_eq!(rerun["confirm"]["title"], "Re-run lint, typecheck in MOSS-438?");
    assert_eq!(a["rows"]["checks:acme/storefront#912"]["subtitle"], "12 of 14 passed");
}

#[test]
fn files_lists_uncommitted_first_then_screen_then_the_branch() {
    let a = answer_of(&load("worktree-mac"));
    let r = ids(&a, "files");
    let d: Vec<String> = r.iter().map(|id| js_string(&a["rows"][id]["detail"])).collect();
    assert!(["new", "edited"].contains(&d[0].as_str()), "{d:?}");
    let first_screen = d.iter().position(|x| x == "screen").unwrap();
    assert!(d[..first_screen].iter().all(|x| ["new", "edited", "deleted"].contains(&x.as_str())), "{d:?}");
    assert!(titles(&a, "files").contains(&"card-form-validation".to_string()), "{:?}", titles(&a, "files"));
    // In main, with nothing changed: the docs, newest first.
    let m = answer_of(&load("main-mac"));
    assert!(js_string(&m["rows"]["menu:files"]["detail"]).ends_with("docs"));
}

#[test]
fn the_busy_tab_lookalikes_and_older_docs() {
    let a = answer_of(&load("busy-mac"));
    assert_eq!(a["rows"]["menu:files"]["detail"], "48 · 2 edited");
    let t = titles(&a, "files");
    let mut seen = std::collections::HashSet::new();
    for x in &t {
        assert!(seen.insert(x.clone()) || x == "MOSS-438", "lookalike title {x} in {t:?}");
    }
    assert!(t.contains(&"Older docs…".to_string()));
    let docs = titles(&a, "docs");
    assert!(docs.len() >= 90, "{}", docs.len());
    let mut seen = std::collections::HashSet::new();
    assert!(docs.iter().all(|x| seen.insert(x.clone())), "lookalikes in Older docs…");
    assert!(titles(&a, "worktrees").contains(&"Done…".to_string()));
    assert!(ids(&a, "done").len() >= 6, "5 done worktrees and the back row");
    // 6 review PRs: each checked out in Worktrees…, opened in PR…, and nowhere else.
    let checkouts = ids(&a, "worktrees").iter().filter(|i| i.starts_with("checkout:")).count();
    assert!(checkouts >= 6);
    assert!(!ids(&a, "issues").iter().any(|i| i.starts_with("checkout:") || i.starts_with("pr:")));
}

#[test]
fn the_phone_has_no_editor_other_tab_last_and_confirms_naming_the_tab() {
    let a = answer_of(&load("worktree-phone"));
    let t = titles(&a, "menu");
    assert_eq!(t.last().unwrap(), "Other tab…");
    assert!(!t.iter().any(|x| x.starts_with("Open in")));
    assert_eq!(a["views"]["menu"]["placeholder"], "Category, or find or ask");
    for (id, r) in a["rows"].as_object().unwrap() {
        // A two-step row (Clean up merged) confirms after its dry run, with what would go.
        // And the failing log only adds a read-only pane: the spec gives it no confirm.
        if r["action"]["mutates"] == true && r["action"]["two_step"] != true && r["action"]["type"] != "log_failed" {
            assert!(r["action"]["confirm"].is_object(), "{id} changes something but doesn't confirm");
            assert_eq!(js_string(&r["action"]["target"]["block_id"]), "block:b1", "{id} carries the tab");
        }
    }
    assert_eq!(a["rows"]["rerun:acme/storefront#912"]["action"]["run_ids"], serde_json::json!([7781]));
    let tabs = titles(&a, "tabs");
    assert_eq!(&tabs[..5], ["MOSS-438", "MOSS-441", "checkout-redesign", "storefront", "~"]);
    assert_eq!(a["rows"]["tab:window:w2"]["action"]["type"], "target_tab");
}

#[test]
fn the_mac_confirms_only_what_always_asks() {
    let a = answer_of(&load("worktree-mac"));
    for (id, r) in a["rows"].as_object().unwrap() {
        if let Some(c) = r["action"].get("confirm") {
            assert_eq!(c["always"], true, "{id}");
        }
    }
}

#[test]
fn copy_holds_the_pr_the_failing_run_and_the_links() {
    let a = answer_of(&load("worktree-mac"));
    let t = titles(&a, "copy");
    assert_eq!(t[0], "#912 Card form validation");
    assert_eq!(t[1], "lint");
    for id in ids(&a, "copy").iter().filter(|i| !i.starts_with("nav:")) {
        let act = &a["rows"][id]["action"];
        assert_eq!(act["type"], "copy_url");
        assert!(js_string(&act["url"]).starts_with("https://"));
    }
    // Links… has no PR, no run and no issue of this tab: those have their own homes.
    let links: Vec<String> = ids(&a, "links").iter().map(|i| js_string(&a["rows"][i]["action"]["url"])).collect();
    assert!(!links.iter().any(|u| u.contains("/pull/912") || u.contains("/actions/runs/") || u.contains("MOSS-438/card")), "{links:?}");
}

#[test]
fn run_ids_from_actions_links() {
    assert_eq!(run_id("https://github.com/acme/storefront/actions/runs/7781/job/90210"), Some(7781));
    assert_eq!(run_id("https://ci.example.dev/build/1"), None);
}

#[test]
fn every_file_row_is_checked_before_it_may_make_a_pane_and_asks_on_the_phone() {
    for (name, phone) in [("worktree-mac", false), ("worktree-phone", true)] {
        let a = answer_of(&load(name));
        let mut n = 0;
        for (id, r) in a["rows"].as_object().unwrap() {
            let ty = js_string(&r["action"]["type"]);
            if ty == "open_file" || ty == "view_md" {
                n += 1;
                assert_eq!(r["action"]["mutates"], true, "{name} {id}");
                assert_eq!(r["action"]["confirm"].is_object(), phone, "{name} {id}");
            }
        }
        assert!(n > 5, "{name}: {n} file rows");
    }
}

/// 5,000 changed files: built quickly, and the views stay a size a palette can show.
#[test]
fn a_huge_change_list_is_bounded() {
    let mut f = load("worktree-mac");
    let root = js_string(&f["answer"]["target"]["path"]);
    let items: Vec<Value> = (0..5000)
        .map(|i| serde_json::json!({ "kind": "changed", "id": format!("changed:{root}/src/f{i}.ts"), "path": format!("{root}/src/f{i}.ts"), "title": format!("f{i}.ts"), "subtitle": "src", "detail": "uncommitted · new", "icon": "code" }))
        .collect();
    f["inputs"]["list"]["items"] = Value::Array(items);
    let t = std::time::Instant::now();
    let a = answer_of(&f);
    let ms = t.elapsed().as_millis();
    assert!(ms < 300, "{ms} ms");
    assert!(ids(&a, "files").len() <= 202, "{} rows in Files…", ids(&a, "files").len());
    assert!(a["rows"].as_object().unwrap().len() <= 400, "{} rows built", a["rows"].as_object().unwrap().len());
    assert_eq!(a["rows"]["menu:files"]["detail"], "200 edited");
}

/// PR… and PRs…: one row per PR, review requests first; the detail is one
/// token (review, a failing CI with its count, draft, else the CI's glyph).
#[test]
fn prs_one_row_each_with_one_token() {
    let a = answer_of(&load("main-mac"));
    let r = ids(&a, "prs");
    assert!(r[0].starts_with("pr:") && a["rows"][&r[0]]["detail"] == "review", "{r:?}");
    assert_eq!(a["rows"]["pr:acme/storefront#912"]["detail"], "✕ 2/14");
    assert_eq!(a["rows"]["pr:acme/storefront#912"]["subtitle"], "MOSS-438");
    assert_eq!(a["rows"]["pr:acme/storefront#904"]["detail"], "draft");
    assert_eq!(a["rows"]["pr:acme/storefront#915"]["detail"], "✓");
    // The phone's 5 characters: the glyph alone.
    assert_eq!(answer_of(&load("main-phone"))["rows"]["pr:acme/storefront#912"]["detail"], "✕");
    for id in &r {
        assert!(a["rows"][id]["action"]["type"] == "open_url" || id.starts_with("nav:"), "{id}");
    }
}

/// Copy…: every link once (the PR and its failing runs first), the subtitle
/// what ↩ copies, cut at its start; only PR and ✕ as tokens.
#[test]
fn copy_lists_the_pr_the_runs_then_the_links() {
    let a = answer_of(&load("worktree-mac"));
    let r = ids(&a, "copy");
    assert_eq!(&r[..3], ["copy:pr", "copy:run:lint", "copy:run:typecheck"]);
    assert_eq!(a["rows"]["copy:pr"]["detail"], "PR");
    assert_eq!(a["rows"]["copy:pr"]["subtitle"], "github.com/acme/storefront/pull/912");
    assert_eq!(a["rows"]["copy:issue"]["title"], "MOSS-438");
    let mut urls: Vec<String> = r.iter().filter(|id| id.starts_with("copy:")).map(|id| js_string(&a["rows"][id]["action"]["url"])).collect();
    let n = urls.len();
    urls.dedup();
    assert_eq!(urls.len(), n);
    for id in r.iter().filter(|id| id.starts_with("copy:")) {
        let d = js_string(&a["rows"][id].get("detail").cloned().unwrap_or(Value::Null));
        assert!(["PR", "✕", "null", ""].contains(&d.as_str()), "{id}: {d}");
        assert_eq!(a["rows"][id]["action"]["type"], "copy_url");
    }
    let p = answer_of(&load("worktree-phone"));
    assert!(js_string(&p["rows"]["copy:issue"]["subtitle"]).starts_with('…'));
}

#[test]
fn clean_up_merged_is_in_done_only_in_a_repo_and_always_a_two_step_change() {
    let a = answer_of(&load("worktree-mac"));
    let done = ids(&a, "done");
    assert_eq!(done.last().map(String::as_str), Some("nav:back:worktrees"));
    assert!(done.contains(&"done:cleanup".to_string()), "{done:?}");
    let row = &a["rows"]["done:cleanup"];
    assert_eq!((row["title"].as_str(), row["icon"].as_str()), (Some("Clean up merged"), Some("terminal")));
    assert_eq!(
        (row["action"]["type"].as_str(), row["action"]["mutates"].as_bool(), row["action"]["two_step"].as_bool()),
        (Some("wt_cleanup"), Some(true), Some(true))
    );
    assert!(row["action"]["repo_root"].as_str().is_some_and(|r| !r.is_empty()));
    let phone = answer_of(&load("worktree-phone"));
    assert!(phone["rows"]["done:cleanup"]["subtitle"].as_str().unwrap().chars().count() <= PHONE.subtitle);
    let home = answer_of(&load("other-mac"));
    assert!(home["rows"].get("done:cleanup").is_none(), "not in ~: it spans repos");
}

/// worktree-mac with this tab's status changed, and the git facts the next step asks for.
fn step_answer(name: &str, patch: impl Fn(&mut Value), next: Value) -> Value {
    let mut f = load(name);
    patch(&mut f["inputs"]["links"]["status"]);
    f["inputs"]["next"] = next;
    answer_of(&f)
}

fn all_green(st: &mut Value) {
    let rollup: Vec<Value> =
        (0..14).map(|n| serde_json::json!({ "__typename": "CheckRun", "conclusion": "SUCCESS", "name": format!("unit {n}"), "status": "COMPLETED" })).collect();
    st["pr"]["statusCheckRollup"] = serde_json::json!(rollup);
}

#[test]
fn no_pr_and_ahead_makes_the_draft_pr_row_1_of_prs_with_no_new_top_level_row() {
    for (name, phone) in [("worktree-mac", false), ("worktree-phone", true)] {
        let before = answer_of(&load(name));
        let a = step_answer(
            name,
            |st| {
                st["pr"] = Value::Null;
                st["git"]["ahead"] = serde_json::json!(3);
            },
            serde_json::json!({ "base": "main", "behind": 0 }),
        );
        assert_eq!(ids(&a, "menu").len(), ids(&before, "menu").len(), "the top level keeps its rows");
        assert_eq!(a["rows"]["menu:prs"]["detail"], "↑3 · no PR");
        assert_eq!(ids(&a, "prs")[0], "next:create");
        let r = &a["rows"]["next:create"];
        assert_eq!((r["detail"].as_str(), r["icon"].as_str()), (Some("new"), Some("plus")));
        let act = &r["action"];
        assert_eq!(
            (act["type"].as_str(), act["mutates"].as_bool(), act["two_step"].as_bool(), act["base"].as_str()),
            (Some("pr_create"), Some(true), Some(true), Some("main"))
        );
        let b = if phone { PHONE } else { MAC };
        assert!(r["title"].as_str().unwrap().chars().count() <= b.title && r["subtitle"].as_str().unwrap().chars().count() <= b.subtitle, "{r}");
        assert!(r["subtitle"].as_str().unwrap().contains("a draft PR into main") || phone, "{r}");
    }
}

#[test]
fn behind_the_base_adds_the_sync_row_after_the_pr_and_the_pr_stays_preselected() {
    let a = step_answer("worktree-mac", all_green, serde_json::json!({ "base": "flight/checkout-redesign", "behind": 12 }));
    assert_eq!(a["rows"]["menu:pr"]["detail"], "↓12 · sync");
    let pr = ids(&a, "pr");
    assert!(pr[0].starts_with("pr:") && pr[1] == "next:sync", "{pr:?}");
    let r = &a["rows"]["next:sync"];
    assert_eq!(r["detail"], "↓12");
    assert_eq!(r["action"]["type"], "wt_sync");
    assert!(r["title"].as_str().unwrap().contains("→ MOSS-438"), "{r}");
    // A failing check wins: no sync row, the failing run is the step.
    let failing = step_answer("worktree-mac", |_| {}, serde_json::json!({ "base": "main", "behind": 12 }));
    assert!(failing["rows"].get("next:sync").is_none());
}

#[test]
fn approved_and_green_says_ready_and_never_offers_a_merge() {
    let a = step_answer(
        "worktree-mac",
        |st| {
            all_green(st);
            st["pr"]["decision"] = serde_json::json!("APPROVED");
        },
        serde_json::json!({ "base": "main", "behind": 0 }),
    );
    assert_eq!(a["rows"]["menu:pr"]["detail"], "ready");
    let pr = ids(&a, "pr");
    assert_eq!(a["rows"][&pr[0]]["detail"], "ready");
    assert_eq!(a["rows"][&pr[0]]["action"]["type"], "open_url", "↩ opens the PR");
    assert!(!a["rows"].as_object().unwrap().values().any(|r| r["action"]["type"] == "pr_merge"));
}

#[test]
fn merged_and_clean_offers_to_remove_the_worktree() {
    let a = step_answer(
        "worktree-mac",
        |st| {
            st["pr"]["state"] = serde_json::json!("MERGED");
            st["git"]["ahead"] = serde_json::json!(0);
            st["git"]["dirty"] = serde_json::json!(0);
        },
        serde_json::json!({ "base": "main", "behind": 0 }),
    );
    assert_eq!(a["rows"]["menu:prs"]["detail"], "merged");
    let r = &a["rows"]["next:remove"];
    assert_eq!(ids(&a, "prs")[0], "next:remove");
    assert_eq!((r["detail"].as_str(), r["action"]["type"].as_str(), r["action"]["two_step"].as_bool()), (Some("done"), Some("wt_remove"), Some(true)));
    // Dirty: nothing is offered.
    let dirty = step_answer(
        "worktree-mac",
        |st| {
            st["pr"]["state"] = serde_json::json!("MERGED");
            st["git"]["ahead"] = serde_json::json!(0);
            st["git"]["dirty"] = serde_json::json!(2);
        },
        serde_json::json!({ "base": "main", "behind": 0 }),
    );
    assert!(dirty["rows"].get("next:remove").is_none());
}

fn needs_answer(name: &str) -> Value {
    let mut f = load(name);
    for it in f["inputs"]["repos"][0]["items"].as_array_mut().unwrap() {
        match it["title"].as_str() {
            Some("MOSS-441") => it["pr"]["decision"] = serde_json::json!("CHANGES_REQUESTED"),
            Some("MOSS-445") => {
                it["pr"] = serde_json::json!({ "number": 921, "state": "open", "decision": "APPROVED", "ci": { "state": "passing", "failed": 0, "total": 14 } })
            }
            _ => {}
        }
    }
    answer_of(&f)
}

#[test]
fn in_tilde_needs_you_comes_first_in_the_order_failing_asked_ready_then_merged() {
    for (name, phone) in [("other-mac", false), ("other-phone", true)] {
        let a = needs_answer(name);
        assert_eq!(titles(&a, "menu")[0], "Needs you…");
        let b = if phone { PHONE } else { MAC };
        let panel = ids(&a, "needs");
        let words: Vec<&str> = panel.iter().filter(|r| r.starts_with("need:")).map(|r| a["rows"][r]["detail"].as_str().unwrap()).collect();
        assert_eq!(words, ["✕", "asked", "ready"], "{panel:?}");
        assert_eq!(a["rows"][&panel[panel.len() - 2]]["title"], "Merged…", "{panel:?}");
        assert_eq!(a["rows"]["menu:needs"]["detail"], "4 · 1 failing");
        for id in &panel {
            let r = &a["rows"][id];
            assert!(r["title"].as_str().unwrap().chars().count() <= b.title && r["subtitle"].as_str().unwrap().chars().count() <= b.subtitle, "{r}");
        }
        // One home: what needs you or is merged isn't also in Worktrees… or Done…
        let wt: Vec<String> = ids(&a, "worktrees");
        for k in ["MOSS-438", "MOSS-441", "MOSS-445", "MOSS-433"] {
            assert!(!wt.iter().any(|r| r.ends_with(k)), "{k} is still in Worktrees…: {wt:?}");
        }
        assert!(a["views"].get("done").is_none() || !ids(&a, "done").iter().any(|r| r.ends_with("MOSS-433")));
        // Merged…: All merged, then one row per worktree; both mutate and ask.
        let m = ids(&a, "merged");
        assert!(m[0].starts_with("merged:all:") && m[1].starts_with("merged:/"), "{m:?}");
        assert_eq!(a["rows"][&m[0]]["action"]["type"], "wt_cleanup");
        assert_eq!(a["rows"][&m[1]]["action"]["type"], "wt_remove");
        assert_eq!(a["rows"][&m[1]]["action"]["two_step"], true);
    }
}

// Audit 6: Merged… counts only the worktrees that can go; the rest say why they stay.
#[test]
fn merged_counts_only_what_can_go_and_says_why_the_rest_stays() {
    let mut f = load("other-mac");
    let items = f["inputs"]["repos"][0]["items"].as_array_mut().unwrap();
    let merged = items.iter().find(|it| it["title"] == "MOSS-433").unwrap().clone();
    for (name, dirty, lost) in [("M-DIRTY", 1, 0), ("M-UNPUSHED", 0, 1)] {
        let mut m = merged.clone();
        m["title"] = serde_json::json!(name);
        m["path"] = serde_json::json!(format!("/r/.worktrees/{name}"));
        m["dirty"] = serde_json::json!(dirty);
        m["unpushed"] = serde_json::json!(lost);
        items.push(m);
    }
    let a = answer_of(&f);
    let m = ids(&a, "merged");
    let sub = |id: &str| a["rows"][id]["subtitle"].as_str().unwrap().to_string();
    assert_eq!(a["rows"]["menu:merged"]["detail"], "1", "only MOSS-433 can go");
    assert_eq!(sub("menu:merged"), "1 with nothing left in it · 2 kept");
    let all = m.iter().find(|r| r.starts_with("merged:all:")).unwrap();
    assert_eq!(a["rows"][all]["detail"], "1");
    let kept = |name: &str| m.iter().find(|r| r.ends_with(name)).unwrap().clone();
    assert_eq!(sub(&kept("M-DIRTY")), "1 uncommitted file · stays");
    assert_eq!(sub(&kept("M-UNPUSHED")), "1 unpushed commit · stays");
    for k in ["M-DIRTY", "M-UNPUSHED"] {
        assert_eq!(a["rows"][&kept(k)]["action"]["type"], "wt_open", "{k}: ↩ goes to it, it isn't removed");
    }
    assert_eq!(a["rows"][&kept("MOSS-433")]["action"]["type"], "wt_remove");
}

#[test]
fn nothing_waiting_hides_needs_you() {
    let mut f = load("other-mac");
    let items = f["inputs"]["repos"][0]["items"].as_array_mut().unwrap();
    items.retain(|it| !matches!(it["title"].as_str(), Some("MOSS-438") | Some("MOSS-433") | Some("MOSS-441")));
    let a = answer_of(&f);
    assert!(!titles(&a, "menu").contains(&"Needs you…".to_string()), "{:?}", titles(&a, "menu"));
    assert!(a["views"].get("needs").is_none() && a["views"].get("merged").is_none());
}

// ---- Linear projects as rows in Issues…

fn project(key: &str, name: &str, issues: u64, worktree: Value, branch: &str, tracks: bool, progress: f64) -> Value {
    serde_json::json!({ "key": key, "name": name, "url": null, "state": "In Progress", "progress": progress, "issues": issues,
        "worktree": worktree, "branch": branch, "tracks": tracks, "base": "origin/main" })
}

/// The worktree-mac fixture with three projects: one with a worktree that has a tab
/// (the flight worktree's tab is open), one whose worktree has none, one with no worktree.
pub fn with_projects(name: &str) -> Value {
    let mut f = load(name);
    let root = js_string(&f["inputs"]["suggest"]["repo"]["root"]);
    let list = serde_json::json!([
        project(
            "checkout-redesign",
            "Checkout redesign",
            3,
            serde_json::json!({ "path": format!("{root}/.worktrees/checkout-redesign"), "label": "checkout-redesign", "branch": "flight/checkout-redesign" }),
            "",
            false,
            0.42
        ),
        project(
            "loyalty-points",
            "Loyalty points",
            1,
            serde_json::json!({ "path": format!("{root}/.worktrees/loyalty-points"), "label": "loyalty-points", "branch": "flight/loyalty-points" }),
            "",
            false,
            0.18
        ),
        project("cart-polish", "Cart polish", 2, Value::Null, "flight/cart-polish", false, 0.1),
        project("coupon-codes", "Coupon codes", 1, Value::Null, "flight/coupon-codes", true, 0.0),
    ]);
    f["inputs"]["suggest"]["projects"]["list"] = list;
    for it in f["inputs"]["suggest"]["items"].as_array_mut().unwrap() {
        if it["id"] == "issue:MOSS-450" {
            it["project"] = serde_json::json!("Checkout redesign");
        }
    }
    answer_of(&f)
}

#[test]
fn issues_lists_the_projects_first_then_the_issues() {
    let a = with_projects("worktree-mac");
    let p: Vec<String> = ids(&a, "issues");
    assert_eq!(&titles(&a, "issues")[..4], ["Checkout redesign", "Loyalty points", "Cart polish", "Coupon codes"]);
    assert!(p[0].starts_with("project:"), "{p:?}");
    assert!(titles(&a, "issues")[4].starts_with("MOSS-"), "issues follow the projects: {:?}", titles(&a, "issues"));
    assert_eq!(a["views"]["issues"]["placeholder"], "Filter projects and issues");
    let r = &a["rows"][&p[0]];
    assert_eq!(r["icon"], "package");
    assert_eq!(r["subtitle"], "project · tab open · 3 of your issues");
    assert_eq!(r["detail"], "42%");
    assert_eq!(a["rows"][&p[1]]["subtitle"], "project · worktree, no tab · 1 issue");
    assert_eq!(a["rows"][&p[1]]["detail"], "18%");
    assert_eq!(a["rows"][&p[2]]["subtitle"], "project · no worktree yet · 2 of your issues");
    assert_eq!(a["rows"][&p[2]]["detail"], "new");
}

#[test]
fn a_project_with_a_tab_goes_to_it_one_without_opens_its_tab_neither_confirms_on_the_mac() {
    let a = with_projects("worktree-mac");
    let p = ids(&a, "issues");
    let root = js_string(&a["repo"]["root"]);
    for (i, label, tab) in [(0, "checkout-redesign", true), (1, "loyalty-points", false)] {
        let act = &a["rows"][&p[i]]["action"];
        assert_eq!(act["type"], "wt_open", "{label}");
        assert_eq!(act["path"], format!("{root}/.worktrees/{label}"));
        assert_eq!(act["mutates"], true);
        assert!(act.get("confirm").is_none(), "the Mac doesn't ask: nothing is created ({tab})");
        assert!(act["target"]["block_id"].is_string(), "carries the tab it was made for");
    }
}

#[test]
fn a_project_without_a_worktree_asks_once_and_says_where_its_branch_comes_from() {
    let a = with_projects("worktree-mac");
    let p = ids(&a, "issues");
    let new = &a["rows"][&p[2]]["action"];
    assert_eq!((new["type"].clone(), new["choice"].clone(), new["tracks"].clone()), ("wt_create".into(), "flight/cart-polish".into(), false.into()));
    assert_eq!(new["mutates"], true);
    assert_eq!(new["confirm"]["always"], true, "created: asked on the Mac too");
    assert_eq!(new["confirm"]["title"], "Create worktree cart-polish?");
    assert_eq!(new["confirm"]["subtitle"], "new flight/cart-polish from origin/main");
    let has = &a["rows"][&p[3]]["action"];
    assert_eq!((has["choice"].clone(), has["tracks"].clone()), ("flight/coupon-codes".into(), true.into()));
    assert_eq!(has["confirm"]["subtitle"], "flight/coupon-codes · from origin's branch");
}

#[test]
fn an_issue_names_its_project_and_keeps_its_action() {
    let a = with_projects("worktree-mac");
    let r = &a["rows"]["start:MOSS-450"];
    assert_eq!(r["subtitle"], "to start · Checkout redesign");
    assert_eq!(r["action"]["type"], "wt_create");
    assert_eq!(r["action"]["choice"], "MOSS-450");
    assert!(r["action"].get("tracks").is_none());
}

#[test]
fn issues_says_how_many_projects_and_issues_within_the_top_detail() {
    let a = with_projects("worktree-mac");
    let d = js_string(&a["rows"]["menu:issues"]["detail"]);
    assert!(rows::len(&d) <= rows::TOP_DETAIL, "{d}");
    assert!(d.starts_with("4 proj"), "{d}");
    assert_eq!(count_issues_detail(3, 4), "3 proj · 4 iss");
    assert_eq!(count_issues_detail(3, 0), "3 projects");
    assert_eq!(count_issues_detail(1, 1), "1 proj · 1 iss");
    assert_eq!(count_issues_detail(0, 4), "4");
    assert!(rows::len(&count_issues_detail(12, 100)) <= rows::TOP_DETAIL);
}

#[test]
fn the_phone_says_it_shorter_and_confirms_creating_naming_the_tab() {
    let a = with_projects("worktree-phone");
    let p = ids(&a, "issues");
    assert_eq!(a["rows"][&p[0]]["subtitle"], "tab open · 3 issues");
    assert_eq!(a["rows"][&p[1]]["subtitle"], "no tab · 1 issue");
    assert_eq!(a["rows"][&p[2]]["subtitle"], "no worktree · 2 issues");
    assert_eq!(a["rows"]["start:MOSS-450"]["subtitle"], "Checkout redesign");
    for i in 0..4 {
        let r = &a["rows"][&p[i]];
        assert!(r["action"]["confirm"].is_object(), "{}: a change asks on the phone", r["title"]);
        assert_eq!(js_string(&r["action"]["target"]["block_id"]), "block:b1");
    }
    assert_eq!(a["rows"][&p[0]]["action"]["confirm"]["title"], "Go to checkout-redesign?");
    assert_eq!(a["rows"][&p[1]]["action"]["confirm"]["title"], "Open tab loyalty-points?");
    assert_eq!(a["rows"][&p[2]]["action"]["confirm"]["title"], "Create worktree cart-polish?");
}

#[test]
fn project_rows_keep_the_budgets_on_the_mac_and_the_phone() {
    for (name, b) in [("worktree-mac", MAC), ("worktree-phone", PHONE)] {
        let mut f = load(name);
        let root = js_string(&f["inputs"]["suggest"]["repo"]["root"]);
        f["inputs"]["suggest"]["projects"]["list"] = serde_json::json!([
            project(
                "a",
                "A really long project name that goes on and on and on",
                12,
                serde_json::json!({ "path": format!("{root}/x"), "label": "x", "branch": "flight/x" }),
                "",
                false,
                1.0
            ),
            project(
                "b",
                "Another quite long project name for the budget",
                100,
                Value::Null,
                "flight/another-quite-long-project-name-for-the-budget",
                true,
                0.0
            ),
        ]);
        let a = answer_of(&f);
        for id in ids(&a, "issues").iter().filter(|i| i.starts_with("project:")) {
            let r = &a["rows"][id];
            assert!(rows::len(&js_string(&r["title"])) <= b.title, "{name} {id}");
            assert!(rows::len(&js_string(&r["subtitle"])) <= b.subtitle, "{name} {id}: {}", r["subtitle"]);
            assert!(rows::len(&js_string(&r["detail"])) <= b.detail, "{name} {id}: {}", r["detail"]);
        }
    }
}
