//! `lua_print.rs` -- port of `java/src/kurumi/LuaPrint.java`
//!
//! Prints Lua bytecode, mirroring the stand-alone `luac -l` output.

use crate::lua_conf;
use crate::lua_object::*;
use crate::lua_opcodes::*;

pub fn lua_u_print(f: &Proto, full: bool) {
    print_function(f, full);
}

pub fn print_string(ts: &crate::lua_string::LuaStr) {
    let s = &ts.bytes;
    print!("\"");
    for &c in s {
        match c {
            b'"' => print!("\\\""),
            b'\\' => print!("\\\\"),
            7 => print!("\\a"),
            8 => print!("\\b"),
            12 => print!("\\f"),
            b'\n' => print!("\\n"),
            b'\r' => print!("\\r"),
            b'\t' => print!("\\t"),
            11 => print!("\\v"),
            _ => {
                if crate::clib::isprint(c) {
                    print!("{}", c as char);
                } else {
                    print!("\\{:03}", c);
                }
            }
        }
    }
    print!("\"");
}

fn print_constant(f: &Proto, i: usize) {
    let o = &f.k[i];
    match o {
        Value::Nil => print!("nil"),
        Value::Boolean(b) => print!("{}", if *b { "true" } else { "false" }),
        Value::Number(n) => print!("{}", lua_conf::lua_number2str(*n)),
        Value::Str(s) => print_string(s),
        _ => print!("? type={}", ttype(o)),
    }
}

fn print_code(f: &Proto) {
    let n = f.code.len();
    let mut pc = 0usize;
    while pc < n {
        let i = f.code[pc];
        let o = GET_OPCODE(i);
        let a = GETARG_A(i);
        let b = GETARG_B(i);
        let c = GETARG_C(i);
        let bx = GETARG_Bx(i);
        let sbx = GETARG_sBx(i);
        let line = crate::lua_debug::getline(f, pc);
        print!("\t{}\t", pc + 1);
        if line > 0 {
            print!("[{}]\t", line);
        } else {
            print!("[-]\t");
        }
        print!("{:<9}\t", OP_NAMES[o as usize]);
        match get_op_mode(o) {
            OpMode::iABC => {
                print!("{}", a);
                if get_b_mode(o) != OpArgMask::OpArgN {
                    print!(" {}", if ISK(b) != 0 { -1 - INDEXK(b) } else { b });
                }
                if get_c_mode(o) != OpArgMask::OpArgN {
                    print!(" {}", if ISK(c) != 0 { -1 - INDEXK(c) } else { c });
                }
            }
            OpMode::iABx => {
                if get_b_mode(o) == OpArgMask::OpArgK {
                    print!("{} {}", a, -1 - bx);
                } else {
                    print!("{} {}", a, bx);
                }
            }
            OpMode::iAsBx => {
                if o == OpCode::OP_JMP {
                    print!("{}", sbx);
                } else {
                    print!("{} {}", a, sbx);
                }
            }
        }
        match o {
            OpCode::OP_LOADK => {
                print!("\t; ");
                print_constant(f, bx as usize);
            }
            OpCode::OP_GETUPVAL | OpCode::OP_SETUPVAL => {
                let name = if !f.upvalues.is_empty() && (b as usize) < f.upvalues.len() {
                    f.upvalues[b as usize].to_string_lossy().into_owned()
                } else {
                    "-".to_string()
                };
                print!("\t; {}", name);
            }
            OpCode::OP_GETGLOBAL | OpCode::OP_SETGLOBAL => {
                let name = match &f.k[bx as usize] {
                    Value::Str(s) => s.to_string_lossy().into_owned(),
                    _ => "?".to_string(),
                };
                print!("\t; {}", name);
            }
            OpCode::OP_GETTABLE | OpCode::OP_SELF => {
                if ISK(c) != 0 {
                    print!("\t; ");
                    print_constant(f, INDEXK(c) as usize);
                }
            }
            OpCode::OP_SETTABLE
            | OpCode::OP_ADD
            | OpCode::OP_SUB
            | OpCode::OP_MUL
            | OpCode::OP_DIV
            | OpCode::OP_POW
            | OpCode::OP_EQ
            | OpCode::OP_LT
            | OpCode::OP_LE => {
                if ISK(b) != 0 || ISK(c) != 0 {
                    print!("\t; ");
                    if ISK(b) != 0 {
                        print_constant(f, INDEXK(b) as usize);
                    } else {
                        print!("-");
                    }
                    print!(" ");
                    if ISK(c) != 0 {
                        print_constant(f, INDEXK(c) as usize);
                    } else {
                        print!("-");
                    }
                }
            }
            OpCode::OP_JMP | OpCode::OP_FORLOOP | OpCode::OP_FORPREP => {
                print!("\t; to {}", sbx + pc as i32 + 2);
            }
            OpCode::OP_CLOSURE => {
                print!("\t; {:p}", f.p[bx as usize].as_ref());
            }
            OpCode::OP_SETLIST => {
                if c == 0 {
                    pc += 1;
                    if pc < f.code.len() {
                        print!("\t; {}", f.code[pc] as i32);
                    }
                } else {
                    print!("\t; {}", c);
                }
            }
            _ => {}
        }
        println!();
        pc += 1;
    }
}

fn ss(x: usize) -> &'static str {
    if x == 1 {
        ""
    } else {
        "s"
    }
}

fn print_header(f: &Proto) {
    let src = f.source.as_ref().map(|s| s.bytes.clone()).unwrap_or_default();
    let s: String = if src.first() == Some(&b'@') || src.first() == Some(&b'=') {
        String::from_utf8_lossy(&src[1..]).into_owned()
    } else if src.first() == Some(&(crate::lua::LUA_SIGNATURE.as_bytes()[0])) {
        "(bstring)".to_string()
    } else {
        "(string)".to_string()
    };
    println!(
        "\n{} <{}:{},{}> ({} Instruction{}, {} bytes at {:p})",
        if f.linedefined == 0 { "main" } else { "function" },
        s,
        f.linedefined,
        f.lastlinedefined,
        f.sizecode(),
        ss(f.sizecode()),
        f.sizecode() * 4,
        f
    );
    println!(
        "{}{} param{}, {} slot{}, {} upvalue{}, {} local{}, {} constant{}, {} function{}",
        f.numparams,
        if f.is_vararg != 0 { "+" } else { "" },
        ss(f.numparams as usize),
        f.maxstacksize,
        ss(f.maxstacksize as usize),
        f.nups,
        ss(f.nups as usize),
        f.sizelocvars(),
        ss(f.sizelocvars()),
        f.sizek(),
        ss(f.sizek()),
        f.sizep(),
        ss(f.sizep())
    );
}

fn print_constants(f: &Proto) {
    let n = f.sizek();
    println!("constants ({}) for {:p}:", n, f);
    for i in 0..n {
        print!("\t{}\t", i + 1);
        print_constant(f, i);
        println!();
    }
}

fn print_locals(f: &Proto) {
    let n = f.sizelocvars();
    println!("locals ({}) for {:p}:", n, f);
    for i in 0..n {
        println!(
            "\t{}\t{}\t{}\t{}",
            i,
            f.locvars[i].varname.to_string_lossy(),
            f.locvars[i].startpc + 1,
            f.locvars[i].endpc + 1
        );
    }
}

fn print_upvalues(f: &Proto) {
    let n = f.sizeupvalues();
    println!("upvalues ({}) for {:p}:", n, f);
    if f.upvalues.is_empty() {
        return;
    }
    for i in 0..n {
        println!("\t{}\t{}", i, f.upvalues[i].to_string_lossy());
    }
}

pub fn print_function(f: &Proto, full: bool) {
    let n = f.sizep();
    print_header(f);
    print_code(f);
    if full {
        print_constants(f);
        print_locals(f);
        print_upvalues(f);
    }
    for i in 0..n {
        print_function(&f.p[i], full);
    }
}
