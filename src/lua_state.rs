//! `lua_state.rs` -- port of `java/src/kurumi/LuaState.java`
//!
//! Global state and per-thread state.  The Java code models the C `lua_State`
//! with explicit stack indices; this port keeps the same representation: the
//! value stack is a `Vec<Value>` and `top` / `base` are indices into it.

use std::cell::{Ref, RefCell, RefMut};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use crate::lua::*;
use crate::lua_object::*;
use crate::lua_table::{lua_h_new, Table};
use crate::lua_tm::TM_N;

/// extra stack space to handle TM calls and some other extras
pub const EXTRA_STACK: usize = 5;
pub const BASIC_CI_SIZE: usize = 8;
pub const BASIC_STACK_SIZE: usize = (2 * LUA_MINSTACK) as usize;

/// Information about a call (port of `LuaState.CallInfo`).
#[derive(Clone)]
pub struct CallInfo {
    pub func: usize, /* function index in the stack */
    pub base: usize, /* base for this function */
    pub top: usize,  /* top for this function */
    pub savedpc: usize,
    pub nresults: i32, /* expected number of results from this function */
    pub tailcalls: i32,
}

impl CallInfo {
    pub fn new() -> CallInfo {
        CallInfo {
            func: 0,
            base: 0,
            top: 0,
            savedpc: 0,
            nresults: 0,
            tailcalls: 0,
        }
    }
}

impl Default for CallInfo {
    fn default() -> Self {
        CallInfo::new()
    }
}

/// `global state', shared by all threads of this state.
pub struct GlobalState {
    pub registry: Value,
    pub mt: Vec<Option<Rc<RefCell<Table>>>>, /* metatables for basic types */
    pub tmname: Vec<Option<Rc<crate::lua_string::LuaStr>>>, /* tag-method names */
    pub gcpause: i32,
    pub gcstepmul: i32,
    pub totalbytes: usize,
    pub gcstate: u8,
    pub panic: Option<CFunction>,
    pub mainthread: Weak<RefCell<LuaState>>,
    pub frealloc: Option<CFunction>,
}

impl GlobalState {
    pub fn new() -> GlobalState {
        GlobalState {
            registry: Value::Nil,
            mt: (0..NUM_TAGS).map(|_| None).collect(),
            tmname: (0..TM_N).map(|_| None).collect(),
            gcpause: crate::lua_conf::LUAI_GCPAUSE,
            gcstepmul: crate::lua_conf::LUAI_GCMUL,
            totalbytes: 0,
            gcstate: 0,
            panic: None,
            mainthread: Weak::new(),
            frealloc: None,
        }
    }
}

/// `per thread' state (port of `LuaState.lua_State`).
pub struct LuaState {
    pub stack: Vec<Value>,
    pub top: usize,  /* first free slot in the stack */
    pub base: usize, /* base of current function */
    pub frames: Vec<CallInfo>,
    pub ci: usize, /* call info for current function */
    pub global: Rc<RefCell<GlobalState>>,
    pub gt: Value,  /* table of globals */
    pub env: Value, /* temporary place for environments */
    pub status: i32,
    pub nccalls: i32,
    pub baseccalls: i32,
    pub hook: Option<LuaHook>,
    pub hookmask: u8,
    pub basehookcount: i32,
    pub hookcount: i32,
    pub allowhook: u8,
    pub errfunc: usize, /* current error handling function (stack index) */
    pub open_upvals: HashMap<usize, Rc<RefCell<Value>>>,
    pub self_ref: Weak<RefCell<LuaState>>,
    pub is_main: bool,
}

impl LuaState {
    /// Creates the initial (empty) main state; `lua_newstate` finishes it.
    pub fn new_state() -> LuaState {
        let g = Rc::new(RefCell::new(GlobalState::new()));
        LuaState {
            stack: vec![Value::Nil; BASIC_STACK_SIZE + EXTRA_STACK],
            top: 0,
            base: 0,
            frames: vec![CallInfo::new(); BASIC_CI_SIZE],
            ci: 0,
            global: g,
            gt: Value::Nil,
            env: Value::Nil,
            status: 0,
            nccalls: 0,
            baseccalls: 0,
            hook: None,
            hookmask: 0,
            basehookcount: 0,
            hookcount: 0,
            allowhook: 1,
            errfunc: 0,
            open_upvals: HashMap::new(),
            self_ref: Weak::new(),
            is_main: true,
        }
    }

    // ** accessors

    pub fn g(&self) -> Ref<'_, GlobalState> {
        self.global.borrow()
    }

    pub fn g_mut(&self) -> RefMut<'_, GlobalState> {
        self.global.borrow_mut()
    }

    #[inline]
    pub fn frame(&self) -> &CallInfo {
        &self.frames[self.ci]
    }

    #[inline]
    pub fn frame_mut(&mut self) -> &mut CallInfo {
        &mut self.frames[self.ci]
    }

    #[inline]
    pub fn current_base(&self) -> usize {
        self.frames[self.ci].base
    }

    #[inline]
    pub fn current_func(&self) -> usize {
        self.frames[self.ci].func
    }

    #[inline]
    pub fn current_top(&self) -> usize {
        self.frames[self.ci].top
    }

    pub fn set_current_top(&mut self, v: usize) {
        self.frames[self.ci].top = v;
    }

    pub fn savedpc(&self) -> usize {
        self.frames[self.ci].savedpc
    }

    pub fn set_savedpc(&mut self, pc: usize) {
        self.frames[self.ci].savedpc = pc;
    }

    /// The closure of the current call.
    pub fn ci_func(&self) -> Rc<Closure> {
        clvalue(&self.stack[self.frames[self.ci].func])
    }

    /// The closure of an arbitrary call info.
    pub fn func_of(&self, ci: usize) -> Rc<Closure> {
        clvalue(&self.stack[self.frames[ci].func])
    }

    pub fn is_lua_ci(&self, ci: usize) -> bool {
        let f = &self.stack[self.frames[ci].func];
        ttisfunction(f) && !clvalue(f).is_c
    }

    pub fn cur_func(&self) -> Rc<Closure> {
        self.ci_func()
    }

    pub fn cur_proto(&self) -> Option<Rc<Proto>> {
        self.ci_func().p.clone()
    }

    // ** stack manipulation

    #[inline]
    pub fn stack_get(&self, i: usize) -> Value {
        self.stack.get(i).cloned().unwrap_or(Value::Nil)
    }

    #[inline]
    pub fn stack_ref(&self, i: usize) -> &Value {
        self.stack.get(i).unwrap_or(&Value::Nil)
    }

    pub fn set_stack(&mut self, i: usize, v: Value) {
        if i >= self.stack.len() {
            self.stack.resize(i + 1, Value::Nil);
        }
        self.stack[i] = v;
    }

    /// Alias-aware register read (locals captured as upvalues live in cells).
    pub fn reg_get(&self, i: usize) -> Value {
        if let Some(cell) = self.open_upvals.get(&i) {
            return cell.borrow().clone();
        }
        self.stack_get(i)
    }

    /// Alias-aware register write.
    pub fn reg_set(&mut self, i: usize, v: Value) {
        if let Some(cell) = self.open_upvals.get(&i) {
            *cell.borrow_mut() = v.clone();
        }
        self.set_stack(i, v);
    }

    /// Makes sure there is room for `n` more slots above `top`.
    pub fn check_stack(&mut self, n: usize) {
        let need = self.top + n + 1;
        if need > self.stack.len() {
            self.stack.resize(need + EXTRA_STACK, Value::Nil);
        }
    }

    /// Pushes a value on the stack (used by C functions and API helpers).
    pub fn push(&mut self, v: Value) {
        let t = self.top;
        self.check_stack(1);
        self.set_stack(t, v);
        self.top = t + 1;
    }

    pub fn push_str(&mut self, s: &str) {
        self.push(Value::Str(crate::lua_string::lua_s_new(s)));
    }

    pub fn push_number(&mut self, n: f64) {
        self.push(Value::Number(n));
    }

    pub fn push_bool(&mut self, b: bool) {
        self.push(Value::Boolean(b));
    }

    pub fn push_nil(&mut self) {
        self.push(Value::Nil);
    }

    /// Number of values between `base` and `top`.
    #[inline]
    pub fn get_top(&self) -> i32 {
        (self.top - self.base) as i32
    }

    /// Upgrades the weak self reference (fails for states not in an `Rc`).
    pub fn self_rc(&self) -> Option<Rc<RefCell<LuaState>>> {
        self.self_ref.upgrade()
    }
}

/// Port of `LuaState.stack_init`.
pub fn stack_init(L: &mut LuaState) {
    L.frames = vec![CallInfo::new(); BASIC_CI_SIZE];
    L.ci = 0;
    L.frames[0].func = 0;
    L.frames[0].savedpc = 0;
    L.frames[0].nresults = 0;
    L.frames[0].tailcalls = 0;
    L.stack = vec![Value::Nil; BASIC_STACK_SIZE + EXTRA_STACK];
    L.top = 0;
    L.set_stack(0, Value::Nil); // `function' entry for this `ci'
    L.top = 1;
    L.base = 1;
    L.frames[0].base = 1;
    L.frames[0].top = L.top + LUA_MINSTACK as usize;
    L.check_stack(L.frames[0].top);
}

/// Port of `LuaState.f_luaopen`.
pub fn f_luaopen(L: &mut LuaState) {
    stack_init(L);
    L.gt = Value::Table(lua_h_new(0, 2)); // table of globals
    {
        let mut g = L.g_mut();
        g.registry = Value::Table(lua_h_new(0, 2)); // registry
        g.totalbytes = 0;
    }
    crate::lua_tm::lua_t_init(L);
    crate::lua_lex::lua_x_init(L);
    let mut g = L.g_mut();
    g.totalbytes = g.totalbytes.saturating_add(1024);
}

/// Port of `LuaState.lua_newstate`.
pub fn lua_newstate() -> Rc<RefCell<LuaState>> {
    let state = LuaState::new_state();
    let rc = Rc::new(RefCell::new(state));
    {
        let mut L = rc.borrow_mut();
        L.self_ref = Rc::downgrade(&rc);
        L.is_main = true;
        L.g_mut().mainthread = Rc::downgrade(&rc);
        L.g_mut().gcstate = 0;
        f_luaopen(&mut L);
    }
    rc
}

/// Port of `LuaState.luaE_newthread`.
pub fn lua_e_newthread(L: &mut LuaState) -> Rc<RefCell<LuaState>> {
    let child = Rc::new(RefCell::new(LuaState::new_state()));
    {
        let mut c = child.borrow_mut();
        c.self_ref = Rc::downgrade(&child);
        c.is_main = false;
        c.global = L.global.clone();
        c.gt = L.gt.clone();
        c.hookmask = L.hookmask;
        c.basehookcount = L.basehookcount;
        c.hook = L.hook;
        c.hookcount = L.basehookcount;
        stack_init(&mut c);
        c.status = 0;
    }
    crate::lua_conf::luai_userstatethread(L, &mut child.borrow_mut());
    child
}
