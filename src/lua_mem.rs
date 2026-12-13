//! `lua_mem.rs` -- port of `java/src/kurumi/LuaMem.java` (memory accounting).
//!
//! The Java port emulates `luaM_*` allocation with reference-counted objects;
//! the Rust port uses `Rc` and therefore only keeps the memory accounting
//! helpers that are observable through the `collectgarbage` API.

pub const MEMERRMSG: &str = "not enough memory";

/// Approximate size of a table (used only for accounting).
pub fn table_size(_t: &crate::lua_table::Table) -> usize {
    56
}

pub fn string_size(s: &crate::lua_string::LuaStr) -> usize {
    s.len() + 32
}

pub fn add_total_bytes(L: &mut crate::lua_state::LuaState, n: usize) {
    let mut g = L.g_mut();
    g.totalbytes = g.totalbytes.saturating_add(n);
}

pub fn sub_total_bytes(L: &mut crate::lua_state::LuaState, n: usize) {
    let mut g = L.g_mut();
    g.totalbytes = g.totalbytes.saturating_sub(n);
}
