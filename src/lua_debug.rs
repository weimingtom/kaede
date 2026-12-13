//! `lua_debug.rs` -- port of `java/src/kurumi/LuaDebug.java`
//!
//! Debug interface, symbolic execution for error messages, and the error
//! raising helpers (`luaG_runerror`, `luaG_typeerror`, ...).

use std::cell::RefCell;
use std::rc::Rc;

use crate::lua::*;
use crate::lua_conf;
use crate::lua_do::{lua_d_call, LuaError};
use crate::lua_func::lua_f_getlocalname;
use crate::lua_object::*;
use crate::lua_opcodes::*;
use crate::lua_state::{CallInfo, LuaState};
use crate::lua_string::{lua_s_new, LuaStr};
use crate::lua_table::{lua_h_new, lua_h_setnum, Table};

/// Port of `LuaDebug.pcRel` (the pc stored in a call info points *after*
/// the instruction being executed).
pub fn pc_rel(L: &LuaState, ci: usize) -> Option<usize> {
    let p = L.func_of(ci).p.clone()?;
    let pc = L.frames[ci].savedpc;
    if pc == 0 || pc > p.code.len() {
        None
    } else {
        Some(pc - 1)
    }
}

pub fn getline(f: &Proto, pc: usize) -> i32 {
    if pc < f.lineinfo.len() {
        f.lineinfo[pc]
    } else {
        0
    }
}

pub fn resethookcount(L: &mut LuaState) {
    L.hookcount = L.basehookcount;
}

pub fn currentpc(L: &LuaState, ci: usize) -> Option<usize> {
    if !L.is_lua_ci(ci) {
        return None;
    }
    pc_rel(L, ci)
}

pub fn currentline(L: &LuaState, ci: usize) -> i32 {
    match currentpc(L, ci) {
        None => -1,
        Some(pc) => {
            let p = L.func_of(ci).p.clone().unwrap();
            getline(&p, pc)
        }
    }
}

/// Port of `lua_sethook`.
pub fn lua_sethook(L: &mut LuaState, func: Option<LuaHook>, mask: i32, count: i32) -> i32 {
    if func.is_none() || mask == 0 {
        L.hook = None;
        L.hookmask = 0;
    } else {
        L.hook = func;
        L.hookmask = mask as u8;
    }
    L.basehookcount = count;
    resethookcount(L);
    1
}

pub fn lua_gethookcount(L: &LuaState) -> i32 {
    L.basehookcount
}

pub fn lua_gethookmask(L: &LuaState) -> i32 {
    L.hookmask as i32
}

/// Port of `lua_getstack`: finds the `level`-th active function.
pub fn lua_getstack(L: &mut LuaState, level: i32, ar: &mut LuaDebug) -> i32 {
    let mut level = level;
    let mut ci = L.ci;
    while level > 0 && ci > 0 {
        level -= 1;
        if L.is_lua_ci(ci) {
            level -= L.frames[ci].tailcalls;
        }
        ci -= 1;
    }
    if level == 0 && ci > 0 {
        ar.i_ci = ci;
        1
    } else if level < 0 {
        ar.i_ci = 0;
        1
    } else {
        0
    }
}

fn getluaproto(L: &LuaState, ci: usize) -> Option<Rc<Proto>> {
    if L.is_lua_ci(ci) {
        L.func_of(ci).p.clone()
    } else {
        None
    }
}

fn findlocal(L: &LuaState, ci: usize, n: i32) -> Option<String> {
    if let Some(fp) = getluaproto(L, ci) {
        let pc = currentpc(L, ci).unwrap_or(0);
        if let Some(name) = lua_f_getlocalname(&fp, n, pc) {
            return Some(name.to_string_lossy().into_owned());
        }
    }
    let limit = if ci == L.ci {
        L.top
    } else {
        L.frames[ci + 1].func
    };
    if limit >= L.frames[ci].base + n as usize && n > 0 {
        Some("(*temporary)".to_string())
    } else {
        None
    }
}

/// Port of `lua_getlocal`; pushes the local value if found.
pub fn lua_getlocal(L: &mut LuaState, ar: &LuaDebug, n: i32) -> Option<String> {
    let ci = ar.i_ci;
    if ci >= L.frames.len() {
        return None;
    }
    let name = findlocal(L, ci, n);
    if name.is_some() {
        let idx = L.frames[ci].base + (n as usize) - 1;
        let v = L.reg_get(idx);
        L.push(v);
    }
    name
}

/// Port of `lua_setlocal`.
pub fn lua_setlocal(L: &mut LuaState, ar: &LuaDebug, n: i32) -> Option<String> {
    let ci = ar.i_ci;
    if ci >= L.frames.len() {
        return None;
    }
    let name = findlocal(L, ci, n);
    if name.is_some() {
        let idx = L.frames[ci].base + (n as usize) - 1;
        let v = L.stack_get(L.top - 1);
        L.reg_set(idx, v);
    }
    L.top -= 1;
    name
}

fn funcinfo(ar: &mut LuaDebug, cl: &Closure) {
    if cl.is_c {
        ar.source = Some("=[C]".to_string());
        ar.linedefined = -1;
        ar.lastlinedefined = -1;
        ar.what = Some("C".to_string());
    } else {
        let p = cl.p.as_ref().unwrap();
        let src = p
            .source
            .clone()
            .map(|s| s.bytes.clone())
            .unwrap_or_default();
        ar.source = Some(String::from_utf8_lossy(&src).into_owned());
        ar.linedefined = p.linedefined;
        ar.lastlinedefined = p.lastlinedefined;
        ar.what = Some(if ar.linedefined == 0 { "main" } else { "Lua" }.to_string());
        ar.short_src = lua_o_chunkid(&src);
    }
    if cl.is_c {
        ar.short_src = "[C]".to_string();
    }
}

fn info_tailcall(ar: &mut LuaDebug) {
    ar.name = Some(String::new());
    ar.namewhat = Some(String::new());
    ar.what = Some("tail".to_string());
    ar.lastlinedefined = -1;
    ar.linedefined = -1;
    ar.currentline = -1;
    ar.source = Some("=(tail call)".to_string());
    ar.short_src = lua_o_chunkid(b"=(tail call)");
    ar.nups = 0;
}

fn collectvalidlines(L: &mut LuaState, f: Option<&Rc<Closure>>) {
    match f {
        None => L.push_nil(),
        Some(f) if f.is_c => L.push_nil(),
        Some(f) => {
            let p = f.p.clone().unwrap();
            let t = lua_h_new(0, 0);
            for &line in p.lineinfo.iter() {
                let _ = lua_h_setnum(&t, line, Value::Boolean(true));
            }
            L.push(Value::Table(t));
        }
    }
}

fn auxgetinfo(
    L: &mut LuaState,
    what: &str,
    ar: &mut LuaDebug,
    f: Option<&Rc<Closure>>,
    ci: Option<usize>,
) -> i32 {
    let mut status = 1;
    let f = match f {
        None => {
            info_tailcall(ar);
            return status;
        }
        Some(f) => f,
    };
    for ch in what.chars() {
        match ch {
            'S' => funcinfo(ar, f),
            'l' => ar.currentline = if let Some(ci) = ci { currentline(L, ci) } else { -1 },
            'u' => ar.nups = f.nupvalues() as i32,
            'n' => {
                if let Some(ci) = ci {
                    let (name, what) = getfuncname(L, ci);
                    ar.name = name;
                    ar.namewhat = Some(what.unwrap_or_default().to_string());
                    if ar.name.is_none() {
                        ar.namewhat = Some(String::new());
                    }
                } else {
                    ar.name = None;
                    ar.namewhat = Some(String::new());
                }
            }
            'L' | 'f' => {}
            _ => status = 0,
        }
    }
    status
}

/// Port of `lua_getinfo`.
pub fn lua_getinfo(L: &mut LuaState, what: &str, ar: &mut LuaDebug) -> i32 {
    let mut what = what.to_string();
    let mut f: Option<Rc<Closure>> = None;
    let mut ci: Option<usize> = None;
    if what.starts_with('>') {
        let idx = L.top - 1;
        let funcval = L.stack_get(idx);
        lua_conf::luai_apicheck(L, ttisfunction(&funcval));
        f = Some(clvalue(&funcval));
        what = what[1..].to_string();
        L.top -= 1;
    } else if ar.i_ci != 0 {
        ci = Some(ar.i_ci);
        f = Some(L.func_of(ar.i_ci));
    }
    let status = auxgetinfo(L, &what, ar, f.as_ref(), ci);
    if what.contains('f') {
        match &f {
            None => L.push_nil(),
            Some(f) => L.push(Value::Function(f.clone())),
        }
    }
    if what.contains('L') {
        collectvalidlines(L, f.as_ref());
    }
    status
}

// ** {======================================================
// ** Symbolic Execution and code checker
// ** =======================================================

fn checkreg(pt: &Proto, reg: i32) -> bool {
    reg < pt.maxstacksize as i32
}

fn precheck(pt: &Proto) -> bool {
    if pt.maxstacksize as i32 > crate::lua_limits::MAXSTACK {
        return false;
    }
    if pt.numparams as i32 + (pt.is_vararg & VARARG_HASARG) as i32 > pt.maxstacksize as i32 {
        return false;
    }
    if (pt.is_vararg & VARARG_NEEDSARG) != 0 && (pt.is_vararg & VARARG_HASARG) == 0 {
        return false;
    }
    if pt.sizeupvalues() > pt.nups as usize {
        return false;
    }
    if pt.sizelineinfo() != 0 && pt.sizelineinfo() != pt.sizecode() {
        return false;
    }
    if !(pt.sizecode() > 0 && GET_OPCODE(pt.code[pt.sizecode() - 1]) == OpCode::OP_RETURN) {
        return false;
    }
    true
}

fn checkopenop(pt: &Proto, pc: usize) -> bool {
    if pc + 1 >= pt.code.len() {
        return false;
    }
    lua_g_checkopenop(pt.code[pc + 1])
}

pub fn lua_g_checkopenop(i: u32) -> bool {
    match GET_OPCODE(i) {
        OpCode::OP_CALL | OpCode::OP_TAILCALL | OpCode::OP_RETURN | OpCode::OP_SETLIST => {
            GETARG_B(i) == 0
        }
        _ => false,
    }
}

fn check_arg_mode(pt: &Proto, r: i32, mode: OpArgMask) -> bool {
    match mode {
        OpArgMask::OpArgN => r == 0,
        OpArgMask::OpArgU => true,
        OpArgMask::OpArgR => checkreg(pt, r),
        OpArgMask::OpArgK => {
            if ISK(r) != 0 {
                INDEXK(r) < pt.sizek() as i32
            } else {
                r < pt.maxstacksize as i32
            }
        }
    }
}

/// Port of `symbexec`: follows the code backwards from `lastpc` looking for
/// the instruction that set register `reg`.
fn symbexec(pt: &Proto, lastpc: usize, reg: i32) -> u32 {
    let mut pc = 0usize;
    let mut last = pt.sizecode() - 1;
    if !precheck(pt) {
        return 0;
    }
    while pc < lastpc {
        let i = pt.code[pc];
        let op = GET_OPCODE(i);
        let a = GETARG_A(i);
        let mut b = 0i32;
        let mut c = 0i32;
        if (op as usize) >= NUM_OPCODES {
            return 0;
        }
        if !checkreg(pt, a) {
            return 0;
        }
        match get_op_mode(op) {
            OpMode::iABC => {
                b = GETARG_B(i);
                c = GETARG_C(i);
                if !check_arg_mode(pt, b, get_b_mode(op)) {
                    return 0;
                }
                if !check_arg_mode(pt, c, get_c_mode(op)) {
                    return 0;
                }
            }
            OpMode::iABx => {
                b = GETARG_Bx(i);
                if get_b_mode(op) == OpArgMask::OpArgK && (b as usize) >= pt.sizek() {
                    return 0;
                }
            }
            OpMode::iAsBx => {
                b = GETARG_sBx(i);
                if get_b_mode(op) == OpArgMask::OpArgR {
                    let dest = pc as i32 + 1 + b;
                    if dest < 0 || dest >= pt.sizecode() as i32 {
                        return 0;
                    }
                    if dest > 0 {
                        let mut j = 0usize;
                        while j < dest as usize {
                            let d = pt.code[dest as usize - 1 - j];
                            if !(GET_OPCODE(d) == OpCode::OP_SETLIST && GETARG_C(d) == 0) {
                                break;
                            }
                            j += 1;
                        }
                        if (j & 1) != 0 {
                            return 0;
                        }
                    }
                }
            }
        }
        if test_a_mode(op) && a == reg {
            last = pc;
        }
        if test_t_mode(op) {
            if pc + 2 >= pt.sizecode() {
                return 0;
            }
            if GET_OPCODE(pt.code[pc + 1]) != OpCode::OP_JMP {
                return 0;
            }
        }
        match op {
            OpCode::OP_LOADBOOL => {
                if c == 1 {
                    if pc + 2 >= pt.sizecode() {
                        return 0;
                    }
                    if !(GET_OPCODE(pt.code[pc + 1]) != OpCode::OP_SETLIST
                        || GETARG_C(pt.code[pc + 1]) != 0)
                    {
                        return 0;
                    }
                }
            }
            OpCode::OP_LOADNIL => {
                if a <= reg && reg <= b {
                    last = pc;
                }
            }
            OpCode::OP_GETUPVAL | OpCode::OP_SETUPVAL => {
                if b < 0 || b as usize >= pt.nups as usize {
                    return 0;
                }
            }
            OpCode::OP_GETGLOBAL | OpCode::OP_SETGLOBAL => {
                if !ttisstring(&pt.k[b as usize]) {
                    return 0;
                }
            }
            OpCode::OP_SELF => {
                checkreg(pt, a + 1);
                if reg == a + 1 {
                    last = pc;
                }
            }
            OpCode::OP_CONCAT => {
                if b >= c {
                    return 0; // at least two operands
                }
            }
            OpCode::OP_TFORLOOP => {
                if c < 1 {
                    return 0;
                }
                if !checkreg(pt, a + 2 + c) {
                    return 0;
                }
                if reg >= a + 2 {
                    last = pc;
                }
            }
            OpCode::OP_FORLOOP | OpCode::OP_FORPREP => {
                if !checkreg(pt, a + 3) {
                    return 0;
                }
                let dest = pc as i32 + 1 + b;
                if reg != NO_REG && (pc as i32) < dest && dest <= lastpc as i32 {
                    pc = (pc as i32 + b) as usize;
                }
            }
            OpCode::OP_JMP => {
                let dest = pc as i32 + 1 + b;
                if reg != NO_REG && (pc as i32) < dest && dest <= lastpc as i32 {
                    pc = (pc as i32 + b) as usize;
                }
            }
            OpCode::OP_CALL | OpCode::OP_TAILCALL => {
                if b != 0 && !checkreg(pt, a + b - 1) {
                    return 0;
                }
                c -= 1;
                if c == LUA_MULTRET {
                    if !checkopenop(pt, pc) {
                        return 0;
                    }
                } else if c != 0 && !checkreg(pt, a + c - 1) {
                    return 0;
                }
                if reg >= a {
                    last = pc;
                }
            }
            OpCode::OP_RETURN => {
                b -= 1;
                if b > 0 && !checkreg(pt, a + b - 1) {
                    return 0;
                }
            }
            OpCode::OP_SETLIST => {
                if b > 0 && !checkreg(pt, a + b) {
                    return 0;
                }
                if c == 0 {
                    pc += 1;
                    if pc + 1 >= pt.sizecode() {
                        return 0;
                    }
                }
            }
            OpCode::OP_CLOSURE => {
                if b < 0 || b as usize >= pt.sizep() {
                    return 0;
                }
                let nup = pt.p[b as usize].nups as usize;
                if pc + nup >= pt.sizecode() {
                    return 0;
                }
                for j in 1..=nup {
                    let op1 = GET_OPCODE(pt.code[pc + j]);
                    if !(op1 == OpCode::OP_GETUPVAL || op1 == OpCode::OP_MOVE) {
                        return 0;
                    }
                }
                if reg != NO_REG {
                    pc += nup;
                }
            }
            OpCode::OP_VARARG => {
                if !((pt.is_vararg & VARARG_ISVARARG) != 0 && (pt.is_vararg & VARARG_NEEDSARG) == 0)
                {
                    return 0;
                }
                b -= 1;
                if b == LUA_MULTRET {
                    if !checkopenop(pt, pc) {
                        return 0;
                    }
                }
                if !checkreg(pt, a + b - 1) {
                    return 0;
                }
            }
            _ => {}
        }
        pc += 1;
    }
    pt.code[last]
}

// ** }======================================================

fn kname(p: &Proto, c: i32) -> String {
    if ISK(c) != 0 {
        let idx = INDEXK(c) as usize;
        if idx < p.k.len() && ttisstring(&p.k[idx]) {
            return svalue(&p.k[idx]).to_string_lossy().into_owned();
        }
    }
    "?".to_string()
}

fn getobjname(L: &LuaState, ci: usize, stackpos: i32) -> Option<(String, &'static str)> {
    if !L.is_lua_ci(ci) {
        return None;
    }
    let p = L.func_of(ci).p.clone().unwrap();
    let pc = currentpc(L, ci)?;
    if let Some(name) = lua_f_getlocalname(&p, stackpos + 1, pc) {
        return Some((name.to_string_lossy().into_owned(), "local"));
    }
    let i = symbexec(&p, pc, stackpos);
    match GET_OPCODE(i) {

        OpCode::OP_GETGLOBAL => {
            let g = GETARG_Bx(i) as usize;
            if g < p.k.len() {
                Some((svalue(&p.k[g]).to_string_lossy().into_owned(), "global"))
            } else {
                None
            }
        }
        OpCode::OP_MOVE => {
            let a = GETARG_A(i);
            let b = GETARG_B(i);
            if b < a {
                getobjname(L, ci, b)
            } else {
                None
            }
        }
        OpCode::OP_GETTABLE => Some((kname(&p, GETARG_C(i)), "field")),
        OpCode::OP_GETUPVAL => {
            let u = GETARG_B(i) as usize;
            let name = if u < p.upvalues.len() {
                p.upvalues[u].to_string_lossy().into_owned()
            } else {
                "?".to_string()
            };
            Some((name, "upvalue"))
        }
        OpCode::OP_SELF => Some((kname(&p, GETARG_C(i)), "method")),
        _ => None,
    }
}

fn getfuncname(L: &LuaState, ci: usize) -> (Option<String>, Option<&'static str>) {
    if (L.is_lua_ci(ci) && L.frames[ci].tailcalls > 0) || ci == 0 || !L.is_lua_ci(ci - 1) {
        return (None, None);
    }
    let caller = ci - 1;
    let p = match L.func_of(caller).p.clone() {
        Some(p) => p,
        None => return (None, None),
    };
    let pc = match currentpc(L, caller) {
        Some(pc) => pc,
        None => return (None, None),
    };
    if pc >= p.code.len() {
        return (None, None);
    }
    let i = p.code[pc];
    if GET_OPCODE(i) == OpCode::OP_CALL
        || GET_OPCODE(i) == OpCode::OP_TAILCALL
        || GET_OPCODE(i) == OpCode::OP_TFORLOOP
    {
        match getobjname(L, caller, GETARG_A(i)) {
            Some((n, w)) => (Some(n), Some(w)),
            None => (None, None),
        }
    } else {
        (None, None)
    }
}

fn isinstack(L: &LuaState, ci: usize, o: &Value) -> bool {
    let base = L.frames[ci].base;
    let top = L.frames[ci].top;
    for i in base..top {
        if let (Some(a), Some(b)) = (gc_id(&L.stack_get(i)), gc_id(o)) {
            if a == b && ttype(&L.stack_get(i)) == ttype(o) {
                return true;
            }
        }
    }
    false
}

/// Stack position of the value `o` relative to `base`, if it is on the stack.
fn stackpos_of(L: &LuaState, ci: usize, o: &Value) -> Option<i32> {
    let base = L.frames[ci].base;
    let top = L.frames[ci].top;
    for i in base..top {
        let v = L.stack_get(i);
        let same = match (gc_id(&v), gc_id(o)) {
            (Some(a), Some(b)) => a == b,
            (None, None) => v.is_nil() == o.is_nil(),
            _ => false,
        };
        if same && ttype(&v) == ttype(o) {
            return Some((i - base) as i32);
        }
    }
    None
}

/// Port of `luaG_typeerror`.  `pos` is the stack position (relative to the
/// current base) of the value when known, which lets error messages name the
/// variable even for numbers/booleans.
pub fn lua_g_typeerror_at(
    L: &mut LuaState,
    o: &Value,
    op: &str,
    pos: Option<i32>,
) -> LuaError {
    let t = crate::lua_tm::lua_t_typenames(ttype(o)).to_string();
    let ci = L.ci;
    let mut kind: Option<(String, &'static str)> = None;
    match pos {
        Some(p) => kind = getobjname(L, ci, p),
        None => {
            // only collectable values have a reliable identity on the stack
            if gc_id(o).is_some() {
                if let Some(p) = stackpos_of(L, ci, o) {
                    kind = getobjname(L, ci, p);
                }
            }
        }
    }
    if let Some((name, what)) = kind {
        lua_g_runerror(
            L,
            &format!("attempt to {} {} '{}' (a {} value)", op, what, name, t),
        )
    } else {
        lua_g_runerror(L, &format!("attempt to {} a {} value", op, t))
    }
}

/// Port of `luaG_typeerror` without a known stack position.
pub fn lua_g_typeerror(L: &mut LuaState, o: &Value, op: &str) -> LuaError {
    lua_g_typeerror_at(L, o, op, None)
}

/// Port of `luaG_concaterror`.
pub fn lua_g_concaterror(L: &mut LuaState, p1: &Value, p2: &Value) -> LuaError {
    lua_g_concaterror_at(L, p1, p2, None, None)
}

/// Port of `luaG_concaterror` with stack positions.
pub fn lua_g_concaterror_at(
    L: &mut LuaState,
    p1: &Value,
    p2: &Value,
    pos1: Option<i32>,
    pos2: Option<i32>,
) -> LuaError {
    let (p, pos) = if ttisstring(p1) || ttisnumber(p1) {
        (p2, pos2)
    } else {
        (p1, pos1)
    };
    lua_g_typeerror_at(L, p, "concatenate", pos)
}

/// Port of `luaG_aritherror`.
pub fn lua_g_aritherror(L: &mut LuaState, p1: &Value, p2: &Value) -> LuaError {
    lua_g_aritherror_at(L, p1, p2, None, None)
}

/// Port of `luaG_aritherror` with stack positions.
pub fn lua_g_aritherror_at(
    L: &mut LuaState,
    p1: &Value,
    p2: &Value,
    pos1: Option<i32>,
    pos2: Option<i32>,
) -> LuaError {
    if crate::lua_vm::lua_v_tonumber_opt(p1).is_none() {
        lua_g_typeerror_at(L, p1, "perform arithmetic on", pos1) // first operand is wrong
    } else {
        lua_g_typeerror_at(L, p2, "perform arithmetic on", pos2)
    }
}

/// Port of `luaG_ordererror`.
pub fn lua_g_ordererror(L: &mut LuaState, p1: &Value, p2: &Value) -> LuaError {
    let t1 = crate::lua_tm::lua_t_typenames(ttype(p1));
    let t2 = crate::lua_tm::lua_t_typenames(ttype(p2));
    if t1.as_bytes().get(2) == t2.as_bytes().get(2) {
        lua_g_runerror(L, &format!("attempt to compare two {} values", t1))
    } else {
        lua_g_runerror(L, &format!("attempt to compare {} with {}", t1, t2))
    }
}

fn addinfo(L: &mut LuaState, msg: &str) -> String {
    let ci = L.ci;
    if L.is_lua_ci(ci) {
        if let Some(p) = getluaproto(L, ci) {
            let line = currentline(L, ci);
            let src = p.source.clone().map(|s| s.bytes.clone()).unwrap_or_default();
            return format!("{}:{}: {}", lua_o_chunkid(&src), line, msg);
        }
    }
    msg.to_string()
}

/// Port of `luaG_errormsg`: applies the current error handler (if any) and
/// produces the error object.
pub fn lua_g_errormsg(L: &mut LuaState, msg: Value) -> LuaError {
    if L.errfunc != 0 {
        let errfunc = L.stack_get(L.errfunc);
        if !ttisfunction(&errfunc) {
            return LuaError::new(LUA_ERRERR, Value::Str(lua_s_new("error in error handling")));
        }
        let top = L.top;
        L.check_stack(3);
        L.set_stack(top, errfunc);
        L.set_stack(top + 1, msg);
        L.top = top + 2;
        match lua_d_call(L, top, 1) {
            Ok(()) => {
                let res = L.stack_get(top);
                L.top = top;
                return LuaError::new(LUA_ERRRUN, res);
            }
            Err(e) => return e,
        }
    }
    LuaError::new(LUA_ERRRUN, msg)
}

/// Port of `luaG_runerror`.
pub fn lua_g_runerror(L: &mut LuaState, msg: &str) -> LuaError {
    let full = addinfo(L, msg);
    lua_g_errormsg(L, Value::Str(lua_s_new(&full)))
}

/// Port of `luaG_concaterror` helper used by `luaO_pushvfstring`.
pub fn chunkid(source: &Rc<LuaStr>) -> String {
    lua_o_chunkid(&source.bytes)
}

