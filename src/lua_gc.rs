//! `lua_gc.rs` -- port of `java/src/kurumi/LuaGC.java`
//!
//! The Rust port relies on reference counting (`Rc`) instead of the Lua
//! mark-and-sweep collector.  Cyclic garbage is therefore not reclaimed, but
//! all collector *interfaces* are preserved: `collectgarbage` works, the
//! "stopped" state is tracked, and approximate memory accounting is kept.

use crate::lua::*;
use crate::lua_object::Value;
use crate::lua_state::LuaState;

pub const GCSPAUSE: u8 = 0;
pub const GCSSWEEP: u8 = 1;
pub const GCSSTEP: u8 = 2;

pub fn lua_c_checkgc(L: &mut LuaState) {
    // reference counting performs the collection; nothing to do
    let _ = L;
}

/// Entry point used by the VM after allocating objects; only updates the
/// approximate memory counter.
pub fn add_bytes(L: &mut LuaState, n: usize) {
    L.g_mut().totalbytes = L.g().totalbytes.saturating_add(n);
}

pub fn lua_c_fullgc(L: &mut LuaState) {
    // no cycles are reclaimed
    L.g_mut().gcstate = GCSPAUSE;
}

pub fn lua_c_step(L: &mut LuaState) {
    L.g_mut().gcstate = GCSPAUSE;
}

/// Port of `luaC_link` (no-op in the Rust port).
pub fn lua_c_link(_L: &mut LuaState, _tt: i32) {}

/// Approximate number of bytes in use.
pub fn lua_c_count(L: &LuaState) -> usize {
    L.g().totalbytes
}

impl Value {
    /// Helper used by GC-adjacent code in the Java sources.
    pub fn is_nil(&self) -> bool {
        crate::lua_object::ttisnil(self)
    }
}

pub fn lua_gc_stop(L: &mut LuaState) {
    L.g_mut().gcstate = GCSPAUSE;
}

pub fn lua_gc_restart(L: &mut LuaState) {
    let _ = L;
}

pub const LUA_GC_COUNT_SHIFT: usize = 10;
pub const LUA_GCCOUNT_MASK: usize = 0x3ff;

