use super::*;

#[test]
fn credentials_are_redacted_from_the_screen() {
    let screen = [
        "ok",
        "export GITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789",
        "password: hunter2",
        "curl -H sk-abcdefghijklmnopqrstuvwx https://x",
        "AKIAABCDEFGHIJKLMNOP is a key id",
        "plain line",
        "-----BEGIN RSA PRIVATE KEY-----",
        "an unterminated block runs to the end",
    ]
    .join("\n");
    let r = redact_screen(&screen);
    for secret in ["ghp_abc", "hunter2", "sk-abcdef", "AKIAABCD", "BEGIN RSA", "unterminated"] {
        assert!(!r.contains(secret), "{secret} survived: {r}");
    }
    assert!(r.contains("plain line") && r.starts_with("ok"));
}

#[test]
fn key_blocks_assignments_and_authorization_go_whole() {
    let screen = [
        "$ cat id",
        "-----BEGIN OPENSSH PRIVATE KEY-----",
        "b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW",
        "MIIEvQshort",
        "-----END OPENSSH PRIVATE KEY-----",
        "after the key",
        "AWS=AKIAABCDEFGHIJKLMNOP",
        "export AWS_ACCESS_KEY_ID=ASIAABCDEFGHIJKLMNOPQR",
        "curl -H 'Authorization: Bearer abc.def.ghi' https://api.test",
        "curl -H \"X: Bearer s3cr3tvalue\" https://api.test",
        "jwt eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJl here",
        "https://example.test/callback?token=secret123",
    ]
    .join("\n");
    let r = redact_screen(&screen);
    for secret in ["b3BlbnNz", "MIIEvQ", "OPENSSH", "AKIAABCD", "ASIAABCD", "abc.def", "s3cr3tvalue", "eyJhbGci", "secret123"] {
        assert!(!r.contains(secret), "{secret} survived: {r}");
    }
    for kept in ["$ cat id", "after the key", "AWS=[redacted]", "https://example.test/callback?token=[redacted]"] {
        assert!(r.contains(kept), "{kept} missing: {r}");
    }
    assert_eq!(redact_line("a plain line about the key handling"), "a plain line about the key handling");
}

#[test]
fn rows_from_the_screen_go_only_with_it_and_redacted() {
    let a = json!({ "rows": {
        "link:screen-0": { "title": "callback", "volatile": true, "action": { "type": "open_url", "url": "https://x.test/cb?token=secret123" } },
        "pr:1": { "title": "keep" } },
        "views": { "links": { "rows": ["link:screen-0"] }, "menu": { "rows": ["pr:1"] } } });
    let off = listing(&a, LISTING_MAX, false);
    assert!(!off.contains("x.test") && !off.contains("secret123") && off.contains("keep"), "{off}");
    let on = listing(&a, LISTING_MAX, true);
    assert!(on.contains("x.test") && !on.contains("secret123"), "{on}");
    let p = prompt("q", &a, None, LISTING_MAX);
    assert!(!p.contains("<screen>") && !p.contains("x.test"), "{p}");
}

#[test]
fn the_screen_is_the_last_60_lines_within_4_kb() {
    let screen: String = (0..200).map(|i| format!("line {i} {}\n", "x".repeat(100))).collect();
    let r = redact_screen(&screen);
    assert!(r.len() <= SCREEN_BYTES && r.lines().count() <= SCREEN_LINES);
    assert!(r.contains("line 199") && !r.contains("line 0 "));
}

#[test]
fn the_listing_drops_repeated_targets_and_the_client_id() {
    let a = json!({ "client": { "id": "c1", "remote": false }, "rows": { "r": { "title": "x", "action": { "type": "open_url", "target": { "block_id": "b" } } } }, "views": {} });
    let l = listing(&a, LISTING_MAX, true);
    assert!(!l.contains("block_id") && !l.contains("c1"), "{l}");
    let big = json!({ "rows": { "md:a": { "title": "x".repeat(300) }, "pr:1": { "title": "keep" } }, "views": { "menu": { "rows": ["pr:1"] }, "files": { "rows": ["md:a"] } } });
    let l = listing(&big, 150, true);
    assert!(l.contains("keep") && !l.contains("md:a"), "{l}");
}

#[test]
fn ask_is_read_only_and_start_is_the_users_own() {
    let c = ask_argv("claude", "/bin/claude", "/w", "/a.md");
    for flag in [
        "-p",
        "--restricted",
        "--safe-mode",
        "--strict-mcp-config",
        "--tools",
        "--allowedTools",
        "--permission-mode",
        "dontAsk",
        "--permission-prompts",
        "none",
        "--no-session-persistence",
        "stream-json",
    ] {
        assert!(c.iter().any(|x| x == flag), "{flag} missing: {c:?}");
    }
    assert!(!c.iter().any(|x| x.contains("dangerously") || x == "bypassPermissions"));
    let x = ask_argv("codex", "/bin/codex", "/w", "/a.md");
    assert_eq!(x[1..5], ["exec", "--sandbox", "read-only", "--ephemeral"]);
    assert_eq!(x.last().map(String::as_str), Some("-"));
    let st = start_argv("claude", "/bin/claude", "/w", "MOSS-438", "fix it", "<listing/>");
    assert!(!st.iter().any(|x| x == "--permission-mode" || x == "--tools" || x == "--model"), "Start keeps the user's own settings: {st:?}");
    assert_eq!(st.last().map(String::as_str), Some("fix it"));
    let sc = start_argv("codex", "/bin/codex", "/w", "MOSS-438", "fix it", "");
    assert_eq!(sc[..3], ["/bin/codex", "-C", "/w"]);
}

fn paths() -> Vec<String> {
    vec!["/w/MOSS-438".into(), "/w/MOSS-441".into()]
}

#[test]
fn do_may_only_name_listed_rows_and_known_folders() {
    let ids = vec!["pr:acme/storefront#912".to_string()];
    let ok = validate_pick(&json!({ "id": "pr:acme/storefront#912", "why": "the PR" }), &ids, &paths(), "/w/MOSS-438").unwrap();
    assert_eq!(ok["pick"]["id"], "pr:acme/storefront#912");
    assert!(validate_pick(&json!({ "id": "rm:everything", "why": "x" }), &ids, &paths(), "/w/MOSS-438").is_err());
    let split = json!({ "rex": "split", "direction": "below", "cwd": "/w/MOSS-441", "command": "pnpm test", "why": "tests" });
    assert_eq!(validate_pick(&split, &ids, &paths(), "/w/MOSS-438").unwrap()["pick"]["cwd"], "/w/MOSS-441");
    assert!(validate_pick(&json!({ "rex": "split", "cwd": "/etc", "why": "x" }), &ids, &paths(), "/w/MOSS-438").is_err(), "a folder that isn't listed");
    assert!(validate_pick(&json!({ "rex": "split", "direction": "diagonal", "why": "x" }), &ids, &paths(), "/w/MOSS-438").is_err());
}

#[test]
fn do_commands_are_one_clean_line_without_secrets() {
    let ids: Vec<String> = vec![];
    for bad in ["echo a\nrm -rf x", "export TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789", &"x".repeat(201), "echo \u{1b}[31m"] {
        let v = json!({ "rex": "tab", "command": bad, "why": "x" });
        assert!(validate_pick(&v, &ids, &paths(), "/w/MOSS-438").is_err(), "{bad:?} should be refused");
    }
    assert!(validate_pick(&json!({ "rex": "session", "name": "bad/name", "why": "x" }), &ids, &paths(), "/w/MOSS-438").is_err());
    assert!(validate_pick(&json!({ "rex": "focus", "why": "x" }), &ids, &paths(), "/w/MOSS-438").is_err(), "focus needs a tab");
    assert_eq!(validate_pick(&json!({ "id": "none", "why": "nothing fits" }), &ids, &paths(), "/w").unwrap()["none"], true);
}

#[test]
fn do_asks_for_structured_output_with_no_tools() {
    let schema = do_schema(&["a".into()], &paths());
    assert_eq!(schema["properties"]["id"]["enum"], json!(["a", "none"]));
    assert_eq!(schema["properties"]["cwd"]["enum"], json!(paths()));
    assert_eq!(schema["properties"]["command"]["maxLength"], 200);
    let argv = do_argv("/bin/claude", &schema);
    for f in ["--json-schema", "--tools", "--permission-mode", "dontAsk", "--no-session-persistence", "--max-budget-usd"] {
        assert!(argv.iter().any(|x| x == f), "{f}: {argv:?}");
    }
    let i = argv.iter().position(|x| x == "--tools").unwrap();
    assert_eq!(argv[i + 1], "", "no tools at all");
}
