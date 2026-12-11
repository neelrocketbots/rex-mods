use super::*;

#[test]
fn the_pr_body_is_the_commit_subjects_and_the_issue_link() {
    let b = body(&["Add the card form".to_string(), "Validate expiry".to_string()], Some("https://linear.app/acme/issue/MOSS-438/card-form"));
    assert_eq!(b, "- Add the card form\n- Validate expiry\n\nIssue: https://linear.app/acme/issue/MOSS-438/card-form");
    assert_eq!(body(&["One".to_string()], None), "- One");
    assert_eq!(body(&[], Some("javascript:alert(1)")), "", "only https links");
}

#[test]
fn names_that_could_be_flags_or_paths_are_not_passed_on() {
    for ok in ["MOSS-438", "feature/card-form", "acme/storefront", "v1.2"] {
        assert!(name_ok(ok), "{ok}");
    }
    for bad in ["", "--force", "-x", "a b", "a;b", "$(x)", "a\nb"] {
        assert!(!name_ok(bad), "{bad:?}");
    }
    let a = json!({ "repo_root": "/", "path": "/", "label": "--force", "branch": "b", "base": "main", "slug": "a/b" });
    assert_eq!(create(&a, &json!({})).0["ok"], false);
}
