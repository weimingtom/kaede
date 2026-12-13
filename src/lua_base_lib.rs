//! `lua_base_lib.rs` -- port of `java/src/kurumi/LuaBaseLib.java`
//!
//! Basic library and the coroutine library.

use std::cell::RefCell;
use std::rc::Rc;

use crate::lua::*;
use crate::lua_api::*;
use crate::lua_aux_lib::*;
use crate::lua_do::{lua_resume, lua_yield, LuaError, LuaResult};
use crate::lua_object::*;
use crate::lua_state::LuaState;
use crate::lua_string::{lua_s_new, LuaStr};
use crate::lua_vm::lua_v_tostring_at;

fn lua_b_print(L: &mut LuaState) -> LuaResult<i32> {
    let n = lua_gettop(L); // number of arguments
    lua_getfield(L, LUA_GLOBALSINDEX, "tostring")?;
    for i in 1..=n {
        lua_pushvalue(L, -1); // function to be called
        lua_pushvalue(L, i); // value to print
        lua_call(L, 1, 1)?;
        let s = match lua_tolstring(L, -1) {
            Some(s) => s,
            None => {
                return Err(lua_l_error_msg(
                    L,
                    "'tostring' must return a string to 'print'",
                ))
            }
        };
        if i > 1 {
            print!("\t");
        }
        print!("{}", s.to_string_lossy());
        lua_pop(L, 1); // pop result
    }
    println!();
    std::io::Write::flush(&mut std::io::stdout()).ok();
    Ok(0)
}

fn strtoul_base(s: &[u8], base: u32) -> (u64, usize) {
    let mut i = 0;
    while i < s.len() && crate::clib::isspace(s[i]) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let start = i;
    let mut val: u64 = 0;
    let mut any = false;
    while i < s.len() {
        let d = match s[i] {
            b'0'..=b'9' => (s[i] - b'0') as u32,
            b'a'..=b'z' => (s[i] - b'a' + 10) as u32,
            b'A'..=b'Z' => (s[i] - b'A' + 10) as u32,
            _ => break,
        };
        if d >= base {
            break;
        }
        any = true;
        val = val.wrapping_mul(base as u64).wrapping_add(d as u64);
        i += 1;
    }
    let _ = start;
    if !any {
        return (0, 0); // no valid digit at all
    }
    if neg {
        ((val as i64).wrapping_neg() as u64, i)
    } else {
        (val, i)
    }
}

fn lua_b_tonumber(L: &mut LuaState) -> LuaResult<i32> {
    let base = lua_l_optinteger(L, 2, 10)?;
    if base == 10 {
        // standard conversion
        lua_l_checkany(L, 1)?;
        if lua_isnumber(L, 1) {
            let n = lua_tonumber(L, 1);
            lua_pushnumber(L, n);
            return Ok(1);
        }
    } else {
        let s = lua_l_checkstring(L, 1)?;
        lua_l_argcheck(L, 2 <= base && base <= 36, 2, "base out of range")?;
        let (n, consumed) = strtoul_base(&s.bytes, base as u32);
        if consumed > 0 {
            let mut j = consumed;
            while j < s.bytes.len() && crate::clib::isspace(s.bytes[j]) {
                j += 1;
            }
            if j == s.bytes.len() {
                lua_pushnumber(L, n as f64);
                return Ok(1);
            }
        }
    }
    lua_pushnil(L); // else not a number
    Ok(1)
}

fn lua_b_error(L: &mut LuaState) -> LuaResult<i32> {
    let level = lua_l_optinteger(L, 2, 1)?;
    lua_settop(L, 1);
    if lua_isstring(L, 1) && level > 0 {
        // add extra information?
        lua_l_where(L, level);
        lua_pushvalue(L, 1);
        lua_concat(L, 2)?;
    }
    Err(lua_error(L))
}

fn lua_b_getmetatable(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checkany(L, 1)?;
    if !lua_getmetatable(L, 1) {
        lua_pushnil(L);
        return Ok(1); // no metatable
    }
    lua_l_getmetafield(L, 1, "__metatable")?;
    Ok(1) // returns either __metatable field (if present) or metatable
}

fn lua_b_setmetatable(L: &mut LuaState) -> LuaResult<i32> {
    let t = lua_type(L, 2);
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    lua_l_argcheck(L, t == LUA_TNIL || t == LUA_TTABLE, 2, "nil or table expected")?;
    if lua_l_getmetafield(L, 1, "__metatable")? {
        return Err(lua_l_error_msg(L, "cannot change a protected metatable"));
    }
    lua_settop(L, 2);
    lua_setmetatable(L, 1);
    Ok(1)
}

fn getfunc(L: &mut LuaState, opt: bool) -> LuaResult<()> {
    if lua_isfunction(L, 1) {
        lua_pushvalue(L, 1);
        Ok(())
    } else {
        let mut ar = LuaDebug::default();
        let level = if opt {
            lua_l_optinteger(L, 1, 1)?
        } else {
            lua_l_checkinteger(L, 1)?
        };
        lua_l_argcheck(L, level >= 0, 1, "level must be non-negative")?;
        if crate::lua_debug::lua_getstack(L, level, &mut ar) == 0 {
            return Err(lua_l_argerror(L, 1, "invalid level"));
        }
        crate::lua_debug::lua_getinfo(L, "f", &mut ar);
        if lua_isnil(L, -1) {
            return Err(lua_l_error_msg(
                L,
                &format!("no function environment for tail call at level {}", level),
            ));
        }
        Ok(())
    }
}

fn lua_b_getfenv(L: &mut LuaState) -> LuaResult<i32> {
    getfunc(L, true)?;
    if lua_iscfunction(L, -1) {
        // is a C function?
        lua_pushvalue(L, LUA_GLOBALSINDEX); // return the thread's global env
    } else {
        lua_getfenv(L, -1)?;
    }
    Ok(1)
}

fn lua_b_setfenv(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checktype(L, 2, LUA_TTABLE)?;
    getfunc(L, false)?;
    lua_pushvalue(L, 2);
    if lua_isnumber(L, 1) && lua_tonumber(L, 1) == 0.0 {
        // change environment of current thread
        lua_pushthread(L);
        lua_insert(L, -2);
        lua_setfenv(L, -2)?;
        return Ok(0);
    }
    if lua_iscfunction(L, -2) || !lua_setfenv(L, -2)? {
        return Err(lua_l_error_msg(
            L,
            "'setfenv' cannot change environment of given object",
        ));
    }
    Ok(1)
}

fn lua_b_rawequal(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checkany(L, 1)?;
    lua_l_checkany(L, 2)?;
    let r = lua_rawequal(L, 1, 2);
    lua_pushboolean(L, r != 0);
    Ok(1)
}

fn lua_b_rawget(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    lua_l_checkany(L, 2)?;
    lua_settop(L, 2);
    lua_rawget(L, 1)?;
    Ok(1)
}

fn lua_b_rawset(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    lua_l_checkany(L, 2)?;
    lua_l_checkany(L, 3)?;
    lua_settop(L, 3);
    lua_rawset(L, 1)?;
    Ok(1)
}

fn lua_b_gcinfo(L: &mut LuaState) -> LuaResult<i32> {
    let n = lua_getgccount(L);
    lua_pushinteger(L, n);
    Ok(1)
}

static OPTS: [&str; 7] = [
    "stop",
    "restart",
    "collect",
    "count",
    "step",
    "setpause",
    "setstepmul",
];
static OPTNUM: [i32; 7] = [
    LUA_GCSTOP,
    LUA_GCRESTART,
    LUA_GCCOLLECT,
    LUA_GCCOUNT,
    LUA_GCSTEP,
    LUA_GCSETPAUSE,
    LUA_GCSETSTEPMUL,
];

fn lua_b_collectgarbage(L: &mut LuaState) -> LuaResult<i32> {
    let o = lua_l_checkoption(L, 1, Some("collect"), &OPTS)?;
    let ex = lua_l_optinteger(L, 2, 0)?;
    let res = lua_gc(L, OPTNUM[o as usize], ex);
    match OPTNUM[o as usize] {
        LUA_GCCOUNT => {
            let b = lua_gc(L, LUA_GCCOUNTB, 0);
            lua_pushnumber(L, res as f64 + (b as f64 / 1024.0));
            Ok(1)
        }
        LUA_GCSTEP => {
            lua_pushboolean(L, res != 0);
            Ok(1)
        }
        _ => {
            lua_pushnumber(L, res as f64);
            Ok(1)
        }
    }
}

fn lua_b_type(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checkany(L, 1)?;
    let t = lua_l_typename(L, 1).to_string();
    lua_pushstring(L, &t);
    Ok(1)
}

fn lua_b_next(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    lua_settop(L, 2); // create a 2nd argument if there isn't one
    if lua_next(L, 1)? != 0 {
        Ok(2)
    } else {
        lua_pushnil(L);
        Ok(1)
    }
}

fn lua_b_pairs(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    lua_pushvalue(L, lua_upvalueindex(1)); // return generator,
    lua_pushvalue(L, 1); // state,
    lua_pushnil(L); // and initial value
    Ok(3)
}

fn ipairsaux(L: &mut LuaState) -> LuaResult<i32> {
    let mut i = lua_l_checkinteger(L, 2)?;
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    i += 1; // next value
    lua_pushinteger(L, i);
    lua_rawgeti(L, 1, i)?;
    if lua_isnil(L, -1) {
        Ok(0)
    } else {
        Ok(2)
    }
}

fn lua_b_ipairs(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    lua_pushvalue(L, lua_upvalueindex(1)); // return generator,
    lua_pushvalue(L, 1); // state,
    lua_pushinteger(L, 0); // and initial value
    Ok(3)
}

fn load_aux(L: &mut LuaState, status: i32) -> LuaResult<i32> {
    if status == 0 {
        Ok(1)
    } else {
        lua_pushnil(L);
        lua_insert(L, -2); // put before error message
        Ok(2) // return nil plus error message
    }
}

fn lua_b_loadstring(L: &mut LuaState) -> LuaResult<i32> {
    let s = lua_l_checkstring(L, 1)?;
    let chunkname = lua_l_optstring(L, 2, &s.to_string_lossy())?;
    let name = chunkname.to_string_lossy().into_owned();
    let status = lua_l_loadbuffer(L, &s.bytes, &name);
    load_aux(L, status)
}

fn lua_b_loadfile(L: &mut LuaState) -> LuaResult<i32> {
    let fname = if lua_type(L, 1) <= 0 {
        None
    } else {
        Some(lua_l_checkstring(L, 1)?.to_string_lossy().into_owned())
    };
    let status = lua_l_loadfile(L, fname.as_deref());
    load_aux(L, status)
}

fn lua_b_load(L: &mut LuaState) -> LuaResult<i32> {
    let cname = lua_l_optstring(L, 2, "=(load)")?;
    lua_l_checktype(L, 1, LUA_TFUNCTION)?;
    lua_settop(L, 3); // function, eventual name, plus one reserved slot
    let name = cname.to_string_lossy().into_owned();
    // Read pieces from the reader function.  Like the streaming parser of
    // Lua 5.1, stop as soon as the accumulated text is a complete chunk (a
    // syntax error that is *not* an end-of-input error stops the reader too).
    let mut data: Vec<u8> = Vec::new();
    loop {
        lua_pushvalue(L, 1); // get function
        // the reader must run protected: a reader error makes `load'
        // return nil plus the error message (see `luaD_protectedparser')
        let st = lua_pcall(L, 0, 1, 0);
        if st != 0 {
            lua_pushnil(L);
            lua_insert(L, -2);
            return Ok(2);
        }
        let mut hit_eof = false;
        if lua_isnil(L, -1) {
            hit_eof = true;
        } else {
            let piece = lua_tolstring(L, -1);
            let bytes = match piece {
                Some(p) => p.bytes.clone(),
                None => return Err(lua_l_error_msg(L, "reader function must return a string")),
            };
            if bytes.is_empty() {
                hit_eof = true; // an empty chunk means EOF (like luaZ_fill)
            } else {
                data.extend_from_slice(&bytes);
            }
        }
        lua_settop(L, 3);
        if hit_eof {
            break;
        }
    }
    // NOTE: the Java/our parser parses a whole buffer, so the reader is always
    // consumed up to EOF before parsing (Lua 5.1 streams and may stop earlier).
    let status = lua_l_loadbuffer(L, &data, &name);
    load_aux(L, status)
}

fn lua_b_dofile(L: &mut LuaState) -> LuaResult<i32> {
    let fname = if lua_type(L, 1) <= 0 {
        None
    } else {
        Some(lua_l_checkstring(L, 1)?.to_string_lossy().into_owned())
    };
    let n = lua_gettop(L);
    if lua_l_loadfile(L, fname.as_deref()) != 0 {
        return Err(lua_error(L));
    }
    lua_call(L, 0, LUA_MULTRET)?;
    Ok(lua_gettop(L) - n)
}

fn lua_b_assert(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checkany(L, 1)?;
    if !lua_toboolean(L, 1) {
        let msg = lua_l_optstring(L, 2, "assertion failed!")?;
        return Err(lua_l_error_msg(L, &msg.to_string_lossy()));
    }
    Ok(lua_gettop(L))
}

fn lua_b_unpack(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    let i = lua_l_optinteger(L, 2, 1)?;
    let e = if lua_type(L, 3) <= 0 {
        lua_objlen(L, 1)
    } else {
        lua_l_checkinteger(L, 3)?
    };
    if i > e {
        return Ok(0); // empty range
    }
    let n = e - i + 1; // number of elements
    if n <= 0 || !lua_checkstack(L, n) {
        return Err(lua_l_error_msg(L, "too many results to unpack"));
    }
    let mut k = i;
    lua_rawgeti(L, 1, k)?; // push arg[i]
    while k < e {
        k += 1;
        lua_rawgeti(L, 1, k)?;
    }
    Ok(n)
}

fn lua_b_select(L: &mut LuaState) -> LuaResult<i32> {
    let n = lua_gettop(L);
    if lua_type(L, 1) == LUA_TSTRING {
        if let Some(s) = lua_tolstring(L, 1) {
            if s.bytes.first() == Some(&b'#') {
                lua_pushinteger(L, n - 1);
                return Ok(1);
            }
        }
    }
    let mut i = lua_l_checkinteger(L, 1)?;
    if i < 0 {
        i = n + i;
    } else if i > n {
        i = n;
    }
    lua_l_argcheck(L, 1 <= i, 1, "index out of range")?;
    Ok(n - i)
}

fn lua_b_pcall(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checkany(L, 1)?;
    let nargs = lua_gettop(L) - 1;
    let status = lua_pcall(L, nargs, LUA_MULTRET, 0);
    lua_pushboolean(L, status == 0);
    lua_insert(L, 1);
    Ok(lua_gettop(L)) // return status + all results
}

fn lua_b_xpcall(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checkany(L, 2)?;
    lua_settop(L, 2);
    lua_insert(L, 1); // put error function under function to be called
    let status = lua_pcall(L, 0, LUA_MULTRET, 1);
    lua_pushboolean(L, status == 0);
    lua_replace(L, 1)?;
    Ok(lua_gettop(L)) // return status + all results
}

fn lua_b_tostring(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checkany(L, 1)?;
    if lua_l_callmeta(L, 1, "__tostring")? {
        // is there a metafield?
        return Ok(1); // use its value
    }
    match lua_type(L, 1) {
        LUA_TNUMBER => {
            let n = lua_tonumber(L, 1);
            lua_pushstring(L, &crate::lua_conf::lua_number2str(n));
        }
        LUA_TSTRING => {
            lua_pushvalue(L, 1);
        }
        LUA_TBOOLEAN => {
            let b = lua_toboolean(L, 1);
            lua_pushstring(L, if b { "true" } else { "false" });
        }
        LUA_TNIL => {
            lua_pushstring(L, "nil");
        }
        _ => {
            let tname = lua_l_typename(L, 1).to_string();
            let p = lua_topointer(L, 1).unwrap_or(0);
            lua_pushstring(L, &format!("{}: 0x{:08x}", tname, p));
        }
    }
    Ok(1)
}

fn lua_b_newproxy(L: &mut LuaState) -> LuaResult<i32> {
    lua_settop(L, 1);
    lua_newuserdata(L, 0); // create proxy
    if !lua_toboolean(L, 1) {
        return Ok(1); // no metatable
    } else if lua_isboolean(L, 1) {
        lua_newtable(L); // create a new metatable `m'...
        lua_pushvalue(L, -1); // ... and mark `m' as a valid metatable
        lua_pushboolean(L, true);
        lua_rawset(L, lua_upvalueindex(1))?; // weaktable[m] = true
    } else {
        let mut validproxy = false;
        if lua_getmetatable(L, 1) {
            lua_rawget(L, lua_upvalueindex(1))?;
            validproxy = lua_toboolean(L, -1);
            lua_pop(L, 1); // remove value
        }
        lua_l_argcheck(L, validproxy, 1, "boolean or proxy expected")?;
        lua_getmetatable(L, 1); // metatable is valid; get it
    }
    lua_setmetatable(L, 2);
    Ok(1)
}

// ** {======================================================
// ** Coroutine library
// ** =======================================================

pub const CO_RUN: usize = 0; // running
pub const CO_SUS: usize = 1; // suspended
pub const CO_NOR: usize = 2; // 'normal' (it resumed another coroutine)
pub const CO_DEAD: usize = 3;

static STATNAMES: [&str; 4] = ["running", "suspended", "normal", "dead"];

fn costatus(L: &LuaState, co: &Rc<RefCell<LuaState>>) -> usize {
    if let Some(me) = L.self_ref.upgrade() {
        if Rc::ptr_eq(&me, co) {
            return CO_RUN;
        }
    }
    let c = co.borrow();
    match c.status {
        LUA_YIELD => CO_SUS,
        0 => {
            if c.ci > 0 {
                CO_NOR // it is running
            } else if c.top == c.base {
                CO_DEAD
            } else {
                CO_SUS // initial state
            }
        }
        _ => CO_DEAD, // some error occurred
    }
}

fn lua_b_costatus(L: &mut LuaState) -> LuaResult<i32> {
    let co = lua_tothread(L, 1);
    let co = match co {
        Some(co) => co,
        None => return Err(lua_l_argerror(L, 1, "coroutine expected")),
    };
    let st = costatus(L, &co);
    lua_pushstring(L, STATNAMES[st]);
    Ok(1)
}

fn auxresume(L: &mut LuaState, co: &Rc<RefCell<LuaState>>, narg: i32) -> LuaResult<i32> {
    let status = costatus(L, co);
    if !lua_checkstack(L, narg) {
        return Err(lua_l_error_msg(L, "too many arguments to resume"));
    }
    if status != CO_SUS {
        let msg = format!("cannot resume {} coroutine", STATNAMES[status]);
        lua_pushstring(L, &msg);
        return Ok(-1); // error flag
    }
    {
        let mut c = co.borrow_mut();
        lua_xmove(L, &mut c, narg);
    }
    let status = {
        let mut c = co.borrow_mut();
        lua_resume(&mut c, narg)
    };
    if status == 0 || status == LUA_YIELD {
        let nres = {
            let c = co.borrow();
            (c.top - c.base) as i32
        };
        if !lua_checkstack(L, nres + 1) {
            return Err(lua_l_error_msg(L, "too many results to resume"));
        }
        {
            let mut c = co.borrow_mut();
            lua_xmove(&mut c, L, nres); // move yielded values
        }
        Ok(nres)
    } else {
        {
            let mut c = co.borrow_mut();
            lua_xmove(&mut c, L, 1); // move error message
        }
        Ok(-1) // error flag
    }
}

fn lua_b_coresume(L: &mut LuaState) -> LuaResult<i32> {
    let co = match lua_tothread(L, 1) {
        Some(co) => co,
        None => return Err(lua_l_argerror(L, 1, "coroutine expected")),
    };
    let narg = lua_gettop(L) - 1;
    let r = auxresume(L, &co, narg)?;
    if r < 0 {
        lua_pushboolean(L, false);
        lua_insert(L, -2);
        Ok(2) // return false + error message
    } else {
        lua_pushboolean(L, true);
        lua_insert(L, -(r + 1));
        Ok(r + 1) // return true + `resume' returns
    }
}

fn lua_b_auxwrap(L: &mut LuaState) -> LuaResult<i32> {
    let co = lua_tothread(L, lua_upvalueindex(1));
    let co = match co {
        Some(co) => co,
        None => return Err(lua_l_error_msg(L, "coroutine expected")),
    };
    let nargs = lua_gettop(L);
    let r = auxresume(L, &co, nargs)?;
    if r < 0 {
        if lua_isstring(L, -1) {
            // error object is a string?
            lua_l_where(L, 1); // add extra info
            lua_insert(L, -2);
            lua_concat(L, 2)?;
        }
        return Err(lua_error(L)); // propagate error
    }
    Ok(r)
}

fn lua_b_cocreate(L: &mut LuaState) -> LuaResult<i32> {
    let nl = lua_newthread(L);
    let is_lua_function = lua_isfunction(L, 1) && !lua_iscfunction(L, 1);
    lua_l_argcheck(L, is_lua_function, 1, "Lua function expected")?;
    lua_pushvalue(L, 1); // move function to top
    {
        let mut c = nl.borrow_mut();
        lua_xmove(L, &mut c, 1); // move function from L to NL
    }
    Ok(1)
}

fn lua_b_cowrap(L: &mut LuaState) -> LuaResult<i32> {
    lua_b_cocreate(L)?;
    lua_pushcclosure(L, lua_b_auxwrap, 1);
    Ok(1)
}

fn lua_b_yield(L: &mut LuaState) -> LuaResult<i32> {
    let n = lua_gettop(L);
    Err(lua_yield(L, n))
}

fn lua_b_corunning(L: &mut LuaState) -> LuaResult<i32> {
    if lua_pushthread(L) {
        lua_pushnil(L); // main thread is not a coroutine
    }
    Ok(1)
}

static CO_FUNCS: &[(&str, CFunction)] = &[
    ("create", lua_b_cocreate),
    ("resume", lua_b_coresume),
    ("running", lua_b_corunning),
    ("status", lua_b_costatus),
    ("wrap", lua_b_cowrap),
    ("yield", lua_b_yield),
];

// ** }======================================================

fn auxopen(L: &mut LuaState, name: &str, f: CFunction, u: CFunction) -> LuaResult<()> {
    lua_pushcfunction(L, u);
    lua_pushcclosure(L, f, 1);
    lua_setfield(L, -2, name)
}

static BASE_FUNCS: &[(&str, CFunction)] = &[
    ("assert", lua_b_assert),
    ("collectgarbage", lua_b_collectgarbage),
    ("dofile", lua_b_dofile),
    ("error", lua_b_error),
    ("gcinfo", lua_b_gcinfo),
    ("getfenv", lua_b_getfenv),
    ("getmetatable", lua_b_getmetatable),
    ("loadfile", lua_b_loadfile),
    ("load", lua_b_load),
    ("loadstring", lua_b_loadstring),
    ("next", lua_b_next),
    ("pcall", lua_b_pcall),
    ("print", lua_b_print),
    ("rawequal", lua_b_rawequal),
    ("rawget", lua_b_rawget),
    ("rawset", lua_b_rawset),
    ("select", lua_b_select),
    ("setfenv", lua_b_setfenv),
    ("setmetatable", lua_b_setmetatable),
    ("tonumber", lua_b_tonumber),
    ("tostring", lua_b_tostring),
    ("type", lua_b_type),
    ("unpack", lua_b_unpack),
    ("xpcall", lua_b_xpcall),
];

fn base_open(L: &mut LuaState) -> LuaResult<()> {
    // set global _G
    lua_pushvalue(L, LUA_GLOBALSINDEX);
    lua_setglobal(L, "_G");
    // open lib into global table
    lua_l_register(L, Some("_G"), BASE_FUNCS)?;
    lua_pushstring(L, LUA_VERSION);
    lua_setglobal(L, "_VERSION"); // set global _VERSION
    // `ipairs' and `pairs' need auxiliary functions as upvalues
    auxopen(L, "ipairs", lua_b_ipairs, ipairsaux)?;
    auxopen(L, "pairs", lua_b_pairs, lua_b_next)?;
    // `newproxy' needs a weaktable as upvalue
    lua_createtable(L, 0, 1); // new table `w'
    lua_pushvalue(L, -1); // `w' will be its own metatable
    lua_setmetatable(L, -2);
    lua_pushstring(L, "kv");
    lua_setfield(L, -2, "__mode")?; // metatable(w).__mode = "kv"
    lua_pushcclosure(L, lua_b_newproxy, 1);
    lua_setglobal(L, "newproxy"); // set global `newproxy'
    Ok(())
}

pub fn luaopen_base(L: &mut LuaState) -> LuaResult<i32> {
    base_open(L)?;
    lua_l_register(L, Some("coroutine"), CO_FUNCS)?;
    Ok(1)
}

