use super::*;

const RAW: &str = "lint\tSet up job\t2026-12-11T09:14:00.1111111Z Current runner version\n\
lint\tRun pnpm lint\t2026-12-11T09:14:02.1234567Z > pnpm eslint .\n\
lint\tRun pnpm lint\t2026-12-11T09:14:03.0000000Z src/checkout/validate.ts:18:12  error  Unexpected any\n\
lint\tRun pnpm lint\t2026-12-11T09:14:03.5000000Z ✖ 1 problem\n\
lint\tComplete job\t2026-12-11T09:14:05.0000000Z Cleaning up\n";

#[test]
fn gh_columns_are_stripped_and_steps_grouped() {
    let steps = parse(RAW);
    assert_eq!(steps.len(), 3);
    assert_eq!((steps[1].job.as_str(), steps[1].name.as_str()), ("lint", "Run pnpm lint"));
    assert_eq!(steps[1].lines, ["> pnpm eslint .", "src/checkout/validate.ts:18:12  error  Unexpected any", "✖ 1 problem"]);
}

#[test]
fn the_pane_folds_setup_opens_at_the_first_error_and_says_what_it_cut() {
    let (text, at) = render("lint ✕  #912 · run 7781 · 4m ago", "https://example.test/runs/7781", &parse(RAW), 60);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "lint ✕  #912 · run 7781 · 4m ago");
    assert_eq!(lines[1], "https://example.test/runs/7781");
    assert!(text.contains("(setup folded: 2 lines)") && !text.contains("Cleaning up") && !text.contains("runner version"), "{text}");
    assert!(text.contains("▸ Run pnpm lint"));
    let at = at.unwrap();
    assert!(lines[at - 1].contains("error  Unexpected any"), "less opens on line {at}: {}", lines[at - 1]);
    let long: String = (0..450).map(|i| format!("build\tCompile\t2026-12-11T09:00:00.0000000Z line {i}\n")).collect();
    let (t, _) = render("h", "u", &parse(&long), 60);
    assert!(t.contains("… 50 earlier lines cut") && t.contains("line 449") && !t.contains("line 49\n") && t.contains("line 50"), "{t}");
}

#[test]
fn timestamps_read_as_seconds() {
    assert_eq!(iso_secs("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(iso_secs("2000-03-01T00:00:01Z"), Some(951_868_801));
    assert_eq!(iso_secs("2026-12-11T09:14:02.5Z").map(|t| t % 86_400), Some(9 * 3600 + 14 * 60 + 2));
    assert_eq!(iso_secs("garbage"), None);
}
