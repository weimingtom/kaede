#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals, unused_variables, unused_mut, unused_assignments, dead_code, unused_imports)]
//! Kurumi Lua 5.1 -- a Rust port of the Java implementation in
//! `java/src/kurumi/`.
//!
//! The module layout mirrors the Java sources one-to-one; see `PORTING.md` and
//! the crate README for the mapping and for the design differences (Rc based
//! memory management instead of a mark-and-sweep collector, `Result` based
//! error handling instead of `longjmp`, etc.).

#[macro_use]
pub mod lua_limits;

pub mod clib;
pub mod lua;
pub mod lua_api;
pub mod lua_aux_lib;
pub mod lua_base_lib;
pub mod lua_code;
pub mod lua_conf;
pub mod lua_debug;
pub mod lua_debug_lib;
pub mod lua_do;
pub mod lua_dump;
pub mod lua_func;
pub mod lua_gc;
pub mod lua_init;
pub mod lua_io_lib;
pub mod lua_lex;
pub mod lua_lib;
pub mod lua_load_lib;
pub mod lua_math_lib;
pub mod lua_mem;
pub mod lua_object;
pub mod lua_opcodes;
pub mod lua_os_lib;
pub mod lua_parser;
pub mod lua_print;
pub mod lua_state;
pub mod lua_str_lib;
pub mod lua_string;
pub mod lua_table;
pub mod lua_table_lib;
pub mod lua_tm;
pub mod lua_undump;
pub mod lua_vm;
pub mod lua_zio;
