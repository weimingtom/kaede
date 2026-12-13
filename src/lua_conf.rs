//! `lua_conf.rs` -- port of `java/src/kurumi/LuaConf.java`
//!
//! Configuration file for Lua (port of `luaconf.h`), plus the numeric
//! conversion helpers (`lua_number2str`, `lua_str2number`, ...).

pub const LUA_PATH: &str = "LUA_PATH";
pub const LUA_CPATH: &str = "LUA_CPATH";
pub const LUA_INIT: &str = "LUA_INIT";

pub const LUA_LDIR: &str = "!\\lua\\";
pub const LUA_CDIR: &str = "!\\";
pub const LUA_PATH_DEFAULT: &str = ".\\?.lua;!\\lua\\?.lua;!\\lua\\?\\init.lua;!\\?.lua;!\\?\\init.lua";
pub const LUA_CPATH_DEFAULT: &str = ".\\?.dll;!\\?.dll;!\\loadall.dll";

pub const LUA_DIRSEP: &str = "\\";

pub const LUA_PATHSEP: &str = ";";
pub const LUA_PATH_MARK: &str = "?";
pub const LUA_EXECDIR: &str = "!";
pub const LUA_IGMARK: &str = "-";

/// `LUA_QL` describes how error messages quote program elements.
pub fn lua_ql(x: &str) -> String {
    format!("'{}'", x)
}

pub fn get_lua_qs() -> &'static str {
    "'%s'"
}

/// `LUA_IDSIZE` gives the maximum size for the description of the source
/// of a function in debug information.
pub const LUA_IDSIZE: usize = 60;

pub fn lua_stdin_is_tty() -> i32 {
    1
}

pub const LUA_PROMPT: &str = "> ";
pub const LUA_PROMPT2: &str = ">> ";

pub const LUA_PROGNAME: &str = "lua";

pub const LUA_MAXINPUT: usize = 512;

pub const LUAI_GCPAUSE: i32 = 200;
pub const LUAI_GCMUL: i32 = 200;

pub const LUAI_MAXCALLS: i32 = 20000;
pub const LUAI_MAXCSTACK: i32 = 8000;
pub const LUAI_MAXCCALLS: i32 = 200;
pub const LUAI_MAXVARS: i32 = 200;
pub const LUAI_MAXUPVALUES: i32 = 60;
pub const LUAL_BUFFERSIZE: usize = 1024;

pub const LUA_NUMBER_SCAN: &str = "%lf";
pub const LUA_NUMBER_FMT: &str = "%.14g";

pub const LUAI_MAXNUMBER2STR: usize = 32;

/// Port of `LuaConf.lua_number2str` (C `LUA_NUMBER_FMT`, i.e. `"%.14g"`).
pub fn lua_number2str(n: f64) -> String {
    if n.is_nan() {
        return if n.is_sign_negative() { "-nan".to_string() } else { "nan".to_string() };
    }
    if n.is_infinite() {
        return if n.is_sign_negative() { "-inf".to_string() } else { "inf".to_string() };
    }
    if n == 0.0 {
        return if n.is_sign_negative() { "-0".to_string() } else { "0".to_string() };
    }
    format_g(n, 14)
}

/// Format `x` like C's `printf("%.<prec>g", x)`.
fn format_g(x: f64, precision: usize) -> String {
    let mut out = String::new();
    let neg = x < 0.0;
    let a = x.abs();

    // exponent = floor(log10(a)), corrected for rounding inaccuracies
    let mut exp = a.log10().floor() as i32;
    while a >= 10f64.powi(exp + 1) {
        exp += 1;
    }
    while a < 10f64.powi(exp) {
        exp -= 1;
    }

    if exp < -4 || exp >= precision as i32 {
        // %e style with `precision - 1` digits after the point
        let s = format!("{:.*e}", precision - 1, a);
        let (mant, e) = s.split_once('e').unwrap();
        let e: i32 = e.parse().unwrap();
        let mant = trim_zeros(mant);
        out.push_str(&mant);
        out.push('e');
        out.push(if e < 0 { '-' } else { '+' });
        let ae = e.abs();
        if ae < 10 {
            out.push('0');
        }
        out.push_str(&ae.to_string());
    } else {
        let decimals = (precision as i32 - 1 - exp).max(0) as usize;
        let s = format!("{:.*}", decimals, a);
        out.push_str(&trim_zeros(&s));
    }

    if neg {
        format!("-{}", out)
    } else {
        out
    }
}

fn trim_zeros(s: &str) -> String {
    if s.contains('.') {
        let t = s.trim_end_matches('0');
        let t = t.trim_end_matches('.');
        t.to_string()
    } else {
        s.to_string()
    }
}

fn is_space(c: u8) -> bool {
    c == b' ' || (0x09..=0x0d).contains(&c)
}

fn hex_val(c: u8) -> Option<u32> {
    match c {
        b'0'..=b'9' => Some((c - b'0') as u32),
        b'a'..=b'f' => Some((c - b'a' + 10) as u32),
        b'A'..=b'F' => Some((c - b'A' + 10) as u32),
        _ => None,
    }
}

/// Port of `LuaConf.lua_str2number`. Returns the parsed number and the
/// number of bytes consumed (0 on failure).
pub fn lua_str2number(s: &[u8]) -> (f64, usize) {
    let mut i = 0usize;
    while i < s.len() && is_space(s[i]) {
        i += 1;
    }
    let start = i;
    let mut j = i;
    let mut neg = false;
    if j < s.len() && (s[j] == b'+' || s[j] == b'-') {
        neg = s[j] == b'-';
        j += 1;
    }
    // hexadecimal integer (the C version falls back to `strtoul(..., 16)`)
    if j + 1 < s.len() && s[j] == b'0' && (s[j + 1] == b'x' || s[j + 1] == b'X') {
        let mut k = j + 2;
        let mut val: u64 = 0;
        let mut any = false;
        while k < s.len() {
            if let Some(d) = hex_val(s[k]) {
                any = true;
                val = val.wrapping_mul(16).wrapping_add(d as u64);
                k += 1;
            } else {
                break;
            }
        }
        if any {
            let v = if neg { (val as f64) * -1.0 } else { val as f64 };
            return (v, k);
        }
        return (0.0, 0);
    }
    // decimal integer / fraction / exponent
    let mut mant = String::new();
    if neg {
        mant.push('-');
    }
    let mut digits = 0;
    while j < s.len() && s[j].is_ascii_digit() {
        mant.push(s[j] as char);
        j += 1;
        digits += 1;
    }
    if j < s.len() && s[j] == b'.' {
        mant.push('.');
        j += 1;
        while j < s.len() && s[j].is_ascii_digit() {
            mant.push(s[j] as char);
            j += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return (0.0, 0);
    }
    if j < s.len() && (s[j] == b'e' || s[j] == b'E') {
        let mut k = j + 1;
        let mut exp = String::new();
        if k < s.len() && (s[k] == b'+' || s[k] == b'-') {
            exp.push(s[k] as char);
            k += 1;
        }
        let mut edigits = 0;
        while k < s.len() && s[k].is_ascii_digit() {
            exp.push(s[k] as char);
            k += 1;
            edigits += 1;
        }
        if edigits > 0 {
            mant.push('e');
            mant.push_str(&exp);
            j = k;
        }
    }
    match mant.parse::<f64>() {
        Ok(v) => (v, j),
        Err(_) => (0.0, 0),
    }
}

/// Port of `LuaConf.lua_number2int`.
pub fn lua_number2int(d: f64) -> i32 {
    d as i32
}

/// Port of `LuaConf.lua_number2integer`.
pub fn lua_number2integer(n: f64) -> i32 {
    n as i32
}

// ** The `luai_num*` functions define the primitive operations over numbers.

pub fn luai_numadd(a: f64, b: f64) -> f64 {
    a + b
}

pub fn luai_numsub(a: f64, b: f64) -> f64 {
    a - b
}

pub fn luai_nummul(a: f64, b: f64) -> f64 {
    a * b
}

pub fn luai_numdiv(a: f64, b: f64) -> f64 {
    a / b
}

pub fn luai_nummod(a: f64, b: f64) -> f64 {
    a - (a / b).floor() * b
}

pub fn luai_numpow(a: f64, b: f64) -> f64 {
    a.powf(b)
}

pub fn luai_numunm(a: f64) -> f64 {
    -a
}

pub fn luai_numeq(a: f64, b: f64) -> bool {
    a == b
}

pub fn luai_numlt(a: f64, b: f64) -> bool {
    a < b
}

pub fn luai_numle(a: f64, b: f64) -> bool {
    a <= b
}

pub fn luai_numisnan(a: f64) -> bool {
    a.is_nan()
}

pub fn luai_apicheck(_L: &crate::lua_state::LuaState, _o: bool) {}

pub fn luai_userstateopen(_L: &mut crate::lua_state::LuaState) {}

pub fn luai_userstateclose(_L: &mut crate::lua_state::LuaState) {}

pub fn luai_userstatethread(
    _L: &mut crate::lua_state::LuaState,
    _L1: &mut crate::lua_state::LuaState,
) {
}

pub fn luai_userstatefree(_L: &mut crate::lua_state::LuaState) {}

pub fn luai_userstateresume(_L: &mut crate::lua_state::LuaState, _n: i32) {}

pub fn luai_userstateyield(_L: &mut crate::lua_state::LuaState, _n: i32) {}

pub const LUA_INTFRMLEN: &str = "l";

pub const LUA_MAXCAPTURES: usize = 32;
