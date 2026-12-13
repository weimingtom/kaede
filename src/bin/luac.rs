#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals, unused_variables, unused_mut, unused_assignments, dead_code, unused_imports)]
//! `bin/luac.rs` -- port of `java/src/kurumi/LuacProgram.java`
//!
//! Lua compiler: saves precompiled chunks to files and/or lists bytecodes.

use std::io::Write;
use std::rc::Rc;

use kurumi::lua::*;
use kurumi::lua_api::*;
use kurumi::lua_aux_lib::*;
use kurumi::lua_conf;
use kurumi::lua_dump::lua_u_dump;
use kurumi::lua_object::{clvalue, Proto};
use kurumi::lua_opcodes::{create_abc, create_abx, OpCode};
use kurumi::lua_print::lua_u_print;
use kurumi::lua_state::LuaState;

const PROGNAME: &str = "luac";
const OUTPUT: &str = "luac.out";

struct Options {
    listing: i32,
    dumping: bool,
    stripping: bool,
    output: Option<String>,
    version: i32,
    files: Vec<String>,
}

fn fatal(msg: &str) -> ! {
    eprintln!("{}: {}", PROGNAME, msg);
    std::process::exit(1);
}

fn usage(msg: &str) -> ! {
    if msg.starts_with('-') {
        eprintln!("{}: unrecognized option '{}'", PROGNAME, msg);
    } else {
        eprintln!("{}: {}", PROGNAME, msg);
    }
    eprintln!(
        "usage: {} [options] [filenames].\nAvailable options are:\n  -        process stdin\n  -l       list\n  -o name  output to file 'name' (default is \"{}\")\n  -p       parse only\n  -s       strip debug information\n  -v       show version information\n  --       stop handling options",
        PROGNAME, OUTPUT
    );
    std::process::exit(1);
}

fn doargs(argv: &[String]) -> Options {
    let mut o = Options {
        listing: 0,
        dumping: true,
        stripping: false,
        output: Some(OUTPUT.to_string()),
        version: 0,
        files: Vec::new(),
    };
    let argc = argv.len();
    let mut i = 1usize;
    while i < argc {
        let a = &argv[i];
        if !a.starts_with('-') {
            break; // end of options; keep it
        } else if a == "--" {
            i += 1;
            if o.version != 0 {
                o.version += 1;
            }
            break;
        } else if a == "-" {
            break; // end of options; use stdin
        } else if a == "-l" {
            o.listing += 1;
        } else if a == "-o" {
            i += 1;
            if i >= argc || argv[i].is_empty() {
                usage(&format!("{} needs argument", lua_conf::lua_ql("-o")));
            }
            o.output = if argv[i] == "-" {
                None
            } else {
                Some(argv[i].clone())
            };
        } else if a == "-p" {
            o.dumping = false;
        } else if a == "-s" {
            o.stripping = true;
        } else if a == "-v" {
            o.version += 1;
        } else {
            usage(a);
        }
        i += 1;
    }
    if i == argc && (o.listing != 0 || !o.dumping) {
        o.dumping = false;
        o.files.push(OUTPUT.to_string());
    } else {
        while i < argc {
            o.files.push(argv[i].clone());
            i += 1;
        }
    }
    if o.version != 0 {
        println!("{}  {}", LUA_RELEASE, LUA_COPYRIGHT);
        if o.version == argc as i32 - 1 {
            std::process::exit(0);
        }
    }
    o
}

fn toproto(L: &LuaState, i: i32) -> Rc<Proto> {
    let idx = (L.top as i32 + i) as usize;
    clvalue(&L.stack_get(idx)).p.clone().unwrap()
}

/// Port of `LuacProgram.combine`: builds the wrapper prototype for several
/// input chunks.
fn combine(L: &LuaState, n: usize) -> Proto {
    if n == 1 {
        return (*toproto(L, -1)).clone();
    }
    let mut f = Proto::new();
    f.source = Some(kurumi::lua_string::lua_s_new(&format!("=({})", PROGNAME)));
    f.maxstacksize = 1;
    let pc = 2 * n + 1;
    f.code = vec![0; pc];
    let mut pcs = 0usize;
    for i in 0..n {
        f.p.push(toproto(L, i as i32 - n as i32 - 1));
        f.code[pcs] = create_abx(OpCode::OP_CLOSURE, 0, i as i32);
        pcs += 1;
        f.code[pcs] = create_abc(OpCode::OP_CALL, 0, 1, 1);
        pcs += 1;
    }
    f.code[pcs] = create_abc(OpCode::OP_RETURN, 0, 1, 0);
    f
}

fn deep_strip(p: &Proto) -> Proto {
    let mut q = p.clone();
    q.source = None;
    q.lineinfo = vec![0; p.code.len()];
    q.locvars.clear();
    q.upvalues.clear();
    q.p = p.p.iter().map(|c| Rc::new(deep_strip(c))).collect();
    q
}

fn main() {
    let mut argv: Vec<String> = vec![PROGNAME.to_string()];
    argv.extend(std::env::args().skip(1));
    let o = doargs(&argv);
    if o.files.is_empty() {
        usage("no input files given");
    }
    let rc = match luaL_newstate() {
        Some(rc) => rc,
        None => fatal("cannot create state: not enough memory"),
    };
    let mut guard = rc.borrow_mut();
    let L: &mut LuaState = &mut guard;
    for f in &o.files {
        let fname = if f == "-" { None } else { Some(f.as_str()) };
        if lua_l_loadfile(L, fname) != 0 {
            let msg = match lua_tolstring(L, -1) {
                Some(s) => s.to_string_lossy().into_owned(),
                None => "cannot load file".to_string(),
            };
            fatal(&msg);
        }
    }
    let mut proto = combine(L, o.files.len());
    if o.listing != 0 {
        lua_u_print(&proto, o.listing > 1);
    }
    if o.dumping {
        if o.stripping {
            proto = deep_strip(&proto);
        }
        let bytes = match lua_u_dump(&proto) {
            Ok(b) => b,
            Err(e) => fatal(&e),
        };
        match &o.output {
            None => {
                let mut out = std::io::stdout();
                if out.write_all(&bytes).is_err() {
                    fatal("cannot write");
                }
            }
            Some(path) => match std::fs::File::create(path) {
                Ok(mut fh) => {
                    if fh.write_all(&bytes).is_err() {
                        fatal("cannot write");
                    }
                }
                Err(e) => fatal(&format!("cannot open {}: {}", path, e)),
            },
        }
    }
    // keep the closure/state alive until here
    drop(guard);
    let _ = Rc::strong_count(&rc);
}
