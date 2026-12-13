# kaede
[WIP] KopiLua (Kuuko / KuukoBack / Kurumi) rust port, by DeepSeek V4.1 Flash

## How to build
```
cargo --version
cargo 1.100.1 (3acc79c0c 2026-11-05)

rustc --version
rustc 1.100.1 (20ddd0171 2026-11-25)

cargo clean
cargo build
./target/debug/lua
```

# Kurumi Lua 5.1 — Rust port

A complete Rust port of the Java Lua 5.1 implementation in `../java/src/kurumi/`
(itself a port of the PUC-Rio C implementation, distributed here as the
`kurumi` package).

The crate produces two programs:

* `lua` — the stand-alone interpreter (`LuaProgram.java`)
* `luac` — the bytecode compiler/lister (`LuacProgram.java`)

and a library (`kurumi`) exposing the same modules as the Java sources.

## Building

Requires a Rust toolchain (edition 2021, no external crates).

```powershell
cargo build --release --manifest-path rust/Cargo.toml
rust/target/release/lua  script.lua
rust/target/release/luac -o out.luac script.lua
```

## Module map (Java → Rust)

| Java | Rust | Notes |
| --- | --- | --- |
| `Lua.java` | `src/lua.rs` | constants and C-API types |
| `LuaConf.java` | `src/lua_conf.rs` | configuration, `%.14g` number formatting, `strtod` |
| `LuaLimits.java` | `src/lua_limits.rs` | assertions/casts |
| `CLib.java` | `src/clib.rs` | character classification, `strtoul` |
| `LuaObject.java` | `src/lua_object.rs` | `Value`, `Proto`, `Closure`, `UserData`, formatting helpers |
| `LuaString.java` | `src/lua_string.rs` | immutable `Rc<LuaStr>` byte strings |
| `LuaTable.java` | `src/lua_table.rs` | array part + insertion-ordered hash part |
| `LuaState.java` | `src/lua_state.rs` | thread/global state, stack, call frames |
| `LuaFunc.java` | `src/lua_func.rs` | closures, upvalues |
| `LuaTM.java` | `src/lua_tm.rs` | metamethods |
| `LuaGC.java` | `src/lua_gc.rs` | reference-counting "collector" interface |
| `LuaDo.java` | `src/lua_do.rs` | calls, protected calls, coroutines |
| `LuaAPI.java` | `src/lua_api.rs` | the C API |
| `LuaVM.java` | `src/lua_vm.rs` | interpreter, metamethod/arithmetic/concat helpers |
| `LuaOpCodes.java` | `src/lua_opcodes.rs` | instruction encoding |
| `LuaCode.java` | `src/lua_code.rs` | code generator |
| `LuaLex.java` | `src/lua_lex.rs` | lexer |
| `LuaParser.java` | `src/lua_parser.rs` | parser |
| `LuaDebug.java` | `src/lua_debug.rs` | debug interface, symbolic execution, error messages |
| `LuaZIO.java` | `src/lua_zio.rs` | buffered chunk input |
| `LuaMem.java` | `src/lua_mem.rs` | memory accounting |
| `LuaAuxLib.java` | `src/lua_aux_lib.rs` | auxiliary library |
| `LuaLib.java` | `src/lua_lib.rs` | library name constants |
| `LuaBaseLib.java` | `src/lua_base_lib.rs` | base + coroutine libraries |
| `LuaStrLib.java` | `src/lua_str_lib.rs` | string library + patterns |
| `LuaMathLib.java` | `src/lua_math_lib.rs` | math library |
| `LuaTableLib.java` | `src/lua_table_lib.rs` | table library |
| `LuaOSLib.java` | `src/lua_os_lib.rs` | os library |
| `LuaIOLib.java` | `src/lua_io_lib.rs` | io library |
| `LuaDebugLib.java` | `src/lua_debug_lib.rs` | debug library |
| `LuaLoadLib.java` | `src/lua_load_lib.rs` | package library / `require` |
| `LuaDump.java` | `src/lua_dump.rs` | binary chunk writer |
| `LuaUndump.java` | `src/lua_undump.rs` | binary chunk reader |
| `LuaPrint.java` | `src/lua_print.rs` | bytecode listing |
| `LuaInit.java` | `src/lua_init.rs` | `luaL_openlibs` |
| `LuaProgram.java` | `src/main.rs` | `lua` binary |
| `LuacProgram.java` | `src/bin/luac.rs` | `luac` binary |
| `Program.java`, `Tools.java`, `StreamProxy.java`, `DateTimeProxy.java`, `ClassType.java` | — | Java-only plumbing (process entry, printf helpers, streams, reflection) replaced by `std` |

## Design differences from the Java/C original

These are deliberate consequences of using safe Rust; each is documented in
the corresponding module.

1. **Memory management.** Objects are `Rc<RefCell<…>>`. Reference counting
   frees acyclic garbage; **cycles, weak tables (`__mode`) and `__gc`
   finalizers are not handled**, and `collectgarbage` is a compatible no-op
   (it reports approximate counts). Everything else is unaffected.
2. **Errors.** `longjmp`/`lua_longjmp` is replaced by
   `Result<_, LuaError>` where `LuaError` is either a thrown Lua value or a
   coroutine yield. `pcall`/`error`/`xpcall` behave as in Lua 5.1.
3. **Stack and call frames.** The C implementation's `StkId` pointers are
   stack indices; `CallInfo` stores `func`/`base`/`top`/`savedpc`.
4. **Upvalues.** A captured local is moved into an `Rc<RefCell<Value>>` cell
   registered in the thread's `open_upvals` map; register reads/writes go
   through `LuaState::reg_get`/`reg_set` so that shared cells stay in sync
   (the equivalent of C's open/closed upvalue list).  Closure environments
   are stored in a `RefCell` so that `setfenv` mutates the shared closure.
5. **Coroutines.** The interpreter loop uses explicit frames and `yield`
   unwinds with a distinguished `LuaError::Yield`; the frames are preserved in
   the coroutine state and resumed where they stopped. Yielding across a
   `pcall`/metamethod boundary is rejected exactly like Lua 5.1.
6. **Strings.** `Rc<LuaStr>` over `Vec<u8>`; equality/hash are content based,
   so there is no global string table/interning step.
7. **Tables.** Array part plus an insertion-ordered hash map, which provides
   the `next` traversal guarantees without Brent's variation or rehashes.
8. **Binary chunks.** The port writes/reads the standard Lua 5.1 format
   (the Java original wrote `Instruction` slots as 8 bytes and is not
   byte-compatible with `luac`).
9. **Number formatting/parsing** follows Lua 5.1 (`%.14g`, C `strtod`
   semantics incl. `0x` integers) rather than Java's `Double.toString`.
10. **Library gaps.** C-module loading (`package.loadlib`) is unsupported and
    `io.popen` raises the documented "not supported" error (like the Java
    port's `LUA_DL`/`popen` fallbacks); `io` implements `setvbuf` buffering
    itself; `os` uses the Windows time-zone API for local time (UTC on other
    platforms).

## Tests

* `rust/tests/core.lua` — core language: closures/upvalues, multiple
  assignment/returns, varargs, loops, metamethods, `pcall`, coroutines, tail
  calls.
* `rust/tests/stdlib.lua` — string patterns/format, math, table, os, io,
  debug, `package`/`require`, `string.dump` round trip.
* `rust/tests/string.lua`, `string_extra.lua`, `mathtable.lua`, `osio.lua`,
  `debugload.lua` — detailed library suites (all passing).
* `rust/tests/lua51/` — the official Lua 5.1 test suite
  (https://www.lua.org/tests/). 15 of the 18 runnable files pass:
  `api.lua`, `attrib.lua`, `code.lua`, `constructs.lua`, `db.lua`,
  `events.lua`, `files.lua`, `literals.lua`, `locals.lua`, `math.lua`,
  `nextvar.lua`, `pm.lua`, `sort.lua`, `strings.lua`, `vararg.lua`.
  The remaining three fail for documented, non-language reasons:
  `big.lua` (a 32-bit `MAX_SIZET` overflow test; on 64-bit builds the
  concatenation simply succeeds), `calls.lua` (asserts an exact number of
  reader calls for `load`; this port parses a whole buffer, see below) and
  `errors.lua` (asserts that `aaa and/or aaa` operands are *not* named in an
  arithmetic error message; the symbolic-execution heuristic names the
  global). `closure.lua` and `gc.lua` are not run: they rely on weak tables,
  finalizers and on collection making progress.
* `rust/tests/run_lua51_tests.ps1` — helper to run the official files.

Known functional limitations: no weak tables, no `__gc` finalizers, and
`load()` reads the reader function to end-of-stream before parsing (so a
syntax error does not stop the reader early).
