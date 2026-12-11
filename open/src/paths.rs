// Node's path helpers for POSIX paths: resolve, normalize, basename, dirname.

/// path.normalize for an absolute path (no trailing slash, . and .. gone).
pub fn normalize(p: &str) -> String {
    let abs = p.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|l| *l != "..") {
                    parts.pop();
                } else if !abs {
                    parts.push("..");
                }
            }
            s => parts.push(s),
        }
    }
    let joined = parts.join("/");
    if abs {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".into()
    } else {
        joined
    }
}

fn cwd() -> String {
    std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "/".into())
}

/// path.resolve(base, p): p when absolute, else base/p, from the current
/// folder when base is relative; normalized.
pub fn resolve(base: &str, p: &str) -> String {
    if p.starts_with('/') {
        return normalize(p);
    }
    let base = if base.starts_with('/') { base.to_string() } else { format!("{}/{base}", cwd()) };
    normalize(&format!("{base}/{p}"))
}

/// path.resolve(p).
pub fn resolve1(p: &str) -> String {
    resolve(&cwd(), p)
}

pub fn basename(p: &str) -> &str {
    let t = p.trim_end_matches('/');
    t.rsplit('/').next().unwrap_or(t)
}

pub fn dirname(p: &str) -> String {
    let t = p.trim_end_matches('/');
    match t.rfind('/') {
        Some(0) => "/".into(),
        Some(i) => t[..i].to_string(),
        None => ".".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(resolve("/a/b", "./c/../d.js"), "/a/b/d.js");
        assert_eq!(resolve("/a/b", "/x//y/"), "/x/y");
        assert_eq!(basename("/a/b.md"), "b.md");
        assert_eq!(dirname("/a/b.md"), "/a");
        assert_eq!(dirname("/b.md"), "/");
    }
}
