//! `lua_string.rs` -- port of `java/src/kurumi/LuaString.java`
//!
//! Lua strings are immutable byte strings.  The Java implementation keeps a
//! global string table and relies on interning; in Rust every string is an
//! `Rc<LuaStr>` whose equality and hashing are content based, which gives the
//! same observable semantics without a global string table.

use std::borrow::Cow;
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use crate::lua_object::{UserData, UserDataKind, Value};

/// An immutable Lua string (byte sequence).
#[derive(Debug)]
pub struct LuaStr {
    pub bytes: Vec<u8>,
    hash: u32,
}

pub type LuaStrRef = Rc<LuaStr>;

impl LuaStr {
    pub fn new(bytes: Vec<u8>) -> LuaStr {
        let mut h: u32 = bytes.len() as u32;
        let step = ((bytes.len() >> 5) + 1).max(1);
        let mut i = bytes.len();
        while i >= step {
            h = h ^ ((h << 5).wrapping_add(h >> 2).wrapping_add(bytes[i - 1] as u32));
            i -= step;
        }
        LuaStr { bytes, hash: h }
    }

    pub fn from_str(s: &str) -> LuaStr {
        LuaStr::new(s.as_bytes().to_vec())
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn to_string_lossy(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.bytes)
    }

    pub fn hash_value(&self) -> u32 {
        self.hash
    }
}

impl PartialEq for LuaStr {
    fn eq(&self, other: &LuaStr) -> bool {
        self.bytes == other.bytes
    }
}

impl Eq for LuaStr {}

impl Hash for LuaStr {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u32(self.hash);
    }
}

/// Port of `LuaString.luaS_newlstr`.
pub fn lua_s_newlstr(s: &[u8]) -> Rc<LuaStr> {
    Rc::new(LuaStr::new(s.to_vec()))
}

/// Port of `LuaString.luaS_new` (a NUL-terminated C string).
pub fn lua_s_new(s: &str) -> Rc<LuaStr> {
    Rc::new(LuaStr::from_str(s))
}

/// Port of `LuaString.luaS_newliteral`.
pub fn lua_s_newliteral(s: &str) -> Rc<LuaStr> {
    Rc::new(LuaStr::from_str(s))
}

/// Port of `LuaString.luaS_newudata` (byte buffer variant).
pub fn lua_s_newudata_bytes(s: usize, e: Option<Rc<RefCell<crate::lua_table::Table>>>) -> Rc<RefCell<UserData>> {
    Rc::new(RefCell::new(UserData {
        data: UserDataKind::Bytes(vec![0u8; s]),
        metatable: None,
        env: e,
    }))
}

/// Creates userdata holding an arbitrary Rust value.
pub fn lua_s_newudata_any(
    data: Box<dyn std::any::Any>,
    e: Option<Rc<RefCell<crate::lua_table::Table>>>,
) -> Rc<RefCell<UserData>> {
    Rc::new(RefCell::new(UserData {
        data: UserDataKind::Any(data),
        metatable: None,
        env: e,
    }))
}

impl Value {
    pub fn str_from(s: &str) -> Value {
        Value::Str(lua_s_new(s))
    }
}

/// Builds a Lua string from an error message: characters in the Latin-1 range
/// are stored as single bytes (Lua messages are byte strings; the lexer maps
/// raw bytes 0x80..0xFF to the corresponding `char`).
pub fn lua_s_from_latin1(msg: &str) -> Rc<LuaStr> {
    let mut bytes = Vec::with_capacity(msg.len());
    for ch in msg.chars() {
        let cp = ch as u32;
        if (0x80..=0xFF).contains(&cp) {
            bytes.push(cp as u8);
        } else {
            let mut buf = [0u8; 4];
            bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        }
    }
    Rc::new(LuaStr::new(bytes))
}
