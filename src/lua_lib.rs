//! `lua_lib.rs` -- port of `java/src/kurumi/LuaLib.java`
//!
//! Names of the standard libraries.

/// Key to file-handle type.
pub const LUA_FILEHANDLE: &str = "FILE*";

pub const LUA_COLIBNAME: &str = "coroutine";
pub const LUA_TABLIBNAME: &str = "table";
pub const LUA_IOLIBNAME: &str = "io";
pub const LUA_OSLIBNAME: &str = "os";
pub const LUA_STRLIBNAME: &str = "string";
pub const LUA_MATHLIBNAME: &str = "math";
pub const LUA_DBLIBNAME: &str = "debug";
pub const LUA_LOADLIBNAME: &str = "package";
