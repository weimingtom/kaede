//! `lua_func.rs` -- port of `java/src/kurumi/LuaFunc.java`
//!
//! Auxiliary functions to manipulate prototypes and closures.

use std::cell::RefCell;
use std::rc::Rc;

use crate::lua::CFunction;
use crate::lua_object::*;
use crate::lua_state::LuaState;
use crate::lua_string::LuaStr;
use crate::lua_table::Table;

/// Port of `luaF_newCclosure`.
pub fn lua_f_new_cclosure(
    f: Option<&CFunction>,
    nelems: usize,
    env: Option<Rc<RefCell<Table>>>,
) -> Rc<Closure> {
    let mut c = Closure::new_c(
        f.copied()
            .unwrap_or_else(|| unreachable!("C closure without function")),
        env,
    );
    c.upvalue = vec![Value::Nil; nelems];
    Rc::new(c)
}

/// Creates a C closure, allowing the function pointer to be set afterwards.
pub fn lua_f_new_cclosure_empty(nelems: usize, env: Option<Rc<RefCell<Table>>>) -> Rc<Closure> {
    let c = Closure {
        is_c: true,
        env: RefCell::new(env),
        c: None,
        upvalue: vec![Value::Nil; nelems],
        p: None,
        upvals: Vec::new(),
    };
    Rc::new(c)
}

/// Port of `luaF_newLclosure`.
pub fn lua_f_new_lclosure(p: Rc<Proto>, env: Option<Rc<RefCell<Table>>>) -> Rc<Closure> {
    Rc::new(Closure::new_lua(p, env))
}

/// Port of `luaF_newupval`.
pub fn lua_f_newupval() -> Rc<RefCell<Value>> {
    Rc::new(RefCell::new(Value::Nil))
}

/// Port of `luaF_findupval`: finds (or creates) the cell for stack slot
/// `level`.  While the variable is open the stack slot and the cell are kept
/// in sync by `LuaState::reg_set`.
pub fn lua_f_findupval(L: &mut LuaState, level: usize) -> Rc<RefCell<Value>> {
    if let Some(cell) = L.open_upvals.get(&level) {
        return cell.clone();
    }
    let cell = Rc::new(RefCell::new(L.reg_get(level)));
    L.open_upvals.insert(level, cell.clone());
    cell
}

/// Port of `luaF_close`: closes all upvalues at stack positions >= `level`.
pub fn lua_f_close(L: &mut LuaState, level: usize) {
    let keys: Vec<usize> = L
        .open_upvals
        .keys()
        .copied()
        .filter(|&k| k >= level)
        .collect();
    for k in keys {
        L.open_upvals.remove(&k);
    }
}

/// Port of `luaF_getlocalname`: looks for the n-th local variable at line
/// `pc` in function `f`.
pub fn lua_f_getlocalname(f: &Proto, local_number: i32, pc: usize) -> Option<Rc<LuaStr>> {
    let mut local_number = local_number;
    for i in 0..f.locvars.len() {
        if f.locvars[i].startpc > pc {
            break;
        }
        if pc < f.locvars[i].endpc {
            local_number -= 1;
            if local_number == 0 {
                return Some(f.locvars[i].varname.clone());
            }
        }
        let _ = i;
    }
    None
}
