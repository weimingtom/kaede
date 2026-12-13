//! `lua_dump.rs` -- port of `java/src/kurumi/LuaDump.java`
//!
//! Writes a precompiled chunk.  The binary format matches Lua 5.1:
//!
//! ```text
//! header: "\x1bLua" 0x51 0x00 endianness sizeof(int) sizeof(size_t)
//!         sizeof(Instruction) sizeof(lua_Number) integral
//! ```
//!
//! On this build that is
//! `1b 4c 75 61 51 00 01 04 08 04 08 00` (little-endian, 4-byte `int`,
//! 8-byte `size_t`, 4-byte instructions, 8-byte IEEE-754 doubles).
//!
//! Note that the Java original declared `sizeof(Instruction)` and the size of
//! a string as `long` (8 bytes).  Standard Lua 5.1 uses `int` for the counts
//! and `size_t` for the string sizes, and 4-byte instructions; this port
//! follows the standard format so that `luac` output and this implementation
//! are interchangeable.

use std::rc::Rc;

use crate::lua::*;
use crate::lua_object::{ttype, Proto, Value};
use crate::lua_string::LuaStr;

/// Version byte of Lua 5.1 binary chunks.
pub const LUAC_VERSION: u8 = 0x51;
/// Official format byte.
pub const LUAC_FORMAT: u8 = 0x00;
/// Size of the binary chunk header.
pub const LUAC_HEADERSIZE: usize = 12;
/// `sizeof(int)` used by this build.
pub const LUAC_INTSIZE: usize = 4;
/// `sizeof(size_t)` used by this build.
pub const LUAC_SIZET_SIZE: usize = 8;
/// `sizeof(Instruction)` used by this build.
pub const LUAC_INSTRUCTION_SIZE: usize = 4;
/// `sizeof(lua_Number)` used by this build.
pub const LUAC_NUMBER_SIZE: usize = 8;

/// Writes the 12-byte chunk header (port of `luaU_header`).
pub fn lua_u_header(out: &mut Vec<u8>) {
    out.extend_from_slice(LUA_SIGNATURE.as_bytes());
    out.push(LUAC_VERSION);
    out.push(LUAC_FORMAT);
    out.push(1); // endianness: 1 = little endian
    out.push(LUAC_INTSIZE as u8);
    out.push(LUAC_SIZET_SIZE as u8);
    out.push(LUAC_INSTRUCTION_SIZE as u8);
    out.push(LUAC_NUMBER_SIZE as u8);
    out.push(0); // is lua_Number integral?  0 = floating point
}

fn dump_block(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(b);
}

fn dump_char(out: &mut Vec<u8>, x: u8) {
    out.push(x);
}

fn dump_int(out: &mut Vec<u8>, x: i32) {
    out.extend_from_slice(&x.to_le_bytes());
}

fn dump_size_t(out: &mut Vec<u8>, x: usize) -> Result<(), String> {
    // The header announces 8-byte size_t values.
    let x = u64::try_from(x).map_err(|_| "value too large for size_t".to_string())?;
    out.extend_from_slice(&x.to_le_bytes());
    Ok(())
}

fn dump_number(out: &mut Vec<u8>, x: f64) {
    out.extend_from_slice(&x.to_le_bytes());
}

/// Port of `DumpString`: `size_t` size including the trailing `'\0'`, or
/// zero for a null/absent string.
fn dump_string(out: &mut Vec<u8>, s: Option<&Rc<LuaStr>>) -> Result<(), String> {
    match s {
        None => dump_size_t(out, 0),
        Some(s) => {
            dump_size_t(out, s.bytes.len() + 1)?;
            dump_block(out, &s.bytes);
            out.push(0); // trailing '\0'
            Ok(())
        }
    }
}

/// Port of `DumpCode`.
fn dump_code(out: &mut Vec<u8>, f: &Proto) -> Result<(), String> {
    let n = i32::try_from(f.code.len()).map_err(|_| "code too large".to_string())?;
    dump_int(out, n);
    for i in &f.code {
        dump_block(out, &i.to_le_bytes());
    }
    Ok(())
}

/// Port of `DumpConstants`.
fn dump_constants(out: &mut Vec<u8>, f: &Proto) -> Result<(), String> {
    let n = i32::try_from(f.k.len()).map_err(|_| "too many constants".to_string())?;
    dump_int(out, n);
    for o in &f.k {
        dump_char(out, ttype(o) as u8);
        match o {
            Value::Nil => {}
            Value::Boolean(b) => dump_char(out, if *b { 1 } else { 0 }),
            Value::Number(x) => dump_number(out, *x),
            Value::Str(s) => dump_string(out, Some(s))?,
            _ => return Err("cannot dump constant of this type".to_string()),
        }
    }
    let np = i32::try_from(f.p.len()).map_err(|_| "too many nested functions".to_string())?;
    dump_int(out, np);
    for child in &f.p {
        dump_function(out, child, f.source.as_ref())?;
    }
    Ok(())
}

/// Port of `DumpDebug`.
fn dump_debug(out: &mut Vec<u8>, f: &Proto) -> Result<(), String> {
    let n = i32::try_from(f.lineinfo.len()).map_err(|_| "too many lines".to_string())?;
    dump_int(out, n);
    for line in &f.lineinfo {
        dump_int(out, *line);
    }
    let n = i32::try_from(f.locvars.len()).map_err(|_| "too many locals".to_string())?;
    dump_int(out, n);
    for lv in &f.locvars {
        dump_string(out, Some(&lv.varname))?;
        dump_int(out, lv.startpc as i32);
        dump_int(out, lv.endpc as i32);
    }
    let n = i32::try_from(f.upvalues.len()).map_err(|_| "too many upvalues".to_string())?;
    dump_int(out, n);
    for uv in &f.upvalues {
        dump_string(out, Some(uv))?;
    }
    Ok(())
}

/// Port of `DumpFunction`.  `parent` is the source of the enclosing function:
/// when a nested function shares it (same `Rc`) the source string is left out,
/// exactly like the reference implementation.
fn dump_function(
    out: &mut Vec<u8>,
    f: &Proto,
    parent: Option<&Rc<LuaStr>>,
) -> Result<(), String> {
    let inherit_source = match (f.source.as_ref(), parent) {
        (Some(src), Some(p)) => Rc::ptr_eq(src, p),
        _ => false,
    };
    if inherit_source {
        dump_string(out, None)?;
    } else {
        dump_string(out, f.source.as_ref())?;
    }
    dump_int(out, f.linedefined);
    dump_int(out, f.lastlinedefined);
    dump_char(out, f.nups);
    dump_char(out, f.numparams);
    dump_char(out, f.is_vararg);
    dump_char(out, f.maxstacksize);
    dump_code(out, f)?;
    dump_constants(out, f)?;
    dump_debug(out, f)?;
    Ok(())
}

/// Dumps `proto` into a binary chunk (port of `luaU_dump` with `strip == 0`).
pub fn lua_u_dump(proto: &Proto) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    lua_u_header(&mut out);
    dump_function(&mut out, proto, None)?;
    Ok(out)
}
