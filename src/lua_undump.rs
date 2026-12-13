//! `lua_undump.rs` -- port of `java/src/kurumi/LuaUndump.java`
//!
//! Loads precompiled chunks in the Lua 5.1 binary format and pushes the
//! resulting closure on the stack.
//!
//! The reader accepts any little-endian Lua 5.1 chunk whose `int` is 4 bytes
//! and whose `lua_Number` is an 8-byte IEEE-754 double, i.e. the chunks
//! written by this port and by a standard 32- or 64-bit Lua 5.1 `luac`
//! (a 64-bit build uses `sizeof(size_t) == 8`, a 32-bit one `4`).  Following
//! `lundump.c`, the sizes of the string values are stored as `size_t`, while
//! all vector counts are plain `int`.

use std::rc::Rc;

use crate::lua::*;
use crate::lua_conf::LUAI_MAXCCALLS;
use crate::lua_func::lua_f_new_lclosure;
use crate::lua_limits::MAXSTACK;
use crate::lua_object::{LocVar, Proto, Value, VARARG_HASARG, VARARG_NEEDSARG};
use crate::lua_opcodes::OpCode;
use crate::lua_state::LuaState;
use crate::lua_string::{lua_s_newliteral, lua_s_newlstr, LuaStr};

/// Version byte of Lua 5.1 binary chunks.
pub const LUAC_VERSION: u8 = 0x51;
/// Official format byte.
pub const LUAC_FORMAT: u8 = 0x00;
/// Size of the binary chunk header.
pub const LUAC_HEADERSIZE: usize = 12;

/// Reader over the chunk bytes.
struct Loader<'a> {
    buff: &'a [u8],
    pos: usize,
    /* sizes taken from the header */
    size_t_size: usize,
    instruction_size: usize,
    /* printable name used in error messages */
    name: String,
}

impl<'a> Loader<'a> {
    fn new(buff: &'a [u8], name: String) -> Loader<'a> {
        Loader {
            buff,
            pos: 0,
            size_t_size: 8,
            instruction_size: 4,
            name,
        }
    }

    /// Builds a Java-style error message:
    /// `<name>: <why> in precompiled chunk`.
    fn err(&self, why: &str) -> String {
        format!("{}: {} in precompiled chunk", self.name, why)
    }

    fn read_block(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = match self.pos.checked_add(n) {
            Some(e) => e,
            None => return Err(self.err("unexpected end")),
        };
        if end > self.buff.len() {
            return Err(self.err("unexpected end"));
        }
        let b = &self.buff[self.pos..end];
        self.pos = end;
        Ok(b)
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.read_block(1)?[0])
    }

    /// Port of `LoadInt` (a 4-byte `int`; negative values are rejected).
    fn load_int(&mut self) -> Result<i32, String> {
        let b = self.read_block(4)?;
        let x = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        if x < 0 {
            Err(self.err("bad integer"))
        } else {
            Ok(x)
        }
    }

    /// Port of `LoadVar(S, size_t)`.
    fn load_size_t(&mut self) -> Result<usize, String> {
        match self.size_t_size {
            4 => {
                let b = self.read_block(4)?;
                Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            }
            8 => {
                let b = self.read_block(8)?;
                let v = u64::from_le_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ]);
                match usize::try_from(v) {
                    Ok(v) => Ok(v),
                    Err(_) => Err(self.err("bad integer")),
                }
            }
            _ => Err(self.err("size mismatch")),
        }
    }

    /// Port of `LoadNumber` (an 8-byte `lua_Number`; the header guaranteed
    /// this size).
    fn load_number(&mut self) -> Result<f64, String> {
        let b = self.read_block(8)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    /// Port of `LoadString`: a `size_t` size including the trailing `'\0'`
    /// (zero means a null string).
    fn load_string(&mut self) -> Result<Option<Rc<LuaStr>>, String> {
        let size = self.load_size_t()?;
        if size == 0 {
            return Ok(None);
        }
        let bytes = self.read_block(size)?;
        let len = size - 1; // remove trailing '\0'
        Ok(Some(lua_s_newlstr(&bytes[..len])))
    }

    /// Makes sure the buffer still contains at least `n * elem` bytes before
    /// reserving a vector, so that a corrupt count cannot make us allocate
    /// gigabytes.
    fn check_count(&self, n: i32, elem: usize) -> Result<usize, String> {
        let n = n as usize;
        let need = match n.checked_mul(elem) {
            Some(v) => v,
            None => return Err(self.err("bad integer")),
        };
        let left = self.buff.len().saturating_sub(self.pos);
        if need > left {
            return Err(self.err("unexpected end"));
        }
        Ok(n)
    }

    /// Port of `LoadHeader`; the individual fields are checked separately so
    /// that the reason for a rejected chunk is reported precisely.
    fn load_header(&mut self) -> Result<(), String> {
        let head = self.read_block(LUAC_HEADERSIZE)?;
        if &head[0..4] != LUA_SIGNATURE.as_bytes() {
            return Err(self.err("bad header"));
        }
        if head[4] != LUAC_VERSION {
            return Err(self.err("version mismatch"));
        }
        if head[5] != LUAC_FORMAT {
            return Err(self.err("format mismatch"));
        }
        if head[6] != 1 {
            /* not little endian */
            return Err(self.err("bad header"));
        }
        let int_size = head[7] as usize;
        let size_t_size = head[8] as usize;
        let instruction_size = head[9] as usize;
        let number_size = head[10] as usize;
        let integral = head[11];
        if int_size != 4
            || (size_t_size != 4 && size_t_size != 8)
            || (instruction_size != 4 && instruction_size != 8)
            || number_size != 8
        {
            return Err(self.err("size mismatch"));
        }
        if integral != 0 {
            /* lua_Number must be a floating-point type */
            return Err(self.err("bad header"));
        }
        self.size_t_size = size_t_size;
        self.instruction_size = instruction_size;
        Ok(())
    }

    /// Port of `LoadCode`.
    fn load_code(&mut self) -> Result<Vec<u32>, String> {
        let n = self.load_int()?;
        let n = self.check_count(n, self.instruction_size)?;
        let mut code = Vec::with_capacity(n);
        for _ in 0..n {
            if self.instruction_size == 4 {
                let b = self.read_block(4)?;
                code.push(u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            } else {
                /* Some builds (and the Java original) use 8-byte slots for
                 * instructions; only the low 32 bits are meaningful. */
                let b = self.read_block(8)?;
                let v = u64::from_le_bytes([
                    b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                ]);
                match u32::try_from(v) {
                    Ok(i) => code.push(i),
                    Err(_) => return Err(self.err("bad code")),
                }
            }
        }
        Ok(code)
    }

    /// Port of `LoadConstants`.
    fn load_constants(
        &mut self,
        parent_source: Option<Rc<LuaStr>>,
        depth: i32,
    ) -> Result<(Vec<Value>, Vec<Rc<Proto>>), String> {
        let n = self.load_int()?;
        let n = self.check_count(n, 1)?;
        let mut k = Vec::with_capacity(n);
        for _ in 0..n {
            let t = self.read_u8()? as i32;
            let v = match t {
                LUA_TNIL => Value::Nil,
                LUA_TBOOLEAN => Value::Boolean(self.read_u8()? != 0),
                LUA_TNUMBER => Value::Number(self.load_number()?),
                LUA_TSTRING => match self.load_string()? {
                    Some(s) => Value::Str(s),
                    None => return Err(self.err("bad constant")),
                },
                _ => return Err(self.err("bad constant")),
            };
            k.push(v);
        }
        let np = self.load_int()?;
        let np = self.check_count(np, 1)?;
        let mut p = Vec::with_capacity(np);
        for _ in 0..np {
            p.push(Rc::new(
                self.load_function(parent_source.clone(), depth + 1)?,
            ));
        }
        Ok((k, p))
    }

    /// Port of `LoadDebug`.
    fn load_debug(&mut self, f: &mut Proto) -> Result<(), String> {
        let n = self.load_int()?;
        let n = self.check_count(n, 4)?;
        let mut lineinfo = Vec::with_capacity(n);
        for _ in 0..n {
            lineinfo.push(self.load_int()?);
        }
        f.lineinfo = lineinfo;

        let n = self.load_int()?;
        let n = self.check_count(n, 1)?;
        let mut locvars = Vec::with_capacity(n);
        for _ in 0..n {
            let varname = match self.load_string()? {
                Some(s) => s,
                None => lua_s_newliteral(""),
            };
            let startpc = self.load_int()? as usize;
            let endpc = self.load_int()? as usize;
            locvars.push(LocVar {
                varname,
                startpc,
                endpc,
            });
        }
        f.locvars = locvars;

        let n = self.load_int()?;
        let n = self.check_count(n, 1)?;
        let mut upvalues = Vec::with_capacity(n);
        for _ in 0..n {
            upvalues.push(match self.load_string()? {
                Some(s) => s,
                None => lua_s_newliteral(""),
            });
        }
        f.upvalues = upvalues;
        Ok(())
    }

    /// Port of `LoadFunction`.
    fn load_function(
        &mut self,
        parent_source: Option<Rc<LuaStr>>,
        depth: i32,
    ) -> Result<Proto, String> {
        if depth > LUAI_MAXCCALLS {
            return Err(self.err("code too deep"));
        }
        let mut f = Proto::new();
        f.source = match self.load_string()? {
            Some(s) => Some(s),
            None => parent_source,
        };
        f.linedefined = self.load_int()?;
        f.lastlinedefined = self.load_int()?;
        f.nups = self.read_u8()?;
        f.numparams = self.read_u8()?;
        f.is_vararg = self.read_u8()?;
        f.maxstacksize = self.read_u8()?;
        f.code = self.load_code()?;
        let (k, p) = self.load_constants(f.source.clone(), depth)?;
        f.k = k;
        f.p = p;
        self.load_debug(&mut f)?;
        if !check_code(&f) {
            return Err(self.err("bad code"));
        }
        Ok(f)
    }
}

/// Local subset of `luaG_checkcode`/`precheck`: the invariants that every
/// valid `Proto` must satisfy.  (The full symbolic-execution checker lives in
/// `lua_debug.rs` but is private to that module.)
fn check_code(f: &Proto) -> bool {
    if f.maxstacksize as i32 > MAXSTACK {
        return false;
    }
    if f.numparams as i32 + (f.is_vararg & VARARG_HASARG) as i32 > f.maxstacksize as i32 {
        return false;
    }
    if (f.is_vararg & VARARG_NEEDSARG) != 0 && (f.is_vararg & VARARG_HASARG) == 0 {
        return false;
    }
    if f.upvalues.len() > f.nups as usize {
        return false;
    }
    if !f.lineinfo.is_empty() && f.lineinfo.len() != f.code.len() {
        return false;
    }
    /* The last instruction must be a RETURN.  Compare the raw opcode field:
     * `get_opcode` panics on values >= NUM_OPCODES, which a corrupt chunk may
     * contain. */
    match f.code.last() {
        Some(&i) => (i & 0x3f) == OpCode::OP_RETURN as u32,
        None => false,
    }
}

/// Computes the chunk name used in error messages (port of the `luaU_undump`
/// prologue).
fn chunk_name(name: &str) -> String {
    let bytes = name.as_bytes();
    match bytes.first() {
        Some(b'@') | Some(b'=') => String::from_utf8_lossy(&bytes[1..]).into_owned(),
        Some(&b) if b == LUA_SIGNATURE.as_bytes()[0] => "binary string".to_string(),
        _ => name.to_string(),
    }
}

/// Port of `luaU_undump`: loads a binary chunk and pushes its closure.
pub fn lua_u_undump(L: &mut LuaState, buff: &[u8], name: &str) -> Result<(), String> {
    let mut s = Loader::new(buff, chunk_name(name));
    s.load_header()?;
    let proto = s.load_function(None, 0)?;
    let env = match &L.gt {
        Value::Table(t) => Some(t.clone()),
        _ => None,
    };
    let cl = lua_f_new_lclosure(Rc::new(proto), env);
    L.push(Value::Function(cl));
    Ok(())
}
