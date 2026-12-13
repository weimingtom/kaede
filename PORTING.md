# Porting guide: Kurumi Lua 5.1 (Java) → Rust

The crate is a binary crate; every module is declared in `src/main.rs`.  The
Java original lives in `../java/src/kurumi/`.  Keep module/file names and
function names close to the Java sources.

Read `src/lua_object.rs`, `src/lua_state.rs`, `src/lua_api.rs`,
`src/lua_aux_lib.rs` before writing library code.

## Core types

```rust
pub enum Value {
    Nil, Boolean(bool), Number(f64), Str(Rc<LuaStr>),
    Table(Rc<RefCell<Table>>), Function(Rc<Closure>),
    LightUserData(usize), UserData(Rc<RefCell<UserData>>),
    Thread(Rc<RefCell<LuaState>>),
}
```

`LuaStr { bytes: Vec<u8> }` — strings are byte strings (`Rc<LuaStr>`), equality
and hashing are content based.

`LuaState` is the per-thread state (stack, call frames).  All interpreter
functions take `&mut LuaState`.

Errors are values, not exceptions:

```rust
pub enum LuaError { Throw { status: i32, value: Value }, Yield }
pub type LuaResult<T> = Result<T, LuaError>;
```

C functions have the type `pub type CFunction = fn(&mut LuaState) -> LuaResult<i32>`.
The `i32` is the number of results left on the stack (0 = none).

## Common API (all take `&mut LuaState`)

Stack: `lua_gettop`, `lua_settop`, `lua_pushvalue`, `lua_remove`, `lua_insert`,
`lua_replace` (returns `LuaResult<()>`), `lua_checkstack`.

Push: `lua_pushnil`, `lua_pushnumber(f64)`, `lua_pushinteger(i32)`,
`lua_pushboolean(bool)`, `lua_pushstring(&str)`, `lua_pushlstring(&[u8])`,
`lua_pushcclosure(f, nup)`, `lua_pushcfunction(f)` (in `crate::lua`),
`lua_pushlightuserdata(usize)`.

Read: `lua_type` (`LUA_T*` constants from `crate::lua`), `lua_isnumber`,
`lua_isstring`, `lua_toboolean`, `lua_tonumber -> f64`, `lua_tointeger -> i32`,
`lua_tolstring -> Option<Rc<LuaStr>>`, `lua_objlen -> i32`,
`lua_touserdata -> Option<Rc<RefCell<UserData>>>`, `lua_tocfunction`.

Table access: `lua_getfield(L, idx, &str) -> LuaResult<()>`,
`lua_setfield(L, idx, &str) -> LuaResult<()>`,
`lua_gettable`, `lua_settable` (key/value on top),
`lua_rawget`, `lua_rawset`, `lua_rawgeti`, `lua_rawseti`,
`lua_next -> LuaResult<i32>`, `lua_getmetatable`, `lua_setmetatable`,
`lua_getfenv`, `lua_setfenv`.

Calls: `lua_call(L, nargs, nresults) -> LuaResult<()>`
(`LUA_MULTRET = -1`), `lua_pcall(L, nargs, nresults, errfunc) -> i32`.

Misc: `lua_concat(L, n)`, `lua_gc`, `lua_error(L) -> LuaError`.

Aux library (`src/lua_aux_lib.rs`): `lua_l_checkstring`, `lua_l_optstring`,
`lua_l_checknumber`, `lua_l_optnumber`, `lua_l_checkinteger`,
`lua_l_optinteger`, `lua_l_checktype`, `lua_l_checkany`,
`lua_l_argcheck(L, cond, narg, msg) -> LuaResult<()>`,
`lua_l_argerror(L, narg, msg) -> LuaError`,
`lua_l_error_msg(L, msg) -> LuaError`,
`lua_l_where(L, level)`, `lua_l_callmeta`, `lua_l_getmetafield`,
`lua_l_newmetatable`, `lua_l_checkudata(L, idx, tname) -> LuaResult<Rc<RefCell<UserData>>>`,
`lua_l_register(L, Some("name"), &[(&str, CFunction)]) -> LuaResult<()>`,
`lua_l_loadfile`, `lua_l_loadstring`, `lua_l_loadbuffer`,
`lua_l_ref`, `lua_l_unref`, `lua_l_gsub`, `LuaLBuffer` (push_result).

`lua_l_register` leaves the library table on the top of the stack.

## Idioms

Raise an error: `return Err(lua_l_error_msg(L, "message"))` or
`return Err(lua_l_argerror(L, 1, "table expected"))`.

Use `?` to propagate `LuaResult` errors.

Userdata: `lua_newuserdata_any(L, Box::new(MyState { .. }))` stores
`Box<dyn Any>`; retrieve with `lua_touserdata` and downcast:

```rust
let ud = lua_l_checkudata(L, 1, "FILE*")?;
let is_open = {
    let mut u = ud.borrow_mut();
    match &mut u.data {
        UserDataKind::Any(a) => a.downcast_mut::<MyState>().map(|s| s.open).unwrap_or(false),
        _ => false,
    }
};
```

Methods are registered in a metatable, typically as:
`lua_l_newmetatable(L, "MYLIB*")`, then `lua_pushcfunction(L, f)`,
`lua_setfield(L, -2, "meth")`, `lua_pushvalue(L, -1)`,
`lua_setfield(L, -2, "__index")`, `lua_pop(L, 1)`.

## Editing rules

* Only modify the files assigned to you.  Do not change shared core files
  (`lua_api.rs`, `lua_vm.rs`, ...); if an API is missing, implement the helper
  inside your own module.
* Build with `cargo build --manifest-path rust/Cargo.toml` from the workspace
  root (`D:\work_dsh\kaede`), or `cargo build` from `rust/`.  Rust is at
  `%USERPROFILE%\.cargo\bin`; prepend it to `PATH` in PowerShell:
  `$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"`.
* Run scripts with `rust\target\debug\lua.exe script.lua` (or `-e "code"`).
* Ignore compile errors located in files owned by other agents; report any
  change you believe the core needs.
