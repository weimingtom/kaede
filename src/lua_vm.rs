//! `lua_vm.rs` -- port of `java/src/kurumi/LuaVM.java`
//!
//! The Lua virtual machine: metamethod handling, arithmetic/comparison
//! helpers, string concatenation and the main interpreter loop.

use std::cell::RefCell;
use std::rc::Rc;

use crate::lua::*;
use crate::lua_conf;
use crate::lua_debug::{
    lua_g_aritherror_at, lua_g_concaterror, lua_g_concaterror_at, lua_g_ordererror,
    lua_g_runerror, lua_g_typeerror_at,
};
use crate::lua_do::{lua_d_call, inc_ci, lua_d_poscall, lua_d_precall, LuaError, LuaResult, Precall};
use crate::lua_func::{lua_f_close, lua_f_findupval, lua_f_new_lclosure};
use crate::lua_object::*;
use crate::lua_opcodes::*;
use crate::lua_state::LuaState;
use crate::lua_string::{lua_s_new, lua_s_newlstr};
use crate::lua_table::{lua_h_get, lua_h_getn, lua_h_resizearray, lua_h_setnum, Table};
use crate::lua_tm::{fasttm, lua_t_gettmbyobj, TMS};

/// limit for table tag-method chains (to avoid loops)
pub const MAXTAGLOOP: i32 = 100;

/// Converts a number on the stack to a string, in place.
pub fn lua_v_tostring_at(L: &mut LuaState, idx: usize) -> bool {
    let v = L.stack_get(idx);
    match v {
        Value::Str(_) => true,
        Value::Number(n) => {
            let s = Value::Str(lua_s_new(&lua_conf::lua_number2str(n)));
            L.set_stack(idx, s);
            true
        }
        _ => false,
    }
}

/// Port of `luaV_tonumber`: accepts numbers and numeric strings.
pub fn lua_v_tonumber_opt(obj: &Value) -> Option<f64> {
    match obj {
        Value::Number(n) => Some(*n),
        Value::Str(s) => lua_o_str2d(&s.bytes),
        _ => None,
    }
}

pub fn tonumber(o: &Value) -> Option<f64> {
    lua_v_tonumber_opt(o)
}

pub fn tostring(L: &mut LuaState, idx: usize) -> bool {
    lua_v_tostring_at(L, idx)
}

/// Port of `equalobj`.
pub fn equalobj(L: &mut LuaState, o1: &Value, o2: &Value) -> LuaResult<bool> {
    if ttype(o1) != ttype(o2) {
        return Ok(false);
    }
    lua_v_equalval(L, o1, o2)
}

fn call_tm_res(L: &mut LuaState, res: usize, f: Value, p1: Value, p2: Value) -> LuaResult<()> {
    let top = L.top;
    L.check_stack(4);
    L.set_stack(top, f);
    L.set_stack(top + 1, p1);
    L.set_stack(top + 2, p2);
    L.top = top + 3;
    lua_d_call(L, top, 1)?;
    let v = L.stack_get(top);
    L.top = top;
    L.reg_set(res, v);
    Ok(())
}

fn call_tm(L: &mut LuaState, f: Value, p1: Value, p2: Value, p3: Value) -> LuaResult<()> {
    let top = L.top;
    L.check_stack(5);
    L.set_stack(top, f);
    L.set_stack(top + 1, p1);
    L.set_stack(top + 2, p2);
    L.set_stack(top + 3, p3);
    L.top = top + 4;
    lua_d_call(L, top, 0)?;
    L.top = top;
    Ok(())
}

/// Port of `luaV_gettable`.
pub fn lua_v_gettable(L: &mut LuaState, t: usize, key: usize, val: usize) -> LuaResult<()> {
    let mut tval = L.reg_get(t);
    let keyval = L.reg_get(key);
    let mut tpos = Some((t - L.base) as i32);
    for _ in 0..MAXTAGLOOP {
        let tm: Value;
        if let Value::Table(h) = &tval {
            let res = lua_h_get(h, &keyval);
            if !ttisnil(&res) {
                L.reg_set(val, res);
                return Ok(());
            }
            let mt = h.borrow().metatable.clone();
            let t = fasttm(L, mt.as_ref(), TMS::Index);
            if ttisnil(&t) {
                // no metamethod: the result is nil
                L.reg_set(val, Value::Nil);
                return Ok(());
            }
            tm = t;
        } else {
            tm = lua_t_gettmbyobj(L, &tval, TMS::Index);
            if ttisnil(&tm) {
                return Err(lua_g_typeerror_at(L, &tval, "index", tpos));
            }
        }
        if ttisfunction(&tm) {
            return call_tm_res(L, val, tm, tval, keyval);
        }
        tval = tm;
        tpos = None; // values from a metatable chain are not on the stack
    }
    Err(lua_g_runerror(L, "loop in gettable"))
}

/// Port of `luaV_settable`.
pub fn lua_v_settable(L: &mut LuaState, t: usize, key: usize, val: usize) -> LuaResult<()> {
    let mut tval = L.reg_get(t);
    let keyval = L.reg_get(key);
    let value = L.reg_get(val);
    let mut tpos = Some((t - L.base) as i32);
    for _ in 0..MAXTAGLOOP {
        let tm;
        if let Value::Table(h) = &tval {
            let old = lua_h_get(h, &keyval);
            if !ttisnil(&old) {
                if let Err(e) = h.borrow_mut().set(&keyval, value.clone()) {
                    return Err(lua_g_runerror(L, e));
                }
                return Ok(());
            }
            let mt = h.borrow().metatable.clone();
            tm = fasttm(L, mt.as_ref(), TMS::NewIndex);
            if ttisnil(&tm) {
                if let Err(e) = h.borrow_mut().set(&keyval, value.clone()) {
                    return Err(lua_g_runerror(L, e));
                }
                return Ok(());
            }
        } else {
            tm = lua_t_gettmbyobj(L, &tval, TMS::NewIndex);
            if ttisnil(&tm) {
                return Err(lua_g_typeerror_at(L, &tval, "index", tpos));
            }
        }
        if ttisfunction(&tm) {
            return call_tm(L, tm, tval, keyval, value);
        }
        tval = tm;
        tpos = None;
    }
    Err(lua_g_runerror(L, "loop in settable"))
}

/// Convenience wrapper: `t[key]` with metamethods, values passed by value.
pub fn vm_get(L: &mut LuaState, t: Value, key: Value) -> LuaResult<Value> {
    let top = L.top;
    L.check_stack(3);
    L.set_stack(top, t);
    L.set_stack(top + 1, key);
    L.top = top + 2;
    let r = lua_v_gettable(L, top, top + 1, top);
    if let Err(e) = r {
        L.top = top;
        return Err(e);
    }
    let v = L.stack_get(top);
    L.top = top;
    Ok(v)
}

/// Convenience wrapper: `t[key] = val` with metamethods.
pub fn vm_set(L: &mut LuaState, t: Value, key: Value, val: Value) -> LuaResult<()> {
    let top = L.top;
    L.check_stack(4);
    L.set_stack(top, t);
    L.set_stack(top + 1, key);
    L.set_stack(top + 2, val);
    L.top = top + 3;
    let r = lua_v_settable(L, top, top + 1, top + 2);
    L.top = top;
    r
}

fn call_bin_tm(L: &mut LuaState, p1: usize, p2: usize, res: usize, event: TMS) -> LuaResult<bool> {
    let v1 = L.reg_get(p1);
    let v2 = L.reg_get(p2);
    let mut tm = lua_t_gettmbyobj(L, &v1, event);
    if ttisnil(&tm) {
        tm = lua_t_gettmbyobj(L, &v2, event);
    }
    if ttisnil(&tm) {
        return Ok(false);
    }
    call_tm_res(L, res, tm, v1, v2)?;
    Ok(true)
}

fn get_comp_tm(
    L: &LuaState,
    mt1: Option<&Rc<RefCell<Table>>>,
    mt2: Option<&Rc<RefCell<Table>>>,
    event: TMS,
) -> Value {
    let tm1 = fasttm(L, mt1, event);
    if ttisnil(&tm1) {
        return Value::Nil;
    }
    if let (Some(a), Some(b)) = (mt1, mt2) {
        if Rc::ptr_eq(a, b) {
            return tm1;
        }
    }
    let tm2 = fasttm(L, mt2, event);
    if ttisnil(&tm2) {
        return Value::Nil;
    }
    if lua_o_rawequalobj(&tm1, &tm2) {
        return tm1;
    }
    Value::Nil
}

fn call_order_tm(L: &mut LuaState, p1: &Value, p2: &Value, event: TMS) -> LuaResult<Option<bool>> {
    let tm1 = lua_t_gettmbyobj(L, p1, event);
    if ttisnil(&tm1) {
        return Ok(None);
    }
    let tm2 = lua_t_gettmbyobj(L, p2, event);
    if !lua_o_rawequalobj(&tm1, &tm2) {
        return Ok(None);
    }
    let top = L.top;
    L.check_stack(4);
    L.set_stack(top, tm1);
    L.set_stack(top + 1, p1.clone());
    L.set_stack(top + 2, p2.clone());
    L.top = top + 3;
    lua_d_call(L, top, 1)?;
    let res = L.stack_get(top);
    L.top = top;
    Ok(Some(!l_isfalse(&res)))
}

fn l_strcmp(l: &Rc<crate::lua_string::LuaStr>, r: &Rc<crate::lua_string::LuaStr>) -> i32 {
    match l.bytes.cmp(&r.bytes) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

/// Port of `luaV_lessthan`.
pub fn lua_v_lessthan(L: &mut LuaState, l: &Value, r: &Value) -> LuaResult<bool> {
    if ttype(l) != ttype(r) {
        return Err(lua_g_ordererror(L, l, r));
    }
    if ttisnumber(l) {
        return Ok(lua_conf::luai_numlt(nvalue(l), nvalue(r)));
    }
    if ttisstring(l) {
        return Ok(l_strcmp(&svalue(l), &svalue(r)) < 0);
    }
    match call_order_tm(L, l, r, TMS::Lt)? {
        Some(res) => Ok(res),
        None => Err(lua_g_ordererror(L, l, r)),
    }
}

fn lessequal(L: &mut LuaState, l: &Value, r: &Value) -> LuaResult<bool> {
    if ttype(l) != ttype(r) {
        return Err(lua_g_ordererror(L, l, r));
    }
    if ttisnumber(l) {
        return Ok(lua_conf::luai_numle(nvalue(l), nvalue(r)));
    }
    if ttisstring(l) {
        return Ok(l_strcmp(&svalue(l), &svalue(r)) <= 0);
    }
    if let Some(res) = call_order_tm(L, l, r, TMS::Le)? {
        return Ok(res);
    }
    if let Some(res) = call_order_tm(L, r, l, TMS::Lt)? {
        return Ok(!res);
    }
    Err(lua_g_ordererror(L, l, r))
}

/// Port of `luaV_equalval` (the values are known to have the same type).
pub fn lua_v_equalval(L: &mut LuaState, t1: &Value, t2: &Value) -> LuaResult<bool> {
    lua_assert!(ttype(t1) == ttype(t2));
    let tm: Value;
    match t1 {
        Value::Nil => return Ok(true),
        Value::Number(n) => return Ok(lua_conf::luai_numeq(*n, nvalue(t2))),
        Value::Boolean(b) => return Ok(*b == bvalue(t2)),
        Value::LightUserData(p) => return Ok(*p == pvalue(t2)),
        Value::Str(s1) => {
            return Ok(match t2 {
                Value::Str(s2) => s1.bytes == s2.bytes,
                _ => false,
            })
        }
        Value::UserData(u1) => {
            let u2 = uvalue(t2);
            if Rc::ptr_eq(u1, &u2) {
                return Ok(true);
            }
            let mt1 = u1.borrow().metatable.clone();
            let mt2 = u2.borrow().metatable.clone();
            tm = get_comp_tm(L, mt1.as_ref(), mt2.as_ref(), TMS::Eq);
        }
        Value::Table(h1) => {
            let h2 = hvalue(t2);
            if Rc::ptr_eq(h1, &h2) {
                return Ok(true);
            }
            let mt1 = h1.borrow().metatable.clone();
            let mt2 = h2.borrow().metatable.clone();
            tm = get_comp_tm(L, mt1.as_ref(), mt2.as_ref(), TMS::Eq);
        }
        _ => return Ok(gc_id(t1) == gc_id(t2)),
    }
    if ttisnil(&tm) {
        return Ok(false);
    }
    let top = L.top;
    L.check_stack(4);
    L.set_stack(top, tm);
    L.set_stack(top + 1, t1.clone());
    L.set_stack(top + 2, t2.clone());
    L.top = top + 3;
    lua_d_call(L, top, 1)?;
    let res = L.stack_get(top);
    L.top = top;
    Ok(!l_isfalse(&res))
}

/// Port of `luaV_concat`.
pub fn lua_v_concat(L: &mut LuaState, total: i32, last: i32) -> LuaResult<()> {
    let mut total = total;
    let mut last = last;
    loop {
        let top = L.base + (last as usize) + 1;
        let mut n = 2i32;
        let ok1 = {
            let v = L.stack_get(top - 2);
            ttisstring(&v) || ttisnumber(&v)
        };
        if !ok1 || !lua_v_tostring_at(L, top - 1) {
            if !call_bin_tm(L, top - 2, top - 1, top - 2, TMS::Concat)? {
                let v1 = L.stack_get(top - 2);
                let v2 = L.stack_get(top - 1);
                return Err(lua_g_concaterror_at(
                    L,
                    &v1,
                    &v2,
                    Some((top - 2 - L.base) as i32),
                    Some((top - 1 - L.base) as i32),
                ));
            }
        } else if {
            let v = L.stack_get(top - 1);
            ttisstring(&v) && svalue(&v).len() == 0
        } {
            lua_v_tostring_at(L, top - 2);
        } else {
            // at least two string values; get as many as possible
            let mut tl = match L.stack_get(top - 1) {
                Value::Str(s) => s.len(),
                _ => 0,
            };
            n = 1;
            while n < total && lua_v_tostring_at(L, top - (n as usize) - 1) {
                let l = match L.stack_get(top - (n as usize) - 1) {
                    Value::Str(s) => s.len(),
                    _ => 0,
                };
                if l >= usize::MAX - tl {
                    return Err(lua_g_runerror(L, "string length overflow"));
                }
                tl += l;
                n += 1;
            }
            let mut buf: Vec<u8> = Vec::with_capacity(tl);
            for i in (1..=n).rev() {
                if let Value::Str(s) = L.stack_get(top - (i as usize)) {
                    buf.extend_from_slice(&s.bytes);
                }
            }
            let s = lua_s_newlstr(&buf);
            L.reg_set(top - n as usize, Value::Str(s));
        }
        total -= n - 1;
        last -= n - 1;
        if total <= 1 {
            break;
        }
    }
    Ok(())
}

fn num_arith(op: TMS, a: f64, b: f64) -> f64 {
    match op {
        TMS::Add => lua_conf::luai_numadd(a, b),
        TMS::Sub => lua_conf::luai_numsub(a, b),
        TMS::Mul => lua_conf::luai_nummul(a, b),
        TMS::Div => lua_conf::luai_numdiv(a, b),
        TMS::Mod => lua_conf::luai_nummod(a, b),
        TMS::Pow => lua_conf::luai_numpow(a, b),
        TMS::Unm => lua_conf::luai_numunm(a),
        _ => panic!("invalid arithmetic op"),
    }
}

/// Port of `LuaVM.Arith`.
pub fn arith(
    L: &mut LuaState,
    ra: usize,
    rb: usize,
    rc: usize,
    op: TMS,
    pos_b: Option<i32>,
    pos_c: Option<i32>,
) -> LuaResult<()> {
    let b = L.reg_get(rb);
    let c = L.reg_get(rc);
    if let (Some(nb), Some(nc)) = (lua_v_tonumber_opt(&b), lua_v_tonumber_opt(&c)) {
        L.reg_set(ra, Value::Number(num_arith(op, nb, nc)));
        Ok(())
    } else if !call_bin_tm(L, rb, rc, ra, op)? {
        Err(lua_g_aritherror_at(L, &b, &c, pos_b, pos_c))
    } else {
        Ok(())
    }
}

/// Port of `LuaVM.dojump` (the jump offset is relative to the next instruction).
fn dojump(pc: &mut usize, sbx: i32) {
    *pc = (*pc as i32 + sbx) as usize;
}

/// Port of `traceexec` (simplified: only count/line hooks).
fn traceexec(L: &mut LuaState, npc: usize, prev_idx: usize) {
    let mask = L.hookmask;
    if mask == 0 {
        return;
    }
    if (mask & LUA_MASKCOUNT as u8) != 0 {
        L.hookcount -= 1;
        if L.hookcount == 0 {
            L.hookcount = L.basehookcount;
            crate::lua_do::lua_d_callhook(L, LUA_HOOKCOUNT, -1);
        }
    }
    if (mask & LUA_MASKLINE as u8) != 0 {
        if let Some(p) = L.cur_proto() {
            let newline = crate::lua_debug::getline(&p, npc);
            let oldline = crate::lua_debug::getline(&p, prev_idx);
            if npc == 0 || npc <= prev_idx || newline != oldline {
                crate::lua_do::lua_d_callhook(L, LUA_HOOKLINE, newline);
            }
        }
    }
}

fn get_env_value(cl: &Closure) -> Option<Rc<RefCell<Table>>> {
    cl.env.borrow().clone()
}

/// Port of `luaV_execute`.
pub fn lua_v_execute(L: &mut LuaState, nexeccalls: i32) -> LuaResult<()> {
    let mut nexeccalls = nexeccalls;
    'reentry: loop {
        let cl = L.ci_func();
        if cl.is_c {
            return Ok(());
        }
        let proto = match cl.p.clone() {
            Some(p) => p,
            None => return Ok(()),
        };
        let mut base = L.base;
        let mut prev_idx: usize = 0;

        loop {
            let ci = L.ci;
            let pc_idx = L.frames[ci].savedpc;
            if pc_idx >= proto.code.len() {
                return Err(lua_g_runerror(L, "corrupted bytecode"));
            }
            let i = proto.code[pc_idx];
            let mut pc = pc_idx + 1;
            L.frames[ci].savedpc = pc;

            if L.hookmask != 0 {
                // `prev_idx' is the previously executed instruction (Java's
                // `oldpc - 1': the saved pc is not moved by jumps)
                traceexec(L, pc_idx, prev_idx);
                base = L.base;
            }

            let a = GETARG_A(i) as usize;
            let ra = base + a;

            match GET_OPCODE(i) {
                OpCode::OP_MOVE => {
                    let b = GETARG_B(i) as usize;
                    let v = L.reg_get(base + b);
                    L.reg_set(ra, v);
                }
                OpCode::OP_LOADK => {
                    let bx = GETARG_Bx(i) as usize;
                    let v = proto.k[bx].clone();
                    L.reg_set(ra, v);
                }
                OpCode::OP_LOADBOOL => {
                    L.reg_set(ra, Value::Boolean(GETARG_B(i) != 0));
                    if GETARG_C(i) != 0 {
                        pc += 1;
                    }
                }
                OpCode::OP_LOADNIL => {
                    let b = GETARG_B(i) as usize;
                    for j in a..=b {
                        L.reg_set(base + j, Value::Nil);
                    }
                }
                OpCode::OP_GETUPVAL => {
                    let b = GETARG_B(i) as usize;
                    let v = cl.upvals[b].borrow().clone();
                    L.reg_set(ra, v);
                }
                OpCode::OP_GETGLOBAL => {
                    let bx = GETARG_Bx(i) as usize;
                    let rb = proto.k[bx].clone();
                    let key = L.top;
                    L.check_stack(2);
                    L.set_stack(key, rb);
                    L.top = key + 1;
                    let env = cl.env.borrow().clone();
                    match &env {
                        Some(t) => {
                            let tv = Value::Table(t.clone());
                            let tidx = L.top;
                            L.set_stack(tidx, tv);
                            L.top = tidx + 1;
                            L.frames[ci].savedpc = pc;
                            let r = lua_v_gettable(L, tidx, key, ra);
                            L.top = key;
                            r?;
                        }
                        None => {
                            let tidx = L.top;
                            let tv = L.gt.clone();
                            L.set_stack(tidx, tv);
                            L.top = tidx + 1;
                            L.frames[ci].savedpc = pc;
                            let r = lua_v_gettable(L, tidx, key, ra);
                            L.top = key;
                            r?;
                        }
                    }
                    base = L.base;
                }
                OpCode::OP_GETTABLE => {
                    let b = GETARG_B(i) as usize;
                    let c = GETARG_C(i) as i32;
                    L.frames[ci].savedpc = pc;
                    if ISK(c) != 0 {
                        let key = L.top;
                        L.check_stack(2);
                        let v = proto.k[INDEXK(c) as usize].clone();
                        L.set_stack(key, v);
                        let r = lua_v_gettable(L, base + b, key, ra);
                        L.top = key;
                        r?;
                    } else {
                        let r = lua_v_gettable(L, base + b, base + c as usize, ra);
                        r?;
                    }
                    base = L.base;
                }
                OpCode::OP_SETGLOBAL => {
                    let bx = GETARG_Bx(i) as usize;
                    let rb = proto.k[bx].clone();
                    let key = L.top;
                    L.check_stack(3);
                    L.set_stack(key, rb);
                    L.top = key + 1;
                    let v = L.reg_get(ra);
                    L.set_stack(key + 1, v);
                    L.top = key + 2;
                    let tidx = L.top;
                    let env = cl.env.borrow().clone();
                    match &env {
                        Some(t) => L.set_stack(tidx, Value::Table(t.clone())),
                        None => L.set_stack(tidx, L.gt.clone()),
                    }
                    L.top = tidx + 1;
                    L.frames[ci].savedpc = pc;
                    let r = lua_v_settable(L, tidx, key, key + 1);
                    L.top = key;
                    r?;
                    base = L.base;
                }
                OpCode::OP_SETUPVAL => {
                    let b = GETARG_B(i) as usize;
                    let v = L.reg_get(ra);
                    *cl.upvals[b].borrow_mut() = v;
                }
                OpCode::OP_SETTABLE => {
                    let b = GETARG_B(i) as i32;
                    let c = GETARG_C(i) as i32;
                    L.frames[ci].savedpc = pc;
                    let ktop = L.top;
                    if ISK(b) != 0 {
                        let v = proto.k[INDEXK(b) as usize].clone();
                        L.check_stack(1);
                        L.set_stack(ktop, v);
                    } else {
                        let v = L.reg_get(base + b as usize);
                        L.check_stack(1);
                        L.set_stack(ktop, v);
                    }
                    let v = if ISK(c) != 0 {
                        proto.k[INDEXK(c) as usize].clone()
                    } else {
                        L.reg_get(base + c as usize)
                    };
                    L.check_stack(2);
                    L.set_stack(ktop + 1, v);
                    L.top = ktop + 2;
                    let r = lua_v_settable(L, ra, ktop, ktop + 1);
                    L.top = ktop;
                    r?;
                    base = L.base;
                }
                OpCode::OP_NEWTABLE => {
                    let b = GETARG_B(i);
                    let c = GETARG_C(i);
                    let t = crate::lua_table::lua_h_new(lua_o_fb2int(b), lua_o_fb2int(c));
                    L.reg_set(ra, Value::Table(t));
                }
                OpCode::OP_SELF => {
                    let b = GETARG_B(i) as usize;
                    let c = GETARG_C(i) as i32;
                    let rb = L.reg_get(base + b);
                    L.reg_set(ra + 1, rb.clone());
                    L.frames[ci].savedpc = pc;
                    if ISK(c) != 0 {
                        let key = L.top;
                        L.check_stack(2);
                        let v = proto.k[INDEXK(c) as usize].clone();
                        L.set_stack(key, v);
                        // the table is R(B), the destination is R(A)
                        let r = lua_v_gettable(L, base + b, key, ra);
                        L.top = key;
                        r?;
                    } else {
                        let r = lua_v_gettable(L, base + b, base + c as usize, ra);
                        r?;
                    }
                    base = L.base;
                }
                OpCode::OP_ADD | OpCode::OP_SUB | OpCode::OP_MUL | OpCode::OP_DIV
                | OpCode::OP_MOD | OpCode::OP_POW => {
                    let b = GETARG_B(i) as i32;
                    let c = GETARG_C(i) as i32;
                    let rb = if ISK(b) != 0 {
                        proto.k[INDEXK(b) as usize].clone()
                    } else {
                        L.reg_get(base + b as usize)
                    };
                    let rc = if ISK(c) != 0 {
                        proto.k[INDEXK(c) as usize].clone()
                    } else {
                        L.reg_get(base + c as usize)
                    };
                    let event = match GET_OPCODE(i) {
                        OpCode::OP_ADD => TMS::Add,
                        OpCode::OP_SUB => TMS::Sub,
                        OpCode::OP_MUL => TMS::Mul,
                        OpCode::OP_DIV => TMS::Div,
                        OpCode::OP_MOD => TMS::Mod,
                        _ => TMS::Pow,
                    };
                    if let (Some(nb), Some(nc)) = (lua_v_tonumber_opt(&rb), lua_v_tonumber_opt(&rc)) {
                        L.reg_set(ra, Value::Number(num_arith(event, nb, nc)));
                    } else {
                        L.frames[ci].savedpc = pc;
                        let btop = L.top;
                        L.check_stack(2);
                        L.set_stack(btop, rb);
                        L.set_stack(btop + 1, rc);
                        L.top = btop + 2;
                        let pos_b = if ISK(b) != 0 { None } else { Some(b) };
                        let pos_c = if ISK(c) != 0 { None } else { Some(c) };
                        let r = arith(L, ra, btop, btop + 1, event, pos_b, pos_c);
                        L.top = btop;
                        r?;
                        base = L.base;
                    }
                }
                OpCode::OP_UNM => {
                    let b = GETARG_B(i) as usize;
                    let rb = L.reg_get(base + b);
                    if let Some(nb) = lua_v_tonumber_opt(&rb) {
                        L.reg_set(ra, Value::Number(lua_conf::luai_numunm(nb)));
                    } else {
                        L.frames[ci].savedpc = pc;
                        let top = L.top;
                        L.check_stack(2);
                        L.set_stack(top, rb.clone());
                        L.set_stack(top + 1, rb);
                        L.top = top + 2;
                        let r = arith(L, ra, top, top + 1, TMS::Unm, Some(b as i32), None);
                        L.top = top;
                        r?;
                        base = L.base;
                    }
                }
                OpCode::OP_NOT => {
                    let b = GETARG_B(i) as usize;
                    let rb = L.reg_get(base + b);
                    L.reg_set(ra, Value::Boolean(l_isfalse(&rb)));
                }
                OpCode::OP_LEN => {
                    let b = GETARG_B(i) as usize;
                    let rb = L.reg_get(base + b);
                    match &rb {
                        Value::Table(t) => {
                            let n = lua_h_getn(t);
                            L.reg_set(ra, Value::Number(n as f64));
                        }
                        Value::Str(s) => {
                            L.reg_set(ra, Value::Number(s.len() as f64));
                        }
                        _ => {
                            L.frames[ci].savedpc = pc;
                            let top = L.top;
                            L.check_stack(3);
                            L.set_stack(top, rb.clone());
                            L.set_stack(top + 1, Value::Nil);
                            L.top = top + 2;
                            let tm = lua_t_gettmbyobj(L, &rb, TMS::Len);
                            if ttisnil(&tm) {
                                L.top = top;
                                return Err(lua_g_typeerror_at(
                                    L,
                                    &rb,
                                    "get length of",
                                    Some((base + b - L.base) as i32),
                                ));
                            }
                            let r = call_tm_res(L, ra, tm, rb, Value::Nil);
                            L.top = top;
                            r?;
                            base = L.base;
                        }
                    }
                }
                OpCode::OP_CONCAT => {
                    let b = GETARG_B(i) as i32;
                    let c = GETARG_C(i) as i32;
                    L.frames[ci].savedpc = pc;
                    let r = lua_v_concat(L, c - b + 1, c);
                    if let Err(e) = r {
                        return Err(e);
                    }
                    let v = L.reg_get(base + b as usize);
                    L.reg_set(ra, v);
                    base = L.base;
                }
                OpCode::OP_JMP => {
                    dojump(&mut pc, GETARG_sBx(i));
                }
                OpCode::OP_EQ | OpCode::OP_LT | OpCode::OP_LE => {
                    let b = GETARG_B(i) as i32;
                    let c = GETARG_C(i) as i32;
                    let rb = if ISK(b) != 0 {
                        proto.k[INDEXK(b) as usize].clone()
                    } else {
                        L.reg_get(base + b as usize)
                    };
                    let rc = if ISK(c) != 0 {
                        proto.k[INDEXK(c) as usize].clone()
                    } else {
                        L.reg_get(base + c as usize)
                    };
                    L.frames[ci].savedpc = pc;
                    let cond = match GET_OPCODE(i) {
                        OpCode::OP_EQ => {
                            if ttype(&rb) != ttype(&rc) {
                                false
                            } else {
                                lua_v_equalval(L, &rb, &rc)?
                            }
                        }
                        OpCode::OP_LT => lua_v_lessthan(L, &rb, &rc)?,
                        _ => lessequal(L, &rb, &rc)?,
                    };
                    base = L.base;
                    if cond == (GETARG_A(i) != 0) {
                        let jmp = proto.code[pc];
                        pc = (pc as i32 + GETARG_sBx(jmp) + 1) as usize;
                    } else {
                        pc += 1;
                    }
                }
                OpCode::OP_TEST => {
                    let rb = L.reg_get(ra);
                    let c = GETARG_C(i);
                    if (l_isfalse(&rb) as i32) != c {
                        let jmp = proto.code[pc];
                        pc = (pc as i32 + GETARG_sBx(jmp) + 1) as usize;
                    } else {
                        pc += 1;
                    }
                }
                OpCode::OP_TESTSET => {
                    let b = GETARG_B(i) as usize;
                    let c = GETARG_C(i);
                    let rb = L.reg_get(base + b);
                    if (l_isfalse(&rb) as i32) != c {
                        L.reg_set(ra, rb);
                        let jmp = proto.code[pc];
                        pc = (pc as i32 + GETARG_sBx(jmp) + 1) as usize;
                    } else {
                        pc += 1;
                    }
                }
                OpCode::OP_CALL => {
                    let b = GETARG_B(i);
                    let nresults = GETARG_C(i) - 1;
                    if b != 0 {
                        L.top = ra + b as usize;
                    }
                    L.frames[ci].savedpc = pc;
                    match lua_d_precall(L, ra, nresults)? {
                        Precall::Lua => {
                            nexeccalls += 1;
                            continue 'reentry;
                        }
                        Precall::C => {
                            if nresults >= 0 {
                                L.top = L.frames[L.ci].top;
                            }
                            base = L.base;
                        }
                    }
                }
                OpCode::OP_TAILCALL => {
                    let b = GETARG_B(i);
                    if b != 0 {
                        L.top = ra + b as usize;
                    }
                    L.frames[ci].savedpc = pc;
                    match lua_d_precall(L, ra, LUA_MULTRET)? {
                        Precall::Lua => {
                            let ci_prev = L.ci - 1;
                            let func_idx = L.frames[ci_prev].func;
                            let pfunc = L.frames[L.ci].func;
                            let newbase_src = L.frames[L.ci].base;
                            if !L.open_upvals.is_empty() {
                                lua_f_close(L, L.frames[ci_prev].base);
                            }
                            let newbase = func_idx + (newbase_src - pfunc);
                            L.base = newbase;
                            L.frames[ci_prev].base = newbase;
                            let mut aux = 0usize;
                            while pfunc + aux < L.top {
                                let v = L.reg_get(pfunc + aux);
                                L.reg_set(func_idx + aux, v);
                                aux += 1;
                            }
                            L.frames[ci_prev].top = func_idx + aux;
                            L.top = func_idx + aux;
                            L.frames[ci_prev].savedpc = 0;
                            L.frames[ci_prev].tailcalls += 1;
                            L.ci = ci_prev;
                            continue 'reentry;
                        }
                        Precall::C => {
                            base = L.base;
                        }
                    }
                }
                OpCode::OP_RETURN => {
                    let b = GETARG_B(i);
                    if b != 0 {
                        L.top = ra + (b as usize) - 1;
                    }
                    if !L.open_upvals.is_empty() {
                        lua_f_close(L, base);
                    }
                    L.frames[ci].savedpc = pc;
                    let n = lua_d_poscall(L, ra);
                    nexeccalls -= 1;
                    if nexeccalls == 0 {
                        return Ok(());
                    }
                    if n != 0 {
                        L.top = L.frames[L.ci].top;
                    }
                    continue 'reentry;
                }
                OpCode::OP_FORLOOP => {
                    let step = nvalue(&L.reg_get(ra + 2));
                    let idx = lua_conf::luai_numadd(nvalue(&L.reg_get(ra)), step);
                    let limit = nvalue(&L.reg_get(ra + 1));
                    let go = if lua_conf::luai_numlt(0.0, step) {
                        lua_conf::luai_numle(idx, limit)
                    } else {
                        lua_conf::luai_numle(limit, idx)
                    };
                    if go {
                        dojump(&mut pc, GETARG_sBx(i));
                        L.reg_set(ra, Value::Number(idx));
                        L.reg_set(ra + 3, Value::Number(idx));
                    }
                }
                OpCode::OP_FORPREP => {
                    L.frames[ci].savedpc = pc;
                    let init = L.reg_get(ra);
                    let plimit = L.reg_get(ra + 1);
                    let pstep = L.reg_get(ra + 2);
                    let initv = match lua_v_tonumber_opt(&init) {
                        Some(n) => n,
                        None => {
                            return Err(lua_g_runerror(
                                L,
                                &format!("{} initial value must be a number", lua_conf::lua_ql("for")),
                            ))
                        }
                    };
                    let limitv = match lua_v_tonumber_opt(&plimit) {
                        Some(n) => n,
                        None => {
                            return Err(lua_g_runerror(
                                L,
                                &format!("{} limit must be a number", lua_conf::lua_ql("for")),
                            ))
                        }
                    };
                    let stepv = match lua_v_tonumber_opt(&pstep) {
                        Some(n) => n,
                        None => {
                            return Err(lua_g_runerror(
                                L,
                                &format!("{} step must be a number", lua_conf::lua_ql("for")),
                            ))
                        }
                    };
                    L.reg_set(ra, Value::Number(initv));
                    L.reg_set(ra + 1, Value::Number(limitv));
                    L.reg_set(ra + 2, Value::Number(stepv));
                    L.reg_set(ra, Value::Number(lua_conf::luai_numsub(initv, stepv)));
                    dojump(&mut pc, GETARG_sBx(i));
                }
                OpCode::OP_TFORLOOP => {
                    let cb = ra + 3;
                    L.check_stack(4);
                    let v2 = L.reg_get(ra + 2);
                    let v1 = L.reg_get(ra + 1);
                    let v0 = L.reg_get(ra);
                    L.set_stack(cb + 2, v2);
                    L.set_stack(cb + 1, v1);
                    L.set_stack(cb, v0);
                    L.top = cb + 3;
                    L.frames[ci].savedpc = pc;
                    let c = GETARG_C(i);
                    lua_d_call(L, cb, c)?;
                    base = L.base;
                    L.top = L.frames[L.ci].top;
                    let cbv = L.reg_get(base + a + 3);
                    if !ttisnil(&cbv) {
                        L.reg_set(base + a + 2, cbv);
                        let jmp = proto.code[pc];
                        pc = (pc as i32 + GETARG_sBx(jmp) + 1) as usize;
                    } else {
                        pc += 1;
                    }
                }
                OpCode::OP_SETLIST => {
                    let mut n = GETARG_B(i);
                    let mut c = GETARG_C(i);
                    if n == 0 {
                        n = (L.top - ra) as i32 - 1;
                        L.top = L.frames[L.ci].top;
                    }
                    if c == 0 {
                        c = proto.code[pc] as i32;
                        pc += 1;
                    }
                    let h = match L.reg_get(ra) {
                        Value::Table(t) => t,
                        _ => return Err(lua_g_runerror(L, "internal error: bad SETLIST")),
                    };
                    let last = (c - 1) * LFIELDS_PER_FLUSH + n;
                    lua_h_resizearray(&h, last.max(0) as usize);
                    let mut l = last;
                    let mut n = n;
                    while n > 0 {
                        let v = L.reg_get(ra + n as usize);
                        if let Err(e) = lua_h_setnum(&h, l, v) {
                            return Err(lua_g_runerror(L, e));
                        }
                        l -= 1;
                        n -= 1;
                    }
                }
                OpCode::OP_CLOSE => {
                    lua_f_close(L, ra);
                }
                OpCode::OP_CLOSURE => {
                    let bx = GETARG_Bx(i) as usize;
                    let p = proto.p[bx].clone();
                    let nup = p.nups as usize;
                    let cur_env = cl.env.borrow().clone();
                    let mut newcl = Closure::new_lua(p.clone(), cur_env);
                    for j in 0..nup {
                        let inst = proto.code[pc];
                        pc += 1;
                        if GET_OPCODE(inst) == OpCode::OP_GETUPVAL {
                            let b = GETARG_B(inst) as usize;
                            newcl.upvals[j] = cl.upvals[b].clone();
                        } else {
                            let b = GETARG_B(inst) as usize;
                            newcl.upvals[j] = lua_f_findupval(L, base + b);
                        }
                    }
                    L.reg_set(ra, Value::Function(Rc::new(newcl)));
                    L.frames[ci].savedpc = pc;
                    base = L.base;
                }
                OpCode::OP_VARARG => {
                    let b = GETARG_B(i) - 1;
                    let func_idx = L.frames[L.ci].func;
                    let cbase = L.frames[L.ci].base;
                    let n = (cbase - func_idx) as i32 - proto.numparams as i32 - 1;
                    let mut b = b;
                    if b == LUA_MULTRET {
                        L.check_stack(n.max(0) as usize);
                        base = L.base;
                        b = n;
                        L.top = ra + (n.max(0) as usize);
                    }
                    for j in 0..b.max(0) {
                        if j < n {
                            let v = L.stack_get((cbase as i32 - n + j) as usize);
                            L.reg_set(ra + j as usize, v);
                        } else {
                            L.reg_set(ra + j as usize, Value::Nil);
                        }
                    }
                }
            }
            prev_idx = pc_idx;
            L.frames[L.ci].savedpc = pc;
        }
    }
}

/// Port of `luaV_equalval` for the C API (kept as a free function name).
pub fn equal_obj(L: &mut LuaState, o1: &Value, o2: &Value) -> LuaResult<bool> {
    equalobj(L, o1, o2)
}

