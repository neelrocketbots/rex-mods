// Enough of the WHATWG URL parser for http(s) URLs read off a screen (what
// `new URL()` gave the JS): host lowercased, the default port dropped, dot
// segments resolved, unsafe path bytes percent-encoded. None: not a URL
// `new URL()` would take.

#[derive(Debug, Clone, PartialEq)]
pub struct Url {
    pub scheme: String,
    pub hostname: String,
    /// "" for the scheme's default port.
    pub port: String,
    pub pathname: String,
    pub search: String,
    pub hash: String,
}

impl Url {
    pub fn host(&self) -> String {
        if self.port.is_empty() {
            self.hostname.clone()
        } else {
            format!("{}:{}", self.hostname, self.port)
        }
    }
    pub fn origin(&self) -> String {
        format!("{}://{}", self.scheme, self.host())
    }
    /// Number(url.port): 0 when there's none.
    pub fn port_number(&self) -> i64 {
        if self.port.is_empty() {
            0
        } else {
            self.port.parse().unwrap_or(0)
        }
    }
}

fn default_port(scheme: &str) -> Option<&'static str> {
    match scheme {
        "http" | "ws" => Some("80"),
        "https" | "wss" => Some("443"),
        "ftp" => Some("21"),
        _ => None,
    }
}

const PATH_ENCODE: &[u8] = b" \"<>`{}";

fn encode(s: &str, extra: &[u8]) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if !(0x21..0x7f).contains(&b) || extra.contains(&b) {
            out.push_str(&format!("%{b:02X}"));
        } else {
            out.push(b as char);
        }
    }
    out
}

fn is_dot(seg: &str) -> bool {
    seg == "." || seg.eq_ignore_ascii_case("%2e")
}

fn is_dotdot(seg: &str) -> bool {
    matches!(seg.to_ascii_lowercase().as_str(), ".." | ".%2e" | "%2e." | "%2e%2e")
}

fn normalize_path(path: &str) -> String {
    let segs: Vec<&str> = path.split('/').skip(1).collect();
    let mut out: Vec<&str> = Vec::new();
    let n = segs.len();
    for (i, seg) in segs.iter().enumerate() {
        let last = i + 1 == n;
        if is_dotdot(seg) {
            out.pop();
            if last {
                out.push("");
            }
        } else if is_dot(seg) {
            if last {
                out.push("");
            }
        } else {
            out.push(seg);
        }
    }
    format!("/{}", out.join("/"))
}

pub fn parse(input: &str) -> Option<Url> {
    let s = input.trim_matches(|c: char| c <= ' ');
    let s: String = s.chars().filter(|&c| c != '\t' && c != '\n' && c != '\r').collect();
    let colon = s.find(':')?;
    let scheme = &s[..colon];
    let mut sc = scheme.chars();
    if !sc.next()?.is_ascii_alphabetic() || !sc.all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None; // the CLIs only ever parse web URLs
    }
    let rest = s[colon + 1..].replace('\\', "/");
    let rest = rest.trim_start_matches('/');
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let after = &rest[end..];
    let hostport = match authority.rfind('@') {
        Some(i) => &authority[i + 1..],
        None => authority,
    };
    let (hostname, port) = if hostport.starts_with('[') {
        let close = hostport.find(']')?;
        let h = &hostport[..=close];
        let p = &hostport[close + 1..];
        let p = match p.strip_prefix(':') {
            Some(p) => p,
            None if p.is_empty() => "",
            None => return None,
        };
        (h.to_ascii_lowercase(), p)
    } else {
        match hostport.rfind(':') {
            Some(i) => (hostport[..i].to_lowercase(), &hostport[i + 1..]),
            None => (hostport.to_lowercase(), ""),
        }
    };
    if hostname.is_empty() || hostname.chars().any(|c| " #%/:<>?@[\\]^|".contains(c) && !hostname.starts_with('[')) {
        return None;
    }
    if !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port = if port.is_empty() {
        String::new()
    } else {
        let n: u32 = port.parse().ok()?;
        if n > 65535 {
            return None;
        }
        let n = n.to_string();
        if Some(n.as_str()) == default_port(&scheme) {
            String::new()
        } else {
            n
        }
    };
    let (before_hash, hash) = match after.find('#') {
        Some(i) => (&after[..i], &after[i..]),
        None => (after, ""),
    };
    let (path, search) = match before_hash.find('?') {
        Some(i) => (&before_hash[..i], &before_hash[i..]),
        None => (before_hash, ""),
    };
    let path = if path.is_empty() { "/".to_string() } else { normalize_path(&encode(path, PATH_ENCODE)) };
    let search = if search.len() <= 1 { String::new() } else { encode(search, b" \"<>'") };
    let hash = if hash.len() <= 1 { String::new() } else { encode(hash, b" \"<>`") };
    Some(Url { scheme, hostname, port, pathname: path, search, hash })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_new_url() {
        let u = parse("HTTPS://Local.Storefront.test:8080/a/../b/?x=1#h").unwrap();
        assert_eq!((u.host(), u.pathname.as_str(), u.search.as_str(), u.hash.as_str()), ("local.storefront.test:8080".into(), "/b/", "?x=1", "#h"));
        assert_eq!(u.origin(), "https://local.storefront.test:8080");
        let u = parse("https://localhost:443").unwrap();
        assert_eq!((u.origin(), u.pathname.as_str(), u.port_number()), ("https://localhost".into(), "/", 0));
        assert_eq!(parse("http://[::1]:3000/x").unwrap().host(), "[::1]:3000");
        assert_eq!(parse("https://x.dev/é").unwrap().pathname, "/%C3%A9");
        assert!(parse("https://local.storefront.test:…").is_none());
        assert!(parse("https://").is_none());
        assert!(parse("nope").is_none());
    }
}
