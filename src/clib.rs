//! `clib.rs` -- port of `java/src/kurumi/CLib.java`
//!
//! C library helpers needed by the Lua core and libraries.  Java's `CharPtr`
//! machinery disappears in the Rust port (byte slices are used instead), so
//! this module only keeps the character classification and numeric helpers.

pub fn isalpha(c: u8) -> bool {
    c.is_ascii_alphabetic()
}

pub fn iscntrl(c: u8) -> bool {
    c < 0x20 || c == 0x7f
}

pub fn isdigit(c: u8) -> bool {
    c.is_ascii_digit()
}

pub fn islower(c: u8) -> bool {
    c.is_ascii_lowercase()
}

pub fn isupper(c: u8) -> bool {
    c.is_ascii_uppercase()
}

pub fn isalnum(c: u8) -> bool {
    c.is_ascii_alphanumeric()
}

pub fn isxdigit(c: u8) -> bool {
    c.is_ascii_hexdigit()
}

pub fn isspace(c: u8) -> bool {
    c == b' ' || (0x09..=0x0d).contains(&c)
}

pub fn isprint(c: u8) -> bool {
    (0x20..=0x7e).contains(&c)
}

pub fn ispunct(c: u8) -> bool {
    c != b' ' && !isalnum(c) && isprint(c)
}

pub fn tolower(c: u8) -> u8 {
    c.to_ascii_lowercase()
}

pub fn toupper(c: u8) -> u8 {
    c.to_ascii_uppercase()
}

/// Port of `strtoul(s, endptr, 16)` as used by `luaO_str2d`.
pub fn strtoul16(s: &[u8]) -> Option<(u64, usize)> {
    let mut i = 0usize;
    while i < s.len() && isspace(s[i]) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    if i + 1 < s.len() && s[i] == b'0' && (s[i + 1] == b'x' || s[i + 1] == b'X') {
        i += 2;
    }
    let mut val: u64 = 0;
    let mut any = false;
    while i < s.len() {
        let d = match s[i] {
            b'0'..=b'9' => (s[i] - b'0') as u64,
            b'a'..=b'f' => (s[i] - b'a' + 10) as u64,
            b'A'..=b'F' => (s[i] - b'A' + 10) as u64,
            _ => break,
        };
        any = true;
        val = val.wrapping_mul(16).wrapping_add(d);
        i += 1;
    }
    if !any {
        return None;
    }
    if neg {
        val = (val as i64).wrapping_neg() as u64;
    }
    Some((val, i))
}

/// A tiny `sprintf("%d")`-like helper.
pub fn format_int(i: i32) -> String {
    i.to_string()
}

/// A tiny `sprintf("%.14g")`-like helper.
pub fn format_num(n: f64) -> String {
    crate::lua_conf::lua_number2str(n)
}

/// Helper used by `string.format("%q")`.
pub fn quote_string(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 2);
    out.push(b'"');
    for &c in bytes {
        match c {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            0 => out.extend_from_slice(b"\\0"),
            _ => out.push(c),
        }
    }
    out.push(b'"');
    out
}
