//! `lua_do.rs` -- port of `java/src/kurumi/LuaDo.java`
//!
//! Stack and call structure of Lua.  Instead of `longjmp`, errors are
//! propagated as `Result` values (`LuaError`).

use std::rc::Rc;

use crate::lua::*;
use crate::lua_conf;
use crate::lua_debug::{lua_g_runerror, lua_g_typeerror, lua_sethook as _unused_sethook};
use crate::lua_func::{lua_f_close, lua_f_new_lclosure};
use crate::lua_object::*;
use crate::lua_opcodes::GET_OPCODE;
use crate::lua_parser::lua_y_parser;
use crate::lua_state::{CallInfo, LuaState, EXTRA_STACK};
use crate::lua_string::{lua_s_new, lua_s_newlstr};
use crate::lua_table::{lua_h_new, lua_h_setnum, lua_h_setstr};
use crate::lua_tm::TMS;
use crate::lua_zio::ZIO;

/// The error type of the Rust port.
pub enum LuaError {
    /// A regular Lua error (status is one of `LUA_ERRRUN`, `LUA_ERRSYNTAX`,
    /// `LUA_ERRMEM`, `LUA_ERRERR`).
    Throw { status: i32, value: Value },
    /// A coroutine yielded (only produced by `lua_yield`).
    Yield,
}

impl LuaError {
    pub fn new(status: i32, value: Value) -> LuaError {
        LuaError::Throw { status, value }
    }

    pub fn status(&self) -> i32 {
        match self {
            LuaError::Throw { status, .. } => *status,
            LuaError::Yield => LUA_YIELD,
        }
    }

    pub fn value(&self) -> Value {
        match self {
            LuaError::Throw { value, .. } => value.clone(),
            LuaError::Yield => Value::Nil,
        }
    }
}

pub type LuaResult<T> = Result<T, LuaError>;

/// Results from `lua_d_precall`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Precall {
    Lua,
    C,
}

/// Port of `luaD_seterrorobj`.
pub fn lua_d_seterrorobj(L: &mut LuaState, errcode: i32, oldtop: usize) {
    match errcode {
        LUA_ERRMEM => {
            L.set_stack(oldtop, Value::Str(lua_s_new(crate::lua_mem::MEMERRMSG)));
        }
        LUA_ERRERR => {
            L.set_stack(oldtop, Value::Str(lua_s_new("error in error handling")));
        }
        _ => {
            let v = L.stack_get(L.top - 1);
            L.set_stack(oldtop, v);
        }
    }
    L.top = oldtop + 1;
}

/// Port of `luaD_growstack` (the `Vec` grows automatically).
pub fn lua_d_checkstack(L: &mut LuaState, n: usize) {
    L.check_stack(n);
}

/// Port of `incr_top`.
pub fn incr_top(L: &mut LuaState) {
    L.check_stack(1);
    let t = L.top;
    L.set_stack(t, Value::Nil);
    L.top = t + 1;
}

/// Port of `luaD_callhook`.
pub fn lua_d_callhook(L: &mut LuaState, event: i32, line: i32) {
    let hook = match L.hook {
        Some(h) => h,
        None => return,
    };
    if L.allowhook == 0 {
        return;
    }
    let mut ar = LuaDebug {
        event,
        currentline: line,
        i_ci: if event == LUA_HOOKTAILRET { 0 } else { L.ci },
        ..Default::default()
    };
    let saved_top = L.top;
    let saved_ci_top = L.frames[L.ci].top;
    L.check_stack(LUA_MINSTACK as usize);
    L.frames[L.ci].top = L.top + LUA_MINSTACK as usize;
    L.allowhook = 0;
    hook(L, &mut ar);
    L.allowhook = 1;
    L.frames[L.ci].top = saved_ci_top;
    L.top = saved_top;
}

/// Port of `adjust_varargs`.
fn adjust_varargs(L: &mut LuaState, p: &Rc<Proto>, actual: usize) -> LuaResult<usize> {
    let nfixargs = p.numparams as usize;
    let mut actual = actual;
    let mut htab: Option<Rc<std::cell::RefCell<crate::lua_table::Table>>> = None;
    while actual < nfixargs {
        L.push(Value::Nil);
        actual += 1;
    }
    if (p.is_vararg & VARARG_NEEDSARG) != 0 {
        // compat. with old-style vararg
        let nvar = actual - nfixargs;
        let t = lua_h_new(nvar as i32, 1);
        for i in 0..nvar {
            let v = L.stack_get(L.top - nvar + i);
            lua_h_setnum(&t, (i + 1) as i32, v).map_err(|e| {
                lua_g_runerror(L, e)
            })?;
        }
        let nkey = lua_s_new("n");
        lua_h_setstr(&t, &nkey, Value::Number(nvar as f64)).map_err(|e| lua_g_runerror(L, e))?;
        htab = Some(t);
    }
    let fixed = L.top - actual;
    let base = L.top;
    for i in 0..nfixargs {
        let v = L.stack_get(fixed + i);
        L.push(v);
        L.set_stack(fixed + i, Value::Nil);
    }
    if let Some(t) = htab {
        L.push(Value::Table(t));
    }
    Ok(base)
}

/// Port of `tryfuncTM`.
fn tryfunc_tm(L: &mut LuaState, func: usize) -> LuaResult<usize> {
    let funcval = L.reg_get(func);
    let tm = crate::lua_tm::lua_t_gettmbyobj(L, &funcval, TMS::Call);
    if !ttisfunction(&tm) {
        return Err(crate::lua_debug::lua_g_typeerror_at(
            L,
            &funcval,
            "call",
            Some((func - L.base) as i32),
        ));
    }
    // open a hole inside the stack at `func'
    L.check_stack(1);
    let mut p = L.top;
    while p > func {
        let v = L.stack_get(p - 1);
        L.set_stack(p, v);
        p -= 1;
    }
    L.top += 1;
    L.reg_set(func, tm);
    Ok(func)
}

/// Port of `inc_ci`.
pub fn inc_ci(L: &mut LuaState) -> usize {
    if L.ci + 1 >= L.frames.len() {
        L.frames.push(CallInfo::new());
    }
    L.ci += 1;
    L.frames[L.ci] = CallInfo::new();
    L.ci
}

/// Port of `luaD_precall`.
pub fn lua_d_precall(L: &mut LuaState, func: usize, nresults: i32) -> LuaResult<Precall> {
    let mut func = func;
    if L.ci + 1 >= lua_conf::LUAI_MAXCALLS as usize {
        // too many nested calls (mirrors `growCI' in the Java sources)
        return Err(lua_g_runerror(L, "stack overflow"));
    }
    if !ttisfunction(&L.reg_get(func)) {
        func = tryfunc_tm(L, func)?;
    }
    let cl = clvalue(&L.reg_get(func));
    if cl.is_c {
        // C function: call it directly
        L.check_stack(LUA_MINSTACK as usize + 1);
        let ci = inc_ci(L);
        L.frames[ci].func = func;
        let base = func + 1;
        L.frames[ci].base = base;
        L.base = base;
        let top = L.top + LUA_MINSTACK as usize;
        L.frames[ci].top = top;
        L.frames[ci].nresults = nresults;
        L.frames[ci].savedpc = 0;
        L.check_stack(top.saturating_sub(L.top) + 1);
        if (L.hookmask & LUA_MASKCALL as u8) != 0 {
            lua_d_callhook(L, LUA_HOOKCALL, -1);
        }
        let f = match cl.c {
            Some(f) => f,
            None => return Err(lua_g_runerror(L, "attempt to call a nil value")),
        };
        let n = f(L)?;
        if n < 0 {
            // yielding
            return Ok(Precall::C);
        }
        let first = L.top - n as usize;
        lua_d_poscall(L, first);
        Ok(Precall::C)
    } else {
        // Lua function: prepare its call
        let p = cl.p.clone().unwrap();
        L.check_stack(p.maxstacksize as usize + 1);
        let base;
        if p.is_vararg == 0 {
            base = func + 1;
            if L.top > base + p.numparams as usize {
                L.top = base + p.numparams as usize;
            }
        } else {
            let nargs = L.top - func - 1;
            base = adjust_varargs(L, &p, nargs)?;
        }
        let ci = inc_ci(L);
        L.frames[ci].func = func;
        L.frames[ci].base = base;
        L.base = base;
        let top = base + p.maxstacksize as usize;
        L.frames[ci].top = top;
        L.check_stack(top.saturating_sub(L.top) + 1);
        L.frames[ci].savedpc = 0;
        L.frames[ci].tailcalls = 0;
        L.frames[ci].nresults = nresults;
        let mut i = L.top;
        while i < top {
            L.set_stack(i, Value::Nil);
            i += 1;
        }
        L.top = top;
        if (L.hookmask & LUA_MASKCALL as u8) != 0 {
            L.frames[ci].savedpc += 1;
            lua_d_callhook(L, LUA_HOOKCALL, -1);
            L.frames[ci].savedpc -= 1;
        }
        Ok(Precall::Lua)
    }
}

/// Port of `luaD_poscall`.
pub fn lua_d_poscall(L: &mut LuaState, first_result: usize) -> i32 {
    let ci = L.ci;
    if (L.hookmask & LUA_MASKRET as u8) != 0 {
        lua_d_callhook(L, LUA_HOOKRET, -1);
        if !L.func_of(ci).is_c {
            // tail calls lost under this entry
            while (L.hookmask & LUA_MASKRET as u8) != 0 && L.frames[ci].tailcalls != 0 {
                L.frames[ci].tailcalls -= 1;
                lua_d_callhook(L, LUA_HOOKTAILRET, -1);
            }
        }
    }
    let res = L.frames[ci].func;
    let wanted = L.frames[ci].nresults;
    let caller = if ci > 0 { ci - 1 } else { 0 };
    L.ci = caller;
    L.base = L.frames[caller].base;
    let mut i = wanted;
    let mut first = first_result;
    let mut r = res;
    while i != 0 && first < L.top {
        let v = L.reg_get(first);
        L.reg_set(r, v);
        r += 1;
        first += 1;
        i -= 1;
    }
    while i > 0 {
        L.reg_set(r, Value::Nil);
        r += 1;
        i -= 1;
    }
    L.top = r;
    wanted - LUA_MULTRET
}

/// Port of `luaD_call`.
pub fn lua_d_call(L: &mut LuaState, func: usize, nresults: i32) -> LuaResult<()> {
    L.nccalls += 1;
    if L.nccalls >= lua_conf::LUAI_MAXCCALLS {
        if L.nccalls == lua_conf::LUAI_MAXCCALLS {
            let e = lua_g_runerror(L, "C stack overflow");
            L.nccalls -= 1;
            return Err(e);
        } else if L.nccalls >= lua_conf::LUAI_MAXCCALLS + (lua_conf::LUAI_MAXCCALLS >> 3) {
            L.nccalls -= 1;
            return Err(LuaError::new(
                LUA_ERRERR,
                Value::Str(lua_s_new("error in error handling")),
            ));
        }
    }
    let r = lua_d_precall(L, func, nresults);
    match r {
        Ok(Precall::Lua) => {
            let e = crate::lua_vm::lua_v_execute(L, 1);
            L.nccalls -= 1;
            crate::lua_gc::lua_c_checkgc(L);
            e
        }
        Ok(Precall::C) => {
            L.nccalls -= 1;
            crate::lua_gc::lua_c_checkgc(L);
            Ok(())
        }
        Err(e) => {
            L.nccalls -= 1;
            Err(e)
        }
    }
}

/// Port of `luaD_pcall`.
pub fn lua_d_pcall<F>(L: &mut LuaState, f: F, old_top: usize, ef: usize) -> i32
where
    F: FnOnce(&mut LuaState) -> LuaResult<()>,
{
    let old_ci = L.ci;
    let old_nccalls = L.nccalls;
    let old_allowhooks = L.allowhook;
    let old_errfunc = L.errfunc;
    L.errfunc = ef;
    let r = f(L);
    let status = match r {
        Ok(()) => 0,
        Err(LuaError::Throw { status, value }) => {
            lua_f_close(L, old_top);
            L.frames.truncate(old_ci + 1);
            L.ci = old_ci;
            L.base = L.frames[old_ci].base;
            L.nccalls = old_nccalls;
            L.allowhook = old_allowhooks;
            L.set_stack(old_top, value);
            L.top = old_top + 1;
            status
        }
        Err(LuaError::Yield) => {
            // yielding across a protected call is not allowed in Lua 5.1
            let e = lua_g_runerror(L, "attempt to yield across metamethod/C-call boundary");
            match e {
                LuaError::Throw { status, .. } => status,
                _ => LUA_ERRRUN,
            }
        }
    };
    L.errfunc = old_errfunc;
    status
}

// ** Coroutines

fn resume_error(L: &mut LuaState, msg: &str) -> i32 {
    L.top = L.frames[L.ci].base;
    let s = Value::Str(lua_s_new(msg));
    L.set_stack(L.top, s);
    L.top += 1;
    LUA_ERRRUN
}

/// Port of `luaD.resume`.
fn resume(L: &mut LuaState, first_arg: usize) -> LuaResult<()> {
    if L.status == 0 {
        // start coroutine
        match lua_d_precall(L, first_arg - 1, LUA_MULTRET)? {
            Precall::Lua => {}
            Precall::C => return Ok(()),
        }
    } else {
        // resuming from previous yield
        L.status = 0;
        let ci = L.ci;
        if !L.is_lua_ci(ci) {
            // `common' yield: finish interrupted execution of `OP_CALL'
            if lua_d_poscall(L, first_arg) != 0 {
                L.top = L.frames[L.ci].top;
            }
        } else {
            L.base = L.frames[ci].base;
        }
    }
    let n = L.ci;
    crate::lua_vm::lua_v_execute(L, n as i32)
}

/// Port of `lua_resume`.
pub fn lua_resume(L: &mut LuaState, nargs: i32) -> i32 {
    if L.status != LUA_YIELD && (L.status != 0 || L.ci != 0) {
        return resume_error(L, "cannot resume non-suspended coroutine");
    }
    if L.nccalls >= lua_conf::LUAI_MAXCCALLS {
        return resume_error(L, "C stack overflow");
    }
    lua_conf::luai_userstateresume(L, nargs);
    L.baseccalls = L.nccalls + 1;
    L.nccalls = L.baseccalls;
    let first_arg = L.top - nargs as usize;
    let r = resume(L, first_arg);
    let status = match r {
        Ok(()) => L.status,
        Err(LuaError::Throw { status, value }) => {
            L.status = status;
            let top = L.top;
            L.set_stack(top, value);
            L.top = top + 1;
            L.frames[L.ci].top = L.top;
            status
        }
        Err(LuaError::Yield) => L.status,
    };
    L.nccalls = L.baseccalls - 1;
    status
}

/// Port of `lua_yield`.
pub fn lua_yield(L: &mut LuaState, nresults: i32) -> LuaError {
    lua_conf::luai_userstateyield(L, nresults);
    if L.nccalls > L.baseccalls {
        return lua_g_runerror(L, "attempt to yield across metamethod/C-call boundary");
    }
    L.base = L.top - nresults as usize;
    L.status = LUA_YIELD;
    LuaError::Yield
}

// ** Protected parser

/// Port of `luaD_protectedparser`: parses a chunk and pushes the resulting
/// closure on the stack.
pub fn lua_d_protectedparser(L: &mut LuaState, z: &mut ZIO, name: &str) -> i32 {
    let old_top = L.top;
    let result = {
        match lua_y_parser(z, name) {
            Ok(proto) => {
                let env = match &L.gt {
                    Value::Table(t) => Some(t.clone()),
                    _ => None,
                };
                let cl = lua_f_new_lclosure(Rc::new(proto), env);
                L.check_stack(1);
                L.set_stack(L.top, Value::Function(cl));
                L.top += 1;
                Ok(())
            }
            Err(msg) => Err(LuaError::new(
                LUA_ERRSYNTAX,
                Value::Str(crate::lua_string::lua_s_from_latin1(&msg)),
            )),
        }
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            let (status, value) = match e {
                LuaError::Throw { status, value } => (status, value),
                LuaError::Yield => (LUA_ERRRUN, Value::Nil),
            };
            L.top = old_top;
            lua_d_seterrorobj(L, status, L.top);
            L.set_stack(L.top, value);
            L.top = old_top + 1;
            status
        }
    }
}

/// Parses a chunk from a byte buffer (used by `luaL_loadbuffer`).
pub fn lua_d_parse_buffer(L: &mut LuaState, buff: &[u8], name: &str) -> LuaResult<()> {
    let mut z = ZIO::from_bytes(buff.to_vec());
    match lua_y_parser(&mut z, name) {
        Ok(proto) => {
            let env = match &L.gt {
                Value::Table(t) => Some(t.clone()),
                _ => None,
            };
            let cl = lua_f_new_lclosure(Rc::new(proto), env);
            L.push(Value::Function(cl));
            Ok(())
        }
        Err(msg) => Err(LuaError::new(LUA_ERRSYNTAX, Value::Str(crate::lua_string::lua_s_from_latin1(&msg)))),
    }
}

