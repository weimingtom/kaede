//! `lua_lex.rs` -- port of `java/src/kurumi/LuaLex.java`
//!
//! Lexical analyzer.  Unlike the Java version there is no global string table
//! carrying a `reserved` flag; reserved words are recognised by lookup.

use std::rc::Rc;

use crate::clib;
use crate::lua_object::{lua_o_chunkid_n, lua_o_str2d};
use crate::lua_string::{lua_s_new, LuaStr};
use crate::lua_zio::ZIO;

pub const FIRST_RESERVED: i32 = 257;

/// maximum length of a reserved word ("function")
pub const TOKEN_LEN: usize = 9;

// ORDER RESERVED
pub const TK_AND: i32 = FIRST_RESERVED;
pub const TK_BREAK: i32 = FIRST_RESERVED + 1;
pub const TK_DO: i32 = FIRST_RESERVED + 2;
pub const TK_ELSE: i32 = FIRST_RESERVED + 3;
pub const TK_ELSEIF: i32 = FIRST_RESERVED + 4;
pub const TK_END: i32 = FIRST_RESERVED + 5;
pub const TK_FALSE: i32 = FIRST_RESERVED + 6;
pub const TK_FOR: i32 = FIRST_RESERVED + 7;
pub const TK_FUNCTION: i32 = FIRST_RESERVED + 8;
pub const TK_IF: i32 = FIRST_RESERVED + 9;
pub const TK_IN: i32 = FIRST_RESERVED + 10;
pub const TK_LOCAL: i32 = FIRST_RESERVED + 11;
pub const TK_NIL: i32 = FIRST_RESERVED + 12;
pub const TK_NOT: i32 = FIRST_RESERVED + 13;
pub const TK_OR: i32 = FIRST_RESERVED + 14;
pub const TK_REPEAT: i32 = FIRST_RESERVED + 15;
pub const TK_RETURN: i32 = FIRST_RESERVED + 16;
pub const TK_THEN: i32 = FIRST_RESERVED + 17;
pub const TK_TRUE: i32 = FIRST_RESERVED + 18;
pub const TK_UNTIL: i32 = FIRST_RESERVED + 19;
pub const TK_WHILE: i32 = FIRST_RESERVED + 20;
pub const TK_CONCAT: i32 = FIRST_RESERVED + 21;
pub const TK_DOTS: i32 = FIRST_RESERVED + 22;
pub const TK_EQ: i32 = FIRST_RESERVED + 23;
pub const TK_GE: i32 = FIRST_RESERVED + 24;
pub const TK_LE: i32 = FIRST_RESERVED + 25;
pub const TK_NE: i32 = FIRST_RESERVED + 26;
pub const TK_NUMBER: i32 = FIRST_RESERVED + 27;
pub const TK_NAME: i32 = FIRST_RESERVED + 28;
pub const TK_STRING: i32 = FIRST_RESERVED + 29;
pub const TK_EOS: i32 = FIRST_RESERVED + 30;

/// number of reserved words
pub const NUM_RESERVED: usize = (TK_WHILE - FIRST_RESERVED + 1) as usize;

pub const EOZ: i32 = -1;

// ORDER RESERVED
pub static LUA_X_TOKENS: [&str; 31] = [
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in",
    "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while", "..",
    "...", "==", ">=", "<=", "~=", "<number>", "<name>", "<string>", "<eof>",
];

fn reserved_token(name: &[u8]) -> Option<i32> {
    for i in 0..NUM_RESERVED {
        if LUA_X_TOKENS[i].as_bytes() == name {
            return Some(FIRST_RESERVED + i as i32);
        }
    }
    None
}

#[derive(Clone, Default)]
pub struct SemInfo {
    pub r: f64, /* lua_Number */
    pub ts: Option<Rc<LuaStr>>,
}

#[derive(Clone, Default)]
pub struct Token {
    pub token: i32,
    pub seminfo: SemInfo,
}

impl Token {
    pub fn new() -> Token {
        Token {
            token: 0,
            seminfo: SemInfo::default(),
        }
    }
}

pub struct LexState {
    pub current: i32,   /* current character (charint) */
    pub linenumber: i32, /* input line counter */
    pub lastline: i32,  /* line of last token `consumed' */
    pub t: Token,       /* current token */
    pub lookahead: Token, /* look ahead token */
    pub z: ZIO,         /* input stream */
    pub buff: Vec<u8>,  /* buffer for tokens */
    pub source: Rc<LuaStr>, /* current source name */
    pub decpoint: u8,   /* locale decimal point */
}

/// Port of `luaX_init` (nothing to do without a string table).
pub fn lua_x_init(_L: &mut crate::lua_state::LuaState) {}

pub fn lua_x_token2str(token: i32) -> String {
    if token < FIRST_RESERVED {
        if clib::iscntrl(token as u8) {
            format!("char({})", token)
        } else {
            format!("{}", token as u8 as char)
        }
    } else {
        LUA_X_TOKENS[(token - FIRST_RESERVED) as usize].to_string()
    }
}

impl LexState {
    pub fn new(z: ZIO, source: Rc<LuaStr>) -> LexState {
        let mut ls = LexState {
            current: EOZ,
            linenumber: 1,
            lastline: 1,
            t: Token::new(),
            lookahead: Token::new(),
            z,
            buff: Vec::new(),
            source,
            decpoint: b'.',
        };
        ls.lookahead.token = TK_EOS;
        ls.next();
        ls
    }

    pub fn next(&mut self) {
        self.current = match self.z.getc() {
            Some(c) => c as i32,
            None => EOZ,
        };
    }

    pub fn curr_is_newline(&self) -> bool {
        self.current == b'\n' as i32 || self.current == b'\r' as i32
    }

    pub fn save(&mut self, c: u8) {
        self.buff.push(c);
    }

    pub fn save_and_next(&mut self) {
        let c = self.current as u8;
        self.save(c);
        self.next();
    }

    pub fn reset_buffer(&mut self) {
        self.buff.clear();
    }

    pub fn buff_len(&self) -> usize {
        self.buff.len()
    }

    /// Port of `luaX_lexerror`.
    pub fn lex_error(&self, msg: &str, token: i32) -> String {
        let chunkid = lua_o_chunkid_n(&self.source.bytes, 80);
        let mut out = format!("{}:{}: {}", chunkid, self.linenumber, msg);
        if token != 0 {
            out.push_str(&format!(" near '{}'", self.txt_token(token)));
        }
        out
    }

    pub fn syntax_error(&self, msg: &str) -> String {
        self.lex_error(msg, self.t.token)
    }

    fn txt_token(&self, token: i32) -> String {
        match token {
            TK_NAME | TK_STRING | TK_NUMBER => {
                // the Java version returns a C string: stop at the first NUL
                let end = self
                    .buff
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(self.buff.len());
                String::from_utf8_lossy(&self.buff[..end]).into_owned()
            }
            _ => lua_x_token2str(token),
        }
    }

    fn inclinenumber(&mut self) -> Result<(), String> {
        let old = self.current;
        lua_assert!(self.curr_is_newline());
        self.next();
        if self.curr_is_newline() && self.current != old {
            self.next();
        }
        self.linenumber += 1;
        if self.linenumber >= crate::lua_limits::MAX_INT {
            return Err(self.syntax_error("chunk has too many lines"));
        }
        Ok(())
    }

    fn check_next(&mut self, set: &[u8]) -> bool {
        if self.current < 0 || !set.contains(&(self.current as u8)) {
            return false;
        }
        self.save_and_next();
        true
    }

    fn buffreplace(&mut self, from: u8, to: u8) {
        for c in self.buff.iter_mut() {
            if *c == from {
                *c = to;
            }
        }
    }

    fn read_numeral(&mut self, seminfo: &mut SemInfo) -> Result<(), String> {
        lua_assert!(clib::isdigit(self.current as u8));
        loop {
            self.save_and_next();
            if !(clib::isdigit(self.current as u8) || self.current == b'.' as i32) {
                break;
            }
        }
        if self.check_next(b"Ee") {
            self.check_next(b"+-");
        }
        while self.current > 0
            && (clib::isalnum(self.current as u8) || self.current == b'_' as i32)
        {
            self.save_and_next();
        }
        self.save(b'\0');
        self.buffreplace(b'.', self.decpoint);
        let bytes = self.buff_without_nul();
        match lua_o_str2d(&bytes) {
            Some(v) => {
                seminfo.r = v;
                Ok(())
            }
            None => Err(self.lex_error("malformed number", TK_NUMBER)),
        }
    }

    fn buff_without_nul(&self) -> Vec<u8> {
        let mut v = self.buff.clone();
        if v.last() == Some(&0) {
            v.pop();
        }
        v
    }

    fn skip_sep(&mut self) -> i32 {
        let mut count = 0i32;
        let s = self.current;
        lua_assert!(s == b'[' as i32 || s == b']' as i32);
        self.save_and_next();
        while self.current == b'=' as i32 {
            self.save_and_next();
            count += 1;
        }
        if self.current == s {
            count
        } else {
            -count - 1
        }
    }

    fn read_long_string(&mut self, seminfo: Option<&mut SemInfo>, sep: i32) -> Result<(), String> {
        self.save_and_next(); // skip 2nd `['
        if self.curr_is_newline() {
            self.inclinenumber()?;
        }
        loop {
            match self.current {
                EOZ => {
                    return Err(self.lex_error(
                        if seminfo.is_some() {
                            "unfinished long string"
                        } else {
                            "unfinished long comment"
                        },
                        TK_EOS,
                    ));
                }
                c if c == b']' as i32 => {
                    if self.skip_sep() == sep {
                        self.save_and_next(); // skip 2nd `]'
                        break;
                    }
                }
                c if c == b'\n' as i32 || c == b'\r' as i32 => {
                    self.save(b'\n');
                    self.inclinenumber()?;
                    if seminfo.is_none() {
                        self.reset_buffer(); // avoid wasting space
                    }
                }
                _ => {
                    if seminfo.is_some() {
                        self.save_and_next();
                    } else {
                        self.next();
                    }
                }
            }
        }
        if let Some(si) = seminfo {
            let start = 2 + sep as usize;
            let len = self.buff.len();
            let bytes = self.buff[start..len - start].to_vec();
            si.ts = Some(crate::lua_string::lua_s_newlstr(&bytes));
        }
        Ok(())
    }

    fn read_string(&mut self, del: i32, seminfo: &mut SemInfo) -> Result<(), String> {
        self.save_and_next();
        while self.current != del {
            match self.current {
                EOZ => return Err(self.lex_error("unfinished string", TK_EOS)),
                c if c == b'\n' as i32 || c == b'\r' as i32 => {
                    return Err(self.lex_error("unfinished string", TK_STRING))
                }
                c if c == b'\\' as i32 => {
                    self.next(); // do not save the `\'
                    let mut c: u8;
                    match self.current {
                        EOZ => continue, // will raise an error next loop
                        x if x == b'a' as i32 => {
                            c = 7;
                        }
                        x if x == b'b' as i32 => {
                            c = 8;
                        }
                        x if x == b'f' as i32 => {
                            c = 12;
                        }
                        x if x == b'n' as i32 => {
                            c = b'\n';
                        }
                        x if x == b'r' as i32 => {
                            c = b'\r';
                        }
                        x if x == b't' as i32 => {
                            c = b'\t';
                        }
                        x if x == b'v' as i32 => {
                            c = 11;
                        }
                        x if x == b'\n' as i32 || x == b'\r' as i32 => {
                            self.save(b'\n');
                            self.inclinenumber()?;
                            continue;
                        }
                        _ => {
                            if !clib::isdigit(self.current as u8) {
                                self.save_and_next(); // handles \\, \", \', and \?
                                continue;
                            } else {
                                // \xxx
                                let mut i = 0;
                                let mut cv: u32 = 0;
                                loop {
                                    cv = cv * 10 + (self.current - b'0' as i32) as u32;
                                    self.next();
                                    i += 1;
                                    if !(i < 3 && clib::isdigit(self.current as u8)) {
                                        break;
                                    }
                                }
                                if cv > 255 {
                                    return Err(self.lex_error(
                                        "escape sequence too large",
                                        TK_STRING,
                                    ));
                                }
                                c = cv as u8;
                                self.save(c);
                                continue;
                            }
                        }
                    }
                    self.save(c);
                    self.next();
                }
                _ => self.save_and_next(),
            }
        }
        self.save_and_next(); // skip delimiter
        let len = self.buff.len();
        let bytes = self.buff[1..len - 1].to_vec();
        seminfo.ts = Some(crate::lua_string::lua_s_newlstr(&bytes));
        Ok(())
    }

    fn llex(&mut self, seminfo: &mut SemInfo) -> Result<i32, String> {
        self.reset_buffer();
        loop {
            match self.current {
                c if c == b'\n' as i32 || c == b'\r' as i32 => {
                    self.inclinenumber()?;
                    continue;
                }
                c if c == b'-' as i32 => {
                    self.next();
                    if self.current != b'-' as i32 {
                        return Ok(b'-' as i32);
                    }
                    // else is a comment
                    self.next();
                    if self.current == b'[' as i32 {
                        let sep = self.skip_sep();
                        self.reset_buffer(); // `skip_sep' may dirty the buffer
                        if sep >= 0 {
                            self.read_long_string(None, sep)?;
                            self.reset_buffer();
                            continue;
                        }
                    }
                    while !self.curr_is_newline() && self.current != EOZ {
                        self.next();
                    }
                    continue;
                }
                c if c == b'[' as i32 => {
                    let sep = self.skip_sep();
                    if sep >= 0 {
                        self.read_long_string(Some(seminfo), sep)?;
                        return Ok(TK_STRING);
                    } else if sep == -1 {
                        return Ok(b'[' as i32);
                    } else {
                        return Err(self.lex_error("invalid long string delimiter", TK_STRING));
                    }
                }
                c if c == b'=' as i32 => {
                    self.next();
                    if self.current != b'=' as i32 {
                        return Ok(b'=' as i32);
                    }
                    self.next();
                    return Ok(TK_EQ);
                }
                c if c == b'<' as i32 => {
                    self.next();
                    if self.current != b'=' as i32 {
                        return Ok(b'<' as i32);
                    }
                    self.next();
                    return Ok(TK_LE);
                }
                c if c == b'>' as i32 => {
                    self.next();
                    if self.current != b'=' as i32 {
                        return Ok(b'>' as i32);
                    }
                    self.next();
                    return Ok(TK_GE);
                }
                c if c == b'~' as i32 => {
                    self.next();
                    if self.current != b'=' as i32 {
                        return Ok(b'~' as i32);
                    }
                    self.next();
                    return Ok(TK_NE);
                }
                c if c == b'"' as i32 || c == b'\'' as i32 => {
                    self.read_string(c, seminfo)?;
                    return Ok(TK_STRING);
                }
                c if c == b'.' as i32 => {
                    self.save_and_next();
                    if self.check_next(b".") {
                        if self.check_next(b".") {
                            return Ok(TK_DOTS);
                        }
                        return Ok(TK_CONCAT);
                    } else if !clib::isdigit(self.current as u8) {
                        return Ok(b'.' as i32);
                    } else {
                        self.read_numeral(seminfo)?;
                        return Ok(TK_NUMBER);
                    }
                }
                EOZ => return Ok(TK_EOS),
                _ => {
                    if self.current > 0 && clib::isspace(self.current as u8) {
                        self.next();
                        continue;
                    } else if self.current > 0 && clib::isdigit(self.current as u8) {
                        self.read_numeral(seminfo)?;
                        return Ok(TK_NUMBER);
                    } else if self.current > 0
                        && (clib::isalpha(self.current as u8) || self.current == b'_' as i32)
                    {
                        while self.current > 0
                            && (clib::isalnum(self.current as u8) || self.current == b'_' as i32)
                        {
                            self.save_and_next();
                        }
                        let name = self.buff.clone();
                        let ts = crate::lua_string::lua_s_newlstr(&name);
                        if let Some(tok) = reserved_token(&name) {
                            return Ok(tok);
                        }
                        seminfo.ts = Some(ts);
                        return Ok(TK_NAME);
                    } else {
                        let c = self.current;
                        self.next();
                        return Ok(c);
                    }
                }
            }
        }
    }

    /// Port of `luaX_next`.
    pub fn next_token(&mut self) -> Result<(), String> {
        self.lastline = self.linenumber;
        if self.lookahead.token != TK_EOS {
            // is there a look-ahead token?
            self.t = self.lookahead.clone();
            self.lookahead.token = TK_EOS;
            Ok(())
        } else {
            let mut si = std::mem::take(&mut self.t.seminfo);
            let tok = self.llex(&mut si)?;
            self.t.seminfo = si;
            self.t.token = tok;
            Ok(())
        }
    }

    /// Port of `luaX_lookahead`.
    pub fn look_ahead(&mut self) -> Result<(), String> {
        lua_assert!(self.lookahead.token == TK_EOS);
        let mut si = std::mem::take(&mut self.lookahead.seminfo);
        let tok = self.llex(&mut si)?;
        self.lookahead.seminfo = si;
        self.lookahead.token = tok;
        Ok(())
    }
}
