//! `lua_debug_lib.rs` -- port of `java/src/kurumi/LuaDebugLib.java`
//!
//! Interface from Lua to its debug API (`debug.*`).
//!
//! The Java code passes the inspected coroutine (`L1`) around as a second
//! `lua_State`.  In this port the inspected state is either the running state
//! itself (`Target::Same`) or another coroutine (`Target::Other`); the small
//! `tgt_*` helpers below dispatch on that distinction.

use std::cell::RefCell;
use std::rc::Rc;

use crate::lua::*;
use crate::lua_api::*;
use crate::lua_aux_lib::*;
use crate::lua_conf::lua_ql;
use crate::lua_debug::{
    lua_gethookcount, lua_gethookmask, lua_getinfo, lua_getlocal, lua_getstack, lua_setlocal,
    lua_sethook,
};
use crate::lua_do::LuaResult;
use crate::lua_state::LuaState;

/// size of the first part of the stack trace
const LEVELS1: i32 = 12;
/// size of the second part of the stack trace
const LEVELS2: i32 = 10;

/// The state a `debug.*` function operates on.
enum Target {
    /// The state the function is running on (the usual case).
    Same,
    /// Another thread, given as the first argument.
    Other(Rc<RefCell<LuaState>>),
}

/// Identity of a state, used as the key of the hook table.
fn state_id(L: &LuaState) -> usize {
    match L.self_rc() {
        Some(rc) => Rc::as_ptr(&rc) as *const u8 as usize,
        None => L as *const LuaState as usize,
    }
}

fn target_id(L: &LuaState, tgt: &Target) -> usize {
    match tgt {
        Target::Same => state_id(L),
        Target::Other(rc) => Rc::as_ptr(rc) as *const u8 as usize,
    }
}

/// Port of `getthread`: returns the thread to inspect plus the argument offset.
///
/// A thread that is currently executing (e.g. the caller of a coroutine that
/// inspects it) cannot be borrowed; that is reported as a Lua error instead of
/// raising a `RefCell` panic.
fn getthread(L: &mut LuaState) -> LuaResult<(Target, i32)> {
    if lua_isthread(L, 1) {
        if let Some(th) = lua_tothread(L, 1) {
            let th_id = Rc::as_ptr(&th) as *const u8 as usize;
            if th_id != state_id(L) {
                if th.try_borrow_mut().is_err() {
                    return Err(lua_l_error_msg(
                        L,
                        "cannot inspect a thread that is currently running",
                    ));
                }
                return Ok((Target::Other(th), 1));
            }
        }
    }
    Ok((Target::Same, 0))
}

fn tgt_getstack(L: &mut LuaState, tgt: &Target, level: i32, ar: &mut LuaDebug) -> i32 {
    match tgt {
        Target::Same => lua_getstack(L, level, ar),
        Target::Other(rc) => lua_getstack(&mut rc.borrow_mut(), level, ar),
    }
}

fn tgt_getinfo(L: &mut LuaState, tgt: &Target, what: &str, ar: &mut LuaDebug) -> i32 {
    match tgt {
        Target::Same => lua_getinfo(L, what, ar),
        Target::Other(rc) => lua_getinfo(&mut rc.borrow_mut(), what, ar),
    }
}

/// Pushes a copy of `L`'s value at `idx` on the target state.
fn tgt_push_value(L: &mut LuaState, tgt: &Target, idx: i32) {
    match tgt {
        Target::Same => lua_pushvalue(L, idx),
        Target::Other(rc) => {
            lua_pushvalue(L, idx);
            lua_xmove(L, &mut rc.borrow_mut(), 1);
        }
    }
}

// ** {======================================================================
// ** Hook support
// ** =======================================================================

/// Unique address used as the registry key of the hook table.
static HOOKKEY: u8 = 0;

fn hook_key() -> usize {
    &HOOKKEY as *const u8 as usize
}

static HOOKNAMES: [&str; 5] = ["call", "return", "line", "count", "tail return"];

/// Port of `hookf`: the hook installed by `debug.sethook`.
///
/// Stock Lua calls the hook function with `lua_call`, so an error inside the
/// hook propagates into the running program.  `LuaHook` has no way to report
/// an error, so the hook is invoked with `lua_pcall` instead: that keeps the
/// interpreter state consistent and the error object is reported on stderr.
fn hookf(L: &mut LuaState, ar: &mut LuaDebug) {
    let id = state_id(L);
    let saved_top = L.top;
    let r = (|| -> LuaResult<()> {
        lua_pushlightuserdata(L, hook_key());
        lua_rawget(L, LUA_REGISTRYINDEX)?;
        lua_pushlightuserdata(L, id);
        lua_rawget(L, -2)?;
        if lua_isfunction(L, -1) {
            let event = ar.event;
            let name = HOOKNAMES.get(event as usize).copied().unwrap_or("?");
            lua_pushstring(L, name);
            if ar.currentline >= 0 {
                lua_pushinteger(L, ar.currentline);
            } else {
                lua_pushnil(L);
            }
            lua_getinfo(L, "lS", ar);
            if lua_pcall(L, 2, 0, 0) != 0 {
                let msg = lua_tolstring(L, -1)
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                eprintln!("error in debug hook: {}", msg);
            }
        }
        Ok(())
    })();
    if r.is_err() {
        // the hook signature cannot report errors; discard its partial results
        L.top = saved_top;
    }
}

/// Port of `makemask`.
fn makemask(smask: &str, count: i32) -> i32 {
    let mut mask = 0;
    if smask.contains('c') {
        mask |= LUA_MASKCALL;
    }
    if smask.contains('r') {
        mask |= LUA_MASKRET;
    }
    if smask.contains('l') {
        mask |= LUA_MASKLINE;
    }
    if count > 0 {
        mask |= LUA_MASKCOUNT;
    }
    mask
}

/// Port of `unmakemask`.
fn unmakemask(mask: i32) -> String {
    let mut smask = String::new();
    if mask & LUA_MASKCALL != 0 {
        smask.push('c');
    }
    if mask & LUA_MASKRET != 0 {
        smask.push('r');
    }
    if mask & LUA_MASKLINE != 0 {
        smask.push('l');
    }
    smask
}

/// Port of `gethooktable`.
fn gethooktable(L: &mut LuaState) -> LuaResult<()> {
    lua_pushlightuserdata(L, hook_key());
    lua_rawget(L, LUA_REGISTRYINDEX)?;
    if !lua_istable(L, -1) {
        lua_pop(L, 1);
        lua_createtable(L, 0, 1);
        lua_pushlightuserdata(L, hook_key());
        lua_pushvalue(L, -2);
        lua_rawset(L, LUA_REGISTRYINDEX)?;
    }
    Ok(())
}

// ** }======================================================================

// ** {======================================================================
// ** The `debug' library
// ** =======================================================================

fn db_getregistry(L: &mut LuaState) -> LuaResult<i32> {
    lua_pushvalue(L, LUA_REGISTRYINDEX);
    Ok(1)
}

fn db_getmetatable(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checkany(L, 1)?;
    if !lua_getmetatable(L, 1) {
        lua_pushnil(L); // no metatable
    }
    Ok(1)
}

fn db_setmetatable(L: &mut LuaState) -> LuaResult<i32> {
    let t = lua_type(L, 2);
    lua_l_argcheck(
        L,
        t == LUA_TNIL || t == LUA_TTABLE,
        2,
        "nil or table expected",
    )?;
    lua_settop(L, 2);
    let res = lua_setmetatable(L, 1);
    lua_pushboolean(L, res);
    Ok(1)
}

fn db_getfenv(L: &mut LuaState) -> LuaResult<i32> {
    lua_getfenv(L, 1)?;
    Ok(1)
}

fn db_setfenv(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checktype(L, 2, LUA_TTABLE)?;
    lua_settop(L, 2);
    if !lua_setfenv(L, 1)? {
        return Err(lua_l_error_msg(
            L,
            &format!(
                "{} cannot change environment of given object",
                lua_ql("setfenv")
            ),
        ));
    }
    Ok(1)
}

fn settabss(L: &mut LuaState, i: &str, v: Option<&str>) -> LuaResult<()> {
    match v {
        Some(v) => lua_pushstring(L, v),
        None => lua_pushnil(L),
    }
    lua_setfield(L, -2, i)
}

fn settabsi(L: &mut LuaState, i: &str, v: i32) -> LuaResult<()> {
    lua_pushinteger(L, v);
    lua_setfield(L, -2, i)
}

/// Port of `treatstackoption`.  The value pushed by `lua_getinfo` sits below
/// the result table in the same-state case; move it back on top and store it.
fn treatstackoption(L: &mut LuaState, tgt: &Target, fname: &str) -> LuaResult<()> {
    match tgt {
        Target::Same => {
            lua_insert(L, -2);
        }
        Target::Other(rc) => {
            lua_xmove(&mut rc.borrow_mut(), L, 1);
        }
    }
    lua_setfield(L, -2, fname)
}

/// The core `funcinfo` stores `"=[C]"` directly in `short_src`, whereas the
/// reference implementation runs `luaO_chunkid` over `"=[C]"`, which yields
/// `"[C]"` (the `=` prefix only marks a "literal" source name).  Normalize it
/// here so `debug.getinfo`/`debug.traceback` match stock Lua.
fn short_src(ar: &LuaDebug) -> &str {
    if ar.short_src == "=[C]" {
        "[C]"
    } else {
        &ar.short_src
    }
}

/// Fills the result table of `debug.getinfo`.
fn fill_info_table(L: &mut LuaState, options: &str, ar: &LuaDebug) -> LuaResult<()> {
    lua_createtable(L, 0, 2);
    if options.contains('S') {
        settabss(L, "source", ar.source.as_deref())?;
        settabss(L, "short_src", Some(short_src(ar)))?;
        settabsi(L, "linedefined", ar.linedefined)?;
        settabsi(L, "lastlinedefined", ar.lastlinedefined)?;
        settabss(L, "what", ar.what.as_deref())?;
    }
    if options.contains('l') {
        settabsi(L, "currentline", ar.currentline)?;
    }
    if options.contains('u') {
        settabsi(L, "nups", ar.nups)?;
    }
    if options.contains('n') {
        settabss(L, "name", ar.name.as_deref())?;
        // `namewhat' is "" (never nil) when no name could be found
        settabss(L, "namewhat", Some(ar.namewhat.as_deref().unwrap_or("")))?;
    }
    Ok(())
}

fn db_getinfo(L: &mut LuaState) -> LuaResult<i32> {
    let (tgt, arg) = getthread(L)?;
    let mut ar = LuaDebug::default();
    let options = lua_l_optstring(L, arg + 2, "flnSu")?
        .to_string_lossy()
        .into_owned();
    let target_options;
    if lua_isnumber(L, arg + 1) {
        let level = lua_tointeger(L, arg + 1);
        if tgt_getstack(L, &tgt, level, &mut ar) == 0 {
            lua_pushnil(L); // level out of range
            return Ok(1);
        }
        target_options = options.clone();
    } else if lua_isfunction(L, arg + 1) {
        target_options = format!(">{}", options);
        tgt_push_value(L, &tgt, arg + 1);
    } else {
        return Err(lua_l_argerror(L, arg + 1, "function or level expected"));
    }
    if tgt_getinfo(L, &tgt, &target_options, &mut ar) == 0 {
        return Err(lua_l_argerror(L, arg + 2, "invalid option"));
    }
    fill_info_table(L, &options, &ar)?;
    if options.contains('L') {
        treatstackoption(L, &tgt, "activelines")?;
    }
    if options.contains('f') {
        treatstackoption(L, &tgt, "func")?;
    }
    Ok(1) // return table
}

fn db_getlocal(L: &mut LuaState) -> LuaResult<i32> {
    let (tgt, arg) = getthread(L)?;
    let mut ar = LuaDebug::default();
    let level = lua_l_checkinteger(L, arg + 1)?;
    if tgt_getstack(L, &tgt, level, &mut ar) == 0 {
        // out of range?
        return Err(lua_l_argerror(L, arg + 1, "level out of range"));
    }
    let n = lua_l_checkinteger(L, arg + 2)?;
    let name = match &tgt {
        Target::Same => lua_getlocal(L, &ar, n),
        Target::Other(rc) => {
            let mut l1 = rc.borrow_mut();
            let name = lua_getlocal(&mut l1, &ar, n);
            if name.is_some() {
                lua_xmove(&mut l1, L, 1);
            }
            name
        }
    };
    match name {
        Some(name) => {
            lua_pushstring(L, &name);
            lua_pushvalue(L, -2);
            Ok(2)
        }
        None => {
            lua_pushnil(L);
            Ok(1)
        }
    }
}

fn db_setlocal(L: &mut LuaState) -> LuaResult<i32> {
    let (tgt, arg) = getthread(L)?;
    let mut ar = LuaDebug::default();
    let level = lua_l_checkinteger(L, arg + 1)?;
    if tgt_getstack(L, &tgt, level, &mut ar) == 0 {
        // out of range?
        return Err(lua_l_argerror(L, arg + 1, "level out of range"));
    }
    lua_l_checkany(L, arg + 3)?;
    lua_settop(L, arg + 3);
    let n = lua_l_checkinteger(L, arg + 2)?;
    let name = match &tgt {
        Target::Same => lua_setlocal(L, &ar, n),
        Target::Other(rc) => {
            let mut l1 = rc.borrow_mut();
            lua_xmove(L, &mut l1, 1);
            lua_setlocal(&mut l1, &ar, n)
        }
    };
    match name {
        Some(name) => lua_pushstring(L, &name),
        None => lua_pushnil(L),
    }
    Ok(1)
}

fn auxupvalue(L: &mut LuaState, get: bool) -> LuaResult<i32> {
    let n = lua_l_checkinteger(L, 2)?;
    lua_l_checktype(L, 1, LUA_TFUNCTION)?;
    if lua_iscfunction(L, 1) {
        // cannot touch C upvalues from Lua
        return Ok(0);
    }
    let name = if get {
        lua_getupvalue(L, 1, n)
    } else {
        lua_setupvalue(L, 1, n)
    };
    let name = match name {
        Some(name) => name,
        None => return Ok(0),
    };
    lua_pushstring(L, &name);
    let get = get as i32;
    lua_insert(L, -(get + 1));
    Ok(get + 1)
}

fn db_getupvalue(L: &mut LuaState) -> LuaResult<i32> {
    auxupvalue(L, true)
}

fn db_setupvalue(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checkany(L, 3)?;
    auxupvalue(L, false)
}

fn db_sethook(L: &mut LuaState) -> LuaResult<i32> {
    let (tgt, arg) = getthread(L)?;
    let mut func: Option<LuaHook> = None;
    let mut mask = 0;
    let mut count = 0;
    if lua_type(L, arg + 1) <= 0 {
        lua_settop(L, arg + 1);
        // turn off hooks
    } else {
        let smask = lua_l_checkstring(L, arg + 2)?
            .to_string_lossy()
            .into_owned();
        lua_l_checktype(L, arg + 1, LUA_TFUNCTION)?;
        count = lua_l_optinteger(L, arg + 3, 0)?;
        func = Some(hookf as LuaHook);
        mask = makemask(&smask, count);
    }
    gethooktable(L)?;
    let id = target_id(L, &tgt);
    lua_pushlightuserdata(L, id);
    lua_pushvalue(L, arg + 1);
    lua_rawset(L, -3)?; // set new hook
    lua_pop(L, 1); // remove hook table
    match &tgt {
        Target::Same => {
            lua_sethook(L, func, mask, count);
        }
        Target::Other(rc) => {
            lua_sethook(&mut rc.borrow_mut(), func, mask, count);
        }
    }
    Ok(0)
}

fn db_gethook(L: &mut LuaState) -> LuaResult<i32> {
    let (tgt, _arg) = getthread(L)?;
    let mask = match &tgt {
        Target::Same => lua_gethookmask(L),
        Target::Other(rc) => lua_gethookmask(&rc.borrow()),
    };
    let hook = match &tgt {
        Target::Same => L.hook,
        Target::Other(rc) => rc.borrow().hook,
    };
    // hooks installed by `debug.sethook' live in the hook table; any other
    // hook is "external"
    #[allow(function_casts_as_integer)]
    let external = match hook {
        None => false,
        Some(h) => h as usize != hookf as usize,
    };
    if external {
        lua_pushstring(L, "external hook");
    } else {
        gethooktable(L)?;
        let id = target_id(L, &tgt);
        lua_pushlightuserdata(L, id);
        lua_rawget(L, -2)?; // get hook
        lua_remove(L, -2); // remove hook table
    }
    lua_pushstring(L, &unmakemask(mask));
    let count = match &tgt {
        Target::Same => lua_gethookcount(L),
        Target::Other(rc) => lua_gethookcount(&rc.borrow()),
    };
    lua_pushinteger(L, count);
    Ok(3)
}

fn db_debug(L: &mut LuaState) -> LuaResult<i32> {
    use std::io::Write;
    loop {
        print!("lua_debug> ");
        std::io::stdout().flush().ok();
        let mut line = String::new();
        match std::io::stdin().read_line(&mut line) {
            Ok(0) | Err(_) => return Ok(0),
            Ok(_) => {}
        }
        if line == "cont\n" || line == "cont" {
            return Ok(0);
        }
        if lua_l_loadbuffer(L, line.as_bytes(), "=(debug command)") != 0
            || lua_pcall(L, 0, 0, 0) != 0
        {
            let msg = lua_tolstring(L, -1)
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            eprintln!("{}", msg);
        }
        lua_settop(L, 0); // remove eventual returns
    }
}

/// Port of `db_errorfb` (`debug.traceback`).
fn db_errorfb(L: &mut LuaState) -> LuaResult<i32> {
    let (tgt, arg) = getthread(L)?;
    let mut ar = LuaDebug::default();
    let mut level;
    if lua_isnumber(L, arg + 2) {
        level = lua_tointeger(L, arg + 2);
        lua_pop(L, 1);
    } else {
        // level 0 may be this own function
        level = if arg == 0 { 1 } else { 0 };
    }
    if lua_gettop(L) == arg {
        lua_pushstring(L, "");
    } else if !lua_isstring(L, arg + 1) {
        return Ok(1); // message is not a string
    } else {
        lua_pushstring(L, "\n");
    }
    lua_pushstring(L, "stack traceback:");
    let mut firstpart = true; // still before eventual `...'
    while tgt_getstack(L, &tgt, level, &mut ar) != 0 {
        level += 1;
        if level > LEVELS1 && firstpart {
            // no more than `LEVELS2' more levels?
            if tgt_getstack(L, &tgt, level + LEVELS2, &mut ar) == 0 {
                level -= 1; // keep going
            } else {
                lua_pushstring(L, "\n\t..."); // too many levels
                while tgt_getstack(L, &tgt, level + LEVELS2, &mut ar) != 0 {
                    // find last levels
                    level += 1;
                }
            }
            firstpart = false;
            continue;
        }
        lua_pushstring(L, "\n\t");
        tgt_getinfo(L, &tgt, "Snl", &mut ar);
        lua_pushstring(L, &format!("{}:", short_src(&ar)));
        if ar.currentline > 0 {
            lua_pushstring(L, &format!("{}:", ar.currentline));
        }
        let namewhat = ar.namewhat.clone().unwrap_or_default();
        if !namewhat.is_empty() {
            // is there a name?
            lua_pushstring(
                L,
                &format!(" in function '{}'", ar.name.clone().unwrap_or_default()),
            );
        } else {
            let what = ar.what.clone().unwrap_or_default();
            if what.starts_with('m') {
                // main?
                lua_pushstring(L, " in main chunk");
            } else if what.starts_with('C') || what.starts_with('t') {
                // C function or tail call
                lua_pushstring(L, " ?");
            } else {
                lua_pushstring(
                    L,
                    &format!(" in function <{}:{}>", short_src(&ar), ar.linedefined),
                );
            }
        }
        let n = lua_gettop(L) - arg;
        lua_concat(L, n)?;
    }
    let n = lua_gettop(L) - arg;
    lua_concat(L, n)?;
    Ok(1)
}

static DEBUG_FUNCS: &[(&str, CFunction)] = &[
    ("debug", db_debug),
    ("getfenv", db_getfenv),
    ("gethook", db_gethook),
    ("getinfo", db_getinfo),
    ("getlocal", db_getlocal),
    ("getregistry", db_getregistry),
    ("getmetatable", db_getmetatable),
    ("getupvalue", db_getupvalue),
    ("setfenv", db_setfenv),
    ("sethook", db_sethook),
    ("setlocal", db_setlocal),
    ("setmetatable", db_setmetatable),
    ("setupvalue", db_setupvalue),
    ("traceback", db_errorfb),
];

pub fn luaopen_debug(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_register(L, Some("debug"), DEBUG_FUNCS)?;
    Ok(1)
}

