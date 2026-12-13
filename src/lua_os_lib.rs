//! `lua_os_lib.rs` -- port of `java/src/kurumi/LuaOSLib.java`
//!
//! Standard Operating System library.  The Java implementation delegates dates
//! to `DateTimeProxy` (a .NET `DateTime` wrapper); this port uses `std::time`
//! (Unix epoch seconds) and a small, self-contained civil-calendar/strftime
//! implementation.  See `lua_conf.rs` for the numeric helpers.
//!
//! The Java code raises "strftime not implemented yet" for every non-`*t`
//! format; the commented-out `strftime` loop there is implemented here for the
//! C89 specifiers plus the common GNU ones (`%e`, `%F`, `%R`, `%T`, `%D`,
//! `%V`, `%G`, `%g`, `%u`, `%z`).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::lua::CFunction;
use crate::lua::*;
use crate::lua_api::*;
use crate::lua_aux_lib::*;
use crate::lua_do::LuaResult;
use crate::lua_state::LuaState;

// ** {======================================================================
// ** Time-zone support
// **
// ** The Java implementation gets the local time zone from `DateTime.Now`.
// ** `std` only exposes UTC, so on Windows we query the Win32 time-zone rules
// ** through a tiny FFI.  Everywhere else (or if the query fails) local time
// ** falls back to UTC.
// ** =======================================================================

#[cfg(windows)]
mod win_tz {
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct SystemTime {
        pub year: u16,
        pub month: u16,
        pub day_of_week: u16,
        pub day: u16,
        pub hour: u16,
        pub minute: u16,
        pub second: u16,
        pub milliseconds: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct TimeZoneInformation {
        pub bias: i32,
        pub standard_name: [u16; 32],
        pub standard_date: SystemTime,
        pub standard_bias: i32,
        pub daylight_name: [u16; 32],
        pub daylight_date: SystemTime,
        pub daylight_bias: i32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetTimeZoneInformation(info: *mut TimeZoneInformation) -> u32;
    }

    pub fn query() -> Option<TimeZoneInformation> {
        let mut info: TimeZoneInformation = unsafe { std::mem::zeroed() };
        let r = unsafe { GetTimeZoneInformation(&mut info) };
        if r == 0xffff_ffff {
            None
        } else {
            Some(info)
        }
    }
}

#[derive(Clone, Copy, Default)]
struct TzRule {
    month: i32,
    week: i32,
    dow: i32,
    hour: i32,
    minute: i32,
    second: i32,
}

struct TzData {
    /// Offset (seconds east of UTC) while standard time is in effect.
    std_offset: i32,
    /// Offset (seconds east of UTC) while daylight time is in effect.
    dst_offset: i32,
    has_dst: bool,
    dst_start: TzRule,
    dst_end: TzRule,
    std_name: String,
    dst_name: String,
}

fn utc_tz() -> TzData {
    TzData {
        std_offset: 0,
        dst_offset: 0,
        has_dst: false,
        dst_start: TzRule::default(),
        dst_end: TzRule::default(),
        std_name: "UTC".to_string(),
        dst_name: "UTC".to_string(),
    }
}

fn tz_data() -> &'static TzData {
    static TZ: OnceLock<TzData> = OnceLock::new();
    TZ.get_or_init(|| {
        #[cfg(windows)]
        {
            if let Some(info) = win_tz::query() {
                let has_dst = info.standard_date.month != 0 && info.daylight_date.month != 0;
                if has_dst {
                    let name = wide_to_string(&info.standard_name);
                    let dst_name = wide_to_string(&info.daylight_name);
                    return TzData {
                        std_offset: -((info.bias + info.standard_bias) * 60),
                        dst_offset: -((info.bias + info.daylight_bias) * 60),
                        has_dst: true,
                        dst_start: rule_from(&info.daylight_date),
                        dst_end: rule_from(&info.standard_date),
                        std_name: if name.is_empty() { "UTC".to_string() } else { name },
                        dst_name: if dst_name.is_empty() { "UTC".to_string() } else { dst_name },
                    };
                }
                let name = wide_to_string(&info.standard_name);
                return TzData {
                    std_offset: -(info.bias * 60),
                    dst_offset: -(info.bias * 60),
                    has_dst: false,
                    dst_start: TzRule::default(),
                    dst_end: TzRule::default(),
                    std_name: if name.is_empty() { "UTC".to_string() } else { name },
                    dst_name: "UTC".to_string(),
                };
            }
        }
        utc_tz()
    })
}

#[cfg(windows)]
fn rule_from(t: &win_tz::SystemTime) -> TzRule {
    // For a time-zone rule SYSTEMTIME, `wDay` holds the week of the month
    // (1..5, 5 = last) and `wDayOfWeek` the day of the week (0 = Sunday).
    TzRule {
        month: t.month as i32,
        week: t.day as i32,
        dow: t.day_of_week as i32,
        hour: t.hour as i32,
        minute: t.minute as i32,
        second: t.second as i32,
    }
}

#[cfg(windows)]
fn wide_to_string(w: &[u16]) -> String {
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n])
}

/// Local offset (seconds east) and DST flag for a UTC instant.
fn local_info(t: i64) -> (i32, bool) {
    let tz = tz_data();
    if !tz.has_dst {
        return (tz.std_offset, false);
    }
    let year = tm_from_epoch(t).year;
    let start_utc = rule_local_secs(year, &tz.dst_start) - tz.std_offset as i64;
    let end_utc = rule_local_secs(year, &tz.dst_end) - tz.dst_offset as i64;
    let is_dst = if start_utc <= end_utc {
        t >= start_utc && t < end_utc
    } else {
        t >= start_utc || t < end_utc
    };
    if is_dst {
        (tz.dst_offset, true)
    } else {
        (tz.std_offset, false)
    }
}

/// The UTC instant of a local wall-clock transition rule in `year`.
fn rule_local_secs(year: i32, r: &TzRule) -> i64 {
    if r.month < 1 || r.month > 12 {
        return 0;
    }
    let first_wday = weekday_of(year, r.month, 1);
    let mut day = 1 + ((r.dow - first_wday + 7) % 7) + (r.week - 1).max(0) * 7;
    let dim = days_in_month(year, r.month);
    while day > dim {
        day -= 7;
    }
    epoch_from_fields(year, r.month, day, r.hour, r.minute, r.second)
}

// ** }======================================================================

// ** {======================================================================
// ** Civil calendar helpers (Howard Hinnant's algorithms)
// ** =======================================================================

#[derive(Clone, Copy, Default)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    wday: i32, /* 0 = Sunday */
    yday: i32, /* 0 = January 1st */
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
        _ => 31,
    }
}

fn days_from_civil(y: i32, m: i32, d: i32) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64; // [0, 11]
    let doy = (153 * mp + 2) / 5 + d as i64 - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i32, i32, i32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    (
        (y + if m <= 2 { 1 } else { 0 }) as i32,
        m as i32,
        d as i32,
    )
}

fn weekday_of(y: i32, m: i32, d: i32) -> i32 {
    // 1970-01-01 was a Thursday (4).
    ((days_from_civil(y, m, d) + 4).rem_euclid(7)) as i32
}

/// Splits epoch seconds into UTC calendar fields.
fn tm_from_epoch(secs: i64) -> Tm {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (year, mon, mday) = civil_from_days(days);
    Tm {
        sec: (rem % 60) as i32,
        min: ((rem / 60) % 60) as i32,
        hour: (rem / 3600) as i32,
        mday,
        mon,
        year,
        wday: ((days + 4).rem_euclid(7)) as i32,
        yday: (days - days_from_civil(year, 1, 1)) as i32,
    }
}

/// Converts calendar fields (which may be out of range, like C `mktime`)
/// to epoch seconds, treating them as UTC.
fn epoch_from_fields(year: i32, mon: i32, day: i32, hour: i32, min: i32, sec: i32) -> i64 {
    let y = year as i64 + (mon as i64 - 1).div_euclid(12);
    let m0 = (mon as i64 - 1).rem_euclid(12); // 0..11
    let days = days_from_civil(y as i32, m0 as i32 + 1, 1) + day as i64 - 1;
    days * 86400 + hour as i64 * 3600 + min as i64 * 60 + sec as i64
}

fn epoch_from_local_fields(year: i32, mon: i32, day: i32, hour: i32, min: i32, sec: i32) -> i64 {
    let utc_guess = epoch_from_fields(year, mon, day, hour, min, sec);
    let (off1, _) = local_info(utc_guess);
    let t1 = utc_guess - off1 as i64;
    let (off2, _) = local_info(t1);
    utc_guess - off2 as i64
}

fn now_epoch() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

// ** }======================================================================

// ** {======================================================================
// ** strftime
// ** =======================================================================

const WDAY_ABBR: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const WDAY_FULL: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MON_ABBR: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MON_FULL: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn push_pad(out: &mut Vec<u8>, v: i64, width: usize, pad: u8) {
    let s = v.abs().to_string();
    let sign = if v < 0 { Some(b'-') } else { None };
    if let Some(sg) = sign {
        out.push(sg);
    }
    for _ in s.len()..width {
        out.push(pad);
    }
    out.extend_from_slice(s.as_bytes());
}

fn iso_week(tm: &Tm) -> (i32, i32) {
    let days = days_from_civil(tm.year, tm.mon, tm.mday);
    let iso_wday = if tm.wday == 0 { 7 } else { tm.wday as i64 };
    let thursday = days + (4 - iso_wday);
    let (iy, _, _) = civil_from_days(thursday);
    let week = ((thursday - days_from_civil(iy, 1, 1)) / 7 + 1) as i32;
    (iy, week)
}

/// Formats `tm` following the Java implementation's (commented-out) loop:
/// every `%X` pair is expanded and everything else is copied verbatim.
fn strftime(fmt: &[u8], tm: &Tm, offset: i32, tzname: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(fmt.len() + 32);
    let mut i = 0usize;
    while i < fmt.len() {
        if fmt[i] != b'%' {
            out.push(fmt[i]);
            i += 1;
            continue;
        }
        i += 1;
        if i >= fmt.len() {
            out.push(b'%');
            break;
        }
        let spec = fmt[i];
        i += 1;
        match spec {
            b'a' => out.extend_from_slice(WDAY_ABBR[(tm.wday as usize) % 7].as_bytes()),
            b'A' => out.extend_from_slice(WDAY_FULL[(tm.wday as usize) % 7].as_bytes()),
            b'b' | b'h' => out.extend_from_slice(MON_ABBR[(tm.mon as usize - 1) % 12].as_bytes()),
            b'B' => out.extend_from_slice(MON_FULL[(tm.mon as usize - 1) % 12].as_bytes()),
            b'c' => out.extend(strftime(b"%a %b %e %H:%M:%S %Y", tm, offset, tzname)),
            b'C' => push_pad(&mut out, tm.year as i64 / 100, 2, b'0'),
            b'd' => push_pad(&mut out, tm.mday as i64, 2, b'0'),
            b'D' => out.extend(strftime(b"%m/%d/%y", tm, offset, tzname)),
            b'e' => push_pad(&mut out, tm.mday as i64, 2, b' '),
            b'F' => out.extend(strftime(b"%Y-%m-%d", tm, offset, tzname)),
            b'g' => {
                let (iy, _) = iso_week(tm);
                push_pad(&mut out, (iy % 100) as i64, 2, b'0');
            }
            b'G' => {
                let (iy, _) = iso_week(tm);
                push_pad(&mut out, iy as i64, 4, b'0');
            }
            b'H' => push_pad(&mut out, tm.hour as i64, 2, b'0'),
            b'I' => {
                let mut h = tm.hour % 12;
                if h == 0 {
                    h = 12;
                }
                push_pad(&mut out, h as i64, 2, b'0');
            }
            b'j' => push_pad(&mut out, tm.yday as i64 + 1, 3, b'0'),
            b'm' => push_pad(&mut out, tm.mon as i64, 2, b'0'),
            b'M' => push_pad(&mut out, tm.min as i64, 2, b'0'),
            b'n' => out.push(b'\n'),
            b'p' => out.extend_from_slice(if tm.hour < 12 { b"AM" } else { b"PM" }),
            b'r' => out.extend(strftime(b"%I:%M:%S %p", tm, offset, tzname)),
            b'R' => out.extend(strftime(b"%H:%M", tm, offset, tzname)),
            b'S' => push_pad(&mut out, tm.sec as i64, 2, b'0'),
            b't' => out.push(b'\t'),
            b'T' => out.extend(strftime(b"%H:%M:%S", tm, offset, tzname)),
            b'u' => {
                let wd = if tm.wday == 0 { 7 } else { tm.wday };
                push_pad(&mut out, wd as i64, 1, b'0');
            }
            b'U' => {
                let week = (tm.yday + 7 - tm.wday) / 7;
                push_pad(&mut out, week as i64, 2, b'0');
            }
            b'V' => {
                let (_, week) = iso_week(tm);
                push_pad(&mut out, week as i64, 2, b'0');
            }
            b'w' => push_pad(&mut out, tm.wday as i64, 1, b'0'),
            b'W' => {
                let week = (tm.yday + 7 - ((tm.wday + 6) % 7)) / 7;
                push_pad(&mut out, week as i64, 2, b'0');
            }
            b'x' => out.extend(strftime(b"%m/%d/%y", tm, offset, tzname)),
            b'X' => out.extend(strftime(b"%H:%M:%S", tm, offset, tzname)),
            b'y' => push_pad(&mut out, (tm.year % 100) as i64, 2, b'0'),
            b'Y' => push_pad(&mut out, tm.year as i64, 4, b'0'),
            b'z' => {
                let sign = if offset < 0 { b'-' } else { b'+' };
                let a = offset.abs();
                out.push(sign);
                push_pad(&mut out, (a / 3600) as i64, 2, b'0');
                push_pad(&mut out, ((a / 60) % 60) as i64, 2, b'0');
            }
            b'Z' => out.extend_from_slice(tzname.as_bytes()),
            b'%' => out.push(b'%'),
            other => {
                out.push(b'%');
                out.push(other);
            }
        }
    }
    out
}

// ** }======================================================================

// ** {======================================================================
// ** os library functions
// ** =======================================================================

fn os_pushresult(
    L: &mut LuaState,
    ok: bool,
    filename: Option<&str>,
    err: Option<&std::io::Error>,
) -> i32 {
    if ok {
        lua_pushboolean(L, true);
        return 1;
    }
    let (msg, en) = match err {
        Some(e) => (e.to_string(), e.raw_os_error().unwrap_or(0)),
        None => ("unknown error".to_string(), 0),
    };
    lua_pushnil(L);
    match filename {
        Some(f) => lua_pushstring(L, &format!("{}: {}", f, msg)),
        None => lua_pushstring(L, &msg),
    }
    lua_pushinteger(L, en);
    3
}

fn os_execute(L: &mut LuaState) -> LuaResult<i32> {
    if lua_type(L, 1) <= 0 {
        // `system(NULL)`: is a command processor available?
        lua_pushinteger(L, 1);
        return Ok(1);
    }
    let cmd = lua_l_checkstring(L, 1)?;
    let line = cmd.to_string_lossy().into_owned();
    if line.is_empty() {
        lua_pushinteger(L, 0);
        return Ok(1);
    }
    #[cfg(windows)]
    let status = {
        let mut c = std::process::Command::new("cmd");
        c.arg("/C").arg(&line);
        c.status()
    };
    #[cfg(not(windows))]
    let status = {
        let mut c = std::process::Command::new("sh");
        c.arg("-c").arg(&line);
        c.status()
    };
    match status {
        Ok(s) => lua_pushinteger(L, s.code().unwrap_or(-1)),
        Err(_) => lua_pushinteger(L, -1),
    }
    Ok(1)
}

fn os_remove(L: &mut LuaState) -> LuaResult<i32> {
    let filename = lua_l_checkstring(L, 1)?;
    let name = filename.to_string_lossy().into_owned();
    let res = if std::path::Path::new(&name).is_dir() {
        std::fs::remove_dir(&name)
    } else {
        std::fs::remove_file(&name)
    };
    match res {
        Ok(()) => Ok(os_pushresult(L, true, None, None)),
        Err(e) => Ok(os_pushresult(L, false, Some(&name), Some(&e))),
    }
}

fn os_rename(L: &mut LuaState) -> LuaResult<i32> {
    let from = lua_l_checkstring(L, 1)?;
    let to = lua_l_checkstring(L, 2)?;
    let fromname = from.to_string_lossy().into_owned();
    let toname = to.to_string_lossy().into_owned();
    match std::fs::rename(&fromname, &toname) {
        Ok(()) => Ok(os_pushresult(L, true, None, None)),
        Err(e) => Ok(os_pushresult(L, false, Some(&fromname), Some(&e))),
    }
}

static TMP_COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_candidate(dir: &std::path::Path) -> std::path::PathBuf {
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    dir.join(format!("lua_{}_{}_{}", std::process::id(), nanos, n))
}

/// Directories to try when creating temporary files.  The second entry is a
/// fallback for confined environments where the system temp directory is not
/// writable by the interpreter.
fn temp_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = vec![std::env::temp_dir()];
    if let Ok(cwd) = std::env::current_dir() {
        if !dirs.contains(&cwd) {
            dirs.push(cwd);
        }
    }
    dirs
}

fn os_tmpname(L: &mut LuaState) -> LuaResult<i32> {
    let mut last_err: Option<std::io::Error> = None;
    for dir in temp_dirs() {
        for _ in 0..50 {
            let path = temp_candidate(&dir);
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(_file) => {
                    let name = path.to_string_lossy().into_owned();
                    lua_pushstring(L, &name);
                    return Ok(1);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    last_err = Some(e);
                    break;
                }
            }
        }
    }
    Err(lua_l_error_msg(
        L,
        &format!(
            "unable to generate a unique filename: {}",
            match last_err {
                Some(e) => e.to_string(),
                None => "too many attempts".to_string(),
            }
        ),
    ))
}

fn os_getenv(L: &mut LuaState) -> LuaResult<i32> {
    let name = lua_l_checkstring(L, 1)?;
    let key = name.to_string_lossy().into_owned();
    match std::env::var_os(&key) {
        Some(v) => lua_pushstring(L, &v.to_string_lossy()),
        None => lua_pushnil(L),
    }
    Ok(1)
}

static CLOCK_START: OnceLock<Instant> = OnceLock::new();

fn os_clock(L: &mut LuaState) -> LuaResult<i32> {
    let start = CLOCK_START.get_or_init(Instant::now);
    lua_pushnumber(L, start.elapsed().as_secs_f64());
    Ok(1)
}

fn setfield_int(L: &mut LuaState, key: &str, value: i32) -> LuaResult<()> {
    lua_pushinteger(L, value);
    lua_setfield(L, -2, key)
}

fn setboolfield(L: &mut LuaState, key: &str, value: bool) -> LuaResult<()> {
    lua_pushboolean(L, value);
    lua_setfield(L, -2, key)
}

fn getfield_int(L: &mut LuaState, key: &str, d: i32) -> LuaResult<i32> {
    lua_getfield(L, -1, key)?;
    if lua_isnumber(L, -1) {
        let res = lua_tointeger(L, -1);
        lua_pop(L, 1);
        Ok(res)
    } else {
        lua_pop(L, 1);
        if d < 0 {
            return Err(lua_l_error_msg(
                L,
                &format!("field '{}' missing in date table", key),
            ));
        }
        Ok(d)
    }
}

fn getboolfield(L: &mut LuaState, key: &str) -> LuaResult<i32> {
    lua_getfield(L, -1, key)?;
    let res = if lua_isnil(L, -1) {
        -1
    } else if lua_toboolean(L, -1) {
        1
    } else {
        0
    };
    lua_pop(L, 1);
    Ok(res)
}

fn os_date(L: &mut LuaState) -> LuaResult<i32> {
    let fmt_string = lua_l_optstring(L, 1, "%c")?;
    let mut fmt: &[u8] = &fmt_string.bytes;
    let mut utc = false;
    if fmt.first() == Some(&b'!') {
        utc = true;
        fmt = &fmt[1..]; // skip `!'
    }
    let t: i64 = if lua_type(L, 2) <= 0 {
        now_epoch()
    } else {
        lua_l_checknumber(L, 2)? as i64
    };
    if fmt == b"*t" {
        let (local_secs, is_dst) = if utc {
            (t, false)
        } else {
            let (off, dst) = local_info(t);
            (t + off as i64, dst)
        };
        let tm = tm_from_epoch(local_secs);
        lua_createtable(L, 0, 9); // 9 = number of fields
        setfield_int(L, "sec", tm.sec)?;
        setfield_int(L, "min", tm.min)?;
        setfield_int(L, "hour", tm.hour)?;
        setfield_int(L, "day", tm.mday)?;
        setfield_int(L, "month", tm.mon)?;
        setfield_int(L, "year", tm.year)?;
        setfield_int(L, "wday", tm.wday + 1)?; // 1..7, Sunday = 1
        setfield_int(L, "yday", tm.yday + 1)?; // 1..366
        setboolfield(L, "isdst", is_dst)?;
        return Ok(1);
    }
    let (local_secs, offset, is_dst) = if utc {
        (t, 0, false)
    } else {
        let (off, dst) = local_info(t);
        (t + off as i64, off, dst)
    };
    let tm = tm_from_epoch(local_secs);
    let tz = tz_data();
    let name = if utc {
        "UTC"
    } else if is_dst {
        &tz.dst_name
    } else {
        &tz.std_name
    };
    let out = strftime(fmt, &tm, offset, name);
    lua_pushlstring(L, &out);
    Ok(1)
}

fn os_time(L: &mut LuaState) -> LuaResult<i32> {
    if lua_type(L, 1) <= 0 {
        // called without args?
        lua_pushnumber(L, now_epoch() as f64);
        return Ok(1);
    }
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    lua_settop(L, 1); // make sure table is at the top
    let sec = getfield_int(L, "sec", 0)?;
    let min = getfield_int(L, "min", 0)?;
    let hour = getfield_int(L, "hour", 12)?;
    let day = getfield_int(L, "day", -1)?;
    let month = getfield_int(L, "month", -1)?;
    let year = getfield_int(L, "year", -1)?;
    let _isdst = getboolfield(L, "isdst")?; // mktime hint; rules decide
    lua_pushnumber(L, epoch_from_local_fields(year, month, day, hour, min, sec) as f64);
    Ok(1)
}

fn os_difftime(L: &mut LuaState) -> LuaResult<i32> {
    let t1 = lua_l_checknumber(L, 1)?;
    let t2 = lua_l_optnumber(L, 2, 0.0)?;
    lua_pushnumber(L, (t1 as i64 - t2 as i64) as f64);
    Ok(1)
}

fn os_setlocale(L: &mut LuaState) -> LuaResult<i32> {
    // locale support is not implemented (mirrors the Java/unsupported branch)
    if lua_type(L, 1) <= 0 {
        lua_pushstring(L, "C");
        return Ok(1);
    }
    let l = lua_l_checkstring(L, 1)?;
    if l.bytes == b"C" || l.bytes == b"POSIX" || l.bytes.is_empty() {
        lua_pushstring(L, "C");
        Ok(1)
    } else {
        lua_pushnil(L); // failed to change locale
        Ok(1)
    }
}

fn os_exit(L: &mut LuaState) -> LuaResult<i32> {
    let code = lua_l_optinteger(L, 1, 0)?;
    std::process::exit(code)
}

// ** }======================================================================

static OS_FUNCS: &[(&str, CFunction)] = &[
    ("clock", os_clock),
    ("date", os_date),
    ("difftime", os_difftime),
    ("execute", os_execute),
    ("exit", os_exit),
    ("getenv", os_getenv),
    ("remove", os_remove),
    ("rename", os_rename),
    ("setlocale", os_setlocale),
    ("time", os_time),
    ("tmpname", os_tmpname),
];

pub fn luaopen_os(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_register(L, Some("os"), OS_FUNCS)?;
    Ok(1)
}
