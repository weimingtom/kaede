# 移植总结：Java Lua 5.1 → Rust

已完成：`java/src/kurumi` 下的 Lua 5.1 实现已完整移植到 `rust/` 目录，可编译、可运行、并通过了官方 Lua 5.1 测试套件的大部分用例。

## 成果

**`rust/` 是一个零依赖的 Rust crate（38 个源文件，约 1.6 万行）：**

- 模块与 Java 文件一一对应：`lua_conf.rs`、`lua_state.rs`、`lua_object.rs`、`lua_table.rs`、`lua_vm.rs`、`lua_code.rs`、`lua_lex.rs`、`lua_parser.rs`、`lua_api.rs`、`lua_do.rs`、`lua_debug.rs` 以及全部标准库（string/math/table/os/io/debug/package）。
- 命令行程序：
  - `lua`（`LuaProgram.java` 的移植）——完整解释器、`-e/-l/-i/-v` 选项、REPL、`arg` 表；
  - `luac`（`LuacProgram.java` 的移植）——`-l` 反汇编、`-o` 输出、`-p`、`-s`、`-v`，生成标准 Lua 5.1 二进制块。
- `cargo build --release` 零警告通过，产物 `rust/target/release/{lua,luac}.exe`。

## 验证结果

- 自建测试全部通过：核心语言（闭包/upvalue、多返回值、varargs、元表、pcall、协程、尾调用）、标准库（模式匹配/format/math/table/os/io/debug/require/string.dump 往返）。
- **官方 Lua 5.1 测试套件 15/18 通过**：`api, attrib, code, constructs, db, events, files, literals, locals, math, nextvar, pm, sort, strings, vararg`。
- 3 个失败均有明确原因并已记录：`big.lua`（32 位 `MAX_SIZET` 溢出测试，64 位下不会溢出）、`calls.lua`（断言 `load` 读取器调用次数，本移植为整块解析）、`errors.lua`（`and/or` 表达式错误信息命名的启发式差异）。
- 经典示例脚本（fib、factorial、sieve、bisect、printf、sort、life）均可运行。

## 主要设计差异（详见 `rust/README.md`）

- 用 `Rc<RefCell<…>>` 引用计数代替标记清除 GC：**循环垃圾、弱表（`__mode`）、`__gc` 终结器不受支持**，`collectgarbage` 为兼容性空操作。
- 用 `Result<_, LuaError>` 代替 `longjmp`；协程通过保存帧 + `LuaError::Yield` 实现。
- 栈/调用帧用索引表示 `StkId`；被捕获局部变量通过 `open_upvals` 单元格保持同步。
- 字符串为 `Rc<LuaStr>` 字节串（按内容比较）；二进制块采用标准 Lua 5.1 格式（Java 原版不兼容标准 `luac`）。
- C 模块加载（`package.loadlib`）与 `io.popen` 不支持（返回与 Java 版一致的 "not supported" 错误）。

## 目录与文档

| 路径 | 说明 |
| --- | --- |
| `rust/README.md` | 移植说明：模块映射、设计差异、构建/运行、测试结果 |
| `rust/PORTING.md` | 移植约定：核心 API、错误约定、库编写模式 |
| `rust/Cargo.toml` | `kurumi` 库 + `lua` / `luac` 两个可执行程序 |
| `rust/src/` | 38 个 Rust 模块（与 Java 源文件一一对应） |
| `rust/tests/` | 自建测试脚本与官方 Lua 5.1 测试套件 |
| `rust/tests/lua51_results.txt` | 官方套件最终运行结果 |
| `rust/tests/run_lua51_tests.ps1` | 复现官方套件测试的脚本 |

## 构建与运行

```powershell
cargo build --release --manifest-path rust/Cargo.toml
rust/target/release/lua  script.lua          # 运行 Lua 脚本
rust/target/release/lua -e "print(1+2)"      # 执行一行代码
rust/target/release/luac -o out.luac a.lua   # 编译为字节码
rust/target/release/luac -l a.lua            # 反汇编
```
