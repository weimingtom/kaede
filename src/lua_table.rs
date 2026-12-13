//! `lua_table.rs` -- port of `java/src/kurumi/LuaTable.java`
//!
//! Tables keep their elements in two parts: an array part (positive integer
//! keys stored contiguously) and a hash part.  The C implementation uses a
//! hand written chained scatter table; this port uses a `HashMap` from key to
//! an insertion ordered entry vector, which preserves the `next` traversal
//! guarantees (no key is visited twice; keys added during traversal may or
//! may not be visited).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::lua_object::{ttisnil, ttistable, Value, NUM_TAGS};
use crate::lua_string::LuaStr;

/// max size of array part is 2^MAXBITS
pub const MAXBITS: i32 = 26;
pub const MAXASIZE: i32 = 1 << MAXBITS;

/// A table key.  Numbers use their bit pattern (with `-0.0` normalised), and
/// object keys are compared by identity.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    Boolean(bool),
    Number(u64),
    Str(Rc<LuaStr>),
    Table(usize),
    Function(usize),
    UserData(usize),
    Thread(usize),
    LightUserData(usize),
}

fn ptr_id<T>(rc: &Rc<T>) -> usize {
    Rc::as_ptr(rc) as *const u8 as usize
}

pub fn key_of(v: &Value) -> Option<Key> {
    match v {
        Value::Nil => None,
        Value::Boolean(b) => Some(Key::Boolean(*b)),
        Value::Number(n) => {
            let n = if *n == 0.0 { 0.0 } else { *n };
            Some(Key::Number(n.to_bits()))
        }
        Value::Str(s) => Some(Key::Str(s.clone())),
        Value::Table(t) => Some(Key::Table(ptr_id(t))),
        Value::Function(c) => Some(Key::Function(ptr_id(c))),
        Value::UserData(u) => Some(Key::UserData(ptr_id(u))),
        Value::Thread(t) => Some(Key::Thread(ptr_id(t))),
        Value::LightUserData(p) => Some(Key::LightUserData(*p)),
    }
}

/// If `key` is a positive integer inside the array part, returns its
/// 0-based index.
fn array_index(key: &Value, sizearray: usize) -> Option<usize> {
    if let Value::Number(n) = key {
        let i = *n as i64;
        if i as f64 == *n && i >= 1 && (i as usize) <= sizearray {
            return Some(i as usize - 1);
        }
    }
    None
}

/// Port of `LuaObject.Table`.
pub struct Table {
    pub flags: u8, /* 1<<p means tagmethod(p) is not present */
    pub metatable: Option<Rc<RefCell<Table>>>,
    pub array: Vec<Value>,
    hash: HashMap<Key, usize>,
    entries: Vec<(Value, Value)>,
}

impl Table {
    pub fn new(narray: usize, nhash: usize) -> Table {
        Table {
            flags: 0xff,
            metatable: None,
            array: vec![Value::Nil; narray],
            hash: HashMap::with_capacity(nhash),
            entries: Vec::with_capacity(nhash),
        }
    }

    pub fn sizearray(&self) -> usize {
        self.array.len()
    }

    /// Port of `luaH_get`.
    pub fn get(&self, key: &Value) -> Value {
        if let Some(i) = array_index(key, self.array.len()) {
            return self.array[i].clone();
        }
        match key_of(key) {
            None => Value::Nil,
            Some(k) => match self.hash.get(&k) {
                Some(&idx) => self.entries[idx].1.clone(),
                None => Value::Nil,
            },
        }
    }

    /// Port of `luaH_getnum` (`key` is 1-based).
    pub fn get_num(&self, key: i32) -> Value {
        if key >= 1 && (key as usize) <= self.array.len() {
            return self.array[key as usize - 1].clone();
        }
        let k = Key::Number((key as f64).to_bits());
        match self.hash.get(&k) {
            Some(&idx) => self.entries[idx].1.clone(),
            None => Value::Nil,
        }
    }

    /// Port of `luaH_getstr`.
    pub fn get_str(&self, key: &Rc<LuaStr>) -> Value {
        match self.hash.get(&Key::Str(key.clone())) {
            Some(&idx) => self.entries[idx].1.clone(),
            None => Value::Nil,
        }
    }

    /// Port of `luaH_set`: inserts (or returns) the slot for `key`.
    pub fn set(&mut self, key: &Value, val: Value) -> Result<(), &'static str> {
        self.flags = 0;
        match key {
            Value::Nil => return Err("table index is nil"),
            Value::Number(n) if n.is_nan() => return Err("table index is NaN"),
            _ => {}
        }
        if let Some(i) = array_index(key, self.array.len()) {
            self.array[i] = val;
            return Ok(());
        }
        let k = key_of(key).unwrap();
        if let Some(&idx) = self.hash.get(&k) {
            self.entries[idx].1 = val;
        } else {
            let idx = self.entries.len();
            self.entries.push((key.clone(), val));
            self.hash.insert(k, idx);
        }
        Ok(())
    }

    /// Port of `luaH_setnum` (`key` is 1-based).
    pub fn set_num(&mut self, key: i32, val: Value) -> Result<(), &'static str> {
        self.flags = 0;
        if key >= 1 && (key as usize) <= self.array.len() {
            self.array[key as usize - 1] = val;
            return Ok(());
        }
        let nk = Key::Number((key as f64).to_bits());
        if let Some(&idx) = self.hash.get(&nk) {
            self.entries[idx].1 = val;
            return Ok(());
        }
        let idx = self.entries.len();
        self.entries.push((Value::Number(key as f64), val));
        self.hash.insert(nk, idx);
        Ok(())
    }

    /// Port of `luaH_setstr`.
    pub fn set_str(&mut self, key: &Rc<LuaStr>, val: Value) -> Result<(), &'static str> {
        self.flags = 0;
        let k = Key::Str(key.clone());
        if let Some(&idx) = self.hash.get(&k) {
            self.entries[idx].1 = val;
            return Ok(());
        }
        let idx = self.entries.len();
        self.entries.push((Value::Str(key.clone()), val));
        self.hash.insert(k, idx);
        Ok(())
    }

    /// Port of `luaH_resizearray` (only growing is required by the VM).
    pub fn resize_array(&mut self, nasize: usize) {
        if nasize <= self.array.len() {
            return;
        }
        let old = self.array.len();
        self.array.resize(nasize, Value::Nil);
        // migrate any integer keys that now fall inside the array part
        for i in old..nasize {
            let k = Key::Number(((i + 1) as f64).to_bits());
            if let Some(&idx) = self.hash.get(&k) {
                let v = std::mem::replace(&mut self.entries[idx].1, Value::Nil);
                self.array[i] = v;
                self.hash.remove(&k);
            }
        }
    }

    /// Port of `luaH_getn` (the `#` operator).
    pub fn getn(&self) -> i32 {
        let j = self.array.len();
        if j > 0 && ttisnil(&self.array[j - 1]) {
            // there is a boundary in the array part: (binary) search for it
            let mut i = 0usize;
            let mut jj = j;
            while jj - i > 1 {
                let m = (i + jj) / 2;
                if ttisnil(&self.array[m - 1]) {
                    jj = m;
                } else {
                    i = m;
                }
            }
            return i as i32;
        }
        if self.hash.is_empty() {
            return j as i32;
        }
        self.unbound_search(j)
    }

    fn unbound_search(&self, mut j: usize) -> i32 {
        let mut i = j;
        j += 1;
        while !ttisnil(&self.get_num(j as i32)) {
            i = j;
            j *= 2;
            if j > i32::MAX as usize {
                // overflow: table was built with bad purposes; linear search
                let mut i = 1;
                while !ttisnil(&self.get_num(i)) {
                    i += 1;
                }
                return i - 1;
            }
        }
        while j - i > 1 {
            let m = (i + j) / 2;
            if ttisnil(&self.get_num(m as i32)) {
                j = m;
            } else {
                i = m;
            }
        }
        i as i32
    }

    /// Traversal position of `key` in the array+entries space.
    fn find_pos(&self, key: &Value) -> Option<usize> {
        if let Some(i) = array_index(key, self.array.len()) {
            return Some(i);
        }
        let k = key_of(key)?;
        let idx = *self.hash.get(&k)?;
        Some(self.array.len() + idx)
    }

    /// Port of `luaH_next`.  Returns `Err(())` for an invalid key.
    pub fn next(&self, key: &Value) -> Result<Option<(Value, Value)>, ()> {
        let mut pos = if ttisnil(key) {
            0
        } else {
            match self.find_pos(key) {
                Some(p) => p + 1,
                None => return Err(()),
            }
        };
        while pos < self.array.len() {
            if !ttisnil(&self.array[pos]) {
                return Ok(Some((Value::Number((pos + 1) as f64), self.array[pos].clone())));
            }
            pos += 1;
        }
        let mut e = pos - self.array.len();
        while e < self.entries.len() {
            if !ttisnil(&self.entries[e].1) {
                return Ok(Some((self.entries[e].0.clone(), self.entries[e].1.clone())));
            }
            e += 1;
        }
        Ok(None)
    }
}

/// Port of `luaH_new`.
pub fn lua_h_new(narray: i32, nhash: i32) -> Rc<RefCell<Table>> {
    Rc::new(RefCell::new(Table::new(
        narray.max(0) as usize,
        nhash.max(0) as usize,
    )))
}

/// Port of `luaH_get` over an `Rc<RefCell<Table>>`.
pub fn lua_h_get(t: &Rc<RefCell<Table>>, key: &Value) -> Value {
    t.borrow().get(key)
}

/// Port of `luaH_getnum`.
pub fn lua_h_getnum(t: &Rc<RefCell<Table>>, key: i32) -> Value {
    t.borrow().get_num(key)
}

/// Port of `luaH_getstr`.
pub fn lua_h_getstr(t: &Rc<RefCell<Table>>, key: &Rc<LuaStr>) -> Value {
    t.borrow().get_str(key)
}

/// Port of `luaH_set`.
pub fn lua_h_set(t: &Rc<RefCell<Table>>, key: &Value, val: Value) -> Result<(), &'static str> {
    t.borrow_mut().set(key, val)
}

/// Port of `luaH_setnum`.
pub fn lua_h_setnum(t: &Rc<RefCell<Table>>, key: i32, val: Value) -> Result<(), &'static str> {
    t.borrow_mut().set_num(key, val)
}

/// Port of `luaH_setstr`.
pub fn lua_h_setstr(t: &Rc<RefCell<Table>>, key: &Rc<LuaStr>, val: Value) -> Result<(), &'static str> {
    t.borrow_mut().set_str(key, val)
}

/// Port of `luaH_resizearray`.
pub fn lua_h_resizearray(t: &Rc<RefCell<Table>>, nasize: usize) {
    t.borrow_mut().resize_array(nasize)
}

/// Port of `luaH_getn`.
pub fn lua_h_getn(t: &Rc<RefCell<Table>>) -> i32 {
    t.borrow().getn()
}

/// Port of `luaH_next`.
pub fn lua_h_next(t: &Rc<RefCell<Table>>, key: &Value) -> Result<Option<(Value, Value)>, ()> {
    t.borrow().next(key)
}

#[allow(dead_code)]
fn _assert_num_tags() {
    let _ = NUM_TAGS;
    let _ = ttistable;
}
