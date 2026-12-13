//! `lua_object.rs` -- port of `java/src/kurumi/LuaObject.java`
//!
//! Some generic functions over Lua objects: tagged values, prototypes,
//! closures, userdata and string formatting helpers.

use std::cell::RefCell;
use std::rc::Rc;

use crate::lua::*;
use crate::lua_conf;
use crate::lua_state::LuaState;
use crate::lua_string::LuaStr;
use crate::lua_table::Table;

/// tags for values visible from Lua
pub const LAST_TAG: i32 = LUA_TTHREAD;
pub const NUM_TAGS: usize = (LAST_TAG + 1) as usize;

/// Extra tags for non-values (kept for parity with the Java sources)
pub const LUA_TPROTO: i32 = LAST_TAG + 1;
pub const LUA_TUPVAL: i32 = LAST_TAG + 2;
pub const LUA_TDEADKEY: i32 = LAST_TAG + 3;

// masks for new-style vararg
pub const VARARG_HASARG: u8 = 1;
pub const VARARG_ISVARARG: u8 = 2;
pub const VARARG_NEEDSARG: u8 = 4;

/// A Lua value (port of `TValue`).
#[derive(Clone)]
pub enum Value {
    Nil,
    Boolean(bool),
    Number(f64),
    Str(Rc<LuaStr>),
    Table(Rc<RefCell<Table>>),
    Function(Rc<Closure>),
    LightUserData(usize),
    UserData(Rc<RefCell<UserData>>),
    Thread(Rc<RefCell<LuaState>>),
}

impl Default for Value {
    fn default() -> Self {
        Value::Nil
    }
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Nil => write!(f, "nil"),
            Value::Boolean(b) => write!(f, "{}", b),
            Value::Number(n) => write!(f, "{}", n),
            Value::Str(s) => write!(f, "{:?}", s.to_string_lossy()),
            Value::Table(t) => write!(f, "table: {:p}", Rc::as_ptr(t)),
            Value::Function(c) => write!(f, "function: {:p}", Rc::as_ptr(c)),
            Value::LightUserData(p) => write!(f, "userdata: 0x{:x}", p),
            Value::UserData(u) => write!(f, "userdata: {:p}", Rc::as_ptr(u)),
            Value::Thread(t) => write!(f, "thread: {:p}", Rc::as_ptr(t)),
        }
    }
}

impl Value {
    pub fn string(s: Rc<LuaStr>) -> Value {
        Value::Str(s)
    }
}

// ** Macros to test type

pub fn ttype(o: &Value) -> i32 {
    match o {
        Value::Nil => LUA_TNIL,
        Value::Boolean(_) => LUA_TBOOLEAN,
        Value::Number(_) => LUA_TNUMBER,
        Value::Str(_) => LUA_TSTRING,
        Value::Table(_) => LUA_TTABLE,
        Value::Function(_) => LUA_TFUNCTION,
        Value::LightUserData(_) => LUA_TLIGHTUSERDATA,
        Value::UserData(_) => LUA_TUSERDATA,
        Value::Thread(_) => LUA_TTHREAD,
    }
}

pub fn ttisnil(o: &Value) -> bool {
    matches!(o, Value::Nil)
}
pub fn ttisnumber(o: &Value) -> bool {
    matches!(o, Value::Number(_))
}
pub fn ttisstring(o: &Value) -> bool {
    matches!(o, Value::Str(_))
}
pub fn ttistable(o: &Value) -> bool {
    matches!(o, Value::Table(_))
}
pub fn ttisfunction(o: &Value) -> bool {
    matches!(o, Value::Function(_))
}
pub fn ttisboolean(o: &Value) -> bool {
    matches!(o, Value::Boolean(_))
}
pub fn ttisuserdata(o: &Value) -> bool {
    matches!(o, Value::UserData(_))
}
pub fn ttisthread(o: &Value) -> bool {
    matches!(o, Value::Thread(_))
}
pub fn ttislightuserdata(o: &Value) -> bool {
    matches!(o, Value::LightUserData(_))
}

// ** Macros to access values

pub fn nvalue(o: &Value) -> f64 {
    match o {
        Value::Number(n) => *n,
        _ => panic!("nvalue: value is not a number"),
    }
}

pub fn bvalue(o: &Value) -> bool {
    match o {
        Value::Boolean(b) => *b,
        _ => panic!("bvalue: value is not a boolean"),
    }
}

pub fn svalue(o: &Value) -> Rc<LuaStr> {
    match o {
        Value::Str(s) => s.clone(),
        _ => panic!("svalue: value is not a string"),
    }
}

pub fn hvalue(o: &Value) -> Rc<RefCell<Table>> {
    match o {
        Value::Table(t) => t.clone(),
        _ => panic!("hvalue: value is not a table"),
    }
}

pub fn clvalue(o: &Value) -> Rc<Closure> {
    match o {
        Value::Function(c) => c.clone(),
        _ => panic!("clvalue: value is not a function"),
    }
}

pub fn uvalue(o: &Value) -> Rc<RefCell<UserData>> {
    match o {
        Value::UserData(u) => u.clone(),
        _ => panic!("uvalue: value is not userdata"),
    }
}

pub fn pvalue(o: &Value) -> usize {
    match o {
        Value::LightUserData(p) => *p,
        _ => panic!("pvalue: value is not light userdata"),
    }
}

pub fn thvalue(o: &Value) -> Rc<RefCell<LuaState>> {
    match o {
        Value::Thread(t) => t.clone(),
        _ => panic!("thvalue: value is not a thread"),
    }
}

pub fn l_isfalse(o: &Value) -> bool {
    match o {
        Value::Nil => true,
        Value::Boolean(b) => !*b,
        _ => false,
    }
}

pub fn iscollectable(o: &Value) -> bool {
    ttype(o) >= LUA_TSTRING
}

pub fn iscfunction(o: &Value) -> bool {
    matches!(o, Value::Function(c) if c.is_c)
}

pub fn islfunction(o: &Value) -> bool {
    matches!(o, Value::Function(c) if !c.is_c)
}

/// Pointer identity of collectable values (used by `luaO_rawequalObj`).
pub fn gc_id(o: &Value) -> Option<usize> {
    match o {
        Value::Str(s) => Some(Rc::as_ptr(s) as *const u8 as usize),
        Value::Table(t) => Some(Rc::as_ptr(t) as *const u8 as usize),
        Value::Function(c) => Some(Rc::as_ptr(c) as *const u8 as usize),
        Value::UserData(u) => Some(Rc::as_ptr(u) as *const u8 as usize),
        Value::Thread(t) => Some(Rc::as_ptr(t) as *const u8 as usize),
        _ => None,
    }
}

pub fn lua_o_rawequalobj(t1: &Value, t2: &Value) -> bool {
    if ttype(t1) != ttype(t2) {
        return false;
    }
    match t1 {
        Value::Nil => true,
        Value::Number(n1) => lua_conf::luai_numeq(*n1, nvalue(t2)),
        Value::Boolean(b1) => *b1 == bvalue(t2),
        Value::LightUserData(p1) => *p1 == pvalue(t2),
        Value::Str(s1) => match t2 {
            Value::Str(s2) => s1.bytes == s2.bytes,
            _ => false,
        },
        _ => gc_id(t1) == gc_id(t2),
    }
}

// ** Prototypes

#[derive(Clone)]
pub struct LocVar {
    pub varname: Rc<LuaStr>,
    pub startpc: usize, /* first point where variable is active */
    pub endpc: usize,   /* first point where variable is dead */
}

/// Function prototypes (port of `LuaObject.Proto`).
pub struct Proto {
    pub k: Vec<Value>, /* constants used by the function */
    pub code: Vec<u32>,
    pub p: Vec<Rc<Proto>>, /* functions defined inside the function */
    pub lineinfo: Vec<i32>, /* map from opcodes to source lines */
    pub locvars: Vec<LocVar>,
    pub upvalues: Vec<Rc<LuaStr>>, /* upvalue names */
    pub source: Option<Rc<LuaStr>>,
    pub linedefined: i32,
    pub lastlinedefined: i32,
    pub nups: u8,
    pub numparams: u8,
    pub is_vararg: u8,
    pub maxstacksize: u8,
}

impl Clone for Proto {
    fn clone(&self) -> Proto {
        Proto {
            k: self.k.clone(),
            code: self.code.clone(),
            p: self.p.clone(),
            lineinfo: self.lineinfo.clone(),
            locvars: self.locvars.clone(),
            upvalues: self.upvalues.clone(),
            source: self.source.clone(),
            linedefined: self.linedefined,
            lastlinedefined: self.lastlinedefined,
            nups: self.nups,
            numparams: self.numparams,
            is_vararg: self.is_vararg,
            maxstacksize: self.maxstacksize,
        }
    }
}
impl Proto {
    pub fn new() -> Proto {
        Proto {
            k: Vec::new(),
            code: Vec::new(),
            p: Vec::new(),
            lineinfo: Vec::new(),
            locvars: Vec::new(),
            upvalues: Vec::new(),
            source: None,
            linedefined: 0,
            lastlinedefined: 0,
            nups: 0,
            numparams: 0,
            is_vararg: 0,
            maxstacksize: 0,
        }
    }

    pub fn sizecode(&self) -> usize {
        self.code.len()
    }
    pub fn sizek(&self) -> usize {
        self.k.len()
    }
    pub fn sizep(&self) -> usize {
        self.p.len()
    }
    pub fn sizelineinfo(&self) -> usize {
        self.lineinfo.len()
    }
    pub fn sizelocvars(&self) -> usize {
        self.locvars.len()
    }
    pub fn sizeupvalues(&self) -> usize {
        self.upvalues.len()
    }
}

// ** Closures

/// Port of `LuaObject.Closure` (C and Lua closures in a single structure).
pub struct Closure {
    pub is_c: bool,
    pub env: RefCell<Option<Rc<RefCell<Table>>>>,
    /* C closure */
    pub c: Option<CFunction>,
    pub upvalue: Vec<Value>,
    /* Lua closure */
    pub p: Option<Rc<Proto>>,
    pub upvals: Vec<Rc<RefCell<Value>>>,
}

impl Closure {
    pub fn new_c(f: CFunction, env: Option<Rc<RefCell<Table>>>) -> Closure {
        Closure {
            is_c: true,
            env: RefCell::new(env),
            c: Some(f),
            upvalue: Vec::new(),
            p: None,
            upvals: Vec::new(),
        }
    }

    pub fn new_lua(p: Rc<Proto>, env: Option<Rc<RefCell<Table>>>) -> Closure {
        let n = p.nups as usize;
        let mut upvals = Vec::with_capacity(n);
        for _ in 0..n {
            upvals.push(Rc::new(RefCell::new(Value::Nil)));
        }
        Closure {
            is_c: false,
            env: RefCell::new(env),
            c: None,
            upvalue: Vec::new(),
            p: Some(p),
            upvals,
        }
    }

    pub fn is_c(&self) -> bool {
        self.is_c
    }

    pub fn nupvalues(&self) -> usize {
        if self.is_c {
            self.upvalue.len()
        } else {
            self.upvals.len()
        }
    }
}

// ** Userdata

pub enum UserDataKind {
    Bytes(Vec<u8>),
    Any(Box<dyn std::any::Any>),
}

pub struct UserData {
    pub data: UserDataKind,
    pub metatable: Option<Rc<RefCell<Table>>>,
    pub env: Option<Rc<RefCell<Table>>>,
}

impl UserData {
    pub fn new_bytes(data: Vec<u8>) -> UserData {
        UserData {
            data: UserDataKind::Bytes(data),
            metatable: None,
            env: None,
        }
    }

    pub fn new_any(data: Box<dyn std::any::Any>) -> UserData {
        UserData {
            data: UserDataKind::Any(data),
            metatable: None,
            env: None,
        }
    }

    pub fn len(&self) -> usize {
        match &self.data {
            UserDataKind::Bytes(b) => b.len(),
            UserDataKind::Any(_) => 0,
        }
    }
}

// ** Conversions

/// Port of `LuaObject.luaO_str2d`: converts a string (as bytes) to a number.
pub fn lua_o_str2d(s: &[u8]) -> Option<f64> {
    let (mut result, mut consumed) = lua_conf::lua_str2number(s);
    if consumed == 0 {
        return None;
    }
    if consumed < s.len() && (s[consumed] == b'x' || s[consumed] == b'X') {
        // maybe an hexadecimal constant?
        if let Some((v, c)) = crate::clib::strtoul16(s) {
            result = v as f64;
            consumed = c;
        }
    }
    while consumed < s.len() && crate::clib::isspace(s[consumed]) {
        consumed += 1;
    }
    if consumed != s.len() {
        return None; // invalid trailing characters
    }
    Some(result)
}

/// Port of `LuaObject.luaO_chunkid`: builds a printable short source name.
pub fn lua_o_chunkid(source: &[u8]) -> String {
    lua_o_chunkid_n(source, crate::lua_conf::LUA_IDSIZE)
}

/// Port of `LuaObject.luaO_chunkid` with an explicit buffer length.
pub fn lua_o_chunkid_n(source: &[u8], idsize: usize) -> String {
    let mut out = String::new();
    if source.first() == Some(&b'=') {
        let rest = &source[1..];
        let bytes = if rest.len() > idsize - 1 {
            &rest[..idsize - 1]
        } else {
            rest
        };
        out.push_str(&String::from_utf8_lossy(bytes));
    } else if source.first() == Some(&b'@') {
        let src = &source[1..];
        let bufflen = (idsize as i32 - (" '...' ".len() + 1) as i32).max(0) as usize;
        let l = src.len();
        if l > bufflen {
            out.push_str("...");
            out.push_str(&String::from_utf8_lossy(&src[l - bufflen..]));
        } else {
            out.push_str(&String::from_utf8_lossy(src));
        }
    } else {
        // out = [string "string"]
        let len = source
            .iter()
            .position(|&c| c == b'\n' || c == b'\r')
            .unwrap_or(source.len());
        let mut bufflen = (idsize as i32 - (" [string \"...\"] ".len() + 1) as i32).max(0) as usize;
        if bufflen == 0 {
            bufflen = 1;
        }
        let len = len.min(bufflen);
        out.push_str("[string \"");
        if len < source.len() {
            out.push_str(&String::from_utf8_lossy(&source[..len]));
            out.push_str("...");
        } else {
            out.push_str(&String::from_utf8_lossy(source));
        }
        out.push_str("\"]");
    }
    out
}

// ** Formatting helpers

/// Argument to `luaO_pushvfstring`.
pub enum FmtArg<'a> {
    Str(&'a str),
    String(Rc<LuaStr>),
    Int(i32),
    Num(f64),
    Char(u8),
    Ptr(usize),
}

/// Port of `LuaObject.luaO_pushvfstring`: formats only `%s`, `%c`, `%d`,
/// `%f`, `%p` and `%%`, then pushes the resulting string on the stack.
pub fn lua_o_pushvfstring(L: &mut LuaState, fmt: &str, args: &[FmtArg]) -> Rc<LuaStr> {
    let mut out: Vec<u8> = Vec::new();
    let bytes = fmt.as_bytes();
    let mut i = 0;
    let mut ai = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        i += 1;
        let c = if i < bytes.len() { bytes[i] } else { 0 };
        match c {
            b's' => {
                if let Some(a) = args.get(ai) {
                    match a {
                        FmtArg::Str(s) => out.extend_from_slice(s.as_bytes()),
                        FmtArg::String(s) => out.extend_from_slice(&s.bytes),
                        FmtArg::Int(n) => out.extend_from_slice(n.to_string().as_bytes()),
                        FmtArg::Num(n) => out.extend_from_slice(lua_conf::lua_number2str(*n).as_bytes()),
                        FmtArg::Char(ch) => out.push(*ch),
                        FmtArg::Ptr(p) => out.extend_from_slice(format!("0x{:08x}", p).as_bytes()),
                    }
                } else {
                    out.extend_from_slice(b"(null)");
                }
                ai += 1;
            }
            b'c' => {
                if let Some(FmtArg::Char(ch)) = args.get(ai) {
                    out.push(*ch);
                } else if let Some(FmtArg::Int(n)) = args.get(ai) {
                    out.push(*n as u8);
                }
                ai += 1;
            }
            b'd' => {
                if let Some(FmtArg::Int(n)) = args.get(ai) {
                    out.extend_from_slice(n.to_string().as_bytes());
                }
                ai += 1;
            }
            b'f' => {
                if let Some(FmtArg::Num(n)) = args.get(ai) {
                    out.extend_from_slice(lua_conf::lua_number2str(*n).as_bytes());
                }
                ai += 1;
            }
            b'p' => {
                if let Some(a) = args.get(ai) {
                    let p = match a {
                        FmtArg::Ptr(p) => *p,
                        FmtArg::Str(s) => s.as_ptr() as usize,
                        FmtArg::String(s) => Rc::as_ptr(s) as *const u8 as usize,
                        FmtArg::Int(n) => *n as usize,
                        FmtArg::Num(n) => n.to_bits() as usize,
                        FmtArg::Char(c) => *c as usize,
                    };
                    out.extend_from_slice(format!("0x{:08x}", p).as_bytes());
                }
                ai += 1;
            }
            b'%' => out.push(b'%'),
            _ => {
                out.push(b'%');
                if c != 0 {
                    out.push(c);
                }
            }
        }
        i += 1;
    }
    let s = Rc::new(LuaStr::new(out));
    L.push(Value::Str(s.clone()));
    s
}

/// Port of `LuaObject.luaO_pushfstring`.
pub fn lua_o_pushfstring(L: &mut LuaState, fmt: &str, args: &[FmtArg]) -> Rc<LuaStr> {
    lua_o_pushvfstring(L, fmt, args)
}

// ** Small numeric helpers

pub fn twoto(x: i32) -> i32 {
    1 << x
}

pub fn ceillog2(x: i32) -> i32 {
    lua_o_log2((x - 1) as u32) + 1
}

/// Converts an integer to a "floating point byte": `(eeeeexxx)`.
pub fn lua_o_int2fb(x: i32) -> i32 {
    let mut x = x;
    let mut e = 0;
    while x >= 16 {
        x = (x + 1) >> 1;
        e += 1;
    }
    if x < 8 {
        x
    } else {
        ((e + 1) << 3) | (x - 8)
    }
}

/// Converts back.
pub fn lua_o_fb2int(x: i32) -> i32 {
    let e = (x >> 3) & 31;
    if e == 0 {
        x
    } else {
        ((x & 7) + 8) << (e - 1)
    }
}



pub fn lua_o_log2(mut x: u32) -> i32 {
    let mut l = -1;
    while x >= 256 {
        l += 8;
        x >>= 8;
    }
    let t = if x == 0 {
        0
    } else {
        (x as f64).log2().floor() as i32
    };
    l + t
}
