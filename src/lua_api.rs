//! `lua_api.rs` -- port of `java/src/kurumi/LuaAPI.java`
//!
//! The Lua C API, expressed over `&mut LuaState` with `usize` stack indices.

use std::cell::RefCell;
use std::rc::Rc;

use crate::lua::*;
use crate::lua_do::{
    lua_d_call, lua_d_pcall, lua_d_parse_buffer, lua_yield, incr_top, LuaError, LuaResult,
};
use crate::lua_func::{lua_f_new_cclosure, lua_f_new_lclosure};
use crate::lua_gc as gc;
use crate::lua_object::*;
use crate::lua_state::{lua_e_newthread, LuaState};
use crate::lua_string::{lua_s_new, lua_s_newlstr, lua_s_newudata_bytes, LuaStr};
use crate::lua_table::{lua_h_getn, lua_h_new, lua_h_resizearray, Table};
use crate::lua_vm::{
    equalobj, lua_v_concat, lua_v_gettable, lua_v_lessthan, lua_v_settable, lua_v_tostring_at,
    lua_v_tonumber_opt,
    vm_get, vm_set,
};

/// An address: either a stack slot or one of the pseudo-indices.
#[derive(Clone, Copy)]
enum Adr {
    Stack(usize),
    Registry,
    Env,
    Globals,
    Up(usize),
}

fn index2adr(L: &mut LuaState, idx: i32) -> Option<Adr> {
    if idx > 0 {
        let i = L.base + (idx - 1) as usize;
        if i >= L.top {
            None
        } else {
            Some(Adr::Stack(i))
        }
    } else if idx > LUA_REGISTRYINDEX {
        if idx == 0 {
            return None;
        }
        let i = L.top as i32 + idx;
        if i < L.base as i32 || i >= L.top as i32 {
            None
        } else {
            Some(Adr::Stack(i as usize))
        }
    } else {
        match idx {
            LUA_REGISTRYINDEX => Some(Adr::Registry),
            LUA_ENVIRONINDEX => Some(Adr::Env),
            LUA_GLOBALSINDEX => Some(Adr::Globals),
            _ => {
                let n = (LUA_GLOBALSINDEX - idx) as usize;
                Some(Adr::Up(n - 1))
            }
        }
    }
}

fn adr_get(L: &mut LuaState, a: Adr) -> Value {
    match a {
        Adr::Stack(i) => L.reg_get(i),
        Adr::Registry => L.g().registry.clone(),
        Adr::Globals => L.gt.clone(),
        Adr::Env => {
            let cl = L.ci_func();
            let envv = cl.env.borrow().clone();
            match envv {
                Some(t) => Value::Table(t),
                None => Value::Nil,
            }
        }
        Adr::Up(n) => {
            let cl = L.ci_func();
            if cl.is_c {
                cl.upvalue.get(n).cloned().unwrap_or(Value::Nil)
            } else {
                cl.upvals
                    .get(n)
                    .map(|c| c.borrow().clone())
                    .unwrap_or(Value::Nil)
            }
        }
    }
}

fn adr_set(L: &mut LuaState, a: Adr, v: Value) -> bool {
    match a {
        Adr::Stack(i) => {
            L.reg_set(i, v);
            true
        }
        Adr::Registry => {
            L.g_mut().registry = v;
            true
        }
        Adr::Globals => {
            L.gt = v;
            true
        }
        Adr::Env => {
            let cl = L.ci_func();
            if let Value::Table(t) = v {
                // the environment lives inside the (shared) closure
                *cl.env.borrow_mut() = Some(t);
                true
            } else {
                false
            }
        }
        Adr::Up(n) => {
            let cl = L.ci_func();
            if cl.is_c {
                false
            } else if n < cl.upvals.len() {
                *cl.upvals[n].borrow_mut() = v;
                true
            } else {
                false
            }
        }
    }
}

fn getcurrenv(L: &mut LuaState) -> Option<Rc<RefCell<Table>>> {
    if L.ci == 0 {
        match &L.gt {
            Value::Table(t) => Some(t.clone()),
            _ => None,
        }
    } else {
        L.ci_func().env.borrow().clone()
    }
}

/// Port of `luaA_pushobject`.
pub fn lua_a_pushobject(L: &mut LuaState, o: Value) {
    L.push(o);
}

// ** basic stack manipulation

pub fn lua_gettop(L: &mut LuaState) -> i32 {
    (L.top - L.base) as i32
}

pub fn lua_settop(L: &mut LuaState, idx: i32) {
    if idx >= 0 {
        let newtop = L.base + idx as usize;
        while L.top < newtop {
            L.push_nil();
        }
        L.top = newtop;
    } else {
        let delta = (-idx - 1) as usize;
        if delta <= L.top - L.base {
            L.top -= delta;
        } else {
            L.top = L.base;
        }
    }
}

pub fn lua_remove(L: &mut LuaState, idx: i32) {
    if let Some(Adr::Stack(p)) = index2adr(L, idx) {
        let mut i = p;
        while i + 1 < L.top {
            let v = L.stack_get(i + 1);
            L.reg_set(i, v);
            i += 1;
        }
        L.top -= 1;
    }
}

pub fn lua_insert(L: &mut LuaState, idx: i32) {
    if let Some(Adr::Stack(p)) = index2adr(L, idx) {
        let top = L.top;
        let v = L.stack_get(top - 1);
        let mut q = top - 1;
        while q > p {
            let t = L.stack_get(q - 1);
            L.reg_set(q, t);
            q -= 1;
        }
        L.reg_set(p, v);
    }
}

pub fn lua_replace(L: &mut LuaState, idx: i32) -> LuaResult<()> {
    if idx == LUA_ENVIRONINDEX && L.ci == 0 {
        return Err(crate::lua_debug::lua_g_runerror(
            L,
            "no calling environment",
        ));
    }
    if L.top <= L.base {
        return Err(crate::lua_debug::lua_g_runerror(L, "not enough elements in the stack"));
    }
    let v = L.stack_get(L.top - 1);
    let a = match index2adr(L, idx) {
        Some(a) => a,
        None => {
            return Err(crate::lua_debug::lua_g_runerror(
                L,
                "invalid index",
            ))
        }
    };
    if !adr_set(L, a, v) {
        return Err(crate::lua_debug::lua_g_runerror(L, "invalid index"));
    }
    L.top -= 1;
    Ok(())
}

pub fn lua_pushvalue(L: &mut LuaState, idx: i32) {
    let v = match index2adr(L, idx) {
        Some(a) => adr_get(L, a),
        None => Value::Nil,
    };
    L.push(v);
}

// ** access functions (stack -> C)

pub fn lua_type(L: &mut LuaState, idx: i32) -> i32 {
    match index2adr(L, idx) {
        None => LUA_TNONE,
        Some(a) => ttype(&adr_get(L, a)),
    }
}

pub fn lua_typename(L: &mut LuaState, t: i32) -> &'static str {
    if t == LUA_TNONE {
        "no value"
    } else {
        crate::lua_tm::lua_t_typenames(t)
    }
}

pub fn lua_iscfunction(L: &mut LuaState, idx: i32) -> bool {
    match index2adr(L, idx) {
        None => false,
        Some(a) => iscfunction(&adr_get(L, a)),
    }
}

pub fn lua_isnumber(L: &mut LuaState, idx: i32) -> bool {
    match index2adr(L, idx) {
        None => false,
        Some(a) => lua_v_tonumber_opt(&adr_get(L, a)).is_some(),
    }
}

pub fn lua_isstring(L: &mut LuaState, idx: i32) -> bool {
    let t = lua_type(L, idx);
    t == LUA_TSTRING || t == LUA_TNUMBER
}

pub fn lua_isuserdata(L: &mut LuaState, idx: i32) -> bool {
    match index2adr(L, idx) {
        None => false,
        Some(a) => {
            let v = adr_get(L, a);
            ttisuserdata(&v) || ttislightuserdata(&v)
        }
    }
}

pub fn lua_rawequal(L: &mut LuaState, index1: i32, index2: i32) -> i32 {
    let (a1, a2) = match (index2adr(L, index1), index2adr(L, index2)) {
        (Some(a1), Some(a2)) => (a1, a2),
        _ => return 0,
    };
    let o1 = adr_get(L, a1);
    let o2 = adr_get(L, a2);
    if lua_o_rawequalobj(&o1, &o2) {
        1
    } else {
        0
    }
}

pub fn lua_equal(L: &mut LuaState, index1: i32, index2: i32) -> LuaResult<i32> {
    let (a1, a2) = match (index2adr(L, index1), index2adr(L, index2)) {
        (Some(a1), Some(a2)) => (a1, a2),
        _ => return Ok(0),
    };
    let o1 = adr_get(L, a1);
    let o2 = adr_get(L, a2);
    Ok(if equalobj(L, &o1, &o2)? { 1 } else { 0 })
}

pub fn lua_lessthan(L: &mut LuaState, index1: i32, index2: i32) -> LuaResult<i32> {
    let (a1, a2) = match (index2adr(L, index1), index2adr(L, index2)) {
        (Some(a1), Some(a2)) => (a1, a2),
        _ => return Ok(0),
    };
    let o1 = adr_get(L, a1);
    let o2 = adr_get(L, a2);
    Ok(if lua_v_lessthan(L, &o1, &o2)? { 1 } else { 0 })
}

pub fn lua_tonumber(L: &mut LuaState, idx: i32) -> f64 {
    match index2adr(L, idx) {
        None => 0.0,
        Some(a) => lua_v_tonumber_opt(&adr_get(L, a)).unwrap_or(0.0),
    }
}

pub fn lua_tointeger(L: &mut LuaState, idx: i32) -> i32 {
    lua_tonumber(L, idx) as i32
}

pub fn lua_toboolean(L: &mut LuaState, idx: i32) -> bool {
    match index2adr(L, idx) {
        None => false,
        Some(a) => !l_isfalse(&adr_get(L, a)),
    }
}

pub fn lua_tolstring(L: &mut LuaState, idx: i32) -> Option<Rc<LuaStr>> {
    let a = index2adr(L, idx)?;
    match a {
        Adr::Stack(i) => {
            let v = L.stack_get(i);
            if matches!(v, Value::Str(_)) {
                return Some(svalue(&v));
            }
            if lua_v_tostring_at(L, i) {
                Some(svalue(&L.stack_get(i)))
            } else {
                None
            }
        }
        _ => {
            let v = adr_get(L, a);
            match v {
                Value::Str(s) => Some(s),
                Value::Number(n) => Some(lua_s_new(&crate::lua_conf::lua_number2str(n))),
                _ => None,
            }
        }
    }
}

pub fn lua_objlen(L: &mut LuaState, idx: i32) -> i32 {
    let a = match index2adr(L, idx) {
        Some(a) => a,
        None => return 0,
    };
    let v = adr_get(L, a);
    match &v {
        Value::Str(s) => s.len() as i32,
        Value::UserData(u) => u.borrow().len() as i32,
        Value::Table(t) => lua_h_getn(t),
        Value::Number(n) => crate::lua_conf::lua_number2str(*n).len() as i32,
        _ => 0,
    }
}

pub fn lua_tocfunction(L: &mut LuaState, idx: i32) -> Option<CFunction> {
    match index2adr(L, idx) {
        None => None,
        Some(a) => {
            let v = adr_get(L, a);
            if iscfunction(&v) {
                clvalue(&v).c
            } else {
                None
            }
        }
    }
}

/// Port of `lua_touserdata`: returns the userdata object (if any).
pub fn lua_touserdata(L: &mut LuaState, idx: i32) -> Option<Rc<RefCell<UserData>>> {
    match index2adr(L, idx) {
        None => None,
        Some(a) => match adr_get(L, a) {
            Value::UserData(u) => Some(u),
            _ => None,
        },
    }
}

pub fn lua_tothread(L: &mut LuaState, idx: i32) -> Option<Rc<RefCell<LuaState>>> {
    match index2adr(L, idx) {
        None => None,
        Some(a) => match adr_get(L, a) {
            Value::Thread(t) => Some(t),
            _ => None,
        },
    }
}

pub fn lua_topointer(L: &mut LuaState, idx: i32) -> Option<usize> {
    match index2adr(L, idx) {
        None => None,
        Some(a) => gc_id(&adr_get(L, a)),
    }
}

// ** push functions (C -> stack)

pub fn lua_pushnil(L: &mut LuaState) {
    L.push_nil();
}

pub fn lua_pushnumber(L: &mut LuaState, n: f64) {
    L.push(Value::Number(n));
}

pub fn lua_pushinteger(L: &mut LuaState, n: i32) {
    L.push(Value::Number(n as f64));
}

pub fn lua_pushlstring(L: &mut LuaState, s: &[u8]) {
    L.push(Value::Str(lua_s_newlstr(s)));
}

pub fn lua_pushstring(L: &mut LuaState, s: &str) {
    L.push(Value::Str(lua_s_new(s)));
}

pub fn lua_pushvfstring(L: &mut LuaState, fmt: &str, args: &[FmtArg]) -> Rc<LuaStr> {
    lua_o_pushvfstring(L, fmt, args)
}

pub fn lua_pushfstring(L: &mut LuaState, fmt: &str) -> Rc<LuaStr> {
    lua_o_pushvfstring(L, fmt, &[])
}

pub fn lua_pushcclosure(L: &mut LuaState, f: CFunction, n: i32) {
    let env = getcurrenv(L);
    let n = n.max(0) as usize;
    let cl = lua_f_new_cclosure(Some(&f), n, env);
    // copy upvalues
    {
        let mut c = Closure {
            is_c: true,
            env: RefCell::new(cl.env.borrow().clone()),
            c: Some(f),
            upvalue: vec![Value::Nil; n],
            p: None,
            upvals: Vec::new(),
        };
        L.top -= n;
        for i in 0..n {
            c.upvalue[i] = L.stack_get(L.top + i);
        }
        L.push(Value::Function(Rc::new(c)));
    }
}

pub fn lua_pushboolean(L: &mut LuaState, b: bool) {
    L.push(Value::Boolean(b));
}

pub fn lua_pushlightuserdata(L: &mut LuaState, p: usize) {
    L.push(Value::LightUserData(p));
}

pub fn lua_pushthread(L: &mut LuaState) -> bool {
    let is_main = L.is_main;
    match L.self_rc() {
        Some(rc) => L.push(Value::Thread(rc)),
        None => L.push_nil(),
    }
    is_main
}

// ** get functions (Lua -> stack)

pub fn lua_gettable(L: &mut LuaState, idx: i32) -> LuaResult<()> {
    let a = match index2adr(L, idx) {
        Some(a) => a,
        None => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("invalid index")))),
    };
    let t = adr_get(L, a);
    let key = L.stack_get(L.top - 1);
    let v = vm_get(L, t, key)?;
    L.set_stack(L.top - 1, v);
    Ok(())
}

pub fn lua_getfield(L: &mut LuaState, idx: i32, k: &str) -> LuaResult<()> {
    let a = match index2adr(L, idx) {
        Some(a) => a,
        None => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("invalid index")))),
    };
    let t = adr_get(L, a);
    let key = Value::Str(lua_s_new(k));
    let v = vm_get(L, t, key)?;
    L.push(v);
    Ok(())
}

pub fn lua_rawget(L: &mut LuaState, idx: i32) -> LuaResult<()> {
    let a = match index2adr(L, idx) {
        Some(a) => a,
        None => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("invalid index")))),
    };
    let t = adr_get(L, a);
    let key = L.stack_get(L.top - 1);
    let v = match &t {
        Value::Table(h) => crate::lua_table::lua_h_get(h, &key),
        _ => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("table expected")))),
    };
    L.set_stack(L.top - 1, v);
    Ok(())
}

pub fn lua_rawgeti(L: &mut LuaState, idx: i32, n: i32) -> LuaResult<()> {
    let a = match index2adr(L, idx) {
        Some(a) => a,
        None => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("invalid index")))),
    };
    let t = adr_get(L, a);
    let v = match &t {
        Value::Table(h) => crate::lua_table::lua_h_getnum(h, n),
        _ => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("table expected")))),
    };
    L.push(v);
    Ok(())
}

pub fn lua_createtable(L: &mut LuaState, narray: i32, nrec: i32) {
    let t = lua_h_new(narray, nrec);
    L.push(Value::Table(t));
}

pub fn lua_getmetatable(L: &mut LuaState, objindex: i32) -> bool {
    let a = match index2adr(L, objindex) {
        Some(a) => a,
        None => return false,
    };
    let obj = adr_get(L, a);
    let mt: Option<Rc<RefCell<Table>>> = match &obj {
        Value::Table(t) => t.borrow().metatable.clone(),
        Value::UserData(u) => u.borrow().metatable.clone(),
        _ => L.g().mt[ttype(&obj) as usize].clone(),
    };
    match mt {
        None => false,
        Some(mt) => {
            L.push(Value::Table(mt));
            true
        }
    }
}

pub fn lua_getfenv(L: &mut LuaState, idx: i32) -> LuaResult<()> {
    let a = match index2adr(L, idx) {
        Some(a) => a,
        None => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("invalid index")))),
    };
    let o = adr_get(L, a);
    let v = match &o {
        Value::Function(c) => {
            let envv = c.env.borrow().clone();
            match envv {
                Some(t) => Value::Table(t),
                None => Value::Nil,
            }
        }
        Value::UserData(u) => match u.borrow().env.clone() {
            Some(t) => Value::Table(t),
            None => Value::Nil,
        },
        Value::Thread(t) => {
            let is_self = match L.self_ref.upgrade() {
                Some(me) => Rc::ptr_eq(&me, t),
                None => false,
            };
            if is_self {
                L.gt.clone()
            } else {
                let g = t.borrow().gt.clone();
                g
            }
        }
        _ => Value::Nil,
    };
    L.push(v);
    Ok(())
}

// ** set functions (stack -> Lua)

pub fn lua_settable(L: &mut LuaState, idx: i32) -> LuaResult<()> {
    let a = match index2adr(L, idx) {
        Some(a) => a,
        None => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("invalid index")))),
    };
    let t = adr_get(L, a);
    let key = L.stack_get(L.top - 2);
    let val = L.stack_get(L.top - 1);
    let r = vm_set(L, t, key, val);
    L.top -= 2;
    r
}

pub fn lua_setfield(L: &mut LuaState, idx: i32, k: &str) -> LuaResult<()> {
    let a = match index2adr(L, idx) {
        Some(a) => a,
        None => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("invalid index")))),
    };
    let t = adr_get(L, a);
    let key = Value::Str(lua_s_new(k));
    let val = L.stack_get(L.top - 1);
    let r = vm_set(L, t, key, val);
    L.top -= 1;
    r
}

pub fn lua_rawset(L: &mut LuaState, idx: i32) -> LuaResult<()> {
    let a = match index2adr(L, idx) {
        Some(a) => a,
        None => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("invalid index")))),
    };
    let t = adr_get(L, a);
    let key = L.stack_get(L.top - 2);
    let val = L.stack_get(L.top - 1);
    L.top -= 2;
    match &t {
        Value::Table(h) => {
            if let Err(e) = crate::lua_table::lua_h_set(h, &key, val) {
                return Err(crate::lua_debug::lua_g_runerror(L, e));
            }
            Ok(())
        }
        _ => Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("table expected")))),
    }
}

pub fn lua_rawseti(L: &mut LuaState, idx: i32, n: i32) -> LuaResult<()> {
    let a = match index2adr(L, idx) {
        Some(a) => a,
        None => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("invalid index")))),
    };
    let t = adr_get(L, a);
    let val = L.stack_get(L.top - 1);
    L.top -= 1;
    match &t {
        Value::Table(h) => {
            if let Err(e) = crate::lua_table::lua_h_setnum(h, n, val) {
                return Err(crate::lua_debug::lua_g_runerror(L, e));
            }
            Ok(())
        }
        _ => Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("table expected")))),
    }
}

pub fn lua_setmetatable(L: &mut LuaState, objindex: i32) -> bool {
    let a = match index2adr(L, objindex) {
        Some(a) => a,
        None => return false,
    };
    let obj = adr_get(L, a);
    let mtv = L.stack_get(L.top - 1);
    let mt = match &mtv {
        Value::Nil => None,
        Value::Table(t) => Some(t.clone()),
        _ => return false,
    };
    match &obj {
        Value::Table(t) => {
            t.borrow_mut().metatable = mt;
        }
        Value::UserData(u) => {
            u.borrow_mut().metatable = mt;
        }
        _ => {
            L.g_mut().mt[ttype(&obj) as usize] = mt;
        }
    }
    L.top -= 1;
    true
}

pub fn lua_setfenv(L: &mut LuaState, idx: i32) -> LuaResult<bool> {
    let a = match index2adr(L, idx) {
        Some(a) => a,
        None => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("invalid index")))),
    };
    let o = adr_get(L, a);
    let nv = L.stack_get(L.top - 1);
    let t = match &nv {
        Value::Table(t) => t.clone(),
        _ => return Ok(false),
    };
    let mut res = true;
    match &o {
        Value::Function(_) => {
            let idxf = match a {
                Adr::Stack(i) => i,
                _ => L.current_func(),
            };
            let cl = clvalue(&L.stack_get(idxf));
            if cl.env.try_borrow_mut().is_err() {
                eprintln!(
                    "DBG env borrow conflict cl={:p} idxf={} ci={} frames={}",
                    Rc::as_ptr(&cl),
                    idxf,
                    L.ci,
                    L.frames.len()
                );
                panic!("env borrow conflict");
            }
            *cl.env.borrow_mut() = Some(t.clone());
        }
        Value::UserData(u) => {
            u.borrow_mut().env = Some(t);
        }
        Value::Thread(th) => {
            // the current thread is already borrowed mutably by its caller
            let is_self = match L.self_ref.upgrade() {
                Some(me) => Rc::ptr_eq(&me, th),
                None => false,
            };
            if is_self {
                L.gt = Value::Table(t);
            } else {
                th.borrow_mut().gt = Value::Table(t);
            }
        }
        _ => res = false,
    }
    L.top -= 1;
    Ok(res)
}

// ** `load' and `call' functions (run Lua code)

pub fn adjustresults(L: &mut LuaState, nres: i32) {
    if nres == LUA_MULTRET && L.top >= L.frames[L.ci].top {
        let t = L.top;
        L.frames[L.ci].top = t;
    }
}

/// Port of `lua_call`.
pub fn lua_call(L: &mut LuaState, nargs: i32, nresults: i32) -> LuaResult<()> {
    if (L.top - L.base) < nargs as usize + 1 {
        return Err(crate::lua_debug::lua_g_runerror(L, "not enough elements in the stack"));
    }
    let func = L.top - (nargs as usize + 1);
    lua_d_call(L, func, nresults)?;
    adjustresults(L, nresults);
    Ok(())
}

/// Port of `lua_pcall`.
pub fn lua_pcall(L: &mut LuaState, nargs: i32, nresults: i32, errfunc: i32) -> i32 {
    let func = L.top - (nargs as usize + 1);
    let ef = if errfunc == 0 {
        0
    } else {
        match index2adr(L, errfunc) {
            Some(Adr::Stack(i)) => i,
            _ => 0,
        }
    };
    let status = lua_d_pcall(L, |L| lua_d_call(L, func, nresults), func, ef);
    adjustresults(L, nresults);
    status
}

/// Port of `lua_cpcall`.
pub fn lua_cpcall(L: &mut LuaState, func: CFunction, ud: usize) -> i32 {
    let top = L.top;
    let env = getcurrenv(L);
    let cl = lua_f_new_cclosure(Some(&func), 0, env);
    L.push(Value::Function(cl));
    L.push(Value::LightUserData(ud));
    lua_d_pcall(L, |L| lua_d_call(L, top, 0), top, 0)
}

/// Port of `lua_load` (the whole chunk is read into memory first).
pub fn lua_load_bytes(L: &mut LuaState, data: &[u8], chunkname: &str) -> i32 {
    match lua_d_parse_buffer(L, data, chunkname) {
        Ok(()) => 0,
        Err(LuaError::Throw { status, value }) => {
            L.push(value);
            status
        }
        Err(LuaError::Yield) => LUA_ERRRUN,
    }
}

pub fn lua_status(L: &mut LuaState) -> i32 {
    L.status
}

// ** Garbage-collection function

pub fn lua_gc(L: &mut LuaState, what: i32, data: i32) -> i32 {
    let mut res = 0;
    match what {
        LUA_GCSTOP => {
            gc::lua_gc_stop(L);
        }
        LUA_GCRESTART => {
            gc::lua_gc_restart(L);
        }
        LUA_GCCOLLECT => {
            gc::lua_c_fullgc(L);
        }
        LUA_GCCOUNT => {
            res = (gc::lua_c_count(L) >> 10) as i32;
        }
        LUA_GCCOUNTB => {
            res = (gc::lua_c_count(L) & 0x3ff) as i32;
        }
        LUA_GCSTEP => {
            gc::lua_c_step(L);
            res = 1;
        }
        LUA_GCSETPAUSE => {
            let g = L.g();
            res = g.gcpause;
            drop(g);
            L.g_mut().gcpause = data;
        }
        LUA_GCSETSTEPMUL => {
            let g = L.g();
            res = g.gcstepmul;
            drop(g);
            L.g_mut().gcstepmul = data;
        }
        _ => {
            res = -1;
        }
    }
    res
}

// ** miscellaneous functions

/// Port of `lua_error`: raises the value on the top of the stack.
pub fn lua_error(L: &mut LuaState) -> LuaError {
    let v = L.stack_get(L.top - 1);
    crate::lua_debug::lua_g_errormsg(L, v)
}

/// Port of `lua_next`.
pub fn lua_next(L: &mut LuaState, idx: i32) -> LuaResult<i32> {
    let a = match index2adr(L, idx) {
        Some(a) => a,
        None => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("invalid index")))),
    };
    let t = adr_get(L, a);
    let key = L.stack_get(L.top - 1);
    let h = match &t {
        Value::Table(h) => h.clone(),
        _ => return Err(LuaError::new(LUA_ERRRUN, Value::Str(lua_s_new("table expected")))),
    };
    match crate::lua_table::lua_h_next(&h, &key) {
        Err(()) => Err(crate::lua_debug::lua_g_runerror(
            L,
            &format!("invalid key to {}", crate::lua_conf::lua_ql("next")),
        )),
        Ok(None) => {
            L.top -= 1;
            Ok(0)
        }
        Ok(Some((k, v))) => {
            let t = L.top - 1;
            L.set_stack(t, k);
            L.set_stack(t + 1, v);
            L.top = t + 2;
            Ok(1)
        }
    }
}

/// Port of `lua_concat`.
pub fn lua_concat(L: &mut LuaState, n: i32) -> LuaResult<()> {
    if n >= 2 {
        let last = (L.top - L.base) as i32 - 1;
        lua_v_concat(L, n, last)?;
        L.top -= (n - 1) as usize;
    } else if n == 0 {
        L.push(Value::Str(lua_s_new("")));
    }
    Ok(())
}

/// Port of `lua_newuserdata` (byte buffer).
pub fn lua_newuserdata(L: &mut LuaState, size: usize) -> Rc<RefCell<UserData>> {
    let env = getcurrenv(L);
    let u = lua_s_newudata_bytes(size, env);
    L.push(Value::UserData(u.clone()));
    u
}

/// Creates userdata holding an arbitrary Rust value.
pub fn lua_newuserdata_any(
    L: &mut LuaState,
    data: Box<dyn std::any::Any>,
) -> Rc<RefCell<UserData>> {
    let env = getcurrenv(L);
    let u = crate::lua_string::lua_s_newudata_any(data, env);
    L.push(Value::UserData(u.clone()));
    u
}

fn aux_upvalue(L: &mut LuaState, fi: i32, n: i32) -> Option<(String, Value)> {
    let a = index2adr(L, fi)?;
    let v = adr_get(L, a);
    if !ttisfunction(&v) {
        return None;
    }
    let f = clvalue(&v);
    if f.is_c {
        if n < 1 || n as usize > f.upvalue.len() {
            return None;
        }
        return Some((String::new(), f.upvalue[n as usize - 1].clone()));
    }
    let p = f.p.clone()?;
    if n < 1 || n as usize > p.upvalues.len() {
        return None;
    }
    let name = p.upvalues[n as usize - 1].to_string_lossy().into_owned();
    let val = f.upvals[n as usize - 1].borrow().clone();
    Some((name, val))
}

pub fn lua_getupvalue(L: &mut LuaState, funcindex: i32, n: i32) -> Option<String> {
    let (name, val) = aux_upvalue(L, funcindex, n)?;
    L.push(val);
    Some(name)
}

pub fn lua_setupvalue(L: &mut LuaState, funcindex: i32, n: i32) -> Option<String> {
    let a = index2adr(L, funcindex)?;
    let v = adr_get(L, a);
    if !ttisfunction(&v) {
        return None;
    }
    let f = clvalue(&v);
    let name = aux_upvalue(L, funcindex, n)?.0;
    let newval = L.stack_get(L.top - 1);
    if f.is_c {
        // C closures cannot be modified through this API in the Rust port
        L.top -= 1;
        return Some(name);
    }
    if n < 1 || n as usize > f.upvals.len() {
        L.top -= 1;
        return None;
    }
    *f.upvals[n as usize - 1].borrow_mut() = newval;
    L.top -= 1;
    Some(name)
}

pub fn lua_setlevel(_from: &mut LuaState, _to: &mut LuaState) {}

pub fn lua_atpanic(L: &mut LuaState, panicf: Option<CFunction>) -> Option<CFunction> {
    let old = L.g().panic;
    L.g_mut().panic = panicf;
    old
}

pub fn lua_newthread(L: &mut LuaState) -> Rc<RefCell<LuaState>> {
    let l1 = lua_e_newthread(L);
    L.push(Value::Thread(l1.clone()));
    l1
}

pub fn lua_xmove(from: &mut LuaState, to: &mut LuaState, n: i32) {
    let n = n as usize;
    if n == 0 {
        return;
    }
    from.top -= n;
    for i in 0..n {
        let v = from.stack_get(from.top + i);
        to.push(v);
    }
}

pub fn lua_checkstack(L: &mut LuaState, size: i32) -> bool {
    if size > 0 {
        L.check_stack(size as usize);
    }
    true
}

/// `lua_pushvfstring` helper for library code: pushes and returns the string.
pub fn push_fstring(L: &mut LuaState, fmt: &str, args: &[FmtArg]) -> Rc<LuaStr> {
    lua_o_pushvfstring(L, fmt, args)
}

