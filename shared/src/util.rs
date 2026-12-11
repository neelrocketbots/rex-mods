// Small helpers the JS had built in: JSON access, SHA-1, base64, URI
// encoding, ISO dates and the local calendar.
use serde_json::{Map, Value};

// ---- JSON ---------------------------------------------------------------------

/// v[key] as a str (None when missing or not a string).
pub fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// A JS truthy test.
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(false),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// v[key] or null (JS `?? null`).
pub fn or_null(v: &Value, key: &str) -> Value {
    match v.get(key) {
        None | Some(Value::Null) => Value::Null,
        Some(x) => x.clone(),
    }
}

/// v[key] as an array (empty when not one).
pub fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

pub fn as_arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

pub fn num(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

pub fn obj() -> Map<String, Value> {
    Map::new()
}

/// A JS-like `{ ...a, ...b }`.
pub fn merge(a: &Value, b: &Value) -> Value {
    let mut m = a.as_object().cloned().unwrap_or_default();
    if let Some(bm) = b.as_object() {
        for (k, v) in bm {
            m.insert(k.clone(), v.clone());
        }
    }
    Value::Object(m)
}

/// JSON.stringify(s) of a string.
pub fn quote(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// JS `String(x)` for a scalar.
pub fn js_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js_number(n),
        other => other.to_string(),
    }
}

pub fn js_number(n: &serde_json::Number) -> String {
    if let Some(i) = n.as_i64() {
        return i.to_string();
    }
    if let Some(u) = n.as_u64() {
        return u.to_string();
    }
    let f = n.as_f64().unwrap_or(0.0);
    if f.fract() == 0.0 && f.abs() < 1e21 {
        format!("{}", f as i64)
    } else {
        format!("{f}")
    }
}

/// JSON.stringify with two-space indent (the format JS wrote).
pub fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

// ---- Strings --------------------------------------------------------------------

/// The string's length in UTF-16 units (JS .length).
pub fn js_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// JS s.slice(0, n) in UTF-16 units (no half surrogate kept).
pub fn js_slice_to(s: &str, n: usize) -> String {
    let mut used = 0;
    let mut out = String::new();
    for c in s.chars() {
        let w = c.len_utf16();
        if used + w > n {
            break;
        }
        used += w;
        out.push(c);
    }
    out
}

/// Characters (code points), as JS [...s].length.
pub fn chars_len(s: &str) -> usize {
    s.chars().count()
}

/// JS \s.
pub fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}

/// JS String.prototype.trim.
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

pub fn js_trim_end(s: &str) -> &str {
    s.trim_end_matches(is_js_space)
}

/// encodeURIComponent.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// decodeURIComponent, leaving a bad escape as it is (JS would throw).
pub fn decode_uri_component(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = b.get(i + 1..i + 3)?;
            let v = u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok()?;
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

// ---- SHA-1 and base64 ----------------------------------------------------------

pub fn sha1_hex(data: &[u8]) -> String {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

// ---- Dates --------------------------------------------------------------------

/// Days since 1970-01-01 of a calendar date.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn digits(s: &[u8], i: usize, n: usize) -> Option<i64> {
    let part = s.get(i..i + n)?;
    if !part.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(part).ok()?.parse().ok()
}

/// Date.parse for the ISO forms GitHub and Linear give ("2026-12-10",
/// "2026-12-10T08:00:00Z", "…T08:00:00.123+02:00"). A time without a zone
/// is taken as UTC. None when it isn't one.
pub fn parse_iso_ms(t: &str) -> Option<i64> {
    let s = t.as_bytes();
    let y = digits(s, 0, 4)?;
    if s.get(4) != Some(&b'-') {
        return None;
    }
    let mo = digits(s, 5, 2)?;
    if s.get(7) != Some(&b'-') {
        return None;
    }
    let d = digits(s, 8, 2)?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    let mut ms = days_from_civil(y, mo, d) * 86_400_000;
    if s.len() == 10 {
        return Some(ms);
    }
    if s.get(10) != Some(&b'T') && s.get(10) != Some(&b' ') {
        return None;
    }
    let h = digits(s, 11, 2)?;
    if s.get(13) != Some(&b':') {
        return None;
    }
    let mi = digits(s, 14, 2)?;
    let mut i = 16;
    let mut sec = 0;
    if s.get(i) == Some(&b':') {
        sec = digits(s, i + 1, 2)?;
        i += 3;
        if s.get(i) == Some(&b'.') {
            let start = i + 1;
            let mut j = start;
            while j < s.len() && s[j].is_ascii_digit() {
                j += 1;
            }
            if j == start {
                return None;
            }
            let frac = std::str::from_utf8(&s[start..j.min(start + 3)]).ok()?;
            let mut f: i64 = frac.parse().ok()?;
            for _ in frac.len()..3 {
                f *= 10;
            }
            ms += f;
            i = j;
        }
    }
    if h > 24 || mi > 59 || sec > 59 {
        return None;
    }
    ms += ((h * 60 + mi) * 60 + sec) * 1000;
    match s.get(i) {
        None => Some(ms),
        Some(b'Z') | Some(b'z') if i + 1 == s.len() => Some(ms),
        Some(&c) if c == b'+' || c == b'-' => {
            let oh = digits(s, i + 1, 2)?;
            let rest = if s.get(i + 3) == Some(&b':') { i + 4 } else { i + 3 };
            let om = digits(s, rest, 2)?;
            if rest + 2 != s.len() {
                return None;
            }
            let off = (oh * 60 + om) * 60_000;
            Some(if c == b'+' { ms - off } else { ms + off })
        }
        _ => None,
    }
}

/// The ISO form of epoch ms (Date.prototype.toISOString).
pub fn iso_of_ms(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let rem = ms.rem_euclid(86_400_000);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3_600_000, rem / 60_000 % 60, rem / 1000 % 60, rem % 1000)
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[repr(C)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
    gmtoff: std::ffi::c_long,
    zone: *const std::ffi::c_char,
}

extern "C" {
    fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
}

/// The local calendar date (year, month 1-12, day) of epoch ms.
pub fn local_date(ms: i64) -> (i64, i64, i64) {
    let t: i64 = ms.div_euclid(1000);
    let mut tm = Tm { sec: 0, min: 0, hour: 0, mday: 1, mon: 0, year: 70, wday: 0, yday: 0, isdst: 0, gmtoff: 0, zone: std::ptr::null() };
    let ok = unsafe { !localtime_r(&t, &mut tm).is_null() };
    if !ok {
        return civil_from_days(ms.div_euclid(86_400_000));
    }
    (tm.year as i64 + 1900, tm.mon as i64 + 1, tm.mday as i64)
}

/// "Mon".."Sun" of a calendar date.
pub fn weekday_short(y: i64, m: i64, d: i64) -> &'static str {
    const NAMES: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    NAMES[days_from_civil(y, m, d).rem_euclid(7) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_known() {
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(sha1_hex(&[b'a'; 100]), "7f9000257a4918d7072655ea468540cdcbd42e0c");
    }

    #[test]
    fn base64_known() {
        assert_eq!(base64(b"https://x"), "aHR0cHM6Ly94");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"a"), "YQ==");
    }

    #[test]
    fn iso_dates() {
        assert_eq!(parse_iso_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso_ms("2026-12-10T00:00:00Z"), Some(1_796_860_800_000));
        assert_eq!(parse_iso_ms("2026-12-10"), Some(1_796_860_800_000));
        assert_eq!(parse_iso_ms("2026-12-10T02:00:00.5+02:00"), Some(1_796_860_800_500));
        assert_eq!(parse_iso_ms("nope"), None);
        assert_eq!(parse_iso_ms(""), None);
        assert_eq!(iso_of_ms(1_796_860_800_500), "2026-12-10T00:00:00.500Z");
        assert_eq!(weekday_short(2026, 12, 11), "Fri");
    }

    #[test]
    fn uri_component() {
        assert_eq!(encode_uri_component("feat/a b"), "feat%2Fa%20b");
        assert_eq!(decode_uri_component("x%20y").as_deref(), Some("x y"));
    }
}
