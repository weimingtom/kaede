//! `lua_init.rs` -- port of `java/src/kurumi/LuaInit.java`
//!
//! Opens all standard libraries.

use crate::lua::CFunction;
use crate::lua::lua_pushcfunction;
use crate::lua_api::{lua_call, lua_pushstring};
use crate::lua_do::LuaResult;
use crate::lua_state::LuaState;

static LUALIBS: &[(&str, CFunction)] = &[
    ("", crate::lua_base_lib::luaopen_base),
    (
        crate::lua_load_lib::LUA_LOADLIBNAME,
        crate::lua_load_lib::luaopen_package,
    ),
    ("table", crate::lua_table_lib::luaopen_table),
    ("io", crate::lua_io_lib::luaopen_io),
    ("os", crate::lua_os_lib::luaopen_os),
    ("string", crate::lua_str_lib::luaopen_string),
    ("math", crate::lua_math_lib::luaopen_math),
    ("debug", crate::lua_debug_lib::luaopen_debug),
];

pub fn lua_l_openlibs(L: &mut LuaState) -> LuaResult<()> {
    for (name, func) in LUALIBS {
        lua_pushcfunction(L, *func);
        lua_pushstring(L, name);
        lua_call(L, 1, 0)?;
    }
    Ok(())
}
