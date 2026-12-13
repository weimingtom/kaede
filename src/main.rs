#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals, unused_variables, unused_mut, unused_assignments, dead_code, unused_imports)]
//! `main.rs` -- port of `java/src/kurumi/LuaProgram.java`
//!
//! Stand-alone Lua interpreter.  This file also declares every module of the
//! crate (there is no separate `lib.rs`).

use std::cell::RefCell;
use std::io::{Read, Write};
use std::rc::Rc;

use kurumi::lua::*;
use kurumi::lua_api::*;
use kurumi::lua_aux_lib::*;
use kurumi::lua_do::LuaError;
use kurumi::lua_object::Value;
use kurumi::lua_init::lua_l_openlibs;
use kurumi::lua_state::LuaState;
use kurumi::lua_string::lua_s_new;
use kurumi::lua_conf::{LUA_PROMPT, LUA_PROMPT2};

static PROGNAME: &str = "lua";

fn l_message(pname: Option<&str>, msg: &str) {
    match pname {
        Some(p) => eprintln!("{}: {}", p, msg),
        None => eprintln!("{}", msg),
    }
}

fn report_error(L: &mut LuaState, status: i32) -> i32 {
    if status != 0 && !lua_isnil(L, -1) {
        let msg = match lua_tolstring(L, -1) {
            Some(s) => s.to_string_lossy().into_owned(),
            None => "(error object is not a string)".to_string(),
        };
        l_message(Some(PROGNAME), &msg);
        lua_pop(L, 1);
    }
    status
}

fn lua_error_to_status(e: LuaError) -> i32 {
    match e {
        LuaError::Throw { status, .. } => status,
        LuaError::Yield => LUA_YIELD,
    }
}

/// Runs a loaded chunk (it must be on the top of the stack).
fn docall(L: &mut LuaState, narg: i32, clear: bool) -> i32 {
    let base = lua_gettop(L) - narg;
    let status = lua_pcall(
        L,
        narg,
        if clear { 0 } else { LUA_MULTRET },
        0,
    );
    let _ = base;
    if status != 0 {
        lua_gc(L, LUA_GCCOLLECT, 0); // force a complete garbage collection
    }
    status
}

fn dofile(L: &mut LuaState, name: Option<&str>) -> i32 {
    let status = if lua_l_loadfile(L, name) != 0 || docall(L, 0, true) != 0 {
        1
    } else {
        0
    };
    report_error(L, status)
}

fn dostring(L: &mut LuaState, s: &str, name: &str) -> i32 {
    let status = if lua_l_loadbuffer(L, s.as_bytes(), name) != 0 || docall(L, 0, true) != 0 {
        1
    } else {
        0
    };
    report_error(L, status)
}

fn dolibrary(L: &mut LuaState, name: &str) -> i32 {
    let r = (|| -> Result<i32, LuaError> {
        lua_getfield(L, LUA_GLOBALSINDEX, "require")?;
        lua_pushstring(L, name);
        Ok(docall(L, 1, true))
    })();
    match r {
        Ok(status) => report_error(L, status),
        Err(e) => report_error(L, lua_error_to_status(e)),
    }
}

fn print_version() {
    l_message(None, &format!("{}  {}", LUA_RELEASE, LUA_COPYRIGHT));
}

fn print_usage() {
    eprintln!(
        "usage: {} [options] [script [args]].\nAvailable options are:\n  -e stat  execute string 'stat'\n  -l name  require library 'name'\n  -i       enter interactive mode after executing 'script'\n  -v       show version information\n  --       stop handling options\n  -        execute stdin and stop handling options",
        PROGNAME
    );
}

/// Port of `collectargs`.
fn collectargs(argv: &[String]) -> Result<(i32, bool, bool, bool), ()> {
    let mut has_i = false;
    let mut has_v = false;
    let mut has_e = false;
    let mut i = 1usize;
    while i < argv.len() {
        if !argv[i].starts_with('-') {
            return Ok((i as i32, has_i, has_v, has_e)); // not an option
        }
        let bytes = argv[i].as_bytes();
        let ch = if bytes.len() > 1 { bytes[1] as char } else { '\0' };
        match ch {
            '-' => {
                if argv[i].len() != 2 {
                    return Err(());
                }
                return Ok((
                    if i + 1 >= argv.len() { i as i32 + 1 } else { 0 },
                    has_i,
                    has_v,
                    has_e,
                ));
            }
            '\0' => return Ok((i as i32, has_i, has_v, has_e)),
            'i' => {
                if argv[i].len() != 2 {
                    return Err(());
                }
                has_i = true;
                has_v = true;
            }
            'v' => {
                if argv[i].len() != 2 {
                    return Err(());
                }
                has_v = true;
            }
            'e' => {
                has_e = true;
                if argv[i].len() == 2 {
                    i += 1;
                    if i >= argv.len() {
                        return Err(());
                    }
                }
            }
            'l' => {
                if argv[i].len() == 2 {
                    i += 1;
                    if i >= argv.len() {
                        return Err(());
                    }
                }
            }
            _ => return Err(()),
        }
        i += 1;
    }
    Ok((0, has_i, has_v, has_e))
}

fn runargs(L: &mut LuaState, argv: &[String], n: i32) -> i32 {
    let mut i = 1usize;
    while i < n as usize {
        let arg = &argv[i];
        let ch = arg.as_bytes().get(1).copied().unwrap_or(0) as char;
        match ch {
            'e' => {
                let mut chunk = arg[2..].to_string();
                if chunk.is_empty() {
                    i += 1;
                    chunk = argv[i].clone();
                }
                if dostring(L, &chunk, "=(command line)") != 0 {
                    return 1;
                }
            }
            'l' => {
                let mut filename = arg[2..].to_string();
                if filename.is_empty() {
                    i += 1;
                    filename = argv[i].clone();
                }
                if dolibrary(L, &filename) != 0 {
                    return 1; // stop if file fails
                }
            }
            _ => {}
        }
        i += 1;
    }
    0
}

fn getargs(L: &mut LuaState, argv: &[String], n: usize) -> i32 {
    let argc = argv.len();
    let narg = argc as i32 - (n as i32 + 1);
    lua_l_checkstack(L, narg + 3, "too many arguments to script").ok();
    for i in n + 1..argc {
        lua_pushstring(L, &argv[i]);
    }
    lua_createtable(L, narg, n as i32 + 1);
    for i in 0..argc {
        lua_pushstring(L, &argv[i]);
        lua_rawseti(L, -2, i as i32 - n as i32).ok();
    }
    narg
}

fn handle_script(L: &mut LuaState, argv: &[String], n: usize) -> i32 {
    let narg = getargs(L, argv, n); // collect arguments
    lua_setglobal(L, "arg");
    let mut fname: Option<&str> = Some(&argv[n]);
    if argv[n] == "-" && argv[n - 1] != "--" {
        fname = None; // stdin
    }
    let status = lua_l_loadfile(L, fname);
    lua_insert(L, -(narg + 1));
    let status = if status == 0 {
        docall(L, narg, false)
    } else {
        lua_pop(L, narg);
        status
    };
    report_error(L, status)
}

fn handle_luainit(L: &mut LuaState) -> i32 {
    match std::env::var("LUA_INIT") {
        Err(_) => 0,
        Ok(init) => {
            if let Some(rest) = init.strip_prefix('@') {
                dofile(L, Some(rest))
            } else {
                dostring(L, &init, "=LUA_INIT")
            }
        }
    }
}

fn loadline(L: &mut LuaState) -> Option<i32> {
    lua_settop(L, 0);
    print!("{}", LUA_PROMPT);
    std::io::stdout().flush().ok();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).ok()? == 0 {
        return None; // no input
    }
    while line.ends_with('\n') || line.ends_with('\r') {
        line.pop();
    }
    if let Some(rest) = line.strip_prefix('=') {
        lua_pushstring(L, &format!("return {}", rest));
    } else {
        lua_pushstring(L, &line);
    }
    let mut buffer = line;
    loop {
        let src: String = match lua_tolstring(L, 1) {
            Some(s) => s.to_string_lossy().into_owned(),
            None => String::new(),
        };
        let status = lua_l_loadbuffer(L, src.as_bytes(), "=stdin");
        if status != LUA_ERRSYNTAX {
            return Some(status);
        }
        // incomplete?
        let msg = lua_tolstring(L, -1).map(|s| s.to_string_lossy().into_owned());
        let incomplete = match &msg {
            Some(m) => m.ends_with("<eof>"),
            None => false,
        };
        if !incomplete {
            return Some(status);
        }
        lua_pop(L, 1);
        print!("{}", LUA_PROMPT2);
        std::io::stdout().flush().ok();
        let mut more = String::new();
        if std::io::stdin().read_line(&mut more).ok()? == 0 {
            return None;
        }
        while more.ends_with('\n') || more.ends_with('\r') {
            more.pop();
        }
        buffer.push('\n');
        buffer.push_str(&more);
        lua_settop(L, 0);
        lua_pushstring(L, &buffer);
    }
}

fn dotty(L: &mut LuaState) {
    while let Some(status) = loadline(L) {
        let status = if status == 0 { docall(L, 0, false) } else { status };
        report_error(L, status);
        if status == 0 && lua_gettop(L) > 0 {
            // any result to print?
            let r = (|| -> Result<i32, LuaError> {
                lua_getfield(L, LUA_GLOBALSINDEX, "print")?;
                lua_insert(L, 1);
                { let nargs = lua_gettop(L) - 1; Ok(lua_pcall(L, nargs, 0, 0)) }
            })();
            match r {
                Ok(st) => {
                    if st != 0 {
                        let m = lua_tolstring(L, -1)
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        l_message(Some(PROGNAME), &format!("error calling 'print' ({})", m));
                    }
                }
                Err(e) => {
                    lua_pop(L, 1);
                    l_message(Some(PROGNAME), &format!("error calling 'print' ({})", e.status()));
                }
            }
        }
    }
    lua_settop(L, 0); // clear stack
    println!();
}

fn pmain(L: &mut LuaState, argv: &[String]) -> i32 {
    lua_gc(L, LUA_GCSTOP, 0); // stop collector during initialization
    if let Err(e) = lua_l_openlibs(L) {
        L.push(e.value());
        report_error(L, e.status());
        return 1;
    }
    lua_gc(L, LUA_GCRESTART, 0);
    let mut status = handle_luainit(L);
    if status != 0 {
        return status;
    }
    let (script, has_i, has_v, has_e) = match collectargs(argv) {
        Ok(v) => v,
        Err(()) => {
            print_usage();
            return 1;
        }
    };
    if has_v {
        print_version();
    }
    status = runargs(L, argv, if script > 0 { script } else { argv.len() as i32 });
    if status != 0 {
        return status;
    }
    if script != 0 {
        status = handle_script(L, argv, script as usize);
    }
    if status != 0 {
        return status;
    }
    if has_i {
        dotty(L);
    } else if script == 0 && !has_e && !has_v {
        if kurumi::lua_conf::lua_stdin_is_tty() != 0 {
            print_version();
            dotty(L);
        } else {
            dofile(L, None); // executes stdin as a file
        }
    }
    0
}

fn main() {
    let mut args: Vec<String> = vec![PROGNAME.to_string()];
    args.extend(std::env::args().skip(1));
    let rc = match luaL_newstate() {
        Some(rc) => rc,
        None => {
            l_message(Some(PROGNAME), "cannot create state: not enough memory");
            std::process::exit(1);
        }
    };
    let status = {
        let mut guard = rc.borrow_mut();
        let L: &mut LuaState = &mut guard;
        pmain(L, &args)
    };
    // drop the state
    drop(rc);
    std::process::exit(if status != 0 { 1 } else { 0 });
}

