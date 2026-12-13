//! `lua_tm.rs` -- port of `java/src/kurumi/LuaTM.java`
//!
//! Tag methods (metamethods).

use std::cell::RefCell;
use std::rc::Rc;

use crate::lua::*;
use crate::lua_object::*;
use crate::lua_state::LuaState;
use crate::lua_string::{lua_s_new, LuaStr};
use crate::lua_table::{lua_h_getstr, Table};

/// WARNING: if you change the order of this enumeration, grep "ORDER TM"
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum TMS {
    Index = 0,
    NewIndex,
    GC,
    Mode,
    Eq, /* last tag method with `fast' access */
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Unm,
    Len,
    Lt,
    Le,
    Concat,
    Call,
    N, /* number of elements in the enum */
}

impl TMS {
    pub fn idx(self) -> usize {
        self as usize
    }
}

/// Number of tag methods (value of `TMS.TM_N`).
pub const TM_N: usize = TMS::N as usize;

const LUA_T_EVENTNAME: [&str; TM_N] = [
    "__index",
    "__newindex",
    "__gc",
    "__mode",
    "__eq",
    "__add",
    "__sub",
    "__mul",
    "__div",
    "__mod",
    "__pow",
    "__unm",
    "__len",
    "__lt",
    "__le",
    "__concat",
    "__call",
];

pub fn lua_t_typenames(t: i32) -> &'static str {
    match t {
        LUA_TNIL => "nil",
        LUA_TBOOLEAN => "boolean",
        LUA_TLIGHTUSERDATA => "userdata",
        LUA_TNUMBER => "number",
        LUA_TSTRING => "string",
        LUA_TTABLE => "table",
        LUA_TFUNCTION => "function",
        LUA_TUSERDATA => "userdata",
        LUA_TTHREAD => "thread",
        LUA_TPROTO => "proto",
        LUA_TUPVAL => "upval",
        _ => "no value",
    }
}

/// Port of `luaT_gettm`: `events` is the metatable.
pub fn lua_t_gettm(events: &Rc<RefCell<Table>>, event: TMS, ename: &Rc<LuaStr>) -> Value {
    let tm = lua_h_getstr(events, ename);
    if ttisnil(&tm) {
        events.borrow_mut().flags |= 1 << event.idx();
        Value::Nil
    } else {
        tm
    }
}

/// Port of `luaT_init`.
pub fn lua_t_init(L: &mut LuaState) {
    for i in 0..TM_N {
        let name = lua_s_new(LUA_T_EVENTNAME[i]);
        L.g_mut().tmname[i] = Some(name);
    }
}

/// Port of `gfasttm` / `fasttm`.
pub fn fasttm(L: &LuaState, et: Option<&Rc<RefCell<Table>>>, e: TMS) -> Value {
    match et {
        None => Value::Nil,
        Some(et) => {
            let flag = et.borrow().flags & (1 << e.idx()) != 0;
            if flag {
                return Value::Nil;
            }
            let name = match L.g().tmname[e.idx()].clone() {
                Some(n) => n,
                None => return Value::Nil,
            };
            lua_t_gettm(et, e, &name)
        }
    }
}

/// Port of `luaT_gettmbyobj`.
pub fn lua_t_gettmbyobj(L: &LuaState, o: &Value, event: TMS) -> Value {
    let mt: Option<Rc<RefCell<Table>>> = match o {
        Value::Table(t) => t.borrow().metatable.clone(),
        Value::UserData(u) => u.borrow().metatable.clone(),
        _ => L.g().mt[ttype(o) as usize].clone(),
    };
    match mt {
        None => Value::Nil,
        Some(mt) => {
            let name = match L.g().tmname[event.idx()].clone() {
                Some(n) => n,
                None => return Value::Nil,
            };
            lua_h_getstr(&mt, &name)
        }
    }
}
