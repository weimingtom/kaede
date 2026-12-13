//! `lua_parser.rs` -- port of `java/src/kurumi/LuaParser.java`
//!
//! Recursive descent parser producing `Proto` objects.  Errors are returned as
//! formatted strings which the caller turns into `LUA_ERRSYNTAX` errors.

use std::rc::Rc;

use crate::lua::LUA_MULTRET;
use crate::lua_code::*;
use crate::lua_conf::{
    lua_ql, LUAI_MAXCCALLS, LUAI_MAXUPVALUES, LUAI_MAXVARS,
};
use crate::lua_lex::*;
use crate::lua_limits::MAX_INT;
use crate::lua_object::*;
use crate::lua_opcodes::*;
use crate::lua_string::{lua_s_new, lua_s_newlstr, LuaStr};
use crate::lua_zio::ZIO;

/// nodes for block list (list of active blocks)
#[derive(Clone, Copy)]
pub struct BlockCnt {
    pub previous: i32, /* chain */
    pub breaklist: i32, /* list of jumps out of this loop */
    pub nactvar: i32,  /* # active locals outside the breakable structure */
    pub upval: bool,   /* true if some variable in the block is an upvalue */
    pub isbreakable: bool, /* true if `block' is a loop */
}

pub struct Parser {
    pub ls: LexState,
    pub fstack: Vec<FuncState>,
    pub blocks: Vec<BlockCnt>,
    pub nccalls: i32,
}

fn init_exp(e: &mut ExpDesc, k: ExpKind, i: i32) {
    e.f = NO_JUMP;
    e.t = NO_JUMP;
    e.k = k;
    e.info = i;
    e.aux = 0;
    e.nval = 0.0;
}

fn hasmultret(k: ExpKind) -> bool {
    k == ExpKind::VCall || k == ExpKind::VVararg
}

impl Parser {
    pub fn new(z: ZIO, name: &str) -> Parser {
        let source = lua_s_new(name);
        Parser {
            ls: LexState::new(z, source),
            fstack: Vec::new(),
            blocks: Vec::new(),
            nccalls: 0,
        }
    }

    pub fn fs(&mut self) -> &mut FuncState {
        self.fstack.last_mut().unwrap()
    }

    pub fn fs_ref(&self) -> &FuncState {
        self.fstack.last().unwrap()
    }

    fn fs_level(&mut self, level: usize) -> &mut FuncState {
        &mut self.fstack[level]
    }

    fn next_token(&mut self) -> Result<(), String> {
        self.ls.next_token()?;
        let ll = self.ls.lastline;
        if let Some(fs) = self.fstack.last_mut() {
            fs.lastline = ll;
        }
        Ok(())
    }

    fn checklimit(&mut self, v: i32, l: i32, what: &str) -> Result<(), String> {
        if v > l {
            let msg = if self.fs_ref().f.linedefined == 0 {
                format!("main function has more than {} {}", l, what)
            } else {
                format!(
                    "function at line {} has more than {} {}",
                    self.fs_ref().f.linedefined,
                    l,
                    what
                )
            };
            return Err(self.ls.lex_error(&msg, 0));
        }
        Ok(())
    }

    fn testnext(&mut self, c: i32) -> Result<bool, String> {
        if self.ls.t.token == c {
            self.next_token()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn check(&mut self, c: i32) -> Result<(), String> {
        if self.ls.t.token != c {
            return Err(self.error_expected(c));
        }
        Ok(())
    }

    fn checknext(&mut self, c: i32) -> Result<(), String> {
        self.check(c)?;
        self.next_token()
    }

    fn error_expected(&self, token: i32) -> String {
        self.ls
            .syntax_error(&format!("'{}' expected", lua_x_token2str(token)))
    }

    fn check_condition(&self, c: bool, msg: &str) -> Result<(), String> {
        if !c {
            return Err(self.ls.syntax_error(msg));
        }
        Ok(())
    }

    fn check_match(&mut self, what: i32, who: i32, where_: i32) -> Result<(), String> {
        if !self.testnext(what)? {
            if where_ == self.ls.linenumber {
                return Err(self.error_expected(what));
            }
            let msg = format!(
                "'{}' expected (to close '{}' at line {})",
                lua_x_token2str(what),
                lua_x_token2str(who),
                where_
            );
            return Err(self.ls.syntax_error(&msg));
        }
        Ok(())
    }

    fn str_checkname(&mut self) -> Result<Rc<LuaStr>, String> {
        self.check(TK_NAME)?;
        let ts = match self.ls.t.seminfo.ts.clone() {
            Some(ts) => ts,
            None => return Err(self.ls.syntax_error("<name> expected")),
        };
        self.next_token()?;
        Ok(ts)
    }

    fn codestring(&mut self, e: &mut ExpDesc, s: &Rc<LuaStr>) -> Result<(), String> {
        let k = lua_k_string_k(self.fs(), s);
        init_exp(e, ExpKind::VK, k);
        Ok(())
    }

    fn checkname(&mut self, e: &mut ExpDesc) -> Result<(), String> {
        let name = self.str_checkname()?;
        self.codestring(e, &name)
    }

    // ** local variables

    fn registerlocalvar(&mut self, varname: Rc<LuaStr>) -> Result<i32, String> {
        self.checklimit(
            self.fs_ref().nlocvars + 1,
            i16::MAX as i32,
            "local variables",
        )?;
        let fs = self.fs();
        let idx = fs.f.locvars.len() as i32;
        fs.f.locvars.push(LocVar {
            varname,
            startpc: 0,
            endpc: 0,
        });
        fs.nlocvars += 1;
        Ok(idx)
    }

    fn new_localvar(&mut self, name: Rc<LuaStr>, n: i32) -> Result<(), String> {
        self.checklimit(
            self.fs_ref().nactvar + n + 1,
            LUAI_MAXVARS,
            "local variables",
        )?;
        let idx = self.registerlocalvar(name)?;
        let slot = (self.fs_ref().nactvar + n) as usize;
        self.fs().actvar[slot] = idx;
        Ok(())
    }

    fn new_localvarliteral(&mut self, name: &str, n: i32) -> Result<(), String> {
        let ts = lua_s_new(name);
        self.new_localvar(ts, n)
    }

    fn adjustlocalvars(&mut self, nvars: i32) -> Result<(), String> {
        let fs = self.fs();
        fs.nactvar += nvars;
        for i in 0..nvars {
            let idx = (fs.nactvar - nvars + i) as usize;
            let loc = fs.actvar[idx] as usize;
            let pc = fs.pc;
            fs.f.locvars[loc].startpc = pc as usize;
        }
        Ok(())
    }

    fn removevars(&mut self, tolevel: i32) {
        let fs = self.fs();
        while fs.nactvar > tolevel {
            fs.nactvar -= 1;
            let loc = fs.actvar[fs.nactvar as usize] as usize;
            let pc = fs.pc as usize;
            fs.f.locvars[loc].endpc = pc;
        }
    }

    fn getlocvar(&mut self, i: i32) -> &mut LocVar {
        let fs = self.fs();
        let loc = fs.actvar[i as usize] as usize;
        let pc = fs.pc;
        let _ = pc;
        &mut fs.f.locvars[loc]
    }

    fn searchvar(&mut self, level: usize, n: &Rc<LuaStr>) -> i32 {
        let fs = &mut self.fstack[level];
        for i in (0..fs.nactvar).rev() {
            let loc = fs.actvar[i as usize] as usize;
            if fs.f.locvars[loc].varname.bytes == n.bytes {
                return i;
            }
        }
        -1
    }

    fn markupval(&mut self, level: usize, var_level: i32) {
        let mut bl = self.fstack[level].bl;
        while bl != -1 && self.blocks[bl as usize].nactvar > var_level {
            bl = self.blocks[bl as usize].previous;
        }
        if bl != -1 {
            self.blocks[bl as usize].upval = true;
        }
    }

    fn indexupvalue(
        &mut self,
        level: usize,
        name: &Rc<LuaStr>,
        v: &ExpDesc,
    ) -> Result<i32, String> {
        let fs = &mut self.fstack[level];
        for i in 0..fs.f.nups as usize {
            if fs.upvalues[i].k as i32 == v.k.ord() && fs.upvalues[i].info as i32 == v.info {
                return Ok(i as i32);
            }
        }
        let nups = fs.f.nups as i32 + 1;
        if nups > LUAI_MAXUPVALUES {
            let linedefined = fs.f.linedefined;
            let msg = if linedefined == 0 {
                format!("main function has more than {} upvalues", LUAI_MAXUPVALUES)
            } else {
                format!(
                    "function at line {} has more than {} upvalues",
                    linedefined, LUAI_MAXUPVALUES
                )
            };
            return Err(msg);
        }
        fs.upvalues[nups as usize - 1] = UpvalDesc {
            k: v.k.ord() as u8,
            info: v.info as u8,
        };
        fs.f.upvalues.push(name.clone());
        fs.f.nups += 1;
        Ok(nups - 1)
    }

    fn singlevaraux(
        &mut self,
        level: i32,
        n: &Rc<LuaStr>,
        var: &mut ExpDesc,
        base_: i32,
    ) -> Result<ExpKind, String> {
        if level < 0 {
            // no more levels?
            init_exp(var, ExpKind::VGlobal, NO_REG); // default is global variable
            return Ok(ExpKind::VGlobal);
        }
        let v = self.searchvar(level as usize, n); // look up at current level
        if v >= 0 {
            init_exp(var, ExpKind::VLocal, v);
            if base_ == 0 {
                self.markupval(level as usize, v); // local will be used as an upval
            }
            return Ok(ExpKind::VLocal);
        }
        // not found at current level; try upper one
        if self.singlevaraux(level - 1, n, var, 0)? == ExpKind::VGlobal {
            return Ok(ExpKind::VGlobal);
        }
        let idx = self.indexupvalue(level as usize, n, var)?;
        var.info = idx;
        var.k = ExpKind::VUpval;
        Ok(ExpKind::VUpval)
    }

    fn singlevar(&mut self, var: &mut ExpDesc) -> Result<(), String> {
        let varname = self.str_checkname()?;
        let level = self.fstack.len() as i32 - 1;
        if self.singlevaraux(level, &varname, var, 1)? == ExpKind::VGlobal {
            var.info = lua_k_string_k(self.fs(), &varname); // info points to global name
        }
        Ok(())
    }

    // ** functions

    fn open_func(&mut self) -> Result<(), String> {
        let source = Some(self.ls.source.clone());
        let lastline = self.ls.lastline;
        let mut fs = FuncState::new(source, lastline);
        fs.f.maxstacksize = 2; // registers 0/1 are always valid
        self.fstack.push(fs);
        Ok(())
    }

    fn close_func(&mut self) -> Result<FuncState, String> {
        self.removevars(0);
        let line = self.ls.lastline;
        lua_k_ret(self.fs(), 0, 0, line)?;
        let fs = self.fstack.pop().unwrap();
        // constants, prototypes, locals and upvalue names are already sized
        // exactly (the builder vectors mirror `nk`/`np`/`nlocvars`).
        lua_assert!(fs.bl == -1);
        Ok(fs)
    }

    fn enterlevel(&mut self) -> Result<(), String> {
        self.nccalls += 1;
        if self.nccalls > LUAI_MAXCCALLS {
            return Err(self.ls.lex_error("chunk has too many syntax levels", 0));
        }
        Ok(())
    }

    fn leavelevel(&mut self) {
        self.nccalls -= 1;
    }

    fn enterblock(&mut self, isbreakable: bool) {
        let idx = self.blocks.len() as i32;
        let nactvar = self.fs_ref().nactvar;
        let previous = self.fs_ref().bl;
        self.blocks.push(BlockCnt {
            previous,
            breaklist: NO_JUMP,
            nactvar,
            upval: false,
            isbreakable,
        });
        self.fs().bl = idx;
    }

    fn leaveblock(&mut self) -> Result<(), String> {
        let bl = self.fs_ref().bl;
        let block = self.blocks[bl as usize];
        self.fs().bl = block.previous;
        self.blocks.pop();
        self.removevars(block.nactvar);
        let line = self.ls.lastline;
        if block.upval {
            self.code_abc(OpCode::OP_CLOSE, block.nactvar, 0, 0)?;
        }
        let fs = self.fs();
        fs.freereg = fs.nactvar;
        let bl_breaklist = block.breaklist;
        lua_k_patchtohere(self.fs(), bl_breaklist)?;
        let _ = line;
        Ok(())
    }

    fn pushclosure(&mut self, child: FuncState, v: &mut ExpDesc) -> Result<(), String> {
        let nups = child.f.nups as usize;
        let proto = Rc::new(child.f);
        let np = {
            let fs = self.fs();
            let np = fs.np;
            fs.f.p.push(proto);
            fs.np += 1;
            np
        };
        let pc = self.code_abx(OpCode::OP_CLOSURE, 0, np)?;
        init_exp(v, ExpKind::VRelocable, pc);
        for i in 0..nups {
            let o = if child.upvalues[i].k as i32 == ExpKind::VLocal.ord() {
                OpCode::OP_MOVE
            } else {
                OpCode::OP_GETUPVAL
            };
            let info = child.upvalues[i].info as i32;
            self.code_abc(o, 0, info, 0)?;
        }
        Ok(())
    }

    // ** code helpers

    fn code_abc(&mut self, o: OpCode, a: i32, b: i32, c: i32) -> Result<i32, String> {
        let line = self.ls.lastline;
        lua_k_code_abc(self.fs(), line, o, a, b, c)
    }

    fn code_abx(&mut self, o: OpCode, a: i32, bc: i32) -> Result<i32, String> {
        let line = self.ls.lastline;
        lua_k_code_abx(self.fs(), line, o, a, bc)
    }

    fn code_asbx(&mut self, o: OpCode, a: i32, sbx: i32) -> Result<i32, String> {
        let line = self.ls.lastline;
        lua_k_code_asbx(self.fs(), line, o, a, sbx)
    }

    fn adjust_assign(&mut self, nvars: i32, nexps: i32, e: &mut ExpDesc) -> Result<(), String> {
        let mut extra = nvars - nexps;
        if hasmultret(e.k) {
            extra += 1; // includes call itself
            if extra < 0 {
                extra = 0;
            }
            lua_k_setreturns(self.fs(), e, extra); // last exp. provides the difference
            if extra > 1 {
                lua_k_reserveregs(self.fs(), extra - 1)?;
            }
        } else {
            if e.k != ExpKind::VVoid {
                lua_k_exp2nextreg(self.fs(), e)?; // close last expression
            }
            if extra > 0 {
                let reg = self.fs_ref().freereg;
                lua_k_reserveregs(self.fs(), extra)?;
                let line = self.ls.lastline;
                lua_k_nil(self.fs(), reg, extra, line)?;
            }
        }
        Ok(())
    }

    // ** grammar

    fn field(&mut self, v: &mut ExpDesc) -> Result<(), String> {
        // field -> ['.' | ':'] NAME
        lua_k_exp2anyreg(self.fs(), v)?;
        self.next_token()?; // skip the dot or colon
        let mut key = ExpDesc::new();
        self.checkname(&mut key)?;
        lua_k_indexed(self.fs(), v, &mut key)
    }

    fn yindex(&mut self, v: &mut ExpDesc) -> Result<(), String> {
        // index -> '[' expr ']'
        self.next_token()?; // skip the '['
        self.expr(v)?;
        lua_k_exp2val(self.fs(), v)?;
        self.checknext(b']' as i32)
    }

    fn recfield(&mut self, cc: &mut ConsControl) -> Result<(), String> {
        // recfield -> (NAME | '['exp1']') = exp1
        let reg = self.fs_ref().freereg;
        let mut key = ExpDesc::new();
        let mut val = ExpDesc::new();
        if self.ls.t.token == TK_NAME {
            let nh = cc.nh;
            self.checklimit(nh, MAX_INT, "items in a constructor")?;
            self.checkname(&mut key)?;
        } else {
            // self.ls.t.token == '['
            self.yindex(&mut key)?;
        }
        cc.nh += 1;
        self.checknext(b'=' as i32)?;
        let rkkey = lua_k_exp2rk(self.fs(), &mut key)?;
        self.expr(&mut val)?;
        let rkval = lua_k_exp2rk(self.fs(), &mut val)?;
        let tinfo = cc.t.info;
        self.code_abc(OpCode::OP_SETTABLE, tinfo, rkkey, rkval)?;
        self.fs().freereg = reg; // free registers
        Ok(())
    }

    fn closelistfield(&mut self, cc: &mut ConsControl) -> Result<(), String> {
        if cc.v.k == ExpKind::VVoid {
            return Ok(()); // there is no list item
        }
        lua_k_exp2nextreg(self.fs(), &mut cc.v)?;
        cc.v.k = ExpKind::VVoid;
        if cc.tostore == LFIELDS_PER_FLUSH {
            let line = self.ls.lastline;
            lua_k_setlist(self.fs(), cc.t.info, cc.na, cc.tostore, line)?;
            cc.tostore = 0; // no more items pending
        }
        Ok(())
    }

    fn lastlistfield(&mut self, cc: &mut ConsControl) -> Result<(), String> {
        if cc.tostore == 0 {
            return Ok(());
        }
        if hasmultret(cc.v.k) {
            lua_k_setmultret(self.fs(), &mut cc.v);
            let line = self.ls.lastline;
            lua_k_setlist(self.fs(), cc.t.info, cc.na, LUA_MULTRET, line)?;
            cc.na -= 1; // do not count last expression (unknown number of elements)
        } else {
            if cc.v.k != ExpKind::VVoid {
                lua_k_exp2nextreg(self.fs(), &mut cc.v)?;
            }
            let line = self.ls.lastline;
            lua_k_setlist(self.fs(), cc.t.info, cc.na, cc.tostore, line)?;
        }
        Ok(())
    }

    fn listfield(&mut self, cc: &mut ConsControl) -> Result<(), String> {
        self.expr(&mut cc.v)?;
        let na = cc.na;
        self.checklimit(na, MAX_INT, "items in a constructor")?;
        cc.na += 1;
        cc.tostore += 1;
        Ok(())
    }

    fn constructor(&mut self, t: &mut ExpDesc) -> Result<(), String> {
        let line = self.ls.linenumber;
        let pc = self.code_abc(OpCode::OP_NEWTABLE, 0, 0, 0)?;
        let mut cc = ConsControl {
            v: ExpDesc::new(),
            t: *t,
            nh: 0,
            na: 0,
            tostore: 0,
        };
        init_exp(t, ExpKind::VRelocable, pc);
        init_exp(&mut cc.v, ExpKind::VVoid, 0); // no value (yet)
        lua_k_exp2nextreg(self.fs(), t)?; // fix it at stack top (for gc)
        cc.t = *t; // cc.t' aliases 	' in the Java sources
        self.checknext(b'{' as i32)?;
        loop {
            lua_assert!(cc.v.k == ExpKind::VVoid || cc.tostore > 0);
            if self.ls.t.token == b'}' as i32 {
                break;
            }
            self.closelistfield(&mut cc)?;
            match self.ls.t.token {
                TK_NAME => {
                    // may be listfields or recfields
                    self.ls.look_ahead()?;
                    if self.ls.lookahead.token != b'=' as i32 {
                        self.listfield(&mut cc)?;
                    } else {
                        self.recfield(&mut cc)?;
                    }
                }
                c if c == b'[' as i32 => {
                    self.recfield(&mut cc)?;
                }
                _ => {
                    self.listfield(&mut cc)?;
                }
            }
            if !(self.testnext(b',' as i32)? || self.testnext(b';' as i32)?) {
                break;
            }
        }
        self.check_match(b'}' as i32, b'{' as i32, line)?;
        self.lastlistfield(&mut cc)?;
        let b = lua_o_int2fb(cc.na as i32);
        let c = lua_o_int2fb(cc.nh as i32);
        let mut inst = self.fs_ref().f.code[pc as usize];
        setarg_b(&mut inst, b);
        setarg_c(&mut inst, c);
        self.fs().f.code[pc as usize] = inst;
        Ok(())
    }

    fn parlist(&mut self) -> Result<(), String> {
        // parlist -> [ param { `,' param } ]
        let mut nparams = 0;
        self.fs().f.is_vararg = 0;
        if self.ls.t.token != b')' as i32 {
            loop {
                match self.ls.t.token {
                    TK_NAME => {
                        let name = self.str_checkname()?;
                        self.new_localvar(name, nparams)?;
                        nparams += 1;
                    }
                    TK_DOTS => {
                        self.next_token()?;
                        // use `arg' as default name
                        self.new_localvarliteral("arg", nparams)?;
                        nparams += 1;
                        self.fs().f.is_vararg = VARARG_HASARG | VARARG_NEEDSARG;
                        self.fs().f.is_vararg |= VARARG_ISVARARG;
                    }
                    _ => {
                        return Err(self.ls.syntax_error(&format!(
                            "<name> or {} expected",
                            lua_ql("...")
                        )))
                    }
                }
                if self.fs_ref().f.is_vararg != 0 {
                    break;
                }
                if !self.testnext(b',' as i32)? {
                    break;
                }
            }
        }
        self.adjustlocalvars(nparams)?;
        let nactvar = self.fs_ref().nactvar;
        let isv = self.fs_ref().f.is_vararg;
        self.fs().f.numparams = (nactvar - (isv & VARARG_HASARG) as i32) as u8;
        let nactvar = self.fs_ref().nactvar;
        lua_k_reserveregs(self.fs(), nactvar)?; // reserve register for parameters
        Ok(())
    }

    fn body(&mut self, e: &mut ExpDesc, needself: bool, line: i32) -> Result<(), String> {
        // body -> `(' parlist `)' chunk END
        self.open_func()?;
        self.fs().f.linedefined = line;
        self.checknext(b'(' as i32)?;
        if needself {
            self.new_localvarliteral("self", 0)?;
            self.adjustlocalvars(1)?;
        }
        self.parlist()?;
        self.checknext(b')' as i32)?;
        self.chunk()?;
        let lastline = self.ls.linenumber;
        self.fs().f.lastlinedefined = lastline;
        self.check_match(TK_END, TK_FUNCTION, line)?;
        let child = self.close_func()?;
        self.pushclosure(child, e)
    }

    fn explist1(&mut self, v: &mut ExpDesc) -> Result<i32, String> {
        // explist1 -> expr { `,' expr }
        let mut n = 1; // at least one expression
        self.expr(v)?;
        while self.testnext(b',' as i32)? {
            lua_k_exp2nextreg(self.fs(), v)?;
            self.expr(v)?;
            n += 1;
        }
        Ok(n)
    }

    fn funcargs(&mut self, f: &mut ExpDesc) -> Result<(), String> {
        let line = self.ls.linenumber;
        let mut args = ExpDesc::new();
        match self.ls.t.token {
            c if c == b'(' as i32 => {
                // funcargs -> `(' [ explist1 ] `)'
                if line != self.ls.lastline {
                    return Err(self
                        .ls
                        .syntax_error("ambiguous syntax (function call x new statement)"));
                }
                self.next_token()?;
                if self.ls.t.token == b')' as i32 {
                    args.k = ExpKind::VVoid; // arg list is empty
                } else {
                    self.explist1(&mut args)?;
                    lua_k_setmultret(self.fs(), &mut args);
                }
                self.check_match(b')' as i32, b'(' as i32, line)?;
            }
            c if c == b'{' as i32 => {
                self.constructor(&mut args)?;
            }
            TK_STRING => {
                let ts = self.ls.t.seminfo.ts.clone().unwrap_or_else(|| lua_s_new(""));
                self.codestring(&mut args, &ts)?;
                self.next_token()?; // must use `seminfo' before `next'
            }
            _ => {
                return Err(self.ls.syntax_error("function arguments expected"));
            }
        }
        lua_assert!(f.k == ExpKind::VNonReloc);
        let base_ = f.info; // base register for call
        let nparams;
        if hasmultret(args.k) {
            nparams = LUA_MULTRET; // open call
        } else {
            if args.k != ExpKind::VVoid {
                lua_k_exp2nextreg(self.fs(), &mut args)?; // close last argument
            }
            nparams = self.fs_ref().freereg - (base_ + 1);
        }
        let pc = self.code_abc(OpCode::OP_CALL, base_, nparams + 1, 2)?;
        init_exp(f, ExpKind::VCall, pc);
        lua_k_fixline(self.fs(), line);
        self.fs().freereg = base_ + 1; // call remove function and arguments
        Ok(())
    }

    fn prefixexp(&mut self, v: &mut ExpDesc) -> Result<(), String> {
        // prefixexp -> NAME | '(' expr ')'
        match self.ls.t.token {
            c if c == b'(' as i32 => {
                let line = self.ls.linenumber;
                self.next_token()?;
                self.expr(v)?;
                self.check_match(b')' as i32, b'(' as i32, line)?;
                lua_k_dischargevars(self.fs(), v)?;
                Ok(())
            }
            TK_NAME => self.singlevar(v),
            _ => Err(self.ls.syntax_error("unexpected symbol")),
        }
    }

    fn primaryexp(&mut self, v: &mut ExpDesc) -> Result<(), String> {
        // primaryexp -> prefixexp { `.' NAME | `[' exp `]' | `:' NAME funcargs | funcargs }
        self.prefixexp(v)?;
        loop {
            match self.ls.t.token {
                c if c == b'.' as i32 => {
                    self.field(v)?;
                }
                c if c == b'[' as i32 => {
                    let mut key = ExpDesc::new();
                    lua_k_exp2anyreg(self.fs(), v)?;
                    self.yindex(&mut key)?;
                    lua_k_indexed(self.fs(), v, &mut key)?;
                }
                c if c == b':' as i32 => {
                    let mut key = ExpDesc::new();
                    self.next_token()?;
                    self.checkname(&mut key)?;
                    lua_k_self(self.fs(), v, &mut key)?;
                    self.funcargs(v)?;
                }
                c if c == b'(' as i32 || c == b'{' as i32 || c == TK_STRING => {
                    lua_k_exp2nextreg(self.fs(), v)?;
                    self.funcargs(v)?;
                }
                _ => return Ok(()),
            }
        }
    }

    fn simpleexp(&mut self, v: &mut ExpDesc) -> Result<(), String> {
        match self.ls.t.token {
            TK_NUMBER => {
                init_exp(v, ExpKind::VKNum, 0);
                v.nval = self.ls.t.seminfo.r;
            }
            TK_STRING => {
                let ts = self.ls.t.seminfo.ts.clone().unwrap_or_else(|| lua_s_new(""));
                self.codestring(v, &ts)?;
            }
            TK_NIL => init_exp(v, ExpKind::VNil, 0),
            TK_TRUE => init_exp(v, ExpKind::VTrue, 0),
            TK_FALSE => init_exp(v, ExpKind::VFalse, 0),
            TK_DOTS => {
                // vararg
                let ok = self.fs_ref().f.is_vararg != 0;
                self.check_condition(
                    ok,
                    &format!("cannot use {} outside a vararg function", lua_ql("...")),
                )?;
                self.fs().f.is_vararg &= !VARARG_NEEDSARG; // don't need 'arg'
                let pc = self.code_abc(OpCode::OP_VARARG, 0, 1, 0)?;
                init_exp(v, ExpKind::VVararg, pc);
            }
            c if c == b'{' as i32 => {
                self.constructor(v)?;
                return Ok(());
            }
            TK_FUNCTION => {
                self.next_token()?;
                let line = self.ls.linenumber;
                return self.body(v, false, line);
            }
            _ => {
                return self.primaryexp(v);
            }
        }
        self.next_token()
    }

    fn subexpr(&mut self, v: &mut ExpDesc, limit: i32) -> Result<BinOpr, String> {
        self.enterlevel()?;
        let uop = getunopr(self.ls.t.token);
        if uop != UnOpr::NoUnOpr {
            self.next_token()?;
            self.subexpr(v, UNARY_PRIORITY)?;
            lua_k_prefix(self.fs(), uop, v)?;
        } else {
            self.simpleexp(v)?;
        }
        // expand while operators have priorities higher than `limit'
        let mut op = getbinopr(self.ls.t.token);
        while op != BinOpr::NoBinOpr && PRIORITY[op as usize].0 > limit {
            let mut v2 = ExpDesc::new();
            self.next_token()?;
            lua_k_infix(self.fs(), op, v)?;
            // read sub-expression with higher priority
            let nextop = self.subexpr(&mut v2, PRIORITY[op as usize].1)?;
            lua_k_posfix(self.fs(), op, v, &mut v2)?;
            op = nextop;
        }
        self.leavelevel();
        Ok(op)
    }

    fn expr(&mut self, v: &mut ExpDesc) -> Result<(), String> {
        self.subexpr(v, 0)?;
        Ok(())
    }

    fn block_follow(token: i32) -> bool {
        matches!(token, TK_ELSE | TK_ELSEIF | TK_END | TK_UNTIL | TK_EOS)
    }

    fn block(&mut self) -> Result<(), String> {
        self.enterblock(false);
        self.chunk()?;
        self.leaveblock()
    }

    fn check_conflict(&mut self, targets: &mut [ExpDesc], v: &ExpDesc) -> Result<(), String> {
        let extra = self.fs_ref().freereg; // eventual position to save local variable
        let mut conflict = false;
        for lh in targets.iter_mut() {
            if lh.k == ExpKind::VIndexed {
                if lh.info == v.info {
                    conflict = true;
                    lh.info = extra; // previous assignment will use safe copy
                }
                if lh.aux == v.info {
                    conflict = true;
                    lh.aux = extra; // previous assignment will use safe copy
                }
            }
        }
        if conflict {
            self.code_abc(OpCode::OP_MOVE, self.fs_ref().freereg, v.info, 0)?; // make copy
            lua_k_reserveregs(self.fs(), 1)?;
        }
        Ok(())
    }

    fn assignment(&mut self, targets: &mut Vec<ExpDesc>, nvars: i32) -> Result<(), String> {
        let mut e = ExpDesc::new();
        let k = targets[nvars as usize - 1].k.ord();
        self.check_condition(
            ExpKind::VLocal.ord() <= k && k <= ExpKind::VIndexed.ord(),
            "syntax error",
        )?;
        if self.testnext(b',' as i32)? {
            // assignment -> `,' primaryexp assignment
            let mut nv = ExpDesc::new();
            self.primaryexp(&mut nv)?;
            if nv.k == ExpKind::VLocal {
                self.check_conflict(targets, &nv)?;
            }
            self.checklimit(
                nvars,
                LUAI_MAXCCALLS - self.nccalls,
                "variables in assignment",
            )?;
            targets.push(nv);
            // the recursive call does its own store; execution then continues
            // here with the default store for this target (as in the Java code)
            self.assignment(targets, nvars + 1)?;
        } else {
            // assignment -> `=' explist1
            self.checknext(b'=' as i32)?;
            let nexps = self.explist1(&mut e)?;
            if nexps != nvars {
                self.adjust_assign(nvars, nexps, &mut e)?;
                if nexps > nvars {
                    self.fs().freereg -= nexps - nvars; // remove extra values
                }
            } else {
                lua_k_setoneret(self.fs(), &mut e); // close last expression
                let var = targets[nvars as usize - 1];
                lua_k_storevar(self.fs(), &var, &mut e)?;
                return Ok(()); // avoid default
            }
        }
        let reg = self.fs_ref().freereg - 1;
        init_exp(&mut e, ExpKind::VNonReloc, reg); // default assignment
        let var = targets[nvars as usize - 1];
        lua_k_storevar(self.fs(), &var, &mut e)
    }

    fn cond(&mut self) -> Result<i32, String> {
        // cond -> exp
        let mut v = ExpDesc::new();
        self.expr(&mut v)?; // read condition
        if v.k == ExpKind::VNil {
            // `falses' are all equal here
            v.k = ExpKind::VFalse;
        }
        lua_k_goiftrue(self.fs(), &mut v)?;
        Ok(v.f)
    }

    fn breakstat(&mut self) -> Result<(), String> {
        let mut upval = false;
        let mut bl = self.fs_ref().bl;
        while bl != -1 && !self.blocks[bl as usize].isbreakable {
            upval |= self.blocks[bl as usize].upval;
            bl = self.blocks[bl as usize].previous;
        }
        if bl == -1 {
            return Err(self.ls.syntax_error("no loop to break"));
        }
        if upval {
            let nactvar = self.blocks[bl as usize].nactvar;
            self.code_abc(OpCode::OP_CLOSE, nactvar, 0, 0)?;
        }
        let line = self.ls.lastline;
        let j = lua_k_jump(self.fs(), line)?;
        let bl = self.fs_ref().bl;
        let mut blk = 0;
        let mut b = bl;
        while b != -1 && !self.blocks[b as usize].isbreakable {
            b = self.blocks[b as usize].previous;
        }
        blk = b;
        let mut breaklist = self.blocks[blk as usize].breaklist;
        lua_k_concat(self.fs(), &mut breaklist, j)?;
        self.blocks[blk as usize].breaklist = breaklist;
        Ok(())
    }

    fn whilestat(&mut self, line: i32) -> Result<(), String> {
        // whilestat -> WHILE cond DO block END
        self.next_token()?; // skip WHILE
        let whileinit = lua_k_getlabel(self.fs());
        let condexit = self.cond()?;
        self.enterblock(true);
        self.checknext(TK_DO)?;
        self.block()?;
        let line2 = self.ls.lastline;
        let j = lua_k_jump(self.fs(), line2)?;
        lua_k_patchlist(self.fs(), j, whileinit)?;
        self.check_match(TK_END, TK_WHILE, line)?;
        self.leaveblock()?;
        lua_k_patchtohere(self.fs(), condexit)?; // false conditions finish the loop
        Ok(())
    }

    fn repeatstat(&mut self, line: i32) -> Result<(), String> {
        // repeatstat -> REPEAT block UNTIL cond
        let repeat_init = lua_k_getlabel(self.fs());
        self.enterblock(true); // loop block
        self.enterblock(false); // scope block
        self.next_token()?; // skip REPEAT
        self.chunk()?;
        self.check_match(TK_UNTIL, TK_REPEAT, line)?;
        let condexit = self.cond()?; // read condition (inside scope block)
        let scope_upval = self.blocks[self.fs_ref().bl as usize].upval;
        if !scope_upval {
            // no upvalues?
            self.leaveblock()?; // finish scope
            lua_k_patchlist(self.fs(), condexit, repeat_init)?; // close the loop
        } else {
            // complete semantics when there are upvalues
            self.breakstat()?; // if condition then break
            lua_k_patchtohere(self.fs(), condexit)?; // else...
            self.leaveblock()?; // finish scope...
            let line2 = self.ls.lastline;
            let j = lua_k_jump(self.fs(), line2)?;
            lua_k_patchlist(self.fs(), j, repeat_init)?; // and repeat
        }
        self.leaveblock()?; // finish loop
        Ok(())
    }

    fn exp1(&mut self) -> Result<ExpKind, String> {
        let mut e = ExpDesc::new();
        self.expr(&mut e)?;
        let k = e.k;
        lua_k_exp2nextreg(self.fs(), &mut e)?;
        Ok(k)
    }

    fn forbody(&mut self, base_: i32, line: i32, nvars: i32, isnum: bool) -> Result<(), String> {
        // forbody -> DO block
        self.adjustlocalvars(3)?; // control variables
        self.checknext(TK_DO)?;
        let prep = if isnum {
            self.code_asbx(OpCode::OP_FORPREP, base_, NO_JUMP)?
        } else {
            let l = self.ls.lastline;
            lua_k_jump(self.fs(), l)?
        };
        self.enterblock(false); // scope for declared variables
        self.adjustlocalvars(nvars)?;
        lua_k_reserveregs(self.fs(), nvars)?;
        self.block()?;
        self.leaveblock()?; // end of scope for declared variables
        lua_k_patchtohere(self.fs(), prep)?;
        let endfor = if isnum {
            self.code_asbx(OpCode::OP_FORLOOP, base_, NO_JUMP)?
        } else {
            self.code_abc(OpCode::OP_TFORLOOP, base_, 0, nvars)?
        };
        lua_k_fixline(self.fs(), line); // pretend that `OP_FOR' starts the loop
        if isnum {
            lua_k_patchlist(self.fs(), endfor, prep + 1)?;
        } else {
            let l = self.ls.lastline;
            let j = lua_k_jump(self.fs(), l)?;
            lua_k_patchlist(self.fs(), j, prep + 1)?;
        }
        Ok(())
    }

    fn fornum(&mut self, varname: Rc<LuaStr>, line: i32) -> Result<(), String> {
        // fornum -> NAME = exp1,exp1[,exp1] forbody
        let base_ = self.fs_ref().freereg;
        self.new_localvarliteral("(for index)", 0)?;
        self.new_localvarliteral("(for limit)", 1)?;
        self.new_localvarliteral("(for step)", 2)?;
        self.new_localvar(varname, 3)?;
        self.checknext(b'=' as i32)?;
        self.exp1()?; // initial value
        self.checknext(b',' as i32)?;
        self.exp1()?; // limit
        if self.testnext(b',' as i32)? {
            self.exp1()?; // optional step
        } else {
            // default step = 1
            let freereg = self.fs_ref().freereg;
            let k = lua_k_number_k(self.fs(), 1.0);
            self.code_abx(OpCode::OP_LOADK, freereg, k)?;
            lua_k_reserveregs(self.fs(), 1)?;
        }
        self.forbody(base_, line, 1, true)
    }

    fn forlist(&mut self, indexname: Rc<LuaStr>) -> Result<(), String> {
        // forlist -> NAME {,NAME} IN explist1 forbody
        let mut e = ExpDesc::new();
        let mut nvars = 0;
        let base_ = self.fs_ref().freereg;
        // create control variables
        self.new_localvarliteral("(for generator)", nvars)?;
        nvars += 1;
        self.new_localvarliteral("(for state)", nvars)?;
        nvars += 1;
        self.new_localvarliteral("(for control)", nvars)?;
        nvars += 1;
        // create declared variables
        self.new_localvar(indexname, nvars)?;
        nvars += 1;
        while self.testnext(b',' as i32)? {
            let n = self.str_checkname()?;
            self.new_localvar(n, nvars)?;
            nvars += 1;
        }
        self.checknext(TK_IN)?;
        let line = self.ls.linenumber;
        let nexps = self.explist1(&mut e)?;
        self.adjust_assign(3, nexps, &mut e)?;
        lua_k_checkstack(self.fs(), 3)?; // extra space to call generator
        self.forbody(base_, line, nvars - 3, false)
    }

    fn forstat(&mut self, line: i32) -> Result<(), String> {
        // forstat -> FOR (fornum | forlist) END
        self.enterblock(true); // scope for loop and control variables
        self.next_token()?; // skip `for'
        let varname = self.str_checkname()?; // first variable name
        match self.ls.t.token {
            c if c == b'=' as i32 => self.fornum(varname, line)?,
            c if c == b',' as i32 || c == TK_IN => self.forlist(varname)?,
            _ => {
                return Err(self
                    .ls
                    .syntax_error(&format!("{} or {} expected", lua_ql("="), lua_ql("in"))))
            }
        }
        self.check_match(TK_END, TK_FOR, line)?;
        self.leaveblock() // loop scope (`break' jumps to this point)
    }

    fn test_then_block(&mut self) -> Result<i32, String> {
        // test_then_block -> [IF | ELSEIF] cond THEN block
        self.next_token()?; // skip IF or ELSEIF
        let condexit = self.cond()?;
        self.checknext(TK_THEN)?;
        self.block()?; // `then' part
        Ok(condexit)
    }

    fn ifstat(&mut self, line: i32) -> Result<(), String> {
        // ifstat -> IF cond THEN block {ELSEIF cond THEN block} [ELSE block] END
        let mut escapelist = NO_JUMP;
        let mut flist = self.test_then_block()?; // IF cond THEN block
        while self.ls.t.token == TK_ELSEIF {
            let l = self.ls.lastline;
            let j = lua_k_jump(self.fs(), l)?;
            lua_k_concat(self.fs(), &mut escapelist, j)?;
            lua_k_patchtohere(self.fs(), flist)?;
            flist = self.test_then_block()?; // ELSEIF cond THEN block
        }
        if self.ls.t.token == TK_ELSE {
            let l = self.ls.lastline;
            let j = lua_k_jump(self.fs(), l)?;
            lua_k_concat(self.fs(), &mut escapelist, j)?;
            lua_k_patchtohere(self.fs(), flist)?;
            self.next_token()?; // skip ELSE (after patch, for correct line info)
            self.block()?; // `else' part
        } else {
            lua_k_concat(self.fs(), &mut escapelist, flist)?;
        }
        lua_k_patchtohere(self.fs(), escapelist)?;
        self.check_match(TK_END, TK_IF, line)
    }

    fn localfunc(&mut self) -> Result<(), String> {
        let mut v = ExpDesc::new();
        let mut b = ExpDesc::new();
        let name = self.str_checkname()?;
        self.new_localvar(name, 0)?;
        let reg = self.fs_ref().freereg;
        init_exp(&mut v, ExpKind::VLocal, reg);
        lua_k_reserveregs(self.fs(), 1)?;
        self.adjustlocalvars(1)?;
        let line = self.ls.linenumber;
        self.body(&mut b, false, line)?;
        lua_k_storevar(self.fs(), &v, &mut b)?;
        // debug information will only see the variable after this point!
        let nactvar = self.fs_ref().nactvar;
        let pc = self.fs_ref().pc as usize;
        let loc = self.fs_ref().actvar[(nactvar - 1) as usize] as usize;
        self.fs().f.locvars[loc].startpc = pc;
        Ok(())
    }

    fn localstat(&mut self) -> Result<(), String> {
        // stat -> LOCAL NAME {`,' NAME} [`=' explist1]
        let mut nvars = 0;
        loop {
            let name = self.str_checkname()?;
            self.new_localvar(name, nvars)?;
            nvars += 1;
            if !self.testnext(b',' as i32)? {
                break;
            }
        }
        let mut e = ExpDesc::new();
        let nexps;
        if self.testnext(b'=' as i32)? {
            nexps = self.explist1(&mut e)?;
        } else {
            e.k = ExpKind::VVoid;
            nexps = 0;
        }
        self.adjust_assign(nvars, nexps, &mut e)?;
        self.adjustlocalvars(nvars)
    }

    fn funcname(&mut self, v: &mut ExpDesc) -> Result<bool, String> {
        // funcname -> NAME {field} [`:' NAME]
        let mut needself = false;
        self.singlevar(v)?;
        while self.ls.t.token == b'.' as i32 {
            self.field(v)?;
        }
        if self.ls.t.token == b':' as i32 {
            needself = true;
            self.field(v)?;
        }
        Ok(needself)
    }

    fn funcstat(&mut self, line: i32) -> Result<(), String> {
        // funcstat -> FUNCTION funcname body
        self.next_token()?; // skip FUNCTION
        let mut v = ExpDesc::new();
        let mut b = ExpDesc::new();
        let needself = self.funcname(&mut v)?;
        self.body(&mut b, needself, line)?;
        lua_k_storevar(self.fs(), &v, &mut b)?;
        lua_k_fixline(self.fs(), line); // definition `happens' in the first line
        Ok(())
    }

    fn exprstat(&mut self) -> Result<(), String> {
        // stat -> func | assignment
        let mut v = ExpDesc::new();
        self.primaryexp(&mut v)?;
        if v.k == ExpKind::VCall {
            // stat -> func
            setarg_c_at(self.fs(), v.info as usize, 1); // call statement uses no results
        } else {
            // stat -> assignment
            let mut targets = vec![v];
            self.assignment(&mut targets, 1)?;
        }
        Ok(())
    }

    fn retstat(&mut self) -> Result<(), String> {
        // stat -> RETURN explist
        self.next_token()?; // skip RETURN
        let mut e = ExpDesc::new();
        let first;
        let mut nret;
        if Self::block_follow(self.ls.t.token) || self.ls.t.token == b';' as i32 {
            first = 0; // return no values
            nret = 0;
        } else {
            nret = self.explist1(&mut e)?; // optional return values
            if hasmultret(e.k) {
                lua_k_setmultret(self.fs(), &mut e);
                if e.k == ExpKind::VCall && nret == 1 {
                    // tail call?
                    let mut inst = self.fs_ref().f.code[e.info as usize];
                    let mut pc = inst;
                    set_opcode(&mut pc, OpCode::OP_TAILCALL);
                    inst = pc;
                    self.fs().f.code[e.info as usize] = inst;
                }
                first = self.fs_ref().nactvar;
                nret = LUA_MULTRET; // return all values
            } else {
                if nret == 1 {
                    // only one single value?
                    first = lua_k_exp2anyreg(self.fs(), &mut e)?;
                } else {
                    lua_k_exp2nextreg(self.fs(), &mut e)?; // values must go to the `stack'
                    first = self.fs_ref().nactvar; // return all `active' values
                }
            }
        }
        let line = self.ls.lastline;
        lua_k_ret(self.fs(), first, nret, line)
    }

    fn statement(&mut self) -> Result<bool, String> {
        let line = self.ls.linenumber; // may be needed for error messages
        match self.ls.t.token {
            TK_IF => {
                self.ifstat(line)?;
                Ok(false)
            }
            TK_WHILE => {
                self.whilestat(line)?;
                Ok(false)
            }
            TK_DO => {
                self.next_token()?; // skip DO
                self.block()?;
                self.check_match(TK_END, TK_DO, line)?;
                Ok(false)
            }
            TK_FOR => {
                self.forstat(line)?;
                Ok(false)
            }
            TK_REPEAT => {
                self.repeatstat(line)?;
                Ok(false)
            }
            TK_FUNCTION => {
                self.funcstat(line)?;
                Ok(false)
            }
            TK_LOCAL => {
                self.next_token()?; // skip LOCAL
                if self.testnext(TK_FUNCTION)? {
                    self.localfunc()?;
                } else {
                    self.localstat()?;
                }
                Ok(false)
            }
            TK_RETURN => {
                self.retstat()?;
                Ok(true) // must be last statement
            }
            TK_BREAK => {
                self.next_token()?; // skip BREAK
                self.breakstat()?;
                Ok(true) // must be last statement
            }
            _ => {
                self.exprstat()?;
                Ok(false)
            }
        }
    }

    fn chunk(&mut self) -> Result<(), String> {
        // chunk -> { stat [`;'] }
        let mut islast = false;
        self.enterlevel()?;
        while !islast && !Self::block_follow(self.ls.t.token) {
            islast = self.statement()?;
            self.testnext(b';' as i32)?;
            let fs = self.fs();
            lua_assert!(fs.f.maxstacksize as i32 >= fs.freereg && fs.freereg >= fs.nactvar);
            fs.freereg = fs.nactvar; // free registers
        }
        self.leavelevel();
        Ok(())
    }
}

/// `ConsControl` for table constructors.
pub struct ConsControl {
    pub v: ExpDesc, /* last list item read */
    pub t: ExpDesc, /* table descriptor */
    pub nh: i32,    /* total number of `record' elements */
    pub na: i32,    /* total number of array elements */
    pub tostore: i32, /* number of array elements pending to be stored */
}

pub const UNARY_PRIORITY: i32 = 8;

/// ORDER OPR: left and right priorities for each binary operator.
pub static PRIORITY: [(i32, i32); 15] = [
    (6, 6),   // add
    (6, 6),   // sub
    (7, 7),   // mul
    (7, 7),   // div
    (7, 7),   // mod
    (10, 9),  // pow
    (5, 4),   // concat
    (3, 3),   // ne
    (3, 3),   // eq
    (3, 3),   // lt
    (3, 3),   // le
    (3, 3),   // gt
    (3, 3),   // ge
    (2, 2),   // and
    (1, 1),   // or
];

fn getunopr(op: i32) -> UnOpr {
    match op {
        TK_NOT => UnOpr::Not,
        c if c == b'-' as i32 => UnOpr::Minus,
        c if c == b'#' as i32 => UnOpr::Len,
        _ => UnOpr::NoUnOpr,
    }
}

fn getbinopr(op: i32) -> BinOpr {
    match op {
        c if c == b'+' as i32 => BinOpr::Add,
        c if c == b'-' as i32 => BinOpr::Sub,
        c if c == b'*' as i32 => BinOpr::Mul,
        c if c == b'/' as i32 => BinOpr::Div,
        c if c == b'%' as i32 => BinOpr::Mod,
        c if c == b'^' as i32 => BinOpr::Pow,
        TK_CONCAT => BinOpr::Concat,
        TK_NE => BinOpr::Ne,
        TK_EQ => BinOpr::Eq,
        c if c == b'<' as i32 => BinOpr::Lt,
        TK_LE => BinOpr::Le,
        c if c == b'>' as i32 => BinOpr::Gt,
        TK_GE => BinOpr::Ge,
        TK_AND => BinOpr::And,
        TK_OR => BinOpr::Or,
        _ => BinOpr::NoBinOpr,
    }
}

fn setarg_c_at(fs: &mut FuncState, pc: usize, c: i32) {
    let mut i = fs.f.code[pc];
    setarg_c(&mut i, c);
    fs.f.code[pc] = i;
}

/// Port of `luaY_parser`: parses a whole chunk, returning its main prototype.
pub fn lua_y_parser(z: &mut ZIO, name: &str) -> Result<Proto, String> {
    let data = std::mem::take(&mut z.data);
    let zio = ZIO::from_bytes(data);
    let mut p = Parser::new(zio, name);
    p.open_func()?;
    p.fs().f.is_vararg = VARARG_ISVARARG; // main func. is always vararg
    p.next_token()?; // read first token
    p.chunk()?;
    p.check(TK_EOS)?;
    let fs = p.close_func()?;
    lua_assert!(fs.f.nups == 0);
    lua_assert!(p.fstack.is_empty());
    Ok(fs.f)
}

