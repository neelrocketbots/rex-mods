use super::*;
use crate::menu::tests::{answer_of, load, ALL};

fn no_path(_: &str) -> bool {
    false
}
fn some_path(w: &str) -> bool {
    ["pnpm", "ls", "open", "go", "git"].contains(&w)
}
fn none(_: &str) -> Option<String> {
    None
}
fn no_issue(_: &str) -> Option<Value> {
    None
}
fn env<'a>(on: &'a dyn Fn(&str) -> bool, resolve: &'a dyn Fn(&str) -> Option<String>) -> Env<'a> {
    Env { on_path: on, resolve, claude: false, codex: false, issue: &no_issue }
}
fn pick(a: &Value, t: &str) -> Value {
    build(a, t, "menu", &env(&no_path, &none))
}
fn ids(p: &Value) -> Vec<String> {
    as_arr(&p["view"]["rows"]).iter().map(js_string).collect()
}

#[test]
fn shapes_are_checked_in_order() {
    let sh = |t: &str| shape(t, &some_path);
    assert_eq!(sh("#920"), Shape::Id);
    assert_eq!(sh("MOSS-441"), Shape::Id);
    assert_eq!(sh("checkout/lib/expiry.ts:42"), Shape::Path);
    assert_eq!(sh("README.md"), Shape::Path);
    assert_eq!(sh("pnpm test card-form"), Shape::Command);
    assert_eq!(sh("ls | wc -l"), Shape::Command);
    assert_eq!(sh("go test ./..."), Shape::Command);
    assert_eq!(sh("open a pane running pnpm test"), Shape::Imperative);
    assert_eq!(sh("focus MOSS-4"), Shape::Imperative);
    assert_eq!(sh("why does lint fail on #912?"), Shape::Question);
    assert_eq!(sh("apple-pay"), Shape::Word);
    assert_eq!(sh("apple pay button"), Shape::Phrase);
    assert_eq!(slug("Apple pay  button!"), "apple-pay-button");
}

#[test]
fn a_handle_is_the_first_row() {
    let a = answer_of(&load("worktree-mac"));
    let first = |t: &str| ids(&pick(&a, t))[0].clone();
    assert_eq!(first("#912"), "t:pr:acme/storefront#912");
    assert_eq!(first("MOSS-441"), "t:wt:/demo/Dev/storefront/.worktrees/MOSS-441");
    assert_eq!(first("CardForm.tsx"), "t:file:/demo/Dev/storefront/.worktrees/MOSS-438/src/checkout/CardForm.tsx");
    assert_eq!(first("#920"), "t:pr:acme/storefront#920");
    let p = pick(&a, "#920");
    assert_eq!(p["rows"]["t:pr:acme/storefront#920"]["subtitle"], "maya-k · in PRs…");
}

#[test]
fn an_existing_name_is_never_new() {
    let a = answer_of(&load("worktree-mac"));
    for t in ["MOSS-441", "checkout-redesign", "flight/checkout-redesign", "MOSS-445", "moss-445"] {
        let p = pick(&a, t);
        assert!(!ids(&p).contains(&"w:new".to_string()), "{t}: {:?}", ids(&p));
        assert!(ids(&p)[0].starts_with("t:wt:"), "{t}: {:?}", ids(&p));
    }
    let p = pick(&a, "MOSS-452");
    assert!(ids(&p).contains(&"w:new".to_string()) || ids(&p)[0] == "t:start:MOSS-452", "{:?}", ids(&p));
    assert!(ids(&pick(&a, "apple-pay")).contains(&"w:new".to_string()));
    let p = pick(&a, "MOSS-999");
    assert_eq!(p["rows"]["w:new"]["action"]["confirm"]["always"], true);
    assert_eq!(p["rows"]["w:open"]["action"]["url"], "https://linear.app/acme/issue/MOSS-999");
}

#[test]
fn at_most_five_rows_from_a_panel() {
    let mut rows = serde_json::Map::new();
    let mut ids = Vec::new();
    for i in 0..12 {
        let id = format!("file:/r/pkg{i}/index.ts");
        rows.insert(
            id.clone(),
            json!({ "title": "index.ts", "subtitle": format!("pkg{i}"), "action": { "type": "open_file", "path": format!("/r/pkg{i}/index.ts") } }),
        );
        ids.push(id);
    }
    let a = json!({ "rows": rows, "views": { "files": { "rows": ids } } });
    let m = matches(&a, "index.ts", 5);
    assert_eq!(m.len(), 5, "{m:?}");
}

#[test]
fn a_category_detail_fits_the_phone() {
    let a = answer_of(&load("worktree-phone"));
    for t in ["#912", "912", "MOSS-441"] {
        let p = pick(&a, t);
        for (id, r) in p["rows"].as_object().unwrap() {
            let d = r["detail"].as_str().unwrap_or("");
            assert!(d.chars().count() <= 5, "{t}: {id} detail {d:?}");
        }
    }
}

#[test]
fn the_tabs_own_name_issue_or_pr_is_never_new() {
    let a = answer_of(&load("worktree-mac"));
    for t in ["MOSS-438", "moss-438", "912", "#912"] {
        let p = pick(&a, t);
        assert!(!ids(&p).contains(&"w:new".to_string()), "{t}: {:?}", ids(&p));
    }
}

#[test]
fn actions_follow_the_shape_and_commands_always_confirm() {
    let a = answer_of(&load("worktree-mac"));
    let p = build(&a, "pnpm test card-form", "menu", &env(&some_path, &none));
    assert_eq!(ids(&p), ["w:run", "w:back"]);
    let c = &p["rows"]["w:run"]["action"];
    assert_eq!(c["type"], "run_text");
    assert_eq!(c["confirm"]["always"], true);
    assert_eq!(c["confirm"]["title"], "pnpm test card-form");
    let q = pick(&a, "why does lint fail on #912?");
    assert_eq!(ids(&q), ["w:find:issues", "w:back"]);
    let w = pick(&a, "apple-pay");
    assert_eq!(ids(&w), ["w:new", "w:find:files", "w:find:issues", "w:back"]);
    let f = build(&a, "checkout/lib/expiry.ts:42", "menu", &env(&no_path, &|p| Some(format!("/demo/{p}"))));
    assert_eq!(f["rows"]["w:file"]["action"]["line"], 42);
}

/// Nothing is unfindable: every row of every view, by its own title.
#[test]
fn every_row_of_every_view_is_found_by_its_title() {
    for name in ALL {
        let a = answer_of(&load(name));
        for (v, view) in a["views"].as_object().unwrap() {
            for id in as_arr(&view["rows"]) {
                let id = js_string(id);
                let row = &a["rows"][&id];
                if row["action"]["type"] == "back" {
                    continue;
                }
                let title = js_string(&row["title"]);
                let p = pick(&a, &title);
                assert!(ids(&p).contains(&format!("t:{id}")), "{name}: {id} ({v}) isn't found by {title:?}");
            }
        }
    }
}

#[test]
fn matches_fit_the_budget() {
    for name in ALL {
        let a = answer_of(&load(name));
        let b = rows::budget(a["client"]["remote"] == true);
        for t in ["#912", "MOSS-441", "design", "checkout", "plan"] {
            let p = pick(&a, t);
            for (id, r) in p["rows"].as_object().unwrap() {
                assert!(rows::len(&js_string(&r["title"])) <= b.title, "{name} {t} {id}");
                if let Some(sub) = r.get("subtitle") {
                    assert!(rows::len(&js_string(sub)) <= b.subtitle, "{name} {t} {id}: {sub}");
                }
            }
        }
    }
}

fn with_agents<'a>(on: &'a dyn Fn(&str) -> bool, resolve: &'a dyn Fn(&str) -> Option<String>) -> Env<'a> {
    Env { on_path: on, resolve, claude: true, codex: true, issue: &no_issue }
}

#[test]
fn agent_rows_follow_the_shape_and_hide_without_the_program() {
    let a = answer_of(&load("worktree-mac"));
    let q = build(&a, "why does lint fail on #912?", "menu", &with_agents(&no_path, &none));
    assert_eq!(ids(&q), ["w:ask:claude", "w:start:claude", "w:ask:codex", "w:start:codex", "w:do", "w:find:issues", "w:back"]);
    assert_eq!(q["rows"]["w:ask:claude"]["detail"], "ask");
    assert_eq!(q["rows"]["w:start:claude"]["subtitle"], "claude in a pane in MOSS-438");
    let c = build(&a, "pnpm test card-form", "menu", &with_agents(&some_path, &none));
    assert_eq!(ids(&c), ["w:run", "w:start:claude", "w:ask:claude", "w:back"]);
    let ph = build(&a, "apple pay button", "menu", &with_agents(&no_path, &none));
    assert_eq!(&ids(&ph)[..2], ["w:start:claude", "w:ask:claude"]);
    let im = build(&a, "open a pane running pnpm test", "menu", &with_agents(&some_path, &none));
    assert_eq!(ids(&im), ["w:do", "w:start:claude", "w:ask:claude", "w:run", "w:back"]);
    assert_eq!(im["rows"]["w:do"]["action"]["type"], "claude_do");
    let act = &ph["rows"]["w:start:claude"]["action"];
    assert_eq!((act["type"].as_str(), act["mutates"].as_bool()), (Some("claude_start"), Some(true)));
    assert!(!ids(&pick(&a, "apple pay button")).iter().any(|i| i.contains("claude")), "no claude on PATH: no rows");
}

#[test]
fn a_typed_issue_id_with_no_row_shows_the_issue_from_linear() {
    let a = answer_of(&load("worktree-mac"));
    let found = |k: &str| {
        (k == "REEF-77")
            .then(|| json!({ "id": "REEF-77", "title": "Refund webhook retries", "url": "https://linear.app/acme/issue/REEF-77/refund", "state": "Triage" }))
    };
    let e = Env { on_path: &no_path, resolve: &none, claude: false, codex: false, issue: &found };
    let p = build(&a, "reef-77", "menu", &e);
    let new = &p["rows"]["w:new"];
    assert_eq!(new["title"], "REEF-77 Refund webhook retries");
    assert_eq!(new["detail"], "Triage");
    assert_eq!(new["action"]["choice"], "REEF-77");
    assert_eq!(p["rows"]["w:open"]["action"]["url"], "https://linear.app/acme/issue/REEF-77/refund");
    // Not found: the rows as before, and a PR number never asks Linear.
    let p = pick(&a, "REEF-78");
    assert_eq!(p["rows"]["w:new"]["title"], "REEF-78");
    let asked = std::cell::Cell::new(false);
    let spy = |_: &str| -> Option<Value> {
        asked.set(true);
        None
    };
    build(&a, "#920", "menu", &Env { on_path: &no_path, resolve: &none, claude: false, codex: false, issue: &spy });
    assert!(!asked.get());
}

#[test]
fn typing_a_projects_name_finds_its_row_and_never_offers_it_as_a_new_branch() {
    let a = crate::menu::tests::with_projects("worktree-mac");
    for (typed, id) in [
        ("Cart polish", "t:project:cart-polish"),
        ("cart polish", "t:project:cart-polish"),
        ("cart-polish", "t:project:cart-polish"),
        ("flight/cart-polish", "t:project:cart-polish"),
        ("Loyalty points", "t:project:loyalty-points"),
        ("checkout redesign", "t:project:checkout-redesign"),
        ("Coupon codes", "t:project:coupon-codes"),
    ] {
        let p = pick(&a, typed);
        assert_eq!(ids(&p)[0], id, "{typed}: {:?}", ids(&p));
        assert!(!ids(&p).contains(&"w:new".to_string()), "{typed}: a project is no new branch: {:?}", ids(&p));
    }
    // The row found is the project's own, with its action and a subtitle that says where it is.
    let p = pick(&a, "cart polish");
    let r = &p["rows"]["t:project:cart-polish"];
    assert_eq!(r["action"]["type"], "wt_create");
    assert_eq!(r["action"]["confirm"]["always"], true);
    assert!(js_string(&r["subtitle"]).ends_with("in Issues…"), "{}", r["subtitle"]);
}
