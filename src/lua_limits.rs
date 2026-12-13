//! `lua_limits.rs` -- port of `java/src/kurumi/LuaLimits.java`
//!
//! Internal assertions, casts and numeric limits.

pub type LuaByte = u8;
pub type LuaMem = usize;
pub type Instruction = u32;

pub const MAX_INT: i32 = i32::MAX;
pub const MAX_LUMEM: usize = usize::MAX;
pub const MAX_SIZET: usize = usize::MAX;

pub const MAXSTACK: i32 = 250;
pub const LUA_MAXUPVALUES: usize = 60;

/// Internal assertion, mirroring `lua_assert` (a no-op in release builds).
#[macro_export]
macro_rules! lua_assert {
    ($cond:expr $(,)?) => {
        debug_assert!($cond)
    };
    ($cond:expr, $($arg:tt)*) => {
        debug_assert!($cond, $($arg)*)
    };
}

pub fn cast_int(x: usize) -> i32 {
    x as i32
}

pub fn cast_byte(x: i32) -> u8 {
    x as u8
}

pub fn cast_num(i: i32) -> f64 {
    i as f64
}

pub fn cast_instruction(x: i64) -> u32 {
    x as u32
}

pub fn lua_lock(_L: &crate::lua_state::LuaState) {}

pub fn lua_unlock(_L: &crate::lua_state::LuaState) {}

pub fn luai_threadyield(_L: &mut crate::lua_state::LuaState) {}

pub fn check_exp<T>(cond: bool, v: T) -> T {
    lua_assert!(cond);
    v
}
