//! `lua_aux_lib.rs` -- port of `java/src/kurumi/LuaAuxLib.java`
//!
//! Auxiliary functions for building Lua libraries.

use std::cell::RefCell;
use std::io::Read;
use std::rc::Rc;

use crate::lua::*;
use crate::lua_conf;
use crate::lua_debug::{lua_g_errormsg, lua_g_runerror, lua_getinfo, lua_getstack};
use crate::lua_do::{LuaError, LuaResult};
use crate::lua_object::*;
use crate::lua_state::LuaState;
use crate::lua_string::{lua_s_new, lua_s_newlstr, LuaStr};
use crate::lua_table::Table;
use crate::lua_api::*;

/// extra error code for `luaL_load'
pub const LUA_ERRFILE: i32 = LUA_ERRERR + 1;

/// pre-defined references
pub const LUA_NOREF: i32 = -2;
pub const LUA_REFNIL: i32 = -1;
pub const FREELIST_REF: i32 = 0;

pub const LIMIT: i32 = LUA_MINSTACK / 2;

pub static LUA_IDENT: &str = "$Lua: Lua 5.1.4 Copyright (C) 1994-2008 Lua.org, PUC-Rio $\n";

/// Port of `abs_index`.
pub fn abs_index(L: &mut LuaState, i: i32) -> i32 {
    if i > 0 || i <= LUA_REGISTRYINDEX {
        i
    } else {
        lua_gettop(L) + i + 1
    }
}

/// Builds an error object (applying the current error handler) and returns it
/// as a `LuaError`.  Mirrors `luaL_error`.
pub fn lua_l_error_msg(L: &mut LuaState, msg: &str) -> LuaError {
    let where_ = lua_l_where_string(L, 1);
    let full = format!("{}{}", where_, msg);
    lua_g_errormsg(L, Value::Str(lua_s_new(&full)))
}

/// Convenience wrapper taking a closure to format the message.
pub fn lua_l_error<F>(L: &mut LuaState, f: F) -> LuaError
where
    F: FnOnce() -> String,
{
    let msg = f();
    lua_l_error_msg(L, &msg)
}

/// Port of `luaL_where` (returns the prefix string instead of pushing it).
pub fn lua_l_where_string(L: &mut LuaState, level: i32) -> String {
    let mut ar = LuaDebug::default();
    if lua_getstack(L, level, &mut ar) != 0 {
        lua_getinfo(L, "Sl", &mut ar);
        if ar.currentline > 0 {
            return format!("{}:{}: ", ar.short_src, ar.currentline);
        }
    }
    String::new()
}

/// Port of `luaL_where` (pushes the location string).
pub fn lua_l_where(L: &mut LuaState, level: i32) {
    let s = lua_l_where_string(L, level);
    L.push(Value::Str(lua_s_new(&s)));
}

/// Port of `luaL_argerror`.
pub fn lua_l_argerror(L: &mut LuaState, narg: i32, extramsg: &str) -> LuaError {
    let mut ar = LuaDebug::default();
    if lua_getstack(L, 0, &mut ar) == 0 {
        // no stack frame?
        return lua_l_error_msg(L, &format!("bad argument #{} ({})", narg, extramsg));
    }
    lua_getinfo(L, "n", &mut ar);
    let mut narg = narg;
    if ar.namewhat.as_deref() == Some("method") {
        narg -= 1; // do not count `self'
        if narg == 0 {
            return lua_l_error_msg(
                L,
                &format!(
                    "calling '{}' on bad self ({})",
                    ar.name.clone().unwrap_or_default(),
                    extramsg
                ),
            );
        }
    }
    let name = ar.name.clone().unwrap_or_else(|| "?".to_string());
    lua_l_error_msg(
        L,
        &format!("bad argument #{} to '{}' ({})", narg, name, extramsg),
    )
}

/// Port of `luaL_typerror`.
pub fn lua_l_typerror(L: &mut LuaState, narg: i32, tname: &str) -> LuaError {
    let msg = format!("{} expected, got {}", tname, lua_l_typename(L, narg));
    lua_l_argerror(L, narg, &msg)
}

fn tag_error(L: &mut LuaState, narg: i32, tag: i32) -> LuaError {
    let tname = crate::lua_tm::lua_t_typenames(tag).to_string();
    lua_l_typerror(L, narg, &tname)
}

pub fn lua_l_typename(L: &mut LuaState, i: i32) -> &'static str {
    let t = lua_type(L, i);
    crate::lua_tm::lua_t_typenames(t)
}

/// Port of `luaL_argcheck`.
pub fn lua_l_argcheck(L: &mut LuaState, cond: bool, numarg: i32, extramsg: &str) -> LuaResult<()> {
    if !cond {
        return Err(lua_l_argerror(L, numarg, extramsg));
    }
    Ok(())
}

/// Port of `luaL_checkstring` / `luaL_checklstring`.
pub fn lua_l_checkstring(L: &mut LuaState, narg: i32) -> LuaResult<Rc<LuaStr>> {
    match lua_tolstring(L, narg) {
        Some(s) => Ok(s),
        None => Err(tag_error(L, narg, LUA_TSTRING)),
    }
}

/// Port of `luaL_optlstring` (returns the default if the argument is absent).
pub fn lua_l_optstring(L: &mut LuaState, narg: i32, def: &str) -> LuaResult<Rc<LuaStr>> {
    if lua_type(L, narg) <= 0 {
        Ok(lua_s_new(def))
    } else {
        lua_l_checkstring(L, narg)
    }
}

/// Port of `luaL_checknumber`.
pub fn lua_l_checknumber(L: &mut LuaState, narg: i32) -> LuaResult<f64> {
    if !lua_isnumber(L, narg) {
        return Err(tag_error(L, narg, LUA_TNUMBER));
    }
    Ok(lua_tonumber(L, narg))
}

/// Port of `luaL_optnumber`.
pub fn lua_l_optnumber(L: &mut LuaState, narg: i32, def: f64) -> LuaResult<f64> {
    if lua_type(L, narg) <= 0 {
        Ok(def)
    } else {
        lua_l_checknumber(L, narg)
    }
}

/// Port of `luaL_checkinteger`.
pub fn lua_l_checkinteger(L: &mut LuaState, narg: i32) -> LuaResult<i32> {
    if !lua_isnumber(L, narg) {
        return Err(tag_error(L, narg, LUA_TNUMBER));
    }
    Ok(lua_tointeger(L, narg))
}

/// Port of `luaL_optinteger`.
pub fn lua_l_optinteger(L: &mut LuaState, narg: i32, def: i32) -> LuaResult<i32> {
    if lua_type(L, narg) <= 0 {
        Ok(def)
    } else {
        lua_l_checkinteger(L, narg)
    }
}

/// Port of `luaL_checktype`.
pub fn lua_l_checktype(L: &mut LuaState, narg: i32, t: i32) -> LuaResult<()> {
    if lua_type(L, narg) != t {
        return Err(tag_error(L, narg, t));
    }
    Ok(())
}

/// Port of `luaL_checkany`.
pub fn lua_l_checkany(L: &mut LuaState, narg: i32) -> LuaResult<()> {
    if lua_type(L, narg) == LUA_TNONE {
        return Err(lua_l_argerror(L, narg, "value expected"));
    }
    Ok(())
}

/// Port of `luaL_checkstack`.
pub fn lua_l_checkstack(L: &mut LuaState, space: i32, mes: &str) -> LuaResult<()> {
    if !lua_checkstack(L, space) {
        return Err(lua_l_error_msg(L, &format!("stack overflow ({})", mes)));
    }
    Ok(())
}

/// Port of `luaL_checkoption`.
pub fn lua_l_checkoption(
    L: &mut LuaState,
    narg: i32,
    def: Option<&str>,
    lst: &[&str],
) -> LuaResult<i32> {
    let name = match def {
        Some(d) => lua_l_optstring(L, narg, d)?,
        None => lua_l_checkstring(L, narg)?,
    };
    for (i, item) in lst.iter().enumerate() {
        if item.as_bytes() == name.bytes.as_slice() {
            return Ok(i as i32);
        }
    }
    let msg = format!("invalid option '{}'", name.to_string_lossy());
    Err(lua_l_argerror(L, narg, &msg))
}

/// Port of `luaL_newmetatable`.
pub fn lua_l_newmetatable(L: &mut LuaState, tname: &str) -> LuaResult<bool> {
    lua_getfield(L, LUA_REGISTRYINDEX, tname)?; // get registry.name
    if !lua_isnil(L, -1) {
        return Ok(false); // leave previous value on top, but return false
    }
    lua_pop(L, 1);
    lua_newtable(L); // create metatable
    lua_pushvalue(L, -1);
    lua_setfield(L, LUA_REGISTRYINDEX, tname)?; // registry.name = metatable
    Ok(true)
}

/// Port of `luaL_getmetatable` (pushes `registry[tname]`).
pub fn lua_l_getmetatable(L: &mut LuaState, tname: &str) -> LuaResult<()> {
    lua_getfield(L, LUA_REGISTRYINDEX, tname)
}

/// Port of `luaL_checkudata`.
pub fn lua_l_checkudata(
    L: &mut LuaState,
    ud: i32,
    tname: &str,
) -> LuaResult<Rc<RefCell<UserData>>> {
    let p = lua_touserdata(L, ud);
    if let Some(p) = p {
        if lua_getmetatable(L, ud) {
            lua_getfield(L, LUA_REGISTRYINDEX, tname)?; // get correct metatable
            if lua_rawequal(L, -1, -2) != 0 {
                lua_pop(L, 2); // remove both metatables
                return Ok(p);
            }
            lua_pop(L, 2);
        }
    }
    let t = tname.to_string();
    Err(lua_l_typerror(L, ud, &t))
}

/// Port of `luaL_getmetafield`.
pub fn lua_l_getmetafield(L: &mut LuaState, obj: i32, event: &str) -> LuaResult<bool> {
    if !lua_getmetatable(L, obj) {
        return Ok(false); // no metatable
    }
    lua_pushstring(L, event);
    lua_rawget(L, -2)?;
    if lua_isnil(L, -1) {
        lua_pop(L, 2); // remove metatable and metafield
        Ok(false)
    } else {
        lua_remove(L, -2); // remove only metatable
        Ok(true)
    }
}

/// Port of `luaL_callmeta`.
pub fn lua_l_callmeta(L: &mut LuaState, obj: i32, event: &str) -> LuaResult<bool> {
    let obj = abs_index(L, obj);
    if !lua_l_getmetafield(L, obj, event)? {
        return Ok(false);
    }
    lua_pushvalue(L, obj);
    lua_call(L, 1, 1)?;
    Ok(true)
}

/// Registers a library.  Port of `luaL_register` / `luaI_openlib`.
pub fn lua_l_register(
    L: &mut LuaState,
    libname: Option<&str>,
    funcs: &[(&str, CFunction)],
) -> LuaResult<()> {
    if let Some(libname) = libname {
        let size = funcs.len() as i32;
        // check whether lib already exists
        lua_l_findtable(L, LUA_REGISTRYINDEX, "_LOADED", 1)?;
        lua_getfield(L, -1, libname)?; // get _LOADED[libname]
        if !lua_istable(L, -1) {
            // not found?
            lua_pop(L, 1); // remove previous result
            // try global variable (and create one if it does not exist)
            if lua_l_findtable(L, LUA_GLOBALSINDEX, libname, size)?.is_some() {
                return Err(lua_l_error_msg(
                    L,
                    &format!("name conflict for module '{}'", libname),
                ));
            }
            lua_pushvalue(L, -1);
            lua_setfield(L, -3, libname)?; // _LOADED[libname] = new table
        }
        lua_remove(L, -2); // remove _LOADED table
        lua_insert(L, -1);
    }
    for (name, func) in funcs {
        lua_pushcclosure(L, *func, 0);
        lua_setfield(L, -2, name)?;
    }
    Ok(())
}

/// Port of `luaL_findtable`.
pub fn lua_l_findtable(
    L: &mut LuaState,
    idx: i32,
    fname: &str,
    szhint: i32,
) -> LuaResult<Option<String>> {
    let mut fname = fname.to_string();
    lua_pushvalue(L, idx);
    loop {
        let (part, rest) = match fname.find('.') {
            Some(p) => (fname[..p].to_string(), Some(fname[p + 1..].to_string())),
            None => (fname.clone(), None),
        };
        lua_pushstring(L, &part);
        lua_rawget(L, -2)?;
        if lua_isnil(L, -1) {
            // no such field?
            lua_pop(L, 1); // remove this nil
            lua_createtable(L, 0, if rest.is_some() { 1 } else { szhint });
            lua_pushstring(L, &part);
            lua_pushvalue(L, -2);
            lua_settable(L, -4)?; // set new table into field
        } else if !lua_istable(L, -1) {
            // field has a non-table value?
            lua_pop(L, 2); // remove table and value
            return Ok(Some(part));
        }
        lua_remove(L, -2); // remove previous table
        match rest {
            Some(r) => fname = r,
            None => break,
        }
    }
    Ok(None)
}

/// Port of `luaL_gsub`.
pub fn lua_l_gsub(L: &mut LuaState, s: &str, p: &str, r: &str) -> Rc<LuaStr> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(pos) = rest.find(p) {
        out.extend_from_slice(rest[..pos].as_bytes());
        out.extend_from_slice(r.as_bytes());
        rest = &rest[pos + p.len()..];
    }
    out.extend_from_slice(rest.as_bytes());
    let st = lua_s_newlstr(&out);
    L.push(Value::Str(st.clone()));
    st
}

/// Port of `luaL_ref`.
pub fn lua_l_ref(L: &mut LuaState, t: i32) -> LuaResult<i32> {
    let t = abs_index(L, t);
    if lua_isnil(L, -1) {
        lua_pop(L, 1); // remove from stack
        return Ok(LUA_REFNIL);
    }
    lua_rawgeti(L, t, FREELIST_REF)?; // get first free element
    let mut ref_ = lua_tointeger(L, -1);
    lua_pop(L, 1);
    if ref_ != 0 {
        // any free element?
        lua_rawgeti(L, t, ref_)?; // remove it from list
        lua_rawseti(L, t, FREELIST_REF)?; // (t[FREELIST_REF] = t[ref])
    } else {
        // no free elements
        ref_ = lua_objlen(L, t);
        ref_ += 1; // create new reference
    }
    lua_rawseti(L, t, ref_)?;
    Ok(ref_)
}

/// Port of `luaL_unref`.
pub fn lua_l_unref(L: &mut LuaState, t: i32, ref_: i32) -> LuaResult<()> {
    if ref_ >= 0 {
        let t = abs_index(L, t);
        lua_rawgeti(L, t, FREELIST_REF)?;
        lua_rawseti(L, t, ref_)?; // t[ref] = t[FREELIST_REF]
        lua_pushinteger(L, ref_);
        lua_rawseti(L, t, FREELIST_REF)?; // t[FREELIST_REF] = ref
    }
    Ok(())
}

// ** Generic buffer manipulation

/// A simple growable byte buffer (port of `luaL_Buffer`).
pub struct LuaLBuffer {
    pub buf: Vec<u8>,
}

impl LuaLBuffer {
    pub fn new() -> LuaLBuffer {
        LuaLBuffer { buf: Vec::new() }
    }

    pub fn add_char(&mut self, c: u8) {
        self.buf.push(c);
    }

    pub fn add_bytes(&mut self, s: &[u8]) {
        self.buf.extend_from_slice(s);
    }

    pub fn add_str(&mut self, s: &str) {
        self.buf.extend_from_slice(s.as_bytes());
    }

    pub fn add_value(&mut self, L: &mut LuaState) -> LuaResult<()> {
        // pops the value on the top of the stack and appends it as a string
        let s = match lua_tolstring(L, -1) {
            Some(s) => s,
            None => return Err(lua_l_error_msg(L, "string expected")),
        };
        self.buf.extend_from_slice(&s.bytes);
        L.top -= 1;
        Ok(())
    }

    /// Pushes the buffer contents as a string.
    pub fn push_result(&mut self, L: &mut LuaState) -> Rc<LuaStr> {
        let s = lua_s_newlstr(&self.buf);
        L.push(Value::Str(s.clone()));
        s
    }
}

/// Port of `luaL_buffinit` (returns a fresh buffer).
pub fn lua_l_buffinit() -> LuaLBuffer {
    LuaLBuffer::new()
}

// ** Load functions

/// Port of `luaL_loadbuffer`.
pub fn lua_l_loadbuffer(L: &mut LuaState, buff: &[u8], name: &str) -> i32 {
    if buff.first() == Some(&(LUA_SIGNATURE.as_bytes()[0])) {
        return match crate::lua_undump::lua_u_undump(L, buff, name) {
            Ok(()) => 0,
            Err(msg) => {
                L.push(Value::Str(lua_s_new(&msg)));
                LUA_ERRSYNTAX
            }
        };
    }
    lua_load_bytes(L, buff, name)
}

/// Port of `luaL_loadstring`.
pub fn lua_l_loadstring(L: &mut LuaState, s: &str) -> i32 {
    lua_l_loadbuffer(L, s.as_bytes(), s)
}

/// Port of `luaL_loadfile`.
pub fn lua_l_loadfile(L: &mut LuaState, filename: Option<&str>) -> i32 {
    let (chunkname, data) = match filename {
        None => {
            let mut data = Vec::new();
            let _ = std::io::stdin().read_to_end(&mut data);
            ("=stdin".to_string(), data)
        }
        Some(f) => match std::fs::read(f) {
            Ok(d) => (format!("@{}", f), d),
            Err(e) => {
                L.push(Value::Str(lua_s_new(&format!(
                    "cannot open {}: {}",
                    f, e
                ))));
                return LUA_ERRFILE;
            }
        },
    };
    let data = strip_shebang(data);
    lua_l_loadbuffer(L, &data, &chunkname)
}

fn strip_shebang(mut data: Vec<u8>) -> Vec<u8> {
    if data.first() == Some(&b'#') {
        // skip first line
        if let Some(pos) = data.iter().position(|&c| c == b'\n') {
            data.drain(0..=pos);
        } else {
            data.clear();
        }
    }
    data
}

// ** State creation

fn panic(_L: &mut LuaState) -> Result<i32, LuaError> {
    // to avoid warnings
    Err(LuaError::new(
        LUA_ERRRUN,
        Value::Str(lua_s_new("PANIC: unprotected error in call to Lua API")),
    ))
}

/// Port of `luaL_newstate`.
pub fn luaL_newstate() -> Option<Rc<RefCell<LuaState>>> {
    let rc = crate::lua_state::lua_newstate();
    {
        let mut L = rc.borrow_mut();
        lua_atpanic(&mut L, Some(panic));
    }
    Some(rc)
}

