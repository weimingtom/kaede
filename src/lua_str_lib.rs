//! `lua_str_lib.rs` -- port of `java/src/kurumi/LuaStrLib.java`
//!
//! Standard library for string operations and pattern matching.
//!
//! The pattern matching engine is a direct port of the Lua 5.1 C
//! implementation (which is what the Java sources follow).  Instead of the
//! `CharPtr` machinery of the Java port we use byte slices plus indices:
//! the source string is `&[u8]`, a pattern is a byte slice that is treated
//! as NUL-terminated (index `>= len` reads as `0`), and captures are stored
//! as `(init, len)` offsets into the source string.

use crate::clib;
use crate::lua::*;
use crate::lua_api::*;
use crate::lua_aux_lib::*;
use crate::lua_conf::lua_ql;
use crate::lua_do::LuaResult;
use crate::lua_object::clvalue;
use crate::lua_state::LuaState;

// ** {======================================================
// ** String library functions
// ** =======================================================

fn posrelat(pos: i32, len: i32) -> i32 {
    // relative string position: negative means back from end
    let mut p = pos as i64;
    if p < 0 {
        p += len as i64 + 1;
    }
    if p < 0 {
        0
    } else if p > i32::MAX as i64 {
        i32::MAX
    } else {
        p as i32
    }
}

fn str_len(L: &mut LuaState) -> LuaResult<i32> {
    let s = lua_l_checkstring(L, 1)?;
    lua_pushinteger(L, s.bytes.len() as i32);
    Ok(1)
}

fn str_sub(L: &mut LuaState) -> LuaResult<i32> {
    let s = lua_l_checkstring(L, 1)?;
    let l = s.bytes.len() as i32;
    let mut start = posrelat(lua_l_checkinteger(L, 2)?, l);
    let mut end = posrelat(lua_l_optinteger(L, 3, -1)?, l);
    if start < 1 {
        start = 1;
    }
    if end > l {
        end = l;
    }
    if start <= end {
        lua_pushlstring(L, &s.bytes[(start - 1) as usize..end as usize]);
    } else {
        lua_pushlstring(L, b"");
    }
    Ok(1)
}

fn str_reverse(L: &mut LuaState) -> LuaResult<i32> {
    let s = lua_l_checkstring(L, 1)?;
    let mut out = s.bytes.clone();
    out.reverse();
    lua_pushlstring(L, &out);
    Ok(1)
}

fn str_lower(L: &mut LuaState) -> LuaResult<i32> {
    let s = lua_l_checkstring(L, 1)?;
    let out: Vec<u8> = s.bytes.iter().map(|&c| clib::tolower(c)).collect();
    lua_pushlstring(L, &out);
    Ok(1)
}

fn str_upper(L: &mut LuaState) -> LuaResult<i32> {
    let s = lua_l_checkstring(L, 1)?;
    let out: Vec<u8> = s.bytes.iter().map(|&c| clib::toupper(c)).collect();
    lua_pushlstring(L, &out);
    Ok(1)
}

fn str_rep(L: &mut LuaState) -> LuaResult<i32> {
    let s = lua_l_checkstring(L, 1)?;
    let n = lua_l_checkinteger(L, 2)?;
    let mut out: Vec<u8> = Vec::new();
    if n > 0 && !s.bytes.is_empty() {
        match s.bytes.len().checked_mul(n as usize) {
            Some(total) => {
                if out.try_reserve_exact(total).is_err() {
                    return Err(lua_l_error_msg(L, "not enough memory"));
                }
            }
            None => return Err(lua_l_error_msg(L, "not enough memory")),
        }
        for _ in 0..n {
            out.extend_from_slice(&s.bytes);
        }
    }
    lua_pushlstring(L, &out);
    Ok(1)
}

fn str_byte(L: &mut LuaState) -> LuaResult<i32> {
    let s = lua_l_checkstring(L, 1)?;
    let l = s.bytes.len() as i32;
    let posi = posrelat(lua_l_optinteger(L, 2, 1)?, l);
    let pose = posrelat(lua_l_optinteger(L, 3, posi)?, l);
    let posi = if posi <= 0 { 1 } else { posi };
    let pose = if pose > l { l } else { pose };
    if posi > pose {
        return Ok(0); // empty interval; return no values
    }
    let n = pose - posi + 1;
    if posi as i64 + n as i64 <= pose as i64 {
        // overflow?
        return Err(lua_l_error_msg(L, "string slice too long"));
    }
    lua_l_checkstack(L, n, "string slice too long")?;
    for i in 0..n {
        let idx = (posi + i - 1) as usize;
        lua_pushinteger(L, s.bytes[idx] as i32);
    }
    Ok(n)
}

fn str_char(L: &mut LuaState) -> LuaResult<i32> {
    let n = lua_gettop(L); // number of arguments
    let mut b = LuaLBuffer::new();
    for i in 1..=n {
        let c = lua_l_checkinteger(L, i)?;
        lua_l_argcheck(L, (0..=255).contains(&c), i, "invalid value")?;
        b.add_char(c as u8);
    }
    b.push_result(L);
    Ok(1)
}

fn str_dump(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checktype(L, 1, LUA_TFUNCTION)?;
    lua_settop(L, 1);
    let fv = L.reg_get(L.base); // argument 1
    let cl = clvalue(&fv);
    let proto = match cl.p.clone() {
        Some(p) => p,
        None => return Err(lua_l_error_msg(L, "unable to dump given function")),
    };
    match crate::lua_dump::lua_u_dump(&proto) {
        Ok(bytes) => {
            lua_pushlstring(L, &bytes);
            Ok(1)
        }
        Err(msg) => Err(lua_l_error_msg(L, &msg)),
    }
}

// ** }======================================================

// ** {======================================================
// ** PATTERN MATCHING
// ** =======================================================

const CAP_UNFINISHED: isize = -1;
const CAP_POSITION: isize = -2;

const L_ESC: u8 = b'%';
const SPECIALS: &[u8] = b"^$*+?.([%-";

const MAX_CAPTURES: usize = crate::lua_conf::LUA_MAXCAPTURES;

#[derive(Clone, Copy)]
struct Capture {
    init: usize,
    len: isize,
}

const NO_CAPTURE: Capture = Capture { init: 0, len: 0 };

struct MatchState<'a> {
    src: &'a [u8],
    src_end: usize,
    level: usize,
    capture: [Capture; MAX_CAPTURES],
}

impl<'a> MatchState<'a> {
    fn new(src: &'a [u8]) -> MatchState<'a> {
        MatchState {
            src,
            src_end: src.len(),
            level: 0,
            capture: [NO_CAPTURE; MAX_CAPTURES],
        }
    }
}

/// Reads a pattern byte; a missing byte or an embedded NUL reads as `'\0'`,
/// which is how the C implementation sees the end of a pattern.
#[inline]
fn pc(p: &[u8], i: usize) -> u8 {
    p.get(i).copied().unwrap_or(0)
}

fn check_capture(L: &mut LuaState, ms: &MatchState, l: u8) -> LuaResult<usize> {
    let idx = l as i32 - b'1' as i32;
    if idx < 0 || idx >= ms.level as i32 || ms.capture[idx as usize].len == CAP_UNFINISHED {
        return Err(lua_l_error_msg(L, "invalid capture index"));
    }
    Ok(idx as usize)
}

fn capture_to_close(L: &mut LuaState, ms: &MatchState) -> LuaResult<usize> {
    let mut level = ms.level as i32;
    level -= 1;
    while level >= 0 {
        if ms.capture[level as usize].len == CAP_UNFINISHED {
            return Ok(level as usize);
        }
        level -= 1;
    }
    Err(lua_l_error_msg(L, "invalid pattern capture"))
}

fn classend(L: &mut LuaState, _ms: &MatchState, p: &[u8], pi: usize) -> LuaResult<usize> {
    let c = pc(p, pi);
    let mut i = pi + 1;
    match c {
        L_ESC => {
            if pc(p, i) == 0 {
                return Err(lua_l_error_msg(
                    L,
                    &format!("malformed pattern (ends with {})", lua_ql("%")),
                ));
            }
            Ok(i + 1)
        }
        b'[' => {
            if pc(p, i) == b'^' {
                i += 1;
            }
            loop {
                // look for a `]'
                if pc(p, i) == 0 {
                    return Err(lua_l_error_msg(
                        L,
                        &format!("malformed pattern (missing {})", lua_ql("]")),
                    ));
                }
                let c = pc(p, i);
                i += 1;
                if c == L_ESC && pc(p, i) != 0 {
                    i += 1; // skip escapes (e.g. `%]')
                }
                if pc(p, i) == b']' {
                    return Ok(i + 1);
                }
            }
        }
        _ => Ok(i),
    }
}

fn match_class(c: u8, cl: u8) -> i32 {
    let res = match clib::tolower(cl) {
        b'a' => clib::isalpha(c),
        b'c' => clib::iscntrl(c),
        b'd' => clib::isdigit(c),
        b'l' => clib::islower(c),
        b'p' => clib::ispunct(c),
        b's' => clib::isspace(c),
        b'u' => clib::isupper(c),
        b'w' => clib::isalnum(c),
        b'x' => clib::isxdigit(c),
        b'z' => c == 0,
        _ => return if cl == c { 1 } else { 0 },
    };
    if clib::islower(cl) {
        if res {
            1
        } else {
            0
        }
    } else if !res {
        1
    } else {
        0
    }
}

/// `p` points at the `'['`; `ec` is the index of the closing `']'`.
fn matchbracketclass(c: u8, p: &[u8], pi: usize, ec: usize) -> i32 {
    let mut sig = 1;
    let mut i = pi + 1;
    if pc(p, i) == b'^' {
        sig = 0;
        i += 1; // skip the `^'
    }
    while i < ec {
        if pc(p, i) == L_ESC {
            i += 1;
            if match_class(c, pc(p, i)) != 0 {
                return sig;
            }
        } else if pc(p, i + 1) == b'-' && i + 2 < ec {
            i += 2;
            if pc(p, i - 2) <= c && c <= pc(p, i) {
                return sig;
            }
        } else if pc(p, i) == c {
            return sig;
        }
        i += 1;
    }
    if sig == 0 {
        1
    } else {
        0
    }
}

fn singlematch(c: u8, p: &[u8], pi: usize, ep: usize) -> i32 {
    match pc(p, pi) {
        b'.' => 1, // matches any char
        L_ESC => match_class(c, pc(p, pi + 1)),
        b'[' => matchbracketclass(c, p, pi, ep - 1),
        _ => {
            if pc(p, pi) == c {
                1
            } else {
                0
            }
        }
    }
}

fn matchbalance(
    L: &mut LuaState,
    ms: &MatchState,
    s: usize,
    p: &[u8],
    pi: usize,
) -> LuaResult<Option<usize>> {
    if pc(p, pi) == 0 || pc(p, pi + 1) == 0 {
        return Err(lua_l_error_msg(L, "unbalanced pattern"));
    }
    if pc(ms.src, s) != pc(p, pi) {
        return Ok(None);
    }
    let b = pc(p, pi);
    let e = pc(p, pi + 1);
    let mut cont = 1i32;
    let mut s = s;
    loop {
        s += 1;
        if s >= ms.src_end {
            break;
        }
        if ms.src[s] == e {
            cont -= 1;
            if cont == 0 {
                return Ok(Some(s + 1));
            }
        } else if ms.src[s] == b {
            cont += 1;
        }
    }
    Ok(None) // string ends out of balance
}

fn max_expand(
    L: &mut LuaState,
    ms: &mut MatchState,
    s: usize,
    p: &[u8],
    pi: usize,
    ep: usize,
) -> LuaResult<Option<usize>> {
    let mut i = 0usize; // counts maximum expand for item
    while s + i < ms.src_end && singlematch(ms.src[s + i], p, pi, ep) != 0 {
        i += 1;
    }
    // keeps trying to match with the maximum repetitions
    loop {
        if let Some(res) = do_match(L, ms, s + i, p, ep + 1)? {
            return Ok(Some(res));
        }
        if i == 0 {
            break;
        }
        i -= 1; // else didn't match; reduce 1 repetition to try again
    }
    Ok(None)
}

fn min_expand(
    L: &mut LuaState,
    ms: &mut MatchState,
    s: usize,
    p: &[u8],
    pi: usize,
    ep: usize,
) -> LuaResult<Option<usize>> {
    let mut s = s;
    loop {
        if let Some(res) = do_match(L, ms, s, p, ep + 1)? {
            return Ok(Some(res));
        } else if s < ms.src_end && singlematch(ms.src[s], p, pi, ep) != 0 {
            s += 1; // try with one more repetition
        } else {
            return Ok(None);
        }
    }
}

fn start_capture(
    L: &mut LuaState,
    ms: &mut MatchState,
    s: usize,
    p: &[u8],
    pi: usize,
    what: isize,
) -> LuaResult<Option<usize>> {
    let level = ms.level;
    if level >= MAX_CAPTURES {
        return Err(lua_l_error_msg(L, "too many captures"));
    }
    ms.capture[level].init = s;
    ms.capture[level].len = what;
    ms.level = level + 1;
    let res = do_match(L, ms, s, p, pi)?;
    if res.is_none() {
        // match failed? undo capture
        ms.level -= 1;
    }
    Ok(res)
}

fn end_capture(
    L: &mut LuaState,
    ms: &mut MatchState,
    s: usize,
    p: &[u8],
    pi: usize,
) -> LuaResult<Option<usize>> {
    let l = capture_to_close(L, ms)?;
    ms.capture[l].len = (s - ms.capture[l].init) as isize; // close capture
    let res = do_match(L, ms, s, p, pi)?;
    if res.is_none() {
        // match failed? undo capture
        ms.capture[l].len = CAP_UNFINISHED;
    }
    Ok(res)
}

fn match_capture(
    L: &mut LuaState,
    ms: &MatchState,
    s: usize,
    l: u8,
) -> LuaResult<Option<usize>> {
    let l = check_capture(L, ms, l)?;
    let len = ms.capture[l].len;
    if len < 0 {
        // a position capture has no contents to compare
        return Ok(None);
    }
    let len = len as usize;
    if ms.src_end - s >= len
        && ms.src[ms.capture[l].init..ms.capture[l].init + len] == ms.src[s..s + len]
    {
        Ok(Some(s + len))
    } else {
        Ok(None)
    }
}

/// Result of the "default" branch of `match`: either a final result or
/// "continue matching at (s, p)" (the C code's `goto init`).
enum MatchStep {
    Done(Option<usize>),
    Again(usize, usize),
}

fn match_dflt(
    L: &mut LuaState,
    ms: &mut MatchState,
    s: usize,
    p: &[u8],
    pi: usize,
) -> LuaResult<MatchStep> {
    let ep = classend(L, ms, p, pi)?; // points to what is next
    let m = s < ms.src_end && singlematch(pc(ms.src, s), p, pi, ep) != 0;
    match pc(p, ep) {
        b'?' => {
            // optional
            if m {
                if let Some(res) = do_match(L, ms, s + 1, p, ep + 1)? {
                    return Ok(MatchStep::Done(Some(res)));
                }
            }
            Ok(MatchStep::Again(s, ep + 1))
        }
        b'*' => Ok(MatchStep::Done(max_expand(L, ms, s, p, pi, ep)?)),
        b'+' => {
            if m {
                Ok(MatchStep::Done(max_expand(L, ms, s + 1, p, pi, ep)?))
            } else {
                Ok(MatchStep::Done(None))
            }
        }
        b'-' => Ok(MatchStep::Done(min_expand(L, ms, s, p, pi, ep)?)),
        _ => {
            if !m {
                Ok(MatchStep::Done(None))
            } else {
                Ok(MatchStep::Again(s + 1, ep))
            }
        }
    }
}

fn do_match(
    L: &mut LuaState,
    ms: &mut MatchState,
    s: usize,
    p: &[u8],
    pi: usize,
) -> LuaResult<Option<usize>> {
    let mut s = s;
    let mut pi = pi;
    loop {
        let dflt: bool;
        match pc(p, pi) {
            b'(' => {
                // start capture
                if pc(p, pi + 1) == b')' {
                    // position capture?
                    return start_capture(L, ms, s, p, pi + 2, CAP_POSITION);
                } else {
                    return start_capture(L, ms, s, p, pi + 1, CAP_UNFINISHED);
                }
            }
            b')' => return end_capture(L, ms, s, p, pi + 1), // end capture
            L_ESC => {
                let c = pc(p, pi + 1);
                if c == b'b' {
                    // balanced string?
                    match matchbalance(L, ms, s, p, pi + 2)? {
                        None => return Ok(None),
                        Some(ns) => {
                            s = ns;
                            pi += 4;
                            continue;
                        }
                    }
                } else if c == b'f' {
                    // frontier?
                    pi += 2;
                    if pc(p, pi) != b'[' {
                        return Err(lua_l_error_msg(
                            L,
                            &format!("missing {} after {} in pattern", lua_ql("["), lua_ql("%f")),
                        ));
                    }
                    let ep = classend(L, ms, p, pi)?; // points to what is next
                    let previous = if s == 0 { 0 } else { ms.src[s - 1] };
                    if matchbracketclass(previous, p, pi, ep - 1) != 0
                        || matchbracketclass(pc(ms.src, s), p, pi, ep - 1) == 0
                    {
                        return Ok(None);
                    }
                    pi = ep;
                    continue;
                } else if clib::isdigit(c) {
                    // capture results (%0-%9)?
                    match match_capture(L, ms, s, c)? {
                        None => return Ok(None),
                        Some(ns) => {
                            s = ns;
                            pi += 2;
                            continue;
                        }
                    }
                } else {
                    dflt = true;
                }
            }
            b'\0' => return Ok(Some(s)), // end of pattern
            b'$' => {
                if pc(p, pi + 1) == 0 {
                    // is the `$' the last char in pattern?
                    return Ok(if s == ms.src_end { Some(s) } else { None });
                }
                dflt = true;
            }
            _ => dflt = true,
        }
        if dflt {
            match match_dflt(L, ms, s, p, pi)? {
                MatchStep::Done(r) => return Ok(r),
                MatchStep::Again(ns, npi) => {
                    s = ns;
                    pi = npi;
                }
            }
        }
    }
}

/// Plain substring search (port of `lmemfind`); returns an offset in `hay`.
fn lmemfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0); // empty strings are everywhere
    }
    if needle.len() > hay.len() {
        return None; // avoids a negative `l1'
    }
    let first = needle[0];
    let last = hay.len() - needle.len();
    let mut i = 0usize;
    while i <= last {
        if hay[i] == first && &hay[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn push_onecapture(
    L: &mut LuaState,
    ms: &MatchState,
    i: usize,
    s: Option<usize>,
    e: usize,
) -> LuaResult<()> {
    if i >= ms.level {
        if i == 0 {
            // ms.level == 0, too
            let s = s.unwrap_or(0);
            lua_pushlstring(L, &ms.src[s..e]); // add whole match
        } else {
            return Err(lua_l_error_msg(L, "invalid capture index"));
        }
    } else {
        let l = ms.capture[i].len;
        if l == CAP_UNFINISHED {
            return Err(lua_l_error_msg(L, "unfinished capture"));
        }
        if l == CAP_POSITION {
            lua_pushinteger(L, ms.capture[i].init as i32 + 1);
        } else {
            let init = ms.capture[i].init;
            lua_pushlstring(L, &ms.src[init..init + l as usize]);
        }
    }
    Ok(())
}

fn push_captures(
    L: &mut LuaState,
    ms: &MatchState,
    s: Option<usize>,
    e: usize,
) -> LuaResult<i32> {
    let nlevels = if ms.level == 0 && s.is_some() {
        1
    } else {
        ms.level
    };
    lua_l_checkstack(L, nlevels as i32, "too many captures")?;
    for i in 0..nlevels {
        push_onecapture(L, ms, i, s, e)?;
    }
    Ok(nlevels as i32) // number of strings pushed
}

fn str_find_aux(L: &mut LuaState, find: bool) -> LuaResult<i32> {
    let s = lua_l_checkstring(L, 1)?;
    let p = lua_l_checkstring(L, 2)?;
    let l1 = s.bytes.len() as i32;
    let l2 = p.bytes.len() as i32;
    let mut init = posrelat(lua_l_optinteger(L, 3, 1)?, l1) - 1;
    if init < 0 {
        init = 0;
    } else if init > l1 {
        init = l1;
    }
    let pattern_has_special = {
        let pz = &p.bytes[..p.bytes.iter().position(|&c| c == 0).unwrap_or(p.bytes.len())];
        pz.iter().any(|c| SPECIALS.contains(c))
    };
    if find && (lua_toboolean(L, 4) || !pattern_has_special) {
        // explicit request? or no special characters? do a plain search
        let hay = &s.bytes[init as usize..];
        if let Some(off) = lmemfind(hay, &p.bytes[..l2 as usize]) {
            let pos = init as usize + off;
            lua_pushinteger(L, pos as i32 + 1);
            lua_pushinteger(L, (pos + l2 as usize) as i32);
            return Ok(2);
        }
    } else {
        let mut pi = 0usize;
        let mut anchor = false;
        if pc(&p.bytes, 0) == b'^' {
            pi = 1;
            anchor = true;
        }
        let mut s1 = init as usize;
        let mut ms = MatchState::new(&s.bytes);
        loop {
            ms.level = 0;
            if let Some(res) = do_match(L, &mut ms, s1, &p.bytes, pi)? {
                if find {
                    lua_pushinteger(L, s1 as i32 + 1); // start
                    lua_pushinteger(L, res as i32); // end
                    let n = push_captures(L, &ms, None, 0)?;
                    return Ok(n + 2);
                } else {
                    return push_captures(L, &ms, Some(s1), res);
                }
            }
            s1 += 1;
            if s1 > ms.src_end || anchor {
                break;
            }
        }
    }
    lua_pushnil(L); // not found
    Ok(1)
}

fn str_find(L: &mut LuaState) -> LuaResult<i32> {
    str_find_aux(L, true)
}

fn str_match(L: &mut LuaState) -> LuaResult<i32> {
    str_find_aux(L, false)
}

fn gmatch_aux(L: &mut LuaState) -> LuaResult<i32> {
    let s = match lua_tolstring(L, lua_upvalueindex(1)) {
        Some(s) => s,
        None => return Err(lua_l_error_msg(L, "string expected")),
    };
    let p = lua_l_checkstring(L, lua_upvalueindex(2))?;
    // The iteration position lives in a one-element table kept as the third
    // upvalue (C closures cannot have their upvalues replaced through
    // `lua_replace` in this port, so an integer upvalue would not work).
    lua_pushvalue(L, lua_upvalueindex(3));
    lua_rawgeti(L, -1, 1)?;
    let pos = lua_tointeger(L, -1);
    lua_pop(L, 2);
    let mut src = if pos < 0 { 0 } else { pos as usize };
    let mut ms = MatchState::new(&s.bytes);
    while src <= ms.src_end {
        ms.level = 0;
        if let Some(e) = do_match(L, &mut ms, src, &p.bytes, 0)? {
            let mut newstart = e;
            if e == src {
                newstart += 1; // empty match? go at least one position
            }
            lua_pushvalue(L, lua_upvalueindex(3));
            lua_pushinteger(L, newstart as i32);
            lua_rawseti(L, -2, 1)?;
            lua_pop(L, 1);
            return push_captures(L, &ms, Some(src), e);
        }
        src += 1;
    }
    Ok(0) // not found
}

fn gmatch(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checkstring(L, 1)?;
    lua_l_checkstring(L, 2)?;
    lua_settop(L, 2);
    lua_createtable(L, 1, 0);
    lua_pushinteger(L, 0);
    lua_rawseti(L, -2, 1)?;
    lua_pushcclosure(L, gmatch_aux, 3);
    Ok(1)
}

fn gfind_nodef(L: &mut LuaState) -> LuaResult<i32> {
    Err(lua_l_error_msg(
        L,
        &format!(
            "{} was renamed to {}",
            lua_ql("string.gfind"),
            lua_ql("string.gmatch")
        ),
    ))
}

fn add_s(
    L: &mut LuaState,
    ms: &MatchState,
    b: &mut LuaLBuffer,
    s: usize,
    e: usize,
) -> LuaResult<()> {
    let news = lua_l_checkstring(L, 3)?;
    let bytes = &news.bytes;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != L_ESC {
            b.add_char(bytes[i]);
            i += 1;
        } else {
            i += 1; // skip ESC
            let c = if i < bytes.len() { bytes[i] } else { 0 };
            if !clib::isdigit(c) {
                b.add_char(c);
            } else if c == b'0' {
                b.add_bytes(&ms.src[s..e]);
            } else {
                push_onecapture(L, ms, (c - b'1') as usize, Some(s), e)?;
                b.add_value(L)?; // add capture to accumulated result
            }
            i += 1;
        }
    }
    Ok(())
}

fn add_value(
    L: &mut LuaState,
    ms: &MatchState,
    b: &mut LuaLBuffer,
    s: usize,
    e: usize,
) -> LuaResult<()> {
    match lua_type(L, 3) {
        LUA_TNUMBER | LUA_TSTRING => {
            add_s(L, ms, b, s, e)?;
            return Ok(());
        }
        LUA_TFUNCTION => {
            lua_pushvalue(L, 3);
            let n = push_captures(L, ms, Some(s), e)?;
            lua_call(L, n, 1)?;
        }
        LUA_TTABLE => {
            push_onecapture(L, ms, 0, Some(s), e)?;
            lua_gettable(L, 3)?;
        }
        _ => {}
    }
    if !lua_toboolean(L, -1) {
        // nil or false?
        lua_pop(L, 1);
        lua_pushlstring(L, &ms.src[s..e]); // keep original text
    } else if !lua_isstring(L, -1) {
        let tname = lua_l_typename(L, -1).to_string();
        return Err(lua_l_error_msg(
            L,
            &format!("invalid replacement value (a {})", tname),
        ));
    }
    b.add_value(L)?; // add result to accumulator
    Ok(())
}

fn str_gsub(L: &mut LuaState) -> LuaResult<i32> {
    let src = lua_l_checkstring(L, 1)?;
    let p = lua_l_checkstring(L, 2)?;
    let tr = lua_type(L, 3);
    let srcl = src.bytes.len() as i32;
    let max_s = lua_l_optinteger(L, 4, srcl + 1)?;
    lua_l_argcheck(
        L,
        tr == LUA_TNUMBER || tr == LUA_TSTRING || tr == LUA_TFUNCTION || tr == LUA_TTABLE,
        3,
        "string/function/table expected",
    )?;
    let mut pi = 0usize;
    let mut anchor = false;
    if pc(&p.bytes, 0) == b'^' {
        pi = 1;
        anchor = true;
    }
    let mut n = 0i32;
    let mut ms = MatchState::new(&src.bytes);
    let mut b = LuaLBuffer::new();
    let mut s = 0usize;
    while n < max_s {
        ms.level = 0;
        let e = do_match(L, &mut ms, s, &p.bytes, pi)?;
        if let Some(e) = e {
            n += 1;
            add_value(L, &ms, &mut b, s, e)?;
            if e > s {
                s = e; // skip it
            } else if s < ms.src_end {
                // empty match: copy one character to avoid an infinite loop
                let c = ms.src[s];
                s += 1;
                b.add_char(c);
            } else {
                break;
            }
        } else if s < ms.src_end {
            let c = ms.src[s];
            s += 1;
            b.add_char(c);
        } else {
            break;
        }
        if anchor {
            break;
        }
    }
    b.add_bytes(&ms.src[s..ms.src_end]);
    b.push_result(L);
    lua_pushinteger(L, n); // number of substitutions
    Ok(2)
}

// ** }======================================================

// ** {======================================================
// ** STRING FORMATTING
// ** =======================================================

#[derive(Clone, Copy)]
struct FormatSpec {
    minus: bool,
    plus: bool,
    space: bool,
    hash: bool,
    zero: bool,
    width: usize,
    precision: Option<usize>,
    conv: u8,
}

impl FormatSpec {
    fn new() -> FormatSpec {
        FormatSpec {
            minus: false,
            plus: false,
            space: false,
            hash: false,
            zero: false,
            width: 0,
            precision: None,
            conv: 0,
        }
    }
}

fn pad_body(body: Vec<u8>, sign_len: usize, width: usize, minus: bool, zero: bool) -> Vec<u8> {
    if body.len() >= width {
        return body;
    }
    let pad = width - body.len();
    if minus {
        let mut out = body;
        out.resize(width, b' ');
        out
    } else if zero {
        let at = sign_len.min(body.len());
        let mut out = Vec::with_capacity(width);
        out.extend_from_slice(&body[..at]);
        out.extend(std::iter::repeat(b'0').take(pad));
        out.extend_from_slice(&body[at..]);
        out
    } else {
        let mut out = Vec::with_capacity(width);
        out.extend(std::iter::repeat(b' ').take(pad));
        out.extend_from_slice(&body);
        out
    }
}

fn pad_spaces(body: Vec<u8>, width: usize, minus: bool) -> Vec<u8> {
    if body.len() >= width {
        return body;
    }
    let pad = width - body.len();
    if minus {
        let mut out = body;
        out.resize(width, b' ');
        out
    } else {
        let mut out = Vec::with_capacity(width);
        out.extend(std::iter::repeat(b' ').take(pad));
        out.extend_from_slice(&body);
        out
    }
}

fn unsigned_digits(mut v: u64, base: u64, upper: bool) -> Vec<u8> {
    if v == 0 {
        return vec![b'0'];
    }
    let mut digits = Vec::new();
    while v > 0 {
        let r = (v % base) as u8;
        let c = if r < 10 {
            b'0' + r
        } else if upper {
            b'A' + (r - 10)
        } else {
            b'a' + (r - 10)
        };
        digits.push(c);
        v /= base;
    }
    digits.reverse();
    digits
}

fn format_signed(v: i64, spec: &FormatSpec) -> Vec<u8> {
    let neg = v < 0;
    let mag = v.unsigned_abs();
    let mut digits = if spec.precision == Some(0) && mag == 0 {
        Vec::new()
    } else {
        unsigned_digits(mag, 10, false)
    };
    if let Some(p) = spec.precision {
        while digits.len() < p {
            digits.insert(0, b'0');
        }
    }
    let sign = if neg {
        Some(b'-')
    } else if spec.plus {
        Some(b'+')
    } else if spec.space {
        Some(b' ')
    } else {
        None
    };
    let sign_len = if sign.is_some() { 1 } else { 0 };
    let mut body = Vec::new();
    if let Some(c) = sign {
        body.push(c);
    }
    body.extend_from_slice(&digits);
    let zero = spec.zero && spec.precision.is_none();
    pad_body(body, sign_len, spec.width, spec.minus, zero)
}

fn format_unsigned(v: u64, base: u64, upper: bool, spec: &FormatSpec) -> Vec<u8> {
    let mut digits = if spec.precision == Some(0) && v == 0 {
        Vec::new()
    } else {
        unsigned_digits(v, base, upper)
    };
    if let Some(p) = spec.precision {
        while digits.len() < p {
            digits.insert(0, b'0');
        }
    }
    if spec.hash && base == 8 && digits.first() != Some(&b'0') {
        // "#o": force a leading zero
        digits.insert(0, b'0');
    }
    let mut body = Vec::new();
    if spec.hash && base == 16 && v != 0 {
        body.extend_from_slice(if upper { b"0X" } else { b"0x" });
    }
    let prefix_len = body.len();
    body.extend_from_slice(&digits);
    let zero = spec.zero && spec.precision.is_none();
    pad_body(body, prefix_len, spec.width, spec.minus, zero)
}

fn fmt_fixed_abs(x: f64, prec: usize, hash: bool) -> String {
    let mut s = format!("{:.*}", prec, x);
    if hash && prec == 0 {
        s.push('.');
    }
    s
}

fn fmt_sci_abs(x: f64, prec: usize, upper: bool, hash: bool) -> String {
    let raw = format!("{:.*e}", prec, x);
    let (mant, exp_s) = match raw.split_once('e') {
        Some((m, e)) => (m, e),
        None => (raw.as_str(), "0"),
    };
    let exp: i32 = exp_s.parse().unwrap_or(0);
    let mut out = String::from(mant);
    if hash && prec == 0 {
        out.push('.');
    }
    out.push(if upper { 'E' } else { 'e' });
    out.push(if exp < 0 { '-' } else { '+' });
    let ae = exp.abs();
    if ae < 10 {
        out.push('0');
    }
    out.push_str(&ae.to_string());
    out
}

/// Removes trailing zeros of the fractional part (C `%g` without `#`),
/// keeping a trailing exponent untouched.
fn strip_g_zeros(s: &str) -> String {
    let (mant, exp) = match s.find(|c| c == 'e' || c == 'E') {
        Some(pos) => (&s[..pos], Some(&s[pos..])),
        None => (s, None),
    };
    let mut m = mant.to_string();
    if m.contains('.') {
        while m.ends_with('0') {
            m.pop();
        }
        if m.ends_with('.') {
            m.pop();
        }
    }
    if let Some(e) = exp {
        m.push_str(e);
    }
    m
}

fn fmt_general_abs(x: f64, precision: usize, upper: bool, hash: bool) -> String {
    let p = if precision == 0 { 1 } else { precision };
    // exponent of the value rounded to `p` significant digits
    let probe = format!("{:.*e}", p - 1, x);
    let exp: i32 = probe
        .split_once('e')
        .map(|(_, e)| e.parse().unwrap_or(0))
        .unwrap_or(0);
    let s = if exp < -4 || exp >= p as i32 {
        fmt_sci_abs(x, p - 1, upper, hash)
    } else {
        let decimals = (p as i32 - 1 - exp).max(0) as usize;
        fmt_fixed_abs(x, decimals, hash)
    };
    if hash {
        s
    } else {
        strip_g_zeros(&s)
    }
}

fn format_float(x: f64, spec: &FormatSpec) -> Vec<u8> {
    let prec = spec.precision.unwrap_or(6);
    let upper = spec.conv == b'E' || spec.conv == b'G';
    let neg = x.is_sign_negative();
    let mut body = Vec::new();
    if x.is_nan() || x.is_infinite() {
        if neg {
            body.push(b'-');
        } else if spec.plus {
            body.push(b'+');
        } else if spec.space {
            body.push(b' ');
        }
        let text = if x.is_nan() {
            if upper {
                "NAN"
            } else {
                "nan"
            }
        } else if upper {
            "INF"
        } else {
            "inf"
        };
        body.extend_from_slice(text.as_bytes());
        let sign_len = if neg || spec.plus || spec.space { 1 } else { 0 };
        // like glibc/musl, the `0' flag is ignored for infinities and NaNs
        return pad_body(body, sign_len, spec.width, spec.minus, false);
    }
    if neg {
        body.push(b'-');
    } else if spec.plus {
        body.push(b'+');
    } else if spec.space {
        body.push(b' ');
    }
    let sign_len = if neg || spec.plus || spec.space { 1 } else { 0 };
    let ax = x.abs();
    let text = match spec.conv {
        b'f' => fmt_fixed_abs(ax, prec, spec.hash),
        b'e' | b'E' => fmt_sci_abs(ax, prec, upper, spec.hash),
        _ => fmt_general_abs(ax, prec, upper, spec.hash),
    };
    body.extend_from_slice(text.as_bytes());
    pad_body(body, sign_len, spec.width, spec.minus, spec.zero)
}

fn addquoted(L: &mut LuaState, b: &mut LuaLBuffer, arg: i32) -> LuaResult<()> {
    let s = lua_l_checkstring(L, arg)?;
    b.add_char(b'"');
    for &c in &s.bytes {
        match c {
            b'"' | b'\\' | b'\n' => {
                b.add_char(b'\\');
                b.add_char(c);
            }
            b'\r' => b.add_bytes(b"\\r"),
            0 => b.add_bytes(b"\\000"),
            _ => b.add_char(c),
        }
    }
    b.add_char(b'"');
    Ok(())
}

/// Port of `scanformat`: parses flags, width and precision.  Returns the
/// index of the conversion character and the parsed specification.
fn scanformat(L: &mut LuaState, f: &[u8], start: usize) -> LuaResult<(usize, FormatSpec)> {
    let mut spec = FormatSpec::new();
    let mut i = start;
    let flag_start = i;
    while i < f.len() {
        match f[i] {
            b'-' => spec.minus = true,
            b'+' => spec.plus = true,
            b' ' => spec.space = true,
            b'#' => spec.hash = true,
            b'0' => spec.zero = true,
            _ => break,
        }
        i += 1;
    }
    if i - flag_start >= 6 {
        return Err(lua_l_error_msg(L, "invalid format (repeated flags)"));
    }
    // width: at most 2 digits
    let mut width = 0usize;
    let mut ndigits = 0;
    while i < f.len() && f[i].is_ascii_digit() && ndigits < 2 {
        width = width * 10 + (f[i] - b'0') as usize;
        i += 1;
        ndigits += 1;
    }
    if i < f.len() && f[i].is_ascii_digit() {
        return Err(lua_l_error_msg(L, "invalid format (width or precision too long)"));
    }
    spec.width = width;
    if i < f.len() && f[i] == b'.' {
        i += 1;
        let mut prec = 0usize;
        let mut ndigits = 0;
        while i < f.len() && f[i].is_ascii_digit() && ndigits < 2 {
            prec = prec * 10 + (f[i] - b'0') as usize;
            i += 1;
            ndigits += 1;
        }
        spec.precision = Some(prec);
        if i < f.len() && f[i].is_ascii_digit() {
            return Err(lua_l_error_msg(L, "invalid format (width or precision too long)"));
        }
    }
    spec.conv = if i < f.len() { f[i] } else { 0 };
    Ok((i, spec))
}

fn c_string_bytes(s: &[u8]) -> Vec<u8> {
    let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    s[..n].to_vec()
}

fn str_format(L: &mut LuaState) -> LuaResult<i32> {
    let fmt = lua_l_checkstring(L, 1)?;
    let f = &fmt.bytes;
    let mut b = LuaLBuffer::new();
    let mut i = 0usize;
    let mut arg = 1i32;
    while i < f.len() {
        if f[i] != L_ESC {
            b.add_char(f[i]);
            i += 1;
        } else if i + 1 < f.len() && f[i + 1] == L_ESC {
            b.add_char(L_ESC); // %%
            i += 2;
        } else {
            // format item
            i += 1;
            arg += 1;
            let (conv_idx, spec) = scanformat(L, f, i)?;
            i = conv_idx + 1;
            let raw: Vec<u8> = match spec.conv {
                b'c' => {
                    let v = lua_l_checknumber(L, arg)? as i32;
                    pad_spaces(vec![v as u8], spec.width, spec.minus)
                }
                b'd' | b'i' => {
                    let v = lua_l_checknumber(L, arg)? as i64;
                    format_signed(v, &spec)
                }
                b'o' => {
                    let v = lua_l_checknumber(L, arg)? as i64 as u64;
                    format_unsigned(v, 8, false, &spec)
                }
                b'u' => {
                    let v = lua_l_checknumber(L, arg)? as i64 as u64;
                    format_unsigned(v, 10, false, &spec)
                }
                b'x' => {
                    let v = lua_l_checknumber(L, arg)? as i64 as u64;
                    format_unsigned(v, 16, false, &spec)
                }
                b'X' => {
                    let v = lua_l_checknumber(L, arg)? as i64 as u64;
                    format_unsigned(v, 16, true, &spec)
                }
                b'e' | b'E' | b'f' | b'g' | b'G' => {
                    format_float(lua_l_checknumber(L, arg)?, &spec)
                }
                b'q' => {
                    addquoted(L, &mut b, arg)?;
                    continue; // skip the `addsize' at the end
                }
                b's' => {
                    let sv = lua_l_checkstring(L, arg)?;
                    if spec.precision.is_none() && sv.bytes.len() >= 100 {
                        // no precision and string is too long to be formatted;
                        // keep original string
                        lua_pushvalue(L, arg);
                        b.add_value(L)?;
                        continue; // skip the `addsize' at the end
                    }
                    let mut bytes = c_string_bytes(&sv.bytes);
                    if let Some(p) = spec.precision {
                        if bytes.len() > p {
                            bytes.truncate(p);
                        }
                    }
                    pad_spaces(bytes, spec.width, spec.minus)
                }
                _ => {
                    // also treat cases `pnLlh'
                    let c = spec.conv;
                    let msg = if c == 0 {
                        "invalid option '%\0' to 'format'".to_string()
                    } else {
                        format!("invalid option '%{}' to 'format'", c as char)
                    };
                    return Err(lua_l_error_msg(L, &msg));
                }
            };
            // like the C buffer, stop at an embedded NUL
            let n = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
            b.add_bytes(&raw[..n]);
        }
    }
    b.push_result(L);
    Ok(1)
}

// ** }======================================================

static STR_FUNCS: &[(&str, CFunction)] = &[
    ("byte", str_byte),
    ("char", str_char),
    ("dump", str_dump),
    ("find", str_find),
    ("format", str_format),
    ("gfind", gfind_nodef),
    ("gmatch", gmatch),
    ("gsub", str_gsub),
    ("len", str_len),
    ("lower", str_lower),
    ("match", str_match),
    ("rep", str_rep),
    ("reverse", str_reverse),
    ("sub", str_sub),
    ("upper", str_upper),
];

fn createmetatable(L: &mut LuaState) -> LuaResult<()> {
    lua_createtable(L, 0, 1); // create metatable for strings
    lua_pushstring(L, ""); // dummy string
    lua_pushvalue(L, -2);
    lua_setmetatable(L, -2); // set string metatable
    lua_pop(L, 1); // pop dummy string
    lua_pushvalue(L, -2); // string library...
    lua_setfield(L, -2, "__index")?; // ...is the __index metamethod
    lua_pop(L, 1); // pop metatable
    Ok(())
}

pub fn luaopen_string(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_register(L, Some("string"), STR_FUNCS)?;
    // LUA_COMPAT_GFIND: `gfind' is an alias for `gmatch'
    lua_getfield(L, -1, "gmatch")?;
    lua_setfield(L, -2, "gfind")?;
    createmetatable(L)?;
    Ok(1)
}
