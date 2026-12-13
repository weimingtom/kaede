//! `lua_opcodes.rs` -- port of `java/src/kurumi/LuaOpCodes.java`
//!
//! Instruction encoding for the Lua 5.1 virtual machine.
//!
//! We assume that instructions are unsigned numbers.  All instructions have an
//! opcode in the first 6 bits.  Instructions can have the following fields:
//!   `A' : 8 bits, `B' : 9 bits, `C' : 9 bits, `Bx' : 18 bits, `sBx' : signed Bx.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpMode {
    iABC,
    iABx,
    iAsBx,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpArgMask {
    OpArgN, /* argument is not used */
    OpArgU, /* argument is used */
    OpArgR, /* argument is a register or a jump offset */
    OpArgK, /* argument is a constant or register/constant */
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum OpCode {
    OP_MOVE = 0,
    OP_LOADK,
    OP_LOADBOOL,
    OP_LOADNIL,
    OP_GETUPVAL,
    OP_GETGLOBAL,
    OP_GETTABLE,
    OP_SETGLOBAL,
    OP_SETUPVAL,
    OP_SETTABLE,
    OP_NEWTABLE,
    OP_SELF,
    OP_ADD,
    OP_SUB,
    OP_MUL,
    OP_DIV,
    OP_MOD,
    OP_POW,
    OP_UNM,
    OP_NOT,
    OP_LEN,
    OP_CONCAT,
    OP_JMP,
    OP_EQ,
    OP_LT,
    OP_LE,
    OP_TEST,
    OP_TESTSET,
    OP_CALL,
    OP_TAILCALL,
    OP_RETURN,
    OP_FORLOOP,
    OP_FORPREP,
    OP_TFORLOOP,
    OP_SETLIST,
    OP_CLOSE,
    OP_CLOSURE,
    OP_VARARG,
}

pub const NUM_OPCODES: usize = 38;

pub static OP_NAMES: [&str; NUM_OPCODES] = [
    "MOVE", "LOADK", "LOADBOOL", "LOADNIL", "GETUPVAL", "GETGLOBAL", "GETTABLE", "SETGLOBAL",
    "SETUPVAL", "SETTABLE", "NEWTABLE", "SELF", "ADD", "SUB", "MUL", "DIV", "MOD", "POW", "UNM",
    "NOT", "LEN", "CONCAT", "JMP", "EQ", "LT", "LE", "TEST", "TESTSET", "CALL", "TAILCALL",
    "RETURN", "FORLOOP", "FORPREP", "TFORLOOP", "SETLIST", "CLOSE", "CLOSURE", "VARARG",
];

pub fn opcode_from_u32(v: u32) -> OpCode {
    match v {
        0 => OpCode::OP_MOVE,
        1 => OpCode::OP_LOADK,
        2 => OpCode::OP_LOADBOOL,
        3 => OpCode::OP_LOADNIL,
        4 => OpCode::OP_GETUPVAL,
        5 => OpCode::OP_GETGLOBAL,
        6 => OpCode::OP_GETTABLE,
        7 => OpCode::OP_SETGLOBAL,
        8 => OpCode::OP_SETUPVAL,
        9 => OpCode::OP_SETTABLE,
        10 => OpCode::OP_NEWTABLE,
        11 => OpCode::OP_SELF,
        12 => OpCode::OP_ADD,
        13 => OpCode::OP_SUB,
        14 => OpCode::OP_MUL,
        15 => OpCode::OP_DIV,
        16 => OpCode::OP_MOD,
        17 => OpCode::OP_POW,
        18 => OpCode::OP_UNM,
        19 => OpCode::OP_NOT,
        20 => OpCode::OP_LEN,
        21 => OpCode::OP_CONCAT,
        22 => OpCode::OP_JMP,
        23 => OpCode::OP_EQ,
        24 => OpCode::OP_LT,
        25 => OpCode::OP_LE,
        26 => OpCode::OP_TEST,
        27 => OpCode::OP_TESTSET,
        28 => OpCode::OP_CALL,
        29 => OpCode::OP_TAILCALL,
        30 => OpCode::OP_RETURN,
        31 => OpCode::OP_FORLOOP,
        32 => OpCode::OP_FORPREP,
        33 => OpCode::OP_TFORLOOP,
        34 => OpCode::OP_SETLIST,
        35 => OpCode::OP_CLOSE,
        36 => OpCode::OP_CLOSURE,
        37 => OpCode::OP_VARARG,
        _ => panic!("invalid opcode {}", v),
    }
}

// ** size and position of opcode arguments.

pub const SIZE_C: u32 = 9;
pub const SIZE_B: u32 = 9;
pub const SIZE_Bx: u32 = SIZE_C + SIZE_B;
pub const SIZE_A: u32 = 8;
pub const SIZE_OP: u32 = 6;

pub const POS_OP: u32 = 0;
pub const POS_A: u32 = POS_OP + SIZE_OP;
pub const POS_C: u32 = POS_A + SIZE_A;
pub const POS_B: u32 = POS_C + SIZE_C;
pub const POS_Bx: u32 = POS_C;

pub const MAXARG_Bx: i32 = (1 << SIZE_Bx) - 1;
pub const MAXARG_sBx: i32 = MAXARG_Bx >> 1;
pub const MAXARG_A: i32 = (1 << SIZE_A) - 1;
pub const MAXARG_B: i32 = (1 << SIZE_B) - 1;
pub const MAXARG_C: i32 = (1 << SIZE_C) - 1;

pub const fn mask1(n: u32, p: u32) -> u32 {
    (!((!0u32) << n)) << p
}

pub const fn mask0(n: u32, p: u32) -> u32 {
    !mask1(n, p)
}

pub fn get_opcode(i: u32) -> OpCode {
    opcode_from_u32((i >> POS_OP) & mask1(SIZE_OP, 0))
}

pub fn set_opcode(i: &mut u32, o: OpCode) {
    *i = (*i & mask0(SIZE_OP, POS_OP)) | ((o as u32) << POS_OP);
}

pub fn getarg_a(i: u32) -> i32 {
    ((i >> POS_A) & mask1(SIZE_A, 0)) as i32
}

pub fn setarg_a(i: &mut u32, a: i32) {
    *i = (*i & mask0(SIZE_A, POS_A)) | (((a as u32) << POS_A) & mask1(SIZE_A, POS_A));
}

pub fn getarg_b(i: u32) -> i32 {
    ((i >> POS_B) & mask1(SIZE_B, 0)) as i32
}

pub fn setarg_b(i: &mut u32, b: i32) {
    *i = (*i & mask0(SIZE_B, POS_B)) | (((b as u32) << POS_B) & mask1(SIZE_B, POS_B));
}

pub fn getarg_c(i: u32) -> i32 {
    ((i >> POS_C) & mask1(SIZE_C, 0)) as i32
}

pub fn setarg_c(i: &mut u32, c: i32) {
    *i = (*i & mask0(SIZE_C, POS_C)) | (((c as u32) << POS_C) & mask1(SIZE_C, POS_C));
}

pub fn getarg_bx(i: u32) -> i32 {
    ((i >> POS_Bx) & mask1(SIZE_Bx, 0)) as i32
}

pub fn setarg_bx(i: &mut u32, b: i32) {
    *i = (*i & mask0(SIZE_Bx, POS_Bx)) | (((b as u32) << POS_Bx) & mask1(SIZE_Bx, POS_Bx));
}

pub fn getarg_sbx(i: u32) -> i32 {
    getarg_bx(i) - MAXARG_sBx
}

pub fn setarg_sbx(i: &mut u32, b: i32) {
    setarg_bx(i, b + MAXARG_sBx);
}

pub fn create_abc(o: OpCode, a: i32, b: i32, c: i32) -> u32 {
    ((o as u32) << POS_OP) | ((a as u32) << POS_A) | ((b as u32) << POS_B) | ((c as u32) << POS_C)
}

pub fn create_abx(o: OpCode, a: i32, bc: i32) -> u32 {
    ((o as u32) << POS_OP) | ((a as u32) << POS_A) | ((bc as u32) << POS_Bx)
}

// ** Macros to operate RK indices

/// this bit 1 means constant (0 means register)
pub const BITRK: i32 = 1 << (SIZE_B - 1);

/// test whether value is a constant
pub fn isk(x: i32) -> i32 {
    x & BITRK
}

/// gets the index of the constant
pub fn indexk(r: i32) -> i32 {
    r & (!BITRK)
}

pub const MAXINDEXRK: i32 = BITRK - 1;

/// code a constant index as a RK value
pub fn rkask(x: i32) -> i32 {
    x | BITRK
}

/// invalid register that fits in 8 bits
pub const NO_REG: i32 = MAXARG_A;

/// number of list items to accumulate before a SETLIST instruction
pub const LFIELDS_PER_FLUSH: i32 = 50;

// ** getOpMode / getBMode / getCMode / testAMode / testTMode

#[derive(Clone, Copy)]
pub struct OpInfo {
    pub mode: OpMode,
    pub b: OpArgMask,
    pub c: OpArgMask,
    pub a: bool, /* instruction sets register A */
    pub t: bool, /* operator is a test */
}

use OpArgMask::*;
use OpMode::*;

pub static OP_INFO: [OpInfo; NUM_OPCODES] = [
    /* OP_MOVE */ OpInfo { mode: iABC, b: OpArgR, c: OpArgN, a: true, t: false },
    /* OP_LOADK */ OpInfo { mode: iABx, b: OpArgK, c: OpArgN, a: true, t: false },
    /* OP_LOADBOOL */ OpInfo { mode: iABC, b: OpArgU, c: OpArgU, a: true, t: false },
    /* OP_LOADNIL */ OpInfo { mode: iABC, b: OpArgR, c: OpArgN, a: true, t: false },
    /* OP_GETUPVAL */ OpInfo { mode: iABC, b: OpArgU, c: OpArgN, a: true, t: false },
    /* OP_GETGLOBAL */ OpInfo { mode: iABx, b: OpArgK, c: OpArgN, a: true, t: false },
    /* OP_GETTABLE */ OpInfo { mode: iABC, b: OpArgR, c: OpArgK, a: true, t: false },
    /* OP_SETGLOBAL */ OpInfo { mode: iABx, b: OpArgK, c: OpArgN, a: false, t: false },
    /* OP_SETUPVAL */ OpInfo { mode: iABC, b: OpArgU, c: OpArgN, a: false, t: false },
    /* OP_SETTABLE */ OpInfo { mode: iABC, b: OpArgK, c: OpArgK, a: false, t: false },
    /* OP_NEWTABLE */ OpInfo { mode: iABC, b: OpArgU, c: OpArgU, a: true, t: false },
    /* OP_SELF */ OpInfo { mode: iABC, b: OpArgR, c: OpArgK, a: true, t: false },
    /* OP_ADD */ OpInfo { mode: iABC, b: OpArgK, c: OpArgK, a: true, t: false },
    /* OP_SUB */ OpInfo { mode: iABC, b: OpArgK, c: OpArgK, a: true, t: false },
    /* OP_MUL */ OpInfo { mode: iABC, b: OpArgK, c: OpArgK, a: true, t: false },
    /* OP_DIV */ OpInfo { mode: iABC, b: OpArgK, c: OpArgK, a: true, t: false },
    /* OP_MOD */ OpInfo { mode: iABC, b: OpArgK, c: OpArgK, a: true, t: false },
    /* OP_POW */ OpInfo { mode: iABC, b: OpArgK, c: OpArgK, a: true, t: false },
    /* OP_UNM */ OpInfo { mode: iABC, b: OpArgR, c: OpArgN, a: true, t: false },
    /* OP_NOT */ OpInfo { mode: iABC, b: OpArgR, c: OpArgN, a: true, t: false },
    /* OP_LEN */ OpInfo { mode: iABC, b: OpArgR, c: OpArgN, a: true, t: false },
    /* OP_CONCAT */ OpInfo { mode: iABC, b: OpArgR, c: OpArgR, a: true, t: false },
    /* OP_JMP */ OpInfo { mode: iAsBx, b: OpArgR, c: OpArgN, a: false, t: false },
    /* OP_EQ */ OpInfo { mode: iABC, b: OpArgK, c: OpArgK, a: false, t: true },
    /* OP_LT */ OpInfo { mode: iABC, b: OpArgK, c: OpArgK, a: false, t: true },
    /* OP_LE */ OpInfo { mode: iABC, b: OpArgK, c: OpArgK, a: false, t: true },
    /* OP_TEST */ OpInfo { mode: iABC, b: OpArgN, c: OpArgU, a: false, t: true },
    /* OP_TESTSET */ OpInfo { mode: iABC, b: OpArgR, c: OpArgU, a: true, t: true },
    /* OP_CALL */ OpInfo { mode: iABC, b: OpArgU, c: OpArgU, a: true, t: false },
    /* OP_TAILCALL */ OpInfo { mode: iABC, b: OpArgU, c: OpArgU, a: true, t: false },
    /* OP_RETURN */ OpInfo { mode: iABC, b: OpArgU, c: OpArgN, a: false, t: false },
    /* OP_FORLOOP */ OpInfo { mode: iAsBx, b: OpArgR, c: OpArgN, a: true, t: false },
    /* OP_FORPREP */ OpInfo { mode: iAsBx, b: OpArgR, c: OpArgN, a: false, t: false },
    /* OP_TFORLOOP */ OpInfo { mode: iABC, b: OpArgN, c: OpArgU, a: false, t: false },
    /* OP_SETLIST */ OpInfo { mode: iABC, b: OpArgU, c: OpArgU, a: false, t: false },
    /* OP_CLOSE */ OpInfo { mode: iABC, b: OpArgR, c: OpArgN, a: false, t: false },
    /* OP_CLOSURE */ OpInfo { mode: iABx, b: OpArgU, c: OpArgN, a: true, t: false },
    /* OP_VARARG */ OpInfo { mode: iABC, b: OpArgU, c: OpArgN, a: true, t: false },
];

pub fn get_op_mode(op: OpCode) -> OpMode {
    OP_INFO[op as usize].mode
}

pub fn get_b_mode(op: OpCode) -> OpArgMask {
    OP_INFO[op as usize].b
}

pub fn get_c_mode(op: OpCode) -> OpArgMask {
    OP_INFO[op as usize].c
}

pub fn test_a_mode(op: OpCode) -> bool {
    OP_INFO[op as usize].a
}

pub fn test_t_mode(op: OpCode) -> bool {
    OP_INFO[op as usize].t
}

/// Port of `GET_OPCODE` (alias used all over the ported sources).
pub fn GET_OPCODE(i: u32) -> OpCode {
    get_opcode(i)
}
pub fn GETARG_A(i: u32) -> i32 {
    getarg_a(i)
}
pub fn GETARG_B(i: u32) -> i32 {
    getarg_b(i)
}
pub fn GETARG_C(i: u32) -> i32 {
    getarg_c(i)
}
pub fn GETARG_Bx(i: u32) -> i32 {
    getarg_bx(i)
}
pub fn GETARG_sBx(i: u32) -> i32 {
    getarg_sbx(i)
}
pub fn ISK(x: i32) -> i32 {
    isk(x)
}
pub fn INDEXK(r: i32) -> i32 {
    indexk(r)
}
pub fn RKASK(x: i32) -> i32 {
    rkask(x)
}
pub fn CREATE_ABC(o: OpCode, a: i32, b: i32, c: i32) -> u32 {
    create_abc(o, a, b, c)
}
pub fn CREATE_ABx(o: OpCode, a: i32, bc: i32) -> u32 {
    create_abx(o, a, bc)
}
