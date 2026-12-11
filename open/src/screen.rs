// File paths in a terminal's text: what "On screen" lists. Pure parsing,
// then a check against the disk (only files that exist are kept).
use crate::re::{group, is_digit, is_word, lit, opt, plus, rep, star, Node, Re};
use std::sync::OnceLock;

fn w_at(c: char) -> bool {
    is_word(c) || matches!(c, '@' | '+' | '-')
}
fn n_char(c: char) -> bool {
    is_word(c) || matches!(c, '.' | '@' | '+' | '-')
}

// A path: optional ~/, ./, ../ or /, folders (dot folders too: .claude/,
// .worktrees/), then a name (.eslintrc.json too) with an extension that
// starts with a letter (so 1.2.3 and 3.14 aren't paths). Then a
// position: (line,col) or :line[:col].
//   (?<![\w/.~@+-])((?:~\/|\.{1,2}\/|\/)?(?:\.?[\w@+-][\w.@+-]*\/)*\.?[\w@+-][\w.@+-]*\.[A-Za-z][\w-]{0,15})(?![\w/])(?:\((\d+),(\d+)\)|:(\d+)(?::(\d+))?)?
fn path_re() -> &'static Re {
    static R: OnceLock<Re> = OnceLock::new();
    R.get_or_init(|| {
        let prefix = opt(Node::Alt(vec![lit("~/"), Node::Seq(vec![rep(Node::Lit('.'), 1, 2), Node::Lit('/')]), Node::Lit('/')]));
        let seg = || Node::Seq(vec![opt(Node::Lit('.')), Node::Class(w_at), star(Node::Class(n_char))]);
        let dirs = star(Node::Seq(vec![seg(), Node::Lit('/')]));
        let fin = Node::Seq(vec![seg(), Node::Lit('.'), Node::Class(|c| c.is_ascii_alphabetic()), rep(Node::Class(|c| is_word(c) || c == '-'), 0, 15)]);
        let num = |g| group(g, plus(Node::Class(is_digit)));
        let pos = opt(Node::Alt(vec![
            Node::Seq(vec![Node::Lit('('), num(2), Node::Lit(','), num(3), Node::Lit(')')]),
            Node::Seq(vec![Node::Lit(':'), num(4), opt(Node::Seq(vec![Node::Lit(':'), num(5)]))]),
        ]));
        Re::new(
            Node::Seq(vec![
                Node::NotBehind(|c| is_word(c) || matches!(c, '/' | '.' | '~' | '@' | '+' | '-')),
                group(1, Node::Seq(vec![prefix, dirs, fin])),
                Node::NotAhead(|c| is_word(c) || c == '/'),
                pos,
            ]),
            5,
        )
    })
}

// File "([^"]+)", line (\d+)
fn py_re() -> &'static Re {
    static R: OnceLock<Re> = OnceLock::new();
    R.get_or_init(|| {
        Re::new(Node::Seq(vec![lit("File \""), group(1, plus(Node::Class(|c| c != '"'))), lit("\", line "), group(2, plus(Node::Class(is_digit)))]), 2)
    })
}

// file:\/\/(\/[^\s)'"]+)
fn file_re() -> &'static Re {
    static R: OnceLock<Re> = OnceLock::new();
    R.get_or_init(|| {
        Re::new(
            Node::Seq(vec![
                lit("file://"),
                group(1, Node::Seq(vec![Node::Lit('/'), plus(Node::Class(|c| !(is_js_space(c) || matches!(c, ')' | '\'' | '"'))))])),
            ]),
            1,
        )
    })
}

// \b[a-z][a-z0-9+.-]*:\/\/\S+ (any case)
fn url_re() -> &'static Re {
    static R: OnceLock<Re> = OnceLock::new();
    R.get_or_init(|| {
        Re::new(
            Node::Seq(vec![
                Node::WordBoundary,
                Node::Class(|c| c.is_ascii_alphabetic()),
                star(Node::Class(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))),
                lit("://"),
                plus(Node::Class(|c| !is_js_space(c))),
            ]),
            0,
        )
    })
}

pub fn is_js_space(c: char) -> bool {
    rexmods::util::is_js_space(c)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cand {
    pub raw: String,
    pub line: Option<u64>,
    pub col: Option<u64>,
}

fn num(s: Option<String>) -> Option<u64> {
    s.and_then(|x| x.parse().ok())
}

fn in_line(line: &str) -> Vec<Cand> {
    let mut out = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let chars = py_re().replace_all(&chars, |m| {
        out.push(Cand { raw: m.get(&chars, 1).unwrap_or_default(), line: num(m.get(&chars, 2)), col: None });
        " ".into()
    });
    let chars = file_re().replace_all(&chars, |m| format!(" {}", m.get(&chars, 1).unwrap_or_default()));
    let chars = url_re().replace_all(&chars, |_| " ".into());
    for m in path_re().find_all(&chars) {
        out.push(Cand {
            raw: m.get(&chars, 1).unwrap_or_default(),
            line: num(m.get(&chars, 2).or_else(|| m.get(&chars, 4))),
            col: num(m.get(&chars, 3).or_else(|| m.get(&chars, 5))),
        });
    }
    out
}

/// -> candidates, newest (lowest on screen) first, from the last max_lines lines.
pub fn parse_screen(text: &str, max_lines: usize) -> Vec<Cand> {
    let trimmed = text.trim_end_matches(is_js_space);
    let all: Vec<&str> = trimmed.split('\n').collect();
    let lines = &all[all.len().saturating_sub(max_lines)..];
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in lines.iter().rev() {
        for c in in_line(line) {
            let key = format!("{}:{}", c.raw, c.line.map(|l| l.to_string()).unwrap_or_default());
            if seen.insert(key) {
                out.push(c);
            }
        }
    }
    out
}

fn is_file(p: &str) -> bool {
    std::fs::metadata(p).map(|m| m.is_file()).unwrap_or(false)
}

pub struct Resolved {
    pub cand: Cand,
    pub path: String,
}

/// Candidates as absolute paths of files that exist: an absolute path as
/// is, ~/ from home, else the terminal's folder, then the repo root. One row
/// per file (its newest mention).
pub fn resolve_screen(cands: Vec<Cand>, cwd: Option<&str>, root: Option<&str>, home: Option<&str>) -> Vec<Resolved> {
    let mut out: Vec<Resolved> = Vec::new();
    for c in cands {
        let tries: Vec<String> = if c.raw.starts_with('/') {
            vec![c.raw.clone()]
        } else if let Some(rest) = c.raw.strip_prefix("~/") {
            home.filter(|h| !h.is_empty()).map(|h| vec![crate::paths::normalize(&format!("{h}/{rest}"))]).unwrap_or_default()
        } else {
            [cwd, root].into_iter().flatten().filter(|d| !d.is_empty()).map(|d| crate::paths::resolve(d, &c.raw)).collect()
        };
        let Some(path) = tries.into_iter().find(|p| is_file(p)) else { continue };
        if out.iter().any(|r| r.path == path) {
            continue;
        }
        out.push(Resolved { cand: c, path });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    type Raw = (String, Option<u64>, Option<u64>);
    fn raws(text: &str) -> Vec<Raw> {
        parse_screen(text, 500).into_iter().map(|c| (c.raw, c.line, c.col)).collect()
    }
    fn r(raw: &str, line: Option<u64>, col: Option<u64>) -> Raw {
        (raw.to_string(), line, col)
    }

    #[test]
    fn parse_screen_reads_path_line_col_forms() {
        assert_eq!(raws("see src/a.js:12 here"), vec![r("src/a.js", Some(12), None)]);
        assert_eq!(raws("x src/a.js:12:5: error"), vec![r("src/a.js", Some(12), Some(5))]);
        assert_eq!(raws("./b/c.ts(3,4): error TS2322"), vec![r("./b/c.ts", Some(3), Some(4))]);
        assert_eq!(raws("edited README.md"), vec![r("README.md", None, None)]);
        assert_eq!(raws("(see 'docs/x.md')."), vec![r("docs/x.md", None, None)]);
    }

    #[test]
    fn parse_screen_reads_stack_traces() {
        assert_eq!(raws("    at fn (/x/y.js:10:5)"), vec![r("/x/y.js", Some(10), Some(5))]);
        assert_eq!(raws("    at /x/z.mjs:3:1"), vec![r("/x/z.mjs", Some(3), Some(1))]);
        assert_eq!(raws("  File \"app/main.py\", line 7, in run"), vec![r("app/main.py", Some(7), None)]);
        assert_eq!(raws("    at file:///x/w.js:2:9"), vec![r("/x/w.js", Some(2), Some(9))]);
    }

    #[test]
    fn parse_screen_long_lines_neither_overflow_nor_stall() {
        // One 200k-char line (a URL that runs on, then a path), and hostile
        // ones that make a backtracker quadratic: no crash, and quick.
        let t = std::time::Instant::now();
        let long = format!("https://example.com/{} see src/app.ts:12", "a".repeat(200_000));
        assert_eq!(raws(&long), vec![r("src/app.ts", Some(12), None)]); // the URL runs to the space
        let long = format!("{} src/app.ts:12", "x".repeat(200_000));
        assert_eq!(raws(&long), vec![r("src/app.ts", Some(12), None)]);
        let _ = raws(&"a-".repeat(100_000));
        let _ = raws(&"a.".repeat(100_000));
        let _ = raws(&"a/".repeat(100_000));
        let _ = raws(&format!("File \"{}", "x".repeat(200_000)));
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "{:?}", t.elapsed());
    }

    #[test]
    fn parse_screen_skips_urls_versions_and_bare_words() {
        assert_eq!(raws("https://x.com/a.js and http://localhost:3000/b.ts"), vec![]);
        assert_eq!(raws("node 1.2.3 v20.1 foo"), vec![]);
        assert_eq!(raws("100.5% 3.14"), vec![]);
    }

    #[test]
    fn parse_screen_newest_first_deduped_last_max_lines_only() {
        assert_eq!(raws("a.js\nb.js:2\na.js"), vec![r("a.js", None, None), r("b.js", Some(2), None)]);
        let old = format!("old.js\n{}", "x\n".repeat(600));
        assert!(parse_screen(&old, 500).is_empty());
        assert_eq!(parse_screen("old.js\nx", 500).into_iter().map(|c| c.raw).collect::<Vec<_>>(), vec!["old.js"]);
    }

    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn tmp() -> String {
        let d = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "rxo-screen-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.to_string_lossy().into_owned()
    }

    #[test]
    fn resolve_screen_keeps_files_that_exist_cwd_then_root_then_home() {
        let d = tmp();
        let (root, home) = (format!("{d}/repo"), format!("{d}/home"));
        let cwd = format!("{root}/sub");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(format!("{cwd}/a.js"), "").unwrap();
        std::fs::write(format!("{root}/top.md"), "").unwrap();
        std::fs::write(format!("{home}/h.txt"), "").unwrap();
        std::fs::create_dir_all(format!("{root}/dir.js")).unwrap();
        let text = format!("a.js:3\ntop.md\n~/h.txt\nmissing.js\ndir.js\n{cwd}/a.js:9");
        let got: Vec<(String, Option<u64>)> =
            resolve_screen(parse_screen(&text, 500), Some(&cwd), Some(&root), Some(&home)).into_iter().map(|x| (x.path, x.cand.line)).collect();
        assert_eq!(got, vec![(format!("{cwd}/a.js"), Some(9)), (format!("{home}/h.txt"), None), (format!("{root}/top.md"), None)]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn parse_screen_reads_paths_in_dot_folders_and_dot_files() {
        assert_eq!(raws("⏺ Read(.claude/rules/general.md)"), vec![r(".claude/rules/general.md", None, None)]);
        assert_eq!(
            raws("  ⎿  Updated .worktrees/checkout-redesign-cart-and-payment/package.json with 2 additions"),
            vec![r(".worktrees/checkout-redesign-cart-and-payment/package.json", None, None)]
        );
        assert_eq!(raws(".github/workflows/ci.yml:12:3: error"), vec![r(".github/workflows/ci.yml", Some(12), Some(3))]);
        assert_eq!(raws("see ~/.config/rex/init.lua and ./.eslintrc.json"), vec![r("~/.config/rex/init.lua", None, None), r("./.eslintrc.json", None, None)]);
        assert_eq!(raws("    at fn (/Users/n/.worktrees/a/src/x.ts:4:2)"), vec![r("/Users/n/.worktrees/a/src/x.ts", Some(4), Some(2))]);
    }

    #[test]
    fn parse_screen_with_dot_folders_still_skips_urls_versions_and_ellipses() {
        assert_eq!(raws("https://github.com/acme/.github/blob/main/README.md"), vec![]);
        assert_eq!(raws("v1.2.3 node 20.1.0 ...done Loading..."), vec![]);
    }

    #[test]
    fn resolve_screen_a_worktrees_file_named_from_the_main_checkout_is_that_file() {
        let d = tmp();
        let wt = format!("{d}/.worktrees/checkout-redesign-cart-and-payment");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::create_dir_all(format!("{d}/.claude/rules")).unwrap();
        std::fs::write(format!("{d}/package.json"), "{}").unwrap();
        std::fs::write(format!("{wt}/package.json"), "{}").unwrap();
        std::fs::write(format!("{d}/.claude/rules/general.md"), "").unwrap();
        let text = "⏺ Read(.claude/rules/general.md)\n  ⎿  Updated .worktrees/checkout-redesign-cart-and-payment/package.json with 2 additions";
        let got: Vec<String> = resolve_screen(parse_screen(text, 500), Some(&d), Some(&d), None).into_iter().map(|x| x.path).collect();
        assert_eq!(got, vec![format!("{wt}/package.json"), format!("{d}/.claude/rules/general.md")]);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
