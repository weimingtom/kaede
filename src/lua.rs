//! `lua.rs` -- port of `java/src/kurumi/Lua.java`
//!
//! Basic type definitions, constants and C-API callback types.

use crate::lua_state::LuaState;

pub const LUA_VERSION: &str = "Lua 5.1";
pub const LUA_RELEASE: &str = "Lua 5.1.4";
pub const LUA_VERSION_NUM: i32 = 501;
pub const LUA_COPYRIGHT: &str = "Copyright (C) 1994-2008 Lua.org, PUC-Rio";
pub const LUA_AUTHORS: &str = "R. Ierusalimschy, L. H. de Figueiredo & W. Celes";

/// mark for precompiled code (`<esc>Lua')
pub const LUA_SIGNATURE: &str = "\x1bLua";

/// option for multiple returns in `lua_pcall' and `lua_call'
pub const LUA_MULTRET: i32 = -1;

/// pseudo-indices
pub const LUA_REGISTRYINDEX: i32 = -10000;
pub const LUA_ENVIRONINDEX: i32 = -10001;
pub const LUA_GLOBALSINDEX: i32 = -10002;

pub fn lua_upvalueindex(i: i32) -> i32 {
    LUA_GLOBALSINDEX - i
}

// thread status; 0 is OK
pub const LUA_YIELD: i32 = 1;
pub const LUA_ERRRUN: i32 = 2;
pub const LUA_ERRSYNTAX: i32 = 3;
pub const LUA_ERRMEM: i32 = 4;
pub const LUA_ERRERR: i32 = 5;

/// basic types
pub const LUA_TNONE: i32 = -1;

pub const LUA_TNIL: i32 = 0;
pub const LUA_TBOOLEAN: i32 = 1;
pub const LUA_TLIGHTUSERDATA: i32 = 2;
pub const LUA_TNUMBER: i32 = 3;
pub const LUA_TSTRING: i32 = 4;
pub const LUA_TTABLE: i32 = 5;
pub const LUA_TFUNCTION: i32 = 6;
pub const LUA_TUSERDATA: i32 = 7;
pub const LUA_TTHREAD: i32 = 8;

/// minimum Lua stack available to a C function
pub const LUA_MINSTACK: i32 = 20;

/// garbage-collection function and options
pub const LUA_GCSTOP: i32 = 0;
pub const LUA_GCRESTART: i32 = 1;
pub const LUA_GCCOLLECT: i32 = 2;
pub const LUA_GCCOUNT: i32 = 3;
pub const LUA_GCCOUNTB: i32 = 4;
pub const LUA_GCSTEP: i32 = 5;
pub const LUA_GCSETPAUSE: i32 = 6;
pub const LUA_GCSETSTEPMUL: i32 = 7;

pub fn lua_pop(L: &mut LuaState, n: i32) {
    crate::lua_api::lua_settop(L, -(n) - 1);
}

pub fn lua_newtable(L: &mut LuaState) {
    crate::lua_api::lua_createtable(L, 0, 0);
}

pub fn lua_register(L: &mut LuaState, n: &str, f: CFunction) {
    lua_pushcfunction(L, f);
    lua_setglobal(L, n);
}

pub fn lua_pushcfunction(L: &mut LuaState, f: CFunction) {
    crate::lua_api::lua_pushcclosure(L, f, 0);
}

pub fn lua_strlen(L: &mut LuaState, i: i32) -> i32 {
    crate::lua_api::lua_objlen(L, i)
}

pub fn lua_isfunction(L: &mut LuaState, n: i32) -> bool {
    crate::lua_api::lua_type(L, n) == LUA_TFUNCTION
}

pub fn lua_istable(L: &mut LuaState, n: i32) -> bool {
    crate::lua_api::lua_type(L, n) == LUA_TTABLE
}

pub fn lua_islightuserdata(L: &mut LuaState, n: i32) -> bool {
    crate::lua_api::lua_type(L, n) == LUA_TLIGHTUSERDATA
}

pub fn lua_isnil(L: &mut LuaState, n: i32) -> bool {
    crate::lua_api::lua_type(L, n) == LUA_TNIL
}

pub fn lua_isboolean(L: &mut LuaState, n: i32) -> bool {
    crate::lua_api::lua_type(L, n) == LUA_TBOOLEAN
}

pub fn lua_isthread(L: &mut LuaState, n: i32) -> bool {
    crate::lua_api::lua_type(L, n) == LUA_TTHREAD
}

pub fn lua_isnone(L: &mut LuaState, n: i32) -> bool {
    crate::lua_api::lua_type(L, n) == LUA_TNONE
}

pub fn lua_isnoneornil(L: &mut LuaState, n: f64) -> bool {
    crate::lua_api::lua_type(L, n as i32) <= 0
}

pub fn lua_pushliteral(L: &mut LuaState, s: &str) {
    crate::lua_api::lua_pushstring(L, s);
}

pub fn lua_setglobal(L: &mut LuaState, s: &str) {
    let _ = crate::lua_api::lua_setfield(L, LUA_GLOBALSINDEX, s);
}

pub fn lua_getglobal(L: &mut LuaState, s: &str) {
    let _ = crate::lua_api::lua_getfield(L, LUA_GLOBALSINDEX, s);
}

pub fn lua_tostring(L: &mut LuaState, i: i32) -> Option<crate::lua_string::LuaStrRef> {
    crate::lua_api::lua_tolstring(L, i)
}

/// `#define lua_open() luaL_newstate()`
pub fn lua_open() -> Option<std::rc::Rc<std::cell::RefCell<LuaState>>> {
    crate::lua_aux_lib::luaL_newstate()
}

pub fn lua_getregistry(L: &mut LuaState) {
    crate::lua_api::lua_pushvalue(L, LUA_REGISTRYINDEX);
}

pub fn lua_getgccount(L: &mut LuaState) -> i32 {
    crate::lua_api::lua_gc(L, LUA_GCCOUNT, 0)
}

// ** {======================================================================
// ** Debug API
// ** =======================================================================

/// Event codes
pub const LUA_HOOKCALL: i32 = 0;
pub const LUA_HOOKRET: i32 = 1;
pub const LUA_HOOKLINE: i32 = 2;
pub const LUA_HOOKCOUNT: i32 = 3;
pub const LUA_HOOKTAILRET: i32 = 4;

/// Event masks
pub const LUA_MASKCALL: i32 = 1 << LUA_HOOKCALL;
pub const LUA_MASKRET: i32 = 1 << LUA_HOOKRET;
pub const LUA_MASKLINE: i32 = 1 << LUA_HOOKLINE;
pub const LUA_MASKCOUNT: i32 = 1 << LUA_HOOKCOUNT;

/// Signature of a function called by the debugger in specific events.
pub type LuaHook = fn(&mut LuaState, &mut LuaDebug);

/// Port of `Lua.lua_Debug`.
#[derive(Clone, Debug, Default)]
pub struct LuaDebug {
    pub event: i32,
    pub name: Option<String>,     /* (n) */
    pub namewhat: Option<String>, /* (n) `global', `local', `field', `method' */
    pub what: Option<String>,     /* (S) `Lua', `C', `main', `tail' */
    pub source: Option<String>,   /* (S) */
    pub currentline: i32,         /* (l) */
    pub nups: i32,                /* (u) number of upvalues */
    pub linedefined: i32,         /* (S) */
    pub lastlinedefined: i32,     /* (S) */
    pub short_src: String,        /* (S) */
    /* private part */
    pub i_ci: usize, /* active function */
}

/// Signature of a Lua-callable C function.
pub type CFunction = fn(&mut LuaState) -> Result<i32, crate::lua_do::LuaError>;

/// Signature of a chunk reader (`lua_Reader`).
pub type LuaReader<'a> = dyn FnMut(&mut LuaState, &mut usize) -> Option<Vec<u8>> + 'a;

/// Signature of a chunk writer (`lua_Writer`).
pub type LuaWriter<'a> = dyn FnMut(&[u8]) -> Result<(), ()> + 'a;
