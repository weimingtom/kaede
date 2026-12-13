//! `lua_code.rs` -- port of `java/src/kurumi/LuaCode.java`
//!
//! Code generator for Lua 5.1 (constant handling, jump lists, expression
//! discharging).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::lua::LUA_MULTRET;
use crate::lua_conf;
use crate::lua_limits::{cast_byte, MAXSTACK};
use crate::lua_object::{lua_o_chunkid_n, lua_o_fb2int, lua_o_int2fb, lua_o_rawequalobj, Proto, Value};
use crate::lua_opcodes::*;
use crate::lua_string::LuaStr;
use crate::lua_table::{key_of, Key, Table};

/// Marks the end of a patch list.
pub const NO_JUMP: i32 = -1;

/// grep "ORDER OPR" if you change these enums
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i32)]
pub enum BinOpr {
    Add = 0,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Concat,
    Ne,
    Eq,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    NoBinOpr,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i32)]
pub enum UnOpr {
    Minus = 0,
    Not,
    Len,
    NoUnOpr,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i32)]
pub enum ExpKind {
    VVoid = 0, /* no value */
    VNil,
    VTrue,
    VFalse,
    VK,        /* info = index of constant in `k' */
    VKNum,     /* nval = numerical value */
    VLocal,    /* info = local register */
    VUpval,    /* info = index of upvalue in `upvalues' */
    VGlobal,   /* info = index of table; aux = index of global name in `k' */
    VIndexed,  /* info = table register; aux = index register (or `k') */
    VJmp,      /* info = instruction pc */
    VRelocable,/* info = instruction pc */
    VNonReloc, /* info = result register */
    VCall,     /* info = instruction pc */
    VVararg,   /* info = instruction pc */
}

impl ExpKind {
    pub fn ord(self) -> i32 {
        self as i32
    }
}

/// Expression descriptor (port of `LuaParser.expdesc`).
#[derive(Clone, Copy)]
pub struct ExpDesc {
    pub k: ExpKind,
    pub info: i32,
    pub aux: i32,
    pub nval: f64,
    pub t: i32, /* patch list of `exit when true' */
    pub f: i32, /* patch list of `exit when false' */
}

impl ExpDesc {
    pub fn new() -> ExpDesc {
        ExpDesc {
            k: ExpKind::VVoid,
            info: 0,
            aux: 0,
            nval: 0.0,
            t: NO_JUMP,
            f: NO_JUMP,
        }
    }

    pub fn copy_from(&mut self, e: &ExpDesc) {
        self.k = e.k;
        self.info = e.info;
        self.aux = e.aux;
        self.nval = e.nval;
        self.t = e.t;
        self.f = e.f;
    }
}

#[derive(Clone, Copy, Default)]
pub struct UpvalDesc {
    pub k: u8,
    pub info: u8,
}

/// State needed to generate code for a given function (port of `FuncState`).
pub struct FuncState {
    pub f: Proto,               /* current function header */
    pub h: Rc<RefCell<Table>>,  /* table to find (and reuse) elements in `k' */
    pub kmap: HashMap<Key, i32>,
    pub pc: i32,                /* next position to code */
    pub lasttarget: i32,        /* `pc' of last `jump target' */
    pub jpc: i32,               /* list of pending jumps to `pc' */
    pub freereg: i32,           /* first free register */
    pub nk: i32,                /* number of elements in `k' */
    pub np: i32,                /* number of elements in `p' */
    pub nlocvars: i32,          /* number of elements in `locvars' */
    pub nactvar: i32,           /* number of active local variables */
    pub upvalues: Vec<UpvalDesc>,
    pub actvar: Vec<i32>,
    pub source: Option<Rc<LuaStr>>,
    pub lastline: i32,
    pub bl: i32, /* index of the current block, -1 if none */
}

impl FuncState {
    pub fn new(source: Option<Rc<LuaStr>>, lastline: i32) -> FuncState {
        let mut f = Proto::new();
        f.source = source.clone();
        f.maxstacksize = 2; // registers 0/1 are always valid
        FuncState {
            f,
            h: Rc::new(RefCell::new(Table::new(0, 0))),
            kmap: HashMap::new(),
            pc: 0,
            lasttarget: -1,
            jpc: NO_JUMP,
            freereg: 0,
            nk: 0,
            np: 0,
            nlocvars: 0,
            nactvar: 0,
            upvalues: vec![UpvalDesc::default(); lua_conf::LUAI_MAXUPVALUES as usize],
            actvar: vec![0; lua_conf::LUAI_MAXVARS as usize],
            source,
            lastline,
            bl: -1,
        }
    }
}

pub fn fs_error(fs: &FuncState, msg: &str) -> String {
    let src = fs
        .source
        .as_ref()
        .map(|s| lua_o_chunkid_n(&s.bytes, 80))
        .unwrap_or_default();
    format!("{}:{}: {}", src, fs.lastline, msg)
}

pub fn hasjumps(e: &ExpDesc) -> bool {
    e.t != e.f
}

fn isnumeral(e: &ExpDesc) -> bool {
    e.k == ExpKind::VKNum && e.t == NO_JUMP && e.f == NO_JUMP
}

fn getcode(e: &ExpDesc) -> i32 {
    e.info
}

/// Port of `luaK_nil`.
pub fn lua_k_nil(fs: &mut FuncState, from: i32, n: i32, line: i32) -> Result<(), String> {
    if fs.pc > fs.lasttarget {
        // no jumps to current position?
        if fs.pc == 0 {
            // function start?
            if from >= fs.nactvar {
                return Ok(()); // positions are already clean
            }
        } else {
            let previous = (fs.pc - 1) as usize;
            let inst = fs.f.code[previous];
            if get_opcode(inst) == OpCode::OP_LOADNIL {
                let pfrom = getarg_a(inst);
                let pto = getarg_b(inst);
                if pfrom <= from && from <= pto + 1 {
                    // can connect both?
                    if from + n - 1 > pto {
                        let mut ii = inst;
                        setarg_b(&mut ii, from + n - 1);
                        fs.f.code[previous] = ii;
                    }
                    return Ok(());
                }
            }
        }
    }
    lua_k_code_abc(fs, line, OpCode::OP_LOADNIL, from, from + n - 1, 0)?; // else no optimization
    Ok(())
}

/// Port of `luaK_jump`.
pub fn lua_k_jump(fs: &mut FuncState, line: i32) -> Result<i32, String> {
    let jpc = fs.jpc; // save list of jumps to here
    fs.jpc = NO_JUMP;
    let mut j = lua_k_code_asbx(fs, line, OpCode::OP_JMP, 0, NO_JUMP)?;
    lua_k_concat(fs, &mut j, jpc)?; // keep them on hold
    Ok(j)
}

/// Port of `luaK_ret`.
pub fn lua_k_ret(fs: &mut FuncState, first: i32, nret: i32, line: i32) -> Result<(), String> {
    lua_k_code_abc(fs, line, OpCode::OP_RETURN, first, nret + 1, 0)?;
    Ok(())
}

fn condjump(fs: &mut FuncState, line: i32, op: OpCode, a: i32, b: i32, c: i32) -> Result<i32, String> {
    lua_k_code_abc(fs, line, op, a, b, c)?;
    lua_k_jump(fs, line)
}

fn fixjump(fs: &mut FuncState, pc: i32, dest: i32) -> Result<(), String> {
    let offset = dest - (pc + 1);
    lua_assert!(dest != NO_JUMP);
    if offset.abs() > MAXARG_sBx {
        return Err(fs_error(fs, "control structure too long"));
    }
    let mut inst = fs.f.code[pc as usize];
    setarg_sbx(&mut inst, offset);
    fs.f.code[pc as usize] = inst;
    Ok(())
}

/// Port of `luaK_getlabel`.
pub fn lua_k_getlabel(fs: &mut FuncState) -> i32 {
    fs.lasttarget = fs.pc;
    fs.pc
}

fn getjump(fs: &FuncState, pc: i32) -> i32 {
    let offset = getarg_sbx(fs.f.code[pc as usize]);
    if offset == NO_JUMP {
        NO_JUMP // end of list
    } else {
        (pc + 1) + offset // turn offset into absolute position
    }
}

fn getjumpcontrol(fs: &FuncState, pc: i32) -> i32 {
    if pc >= 1 && test_t_mode(get_opcode(fs.f.code[(pc - 1) as usize])) {
        pc - 1
    } else {
        pc
    }
}

fn need_value(fs: &FuncState, mut list: i32) -> bool {
    while list != NO_JUMP {
        let i = getjumpcontrol(fs, list);
        if get_opcode(fs.f.code[i as usize]) != OpCode::OP_TESTSET {
            return true;
        }
        list = getjump(fs, list);
    }
    false
}

fn patchtestreg(fs: &mut FuncState, node: i32, reg: i32) -> bool {
    let i = getjumpcontrol(fs, node);
    let inst = fs.f.code[i as usize];
    if get_opcode(inst) != OpCode::OP_TESTSET {
        return false; // cannot patch other instructions
    }
    if reg != NO_REG && reg != getarg_b(inst) {
        let mut ii = inst;
        setarg_a(&mut ii, reg);
        fs.f.code[i as usize] = ii;
    } else {
        // no register to put value or register already has the value
        let b = getarg_b(inst);
        let c = getarg_c(inst);
        fs.f.code[i as usize] = create_abc(OpCode::OP_TEST, b, 0, c);
    }
    true
}

fn removevalues(fs: &mut FuncState, mut list: i32) {
    while list != NO_JUMP {
        patchtestreg(fs, list, NO_REG);
        list = getjump(fs, list);
    }
}

fn patchlistaux(
    fs: &mut FuncState,
    mut list: i32,
    vtarget: i32,
    reg: i32,
    dtarget: i32,
) -> Result<(), String> {
    while list != NO_JUMP {
        let next = getjump(fs, list);
        if patchtestreg(fs, list, reg) {
            fixjump(fs, list, vtarget)?;
        } else {
            fixjump(fs, list, dtarget)?; // jump to default target
        }
        list = next;
    }
    Ok(())
}

fn dischargejpc(fs: &mut FuncState) -> Result<(), String> {
    let jpc = fs.jpc;
    let pc = fs.pc;
    patchlistaux(fs, jpc, pc, NO_REG, pc)?;
    fs.jpc = NO_JUMP;
    Ok(())
}

/// Port of `luaK_patchlist`.
pub fn lua_k_patchlist(fs: &mut FuncState, list: i32, target: i32) -> Result<(), String> {
    if target == fs.pc {
        lua_k_patchtohere(fs, list)
    } else {
        lua_assert!(target < fs.pc);
        patchlistaux(fs, list, target, NO_REG, target)
    }
}

/// Port of `luaK_patchtohere`.
pub fn lua_k_patchtohere(fs: &mut FuncState, list: i32) -> Result<(), String> {
    lua_k_getlabel(fs);
    let mut jpc = fs.jpc;
    lua_k_concat(fs, &mut jpc, list)?;
    fs.jpc = jpc;
    Ok(())
}

/// Port of `luaK_concat`.
pub fn lua_k_concat(fs: &mut FuncState, l1: &mut i32, l2: i32) -> Result<(), String> {
    if l2 == NO_JUMP {
        return Ok(());
    }
    if *l1 == NO_JUMP {
        *l1 = l2;
    } else {
        let mut list = *l1;
        let mut next = getjump(fs, list);
        while next != NO_JUMP {
            list = next;
            next = getjump(fs, list);
        }
        fixjump(fs, list, l2)?;
    }
    Ok(())
}

/// Port of `luaK_checkstack`.
pub fn lua_k_checkstack(fs: &mut FuncState, n: i32) -> Result<(), String> {
    let newstack = fs.freereg + n;
    if newstack > fs.f.maxstacksize as i32 {
        if newstack >= MAXSTACK {
            return Err(fs_error(fs, "function or expression too complex"));
        }
        fs.f.maxstacksize = cast_byte(newstack);
    }
    Ok(())
}

/// Port of `luaK_reserveregs`.
pub fn lua_k_reserveregs(fs: &mut FuncState, n: i32) -> Result<(), String> {
    lua_k_checkstack(fs, n)?;
    fs.freereg += n;
    Ok(())
}

fn freereg(fs: &mut FuncState, reg: i32) {
    if ISK(reg) == 0 && reg >= fs.nactvar {
        fs.freereg -= 1;
        lua_assert!(reg == fs.freereg);
    }
}

fn freeexp(fs: &mut FuncState, e: &ExpDesc) {
    if e.k == ExpKind::VNonReloc {
        freereg(fs, e.info);
    }
}

fn addk(fs: &mut FuncState, k: &Value, v: Value) -> i32 {
    if let Some(key) = key_of(k) {
        if let Some(&idx) = fs.kmap.get(&key) {
            return idx;
        }
        let idx = fs.nk;
        fs.kmap.insert(key, idx);
        fs.f.k.push(v);
        fs.nk += 1;
        return idx;
    }
    // nil constants are keyed by the anchor table, which always maps
    let idx = fs.nk;
    fs.f.k.push(v);
    fs.nk += 1;
    idx
}

/// Port of `luaK_stringK`.
pub fn lua_k_string_k(fs: &mut FuncState, s: &Rc<LuaStr>) -> i32 {
    let v = Value::Str(s.clone());
    let key = v.clone();
    addk(fs, &key, v)
}

/// Port of `luaK_numberK`.
pub fn lua_k_number_k(fs: &mut FuncState, r: f64) -> i32 {
    let v = Value::Number(r);
    let key = v.clone();
    addk(fs, &key, v)
}

fn bool_k(fs: &mut FuncState, b: bool) -> i32 {
    let v = Value::Boolean(b);
    let key = v.clone();
    addk(fs, &key, v)
}

fn nil_k(fs: &mut FuncState) -> i32 {
    let k = Value::Table(fs.h.clone());
    let v = Value::Nil;
    addk(fs, &k, v)
}

/// Port of `luaK_setreturns`.
pub fn lua_k_setreturns(fs: &mut FuncState, e: &mut ExpDesc, nresults: i32) {
    if e.k == ExpKind::VCall {
        setarg_c_at(fs, e.info as usize, nresults + 1);
    } else if e.k == ExpKind::VVararg {
        setarg_b_at(fs, e.info as usize, nresults + 1);
        setarg_a_at(fs, e.info as usize, fs.freereg);
        let _ = lua_k_reserveregs(fs, 1);
    }
}

/// Port of `luaK_setmultret`.
pub fn lua_k_setmultret(fs: &mut FuncState, e: &mut ExpDesc) {
    lua_k_setreturns(fs, e, LUA_MULTRET);
}

fn setarg_a_at(fs: &mut FuncState, pc: usize, a: i32) {
    let mut i = fs.f.code[pc];
    setarg_a(&mut i, a);
    fs.f.code[pc] = i;
}
fn setarg_b_at(fs: &mut FuncState, pc: usize, b: i32) {
    let mut i = fs.f.code[pc];
    setarg_b(&mut i, b);
    fs.f.code[pc] = i;
}
fn setarg_c_at(fs: &mut FuncState, pc: usize, c: i32) {
    let mut i = fs.f.code[pc];
    setarg_c(&mut i, c);
    fs.f.code[pc] = i;
}

/// Port of `luaK_setoneret`.
pub fn lua_k_setoneret(fs: &mut FuncState, e: &mut ExpDesc) {
    if e.k == ExpKind::VCall {
        e.k = ExpKind::VNonReloc;
        e.info = getarg_a(fs.f.code[e.info as usize]);
    } else if e.k == ExpKind::VVararg {
        setarg_b_at(fs, e.info as usize, 2);
        e.k = ExpKind::VRelocable;
    }
}

/// Port of `luaK_dischargevars`.
pub fn lua_k_dischargevars(fs: &mut FuncState, e: &mut ExpDesc) -> Result<(), String> {
    match e.k {
        ExpKind::VLocal => {
            e.k = ExpKind::VNonReloc;
        }
        ExpKind::VUpval => {
            e.info = lua_k_code_abc(fs, fs.lastline, OpCode::OP_GETUPVAL, 0, e.info, 0)?;
            e.k = ExpKind::VRelocable;
        }
        ExpKind::VGlobal => {
            e.info = lua_k_code_abx(fs, fs.lastline, OpCode::OP_GETGLOBAL, 0, e.info)?;
            e.k = ExpKind::VRelocable;
        }
        ExpKind::VIndexed => {
            freereg(fs, e.aux);
            freereg(fs, e.info);
            e.info = lua_k_code_abc(fs, fs.lastline, OpCode::OP_GETTABLE, 0, e.info, e.aux)?;
            e.k = ExpKind::VRelocable;
        }
        ExpKind::VVararg | ExpKind::VCall => {
            lua_k_setoneret(fs, e);
        }
        _ => {}
    }
    Ok(())
}

fn code_label(fs: &mut FuncState, a: i32, b: i32, jump: i32, line: i32) -> Result<i32, String> {
    lua_k_getlabel(fs);
    lua_k_code_abc(fs, line, OpCode::OP_LOADBOOL, a, b, jump)
}

fn discharge2reg(fs: &mut FuncState, e: &mut ExpDesc, reg: i32) -> Result<(), String> {
    let line = fs.lastline;
    lua_k_dischargevars(fs, e)?;
    match e.k {
        ExpKind::VNil => {
            lua_k_nil(fs, reg, 1, line)?;
        }
        ExpKind::VFalse | ExpKind::VTrue => {
            lua_k_code_abc(
                fs,
                line,
                OpCode::OP_LOADBOOL,
                reg,
                if e.k == ExpKind::VTrue { 1 } else { 0 },
                0,
            )?;
        }
        ExpKind::VK => {
            lua_k_code_abx(fs, line, OpCode::OP_LOADK, reg, e.info)?;
        }
        ExpKind::VKNum => {
            let k = lua_k_number_k(fs, e.nval);
            lua_k_code_abx(fs, line, OpCode::OP_LOADK, reg, k)?;
        }
        ExpKind::VRelocable => {
            let pc = getcode(e);
            setarg_a_at(fs, pc as usize, reg);
        }
        ExpKind::VNonReloc => {
            if reg != e.info {
                lua_k_code_abc(fs, line, OpCode::OP_MOVE, reg, e.info, 0)?;
            }
        }
        _ => {
            lua_assert!(e.k == ExpKind::VVoid || e.k == ExpKind::VJmp);
            return Ok(()); // nothing to do...
        }
    }
    e.info = reg;
    e.k = ExpKind::VNonReloc;
    Ok(())
}

fn discharge2anyreg(fs: &mut FuncState, e: &mut ExpDesc) -> Result<(), String> {
    if e.k != ExpKind::VNonReloc {
        lua_k_reserveregs(fs, 1)?;
        let reg = fs.freereg - 1;
        discharge2reg(fs, e, reg)?;
    }
    Ok(())
}

fn exp2reg(fs: &mut FuncState, e: &mut ExpDesc, reg: i32) -> Result<(), String> {
    discharge2reg(fs, e, reg)?;
    if e.k == ExpKind::VJmp {
        let mut t = e.t;
        let info = e.info;
        lua_k_concat(fs, &mut t, info)?; // put this jump in `t' list
        e.t = t;
    }
    if hasjumps(e) {
        let mut p_f = NO_JUMP; // position of an eventual LOAD false
        let mut p_t = NO_JUMP; // position of an eventual LOAD true
        if need_value(fs, e.t) || need_value(fs, e.f) {
            let line = fs.lastline;
            let fj = if e.k == ExpKind::VJmp {
                NO_JUMP
            } else {
                lua_k_jump(fs, line)?
            };
            p_f = code_label(fs, reg, 0, 1, line)?;
            p_t = code_label(fs, reg, 1, 0, line)?;
            lua_k_patchtohere(fs, fj)?;
        }
        let final_ = lua_k_getlabel(fs);
        let (ef, et) = (e.f, e.t);
        patchlistaux(fs, ef, final_, reg, p_f)?;
        patchlistaux(fs, et, final_, reg, p_t)?;
    }
    e.f = NO_JUMP;
    e.t = NO_JUMP;
    e.info = reg;
    e.k = ExpKind::VNonReloc;
    Ok(())
}

/// Port of `luaK_exp2nextreg`.
pub fn lua_k_exp2nextreg(fs: &mut FuncState, e: &mut ExpDesc) -> Result<(), String> {
    lua_k_dischargevars(fs, e)?;
    freeexp(fs, e);
    lua_k_reserveregs(fs, 1)?;
    let reg = fs.freereg - 1;
    exp2reg(fs, e, reg)
}

/// Port of `luaK_exp2anyreg`.
pub fn lua_k_exp2anyreg(fs: &mut FuncState, e: &mut ExpDesc) -> Result<i32, String> {
    lua_k_dischargevars(fs, e)?;
    if e.k == ExpKind::VNonReloc {
        if !hasjumps(e) {
            return Ok(e.info); // exp is already in a register
        }
        if e.info >= fs.nactvar {
            // reg. is not a local?
            let info = e.info;
            exp2reg(fs, e, info)?;
            return Ok(e.info);
        }
    }
    lua_k_exp2nextreg(fs, e)?;
    Ok(e.info)
}

/// Port of `luaK_exp2val`.
pub fn lua_k_exp2val(fs: &mut FuncState, e: &mut ExpDesc) -> Result<(), String> {
    if hasjumps(e) {
        lua_k_exp2anyreg(fs, e)?;
        Ok(())
    } else {
        lua_k_dischargevars(fs, e)
    }
}

/// Port of `luaK_exp2RK`.
pub fn lua_k_exp2rk(fs: &mut FuncState, e: &mut ExpDesc) -> Result<i32, String> {
    lua_k_exp2val(fs, e)?;
    match e.k {
        ExpKind::VKNum | ExpKind::VTrue | ExpKind::VFalse | ExpKind::VNil => {
            if fs.nk <= MAXINDEXRK {
                // constant fit in RK operand?
                e.info = match e.k {
                    ExpKind::VNil => nil_k(fs),
                    ExpKind::VKNum => lua_k_number_k(fs, e.nval),
                    _ => bool_k(fs, e.k == ExpKind::VTrue),
                };
                e.k = ExpKind::VK;
                return Ok(RKASK(e.info));
            }
        }
        ExpKind::VK => {
            if e.info <= MAXINDEXRK {
                // constant fit in argC?
                return Ok(RKASK(e.info));
            }
        }
        _ => {}
    }
    // not a constant in the right range: put it in a register
    lua_k_exp2anyreg(fs, e)
}

/// Port of `luaK_storevar`.
pub fn lua_k_storevar(fs: &mut FuncState, var: &ExpDesc, ex: &mut ExpDesc) -> Result<(), String> {
    let line = fs.lastline;
    match var.k {
        ExpKind::VLocal => {
            freeexp(fs, ex);
            let info = var.info;
            exp2reg(fs, ex, info)?;
            return Ok(());
        }
        ExpKind::VUpval => {
            let e = lua_k_exp2anyreg(fs, ex)?;
            lua_k_code_abc(fs, line, OpCode::OP_SETUPVAL, e, var.info, 0)?;
        }
        ExpKind::VGlobal => {
            let e = lua_k_exp2anyreg(fs, ex)?;
            lua_k_code_abx(fs, line, OpCode::OP_SETGLOBAL, e, var.info)?;
        }
        ExpKind::VIndexed => {
            let e = lua_k_exp2rk(fs, ex)?;
            lua_k_code_abc(fs, line, OpCode::OP_SETTABLE, var.info, var.aux, e)?;
        }
        _ => {
            lua_assert!(false, "invalid var kind to store");
        }
    }
    freeexp(fs, ex);
    Ok(())
}

/// Port of `luaK_self`.
pub fn lua_k_self(fs: &mut FuncState, e: &mut ExpDesc, key: &mut ExpDesc) -> Result<(), String> {
    let line = fs.lastline;
    lua_k_exp2anyreg(fs, e)?;
    freeexp(fs, e);
    let func = fs.freereg;
    lua_k_reserveregs(fs, 2)?;
    let rk = lua_k_exp2rk(fs, key)?;
    lua_k_code_abc(fs, line, OpCode::OP_SELF, func, e.info, rk)?;
    freeexp(fs, key);
    e.info = func;
    e.k = ExpKind::VNonReloc;
    Ok(())
}

fn invertjump(fs: &mut FuncState, e: &ExpDesc) {
    let pc = getjumpcontrol(fs, e.info);
    let inst = fs.f.code[pc as usize];
    lua_assert!(
        test_t_mode(get_opcode(inst))
            && get_opcode(inst) != OpCode::OP_TESTSET
            && get_opcode(inst) != OpCode::OP_TEST
    );
    let mut ii = inst;
    setarg_a(&mut ii, if getarg_a(inst) == 0 { 1 } else { 0 });
    fs.f.code[pc as usize] = ii;
}

fn jumponcond(fs: &mut FuncState, e: &mut ExpDesc, cond: i32) -> Result<i32, String> {
    let line = fs.lastline;
    if e.k == ExpKind::VRelocable {
        let ie = getcode(e);
        if get_opcode(fs.f.code[ie as usize]) == OpCode::OP_NOT {
            fs.pc -= 1; // remove previous OP_NOT
            let b = getarg_b(fs.f.code[ie as usize]);
            return condjump(fs, line, OpCode::OP_TEST, b, 0, if cond == 0 { 1 } else { 0 });
        }
    }
    discharge2anyreg(fs, e)?;
    freeexp(fs, e);
    let info = e.info;
    condjump(fs, line, OpCode::OP_TESTSET, NO_REG, info, cond)
}

/// Port of `luaK_goiftrue`.
pub fn lua_k_goiftrue(fs: &mut FuncState, e: &mut ExpDesc) -> Result<(), String> {
    lua_k_dischargevars(fs, e)?;
    let pc = match e.k {
        ExpKind::VK | ExpKind::VKNum | ExpKind::VTrue => NO_JUMP, // always true
        ExpKind::VFalse => lua_k_jump(fs, fs.lastline)?,           // always jump
        ExpKind::VJmp => {
            invertjump(fs, e);
            e.info
        }
        _ => jumponcond(fs, e, 0)?,
    };
    let mut f = e.f;
    lua_k_concat(fs, &mut f, pc)?; // insert last jump in `f' list
    e.f = f;
    let t = e.t;
    lua_k_patchtohere(fs, t)?;
    e.t = NO_JUMP;
    Ok(())
}

/// Port of `luaK_goiffalse`.
pub fn lua_k_goiffalse(fs: &mut FuncState, e: &mut ExpDesc) -> Result<(), String> {
    lua_k_dischargevars(fs, e)?;
    let pc = match e.k {
        ExpKind::VNil | ExpKind::VFalse => NO_JUMP, // always false
        ExpKind::VTrue => lua_k_jump(fs, fs.lastline)?, // always jump
        ExpKind::VJmp => e.info,
        _ => jumponcond(fs, e, 1)?,
    };
    let mut t = e.t;
    lua_k_concat(fs, &mut t, pc)?; // insert last jump in `t' list
    e.t = t;
    let f = e.f;
    lua_k_patchtohere(fs, f)?;
    e.f = NO_JUMP;
    Ok(())
}

fn codenot(fs: &mut FuncState, e: &mut ExpDesc) -> Result<(), String> {
    let line = fs.lastline;
    lua_k_dischargevars(fs, e)?;
    match e.k {
        ExpKind::VNil | ExpKind::VFalse => e.k = ExpKind::VTrue,
        ExpKind::VK | ExpKind::VKNum | ExpKind::VTrue => e.k = ExpKind::VFalse,
        ExpKind::VJmp => invertjump(fs, e),
        ExpKind::VRelocable | ExpKind::VNonReloc => {
            discharge2anyreg(fs, e)?;
            freeexp(fs, e);
            let info = e.info;
            e.info = lua_k_code_abc(fs, line, OpCode::OP_NOT, 0, info, 0)?;
            e.k = ExpKind::VRelocable;
        }
        _ => lua_assert!(false, "cannot happen"),
    }
    // interchange true and false lists
    let temp = e.f;
    e.f = e.t;
    e.t = temp;
    let (f, t) = (e.f, e.t);
    removevalues(fs, f);
    removevalues(fs, t);
    Ok(())
}

/// Port of `luaK_indexed`.
pub fn lua_k_indexed(fs: &mut FuncState, t: &mut ExpDesc, k: &mut ExpDesc) -> Result<(), String> {
    t.aux = lua_k_exp2rk(fs, k)?;
    t.k = ExpKind::VIndexed;
    Ok(())
}

fn constfolding(op: OpCode, e1: &mut ExpDesc, e2: &ExpDesc) -> bool {
    if !isnumeral(e1) || !isnumeral(e2) {
        return false;
    }
    let v1 = e1.nval;
    let v2 = e2.nval;
    let r = match op {
        OpCode::OP_ADD => lua_conf::luai_numadd(v1, v2),
        OpCode::OP_SUB => lua_conf::luai_numsub(v1, v2),
        OpCode::OP_MUL => lua_conf::luai_nummul(v1, v2),
        OpCode::OP_DIV => {
            if v2 == 0.0 {
                return false; // do not attempt to divide by 0
            }
            lua_conf::luai_numdiv(v1, v2)
        }
        OpCode::OP_MOD => {
            if v2 == 0.0 {
                return false; // do not attempt to divide by 0
            }
            lua_conf::luai_nummod(v1, v2)
        }
        OpCode::OP_POW => lua_conf::luai_numpow(v1, v2),
        OpCode::OP_UNM => lua_conf::luai_numunm(v1),
        _ => return false, // no constant folding for 'len'
    };
    if lua_conf::luai_numisnan(r) {
        return false; // do not attempt to produce NaN
    }
    e1.nval = r;
    true
}

fn codearith(
    fs: &mut FuncState,
    op: OpCode,
    e1: &mut ExpDesc,
    e2: &mut ExpDesc,
) -> Result<(), String> {
    if constfolding(op, e1, e2) {
        return Ok(());
    }
    let o2 = if op != OpCode::OP_UNM && op != OpCode::OP_LEN {
        lua_k_exp2rk(fs, e2)?
    } else {
        0
    };
    let o1 = lua_k_exp2rk(fs, e1)?;
    if o1 > o2 {
        freeexp(fs, e1);
        freeexp(fs, e2);
    } else {
        freeexp(fs, e2);
        freeexp(fs, e1);
    }
    let line = fs.lastline;
    e1.info = lua_k_code_abc(fs, line, op, 0, o1, o2)?;
    e1.k = ExpKind::VRelocable;
    Ok(())
}

fn codecomp(
    fs: &mut FuncState,
    op: OpCode,
    mut cond: i32,
    e1: &mut ExpDesc,
    e2: &mut ExpDesc,
) -> Result<(), String> {
    let mut o1 = lua_k_exp2rk(fs, e1)?;
    let mut o2 = lua_k_exp2rk(fs, e2)?;
    freeexp(fs, e2);
    freeexp(fs, e1);
    if cond == 0 && op != OpCode::OP_EQ {
        // exchange args to replace by `<' or `<='
        std::mem::swap(&mut o1, &mut o2);
        cond = 1;
    }
    let line = fs.lastline;
    e1.info = condjump(fs, line, op, cond, o1, o2)?;
    e1.k = ExpKind::VJmp;
    Ok(())
}

/// Port of `luaK_prefix`.
pub fn lua_k_prefix(fs: &mut FuncState, op: UnOpr, e: &mut ExpDesc) -> Result<(), String> {
    let mut e2 = ExpDesc::new();
    e2.t = NO_JUMP;
    e2.f = NO_JUMP;
    e2.k = ExpKind::VKNum;
    e2.nval = 0.0;
    match op {
        UnOpr::Minus => {
            if !isnumeral(e) {
                lua_k_exp2anyreg(fs, e)?; // cannot operate on non-numeric constants
            }
            codearith(fs, OpCode::OP_UNM, e, &mut e2)?;
        }
        UnOpr::Not => {
            codenot(fs, e)?;
        }
        UnOpr::Len => {
            lua_k_exp2anyreg(fs, e)?; // cannot operate on constants
            codearith(fs, OpCode::OP_LEN, e, &mut e2)?;
        }
        _ => lua_assert!(false, "invalid unop"),
    }
    Ok(())
}

/// Port of `luaK_infix`.
pub fn lua_k_infix(fs: &mut FuncState, op: BinOpr, v: &mut ExpDesc) -> Result<(), String> {
    match op {
        BinOpr::And => {
            lua_k_goiftrue(fs, v)?;
        }
        BinOpr::Or => {
            lua_k_goiffalse(fs, v)?;
        }
        BinOpr::Concat => {
            lua_k_exp2nextreg(fs, v)?; // operand must be on the `stack'
        }
        BinOpr::Add | BinOpr::Sub | BinOpr::Mul | BinOpr::Div | BinOpr::Mod | BinOpr::Pow => {
            if !isnumeral(v) {
                lua_k_exp2rk(fs, v)?;
            }
        }
        _ => {
            lua_k_exp2rk(fs, v)?;
        }
    }
    Ok(())
}

/// Port of `luaK_posfix`.
pub fn lua_k_posfix(
    fs: &mut FuncState,
    op: BinOpr,
    e1: &mut ExpDesc,
    e2: &mut ExpDesc,
) -> Result<(), String> {
    match op {
        BinOpr::And => {
            lua_assert!(e1.t == NO_JUMP); // list must be closed
            lua_k_dischargevars(fs, e2)?;
            let mut f = e2.f;
            let ef = e1.f;
            lua_k_concat(fs, &mut f, ef)?;
            e2.f = f;
            e1.copy_from(e2);
        }
        BinOpr::Or => {
            lua_assert!(e1.f == NO_JUMP); // list must be closed
            lua_k_dischargevars(fs, e2)?;
            let mut t = e2.t;
            let et = e1.t;
            lua_k_concat(fs, &mut t, et)?;
            e2.t = t;
            e1.copy_from(e2);
        }
        BinOpr::Concat => {
            lua_k_exp2val(fs, e2)?;
            if e2.k == ExpKind::VRelocable
                && get_opcode(fs.f.code[e2.info as usize]) == OpCode::OP_CONCAT
            {
                lua_assert!(e1.info == getarg_b(fs.f.code[e2.info as usize]) - 1);
                freeexp(fs, e1);
                setarg_b_at(fs, e2.info as usize, e1.info);
                e1.k = ExpKind::VRelocable;
                e1.info = e2.info;
            } else {
                lua_k_exp2nextreg(fs, e2)?; // operand must be on the 'stack'
                codearith(fs, OpCode::OP_CONCAT, e1, e2)?;
            }
        }
        BinOpr::Add => codearith(fs, OpCode::OP_ADD, e1, e2)?,
        BinOpr::Sub => codearith(fs, OpCode::OP_SUB, e1, e2)?,
        BinOpr::Mul => codearith(fs, OpCode::OP_MUL, e1, e2)?,
        BinOpr::Div => codearith(fs, OpCode::OP_DIV, e1, e2)?,
        BinOpr::Mod => codearith(fs, OpCode::OP_MOD, e1, e2)?,
        BinOpr::Pow => codearith(fs, OpCode::OP_POW, e1, e2)?,
        BinOpr::Eq => codecomp(fs, OpCode::OP_EQ, 1, e1, e2)?,
        BinOpr::Ne => codecomp(fs, OpCode::OP_EQ, 0, e1, e2)?,
        BinOpr::Lt => codecomp(fs, OpCode::OP_LT, 1, e1, e2)?,
        BinOpr::Le => codecomp(fs, OpCode::OP_LE, 1, e1, e2)?,
        BinOpr::Gt => codecomp(fs, OpCode::OP_LT, 0, e1, e2)?,
        BinOpr::Ge => codecomp(fs, OpCode::OP_LE, 0, e1, e2)?,
        BinOpr::NoBinOpr => lua_assert!(false, "invalid binop"),
    }
    Ok(())
}

/// Port of `luaK_fixline`.
pub fn lua_k_fixline(fs: &mut FuncState, line: i32) {
    let pc = (fs.pc - 1) as usize;
    if pc < fs.f.lineinfo.len() {
        fs.f.lineinfo[pc] = line;
    }
}

fn lua_k_code(fs: &mut FuncState, i: u32, line: i32) -> Result<i32, String> {
    dischargejpc(fs)?; // `pc' will change
    let pc = fs.pc as usize;
    if fs.f.code.len() <= pc {
        fs.f.code.resize(pc + 1, 0);
        fs.f.lineinfo.resize(pc + 1, line);
    }
    fs.f.code[pc] = i;
    fs.f.lineinfo[pc] = line;
    fs.pc += 1;
    Ok(pc as i32)
}

/// Port of `luaK_codeABC`.
pub fn lua_k_code_abc(
    fs: &mut FuncState,
    line: i32,
    o: OpCode,
    a: i32,
    b: i32,
    c: i32,
) -> Result<i32, String> {
    lua_assert!(get_op_mode(o) == OpMode::iABC);
    lua_assert!(get_b_mode(o) != OpArgMask::OpArgN || b == 0);
    lua_assert!(get_c_mode(o) != OpArgMask::OpArgN || c == 0);
    lua_k_code(fs, create_abc(o, a, b, c), line)
}

/// Port of `luaK_codeABx`.
pub fn lua_k_code_abx(
    fs: &mut FuncState,
    line: i32,
    o: OpCode,
    a: i32,
    bc: i32,
) -> Result<i32, String> {
    lua_assert!(matches!(get_op_mode(o), OpMode::iABx | OpMode::iAsBx));
    lua_assert!(get_c_mode(o) == OpArgMask::OpArgN);
    lua_k_code(fs, create_abx(o, a, bc), line)
}

/// Port of `luaK_codeAsBx`.
pub fn lua_k_code_asbx(
    fs: &mut FuncState,
    line: i32,
    o: OpCode,
    a: i32,
    sbx: i32,
) -> Result<i32, String> {
    lua_k_code_abx(fs, line, o, a, sbx + MAXARG_sBx)
}

/// Port of `luaK_setlist`.
pub fn lua_k_setlist(
    fs: &mut FuncState,
    base: i32,
    nelems: i32,
    tostore: i32,
    line: i32,
) -> Result<(), String> {
    let c = (nelems - 1) / LFIELDS_PER_FLUSH + 1;
    let b = if tostore == LUA_MULTRET { 0 } else { tostore };
    lua_assert!(tostore != 0);
    if c <= MAXARG_C {
        lua_k_code_abc(fs, line, OpCode::OP_SETLIST, base, b, c)?;
    } else {
        lua_k_code_abc(fs, line, OpCode::OP_SETLIST, base, b, 0)?;
        lua_k_code(fs, c as u32, line)?;
    }
    fs.freereg = base + 1; // free registers with list values
    Ok(())
}

