//! `lua_io_lib.rs` -- port of `java/src/kurumi/LuaIOLib.java`
//!
//! Standard I/O library.  The Java code wraps `StreamProxy` (a `System.IO.Stream`
//! wrapper) in a userdata called `FilePtr`; this port wraps native handles in a
//! `Handle` enum stored in a `"FILE*"` userdata.  As in the Java/C originals,
//! `io` keeps its current input/output files in a private environment table
//! (the closure environment), together with the `__close` metamethod used by
//! `file:close`.

use std::cell::RefCell;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, Read, Seek, SeekFrom, Write};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::lua::*;
use crate::lua_api::*;
use crate::lua_aux_lib::*;
use crate::lua_do::{LuaError, LuaResult};
use crate::lua_object::{UserData, UserDataKind};
use crate::lua_state::LuaState;

/// Name of the file-handle metatable (`LuaLib.LUA_FILEHANDLE`).
const FILE_HANDLE: &str = "FILE*";

pub const IO_INPUT: i32 = 1;
pub const IO_OUTPUT: i32 = 2;

static FNAMES: [&str; 2] = ["input", "output"];

/// `setvbuf` buffering modes (C's `_IONBF`, `_IOFBF`, `_IOLBF`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum BufMode {
    No,
    Full,
    Line,
}

/// State of an open file: the native handle plus a stdio-like write buffer.
///
/// The buffer exists so that `file:setvbuf` and the default (fully buffered)
/// file behaviour match C stdio: data written to one handle is not visible to
/// another handle until it is flushed (by `flush`, `close`, `seek`, a read on
/// the *same* handle, dropping the handle, or program exit).  `Drop` flushes
/// as a last resort so that abandoned handles (e.g. `io.output(f)` being
/// replaced) still write their data, matching the GC finalizer of the C/Java
/// implementations.
struct FileState {
    file: File,
    buf: Vec<u8>,
    mode: BufMode,
    size: usize,
    /// Whether the handle was opened with write access.  C stdio reports an
    /// error immediately when writing to a read-only stream, even if the data
    /// would otherwise be buffered.
    writable: bool,
}

impl FileState {
    fn new(file: File, writable: bool) -> FileState {
        FileState {
            file,
            buf: Vec::new(),
            mode: BufMode::Full, // C stdio: files are fully buffered by default
            size: crate::lua_conf::LUAL_BUFFERSIZE,
            writable,
        }
    }

    /// Writes the pending buffer to the OS and clears it.
    fn flush_buf(&mut self) -> std::io::Result<()> {
        if !self.buf.is_empty() {
            self.file.write_all(&self.buf)?;
            self.buf.clear();
        }
        self.file.flush()
    }

    fn write_bytes(&mut self, data: &[u8]) -> std::io::Result<()> {
        if !self.writable {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "Bad file descriptor",
            ));
        }
        match self.mode {
            BufMode::No => {
                self.file.write_all(data)?;
                self.file.flush()
            }
            BufMode::Full => {
                self.buf.extend_from_slice(data);
                if self.buf.len() >= self.size {
                    self.flush_buf()?;
                }
                Ok(())
            }
            BufMode::Line => {
                self.buf.extend_from_slice(data);
                if data.contains(&b'\n') || self.buf.len() >= self.size {
                    self.flush_buf()?;
                }
                Ok(())
            }
        }
    }
}

impl Drop for FileState {
    fn drop(&mut self) {
        unregister_file(self as *const FileState as usize);
        let _ = self.flush_buf();
    }
}

/// A native stream wrapped by a `"FILE*"` userdata.
enum Handle {
    File(FileState),
    Stdin,
    Stdout,
    Stderr,
    /// The stream was closed (the Rust `File` was dropped).
    Closed,
}

// ** {======================================================================
// ** Flush-at-exit registry
// **
// ** `std::process::exit` (used by `os.exit` and by `main`) does not run Rust
// ** destructors, so register an `atexit` hook that flushes every live file
// ** buffer.  Normal interpreter exit also drops the state and therefore the
// ** handles; the registry is then empty.
// ** =======================================================================

static LIVE_FILES: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static ATEXIT_INSTALLED: OnceLock<()> = OnceLock::new();

extern "C" {
    fn atexit(cb: extern "C" fn()) -> i32;
}

extern "C" fn flush_all_at_exit() {
    if let Ok(files) = LIVE_FILES.lock() {
        for &addr in files.iter() {
            // Every registered address belongs to a live `FileState`: the
            // `Drop` implementation unregisters it before the memory is freed.
            let fs = unsafe { &mut *(addr as *mut FileState) };
            let _ = fs.flush_buf();
        }
    }
}

fn ensure_atexit() {
    ATEXIT_INSTALLED.get_or_init(|| unsafe {
        atexit(flush_all_at_exit);
    });
}

fn register_file(fs: &FileState) {
    ensure_atexit();
    if let Ok(mut files) = LIVE_FILES.lock() {
        files.push(fs as *const FileState as usize);
    }
}

fn unregister_file(addr: usize) {
    if let Ok(mut files) = LIVE_FILES.lock() {
        if let Some(pos) = files.iter().position(|&a| a == addr) {
            files.swap_remove(pos);
        }
    }
}

/// Installs a newly opened file into a `Handle::Closed` userdata and registers
/// it for the exit-time flush.
fn install_file(ud: &Rc<RefCell<UserData>>, fs: FileState) {
    let mut u = ud.borrow_mut();
    if let Some(slot) = handle_mut(&mut u) {
        *slot = Handle::File(fs);
        if let Handle::File(state) = slot {
            register_file(state);
        }
    }
}

// ** {======================================================================
// ** Userdata helpers
// ** =======================================================================

fn handle_mut(u: &mut UserData) -> Option<&mut Handle> {
    match &mut u.data {
        UserDataKind::Any(a) => a.downcast_mut::<Handle>(),
        _ => None,
    }
}

fn handle_ref(u: &UserData) -> Option<&Handle> {
    match &u.data {
        UserDataKind::Any(a) => a.downcast_ref::<Handle>(),
        _ => None,
    }
}

fn is_closed(ud: &Rc<RefCell<UserData>>) -> bool {
    match handle_ref(&ud.borrow()) {
        Some(h) => matches!(h, Handle::Closed),
        None => true,
    }
}

fn is_regular_file(ud: &Rc<RefCell<UserData>>) -> bool {
    matches!(handle_ref(&ud.borrow()), Some(Handle::File(_)))
}

fn set_handle(ud: &Rc<RefCell<UserData>>, h: Handle) {
    if let Some(slot) = handle_mut(&mut ud.borrow_mut()) {
        *slot = h;
    }
}

fn einval() -> std::io::Error {
    std::io::Error::from_raw_os_error(22)
}

// ** }======================================================================

// ** {======================================================================
// ** Low-level stream operations over `Handle`
// ** =======================================================================

fn handle_read(h: &mut Handle, buf: &mut [u8]) -> std::io::Result<usize> {
    match h {
        Handle::File(fs) => {
            // Switching from writing to reading on the same stream flushes the
            // pending output first (as C stdio does).
            fs.flush_buf()?;
            fs.file.read(buf)
        }
        Handle::Stdin => std::io::stdin().read(buf),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "Bad file descriptor",
        )),
    }
}

fn handle_write_all(h: &mut Handle, data: &[u8]) -> std::io::Result<()> {
    match h {
        Handle::File(fs) => fs.write_bytes(data),
        Handle::Stdout => {
            let mut out = std::io::stdout();
            out.write_all(data)?;
            // std's stdout is only line buffered, and the interpreter exits
            // through `process::exit`, so flush explicitly to avoid losing the
            // tail of `io.write`.
            out.flush()
        }
        Handle::Stderr => {
            let mut err = std::io::stderr();
            err.write_all(data)?;
            err.flush()
        }
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "Bad file descriptor",
        )),
    }
}

fn handle_flush(h: &mut Handle) -> std::io::Result<()> {
    match h {
        Handle::File(fs) => fs.flush_buf(),
        Handle::Stdout => std::io::stdout().flush(),
        Handle::Stderr => std::io::stderr().flush(),
        Handle::Stdin => Ok(()),
        Handle::Closed => Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "attempt to use a closed file",
        )),
    }
}

fn handle_seek(h: &mut Handle, op: i32, offset: i64) -> std::io::Result<u64> {
    match h {
        Handle::File(fs) => {
            // Flush pending output first: the stream position (and, for
            // `seek("end")`, the file size) must reflect buffered writes.
            fs.flush_buf()?;
            let from = match op {
                0 => {
                    if offset < 0 {
                        return Err(einval());
                    }
                    SeekFrom::Start(offset as u64)
                }
                1 => SeekFrom::Current(offset),
                _ => SeekFrom::End(offset),
            };
            fs.file.seek(from)
        }
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "Illegal seek",
        )),
    }
}

fn read_byte(h: &mut Handle) -> std::io::Result<Option<u8>> {
    let mut b = [0u8; 1];
    match handle_read(h, &mut b)? {
        0 => Ok(None),
        _ => Ok(Some(b[0])),
    }
}

/// Pushes the byte read by `test_eof` back.  Only possible for real files.
fn unread_byte(h: &mut Handle) {
    if let Handle::File(fs) = h {
        let _ = fs.file.seek(SeekFrom::Current(-1));
    }
}

/// Reads one line (without the newline, or with it when `keep_eol`).
/// Returns `None` on EOF when no byte was read.
fn read_line_impl(h: &mut Handle, keep_eol: bool) -> std::io::Result<Option<Vec<u8>>> {
    match h {
        Handle::File(fs) => {
            fs.flush_buf()?; // flush pending output before switching to input
            let mut out: Vec<u8> = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = fs.file.read(&mut chunk)?;
                if n == 0 {
                    break;
                }
                if let Some(p) = chunk[..n].iter().position(|&c| c == b'\n') {
                    out.extend_from_slice(&chunk[..p]);
                    if keep_eol {
                        out.push(b'\n');
                    }
                    let back = (n - p - 1) as i64;
                    if back > 0 {
                        fs.file.seek(SeekFrom::Current(-back))?;
                    }
                    return Ok(Some(out));
                }
                out.extend_from_slice(&chunk[..n]);
            }
            Ok(if out.is_empty() { None } else { Some(out) })
        }
        Handle::Stdin => {
            let mut out: Vec<u8> = Vec::new();
            let stdin = std::io::stdin();
            let mut lock = stdin.lock();
            let n = lock.read_until(b'\n', &mut out)?;
            if n == 0 {
                return Ok(None);
            }
            let had_eol = out.last() == Some(&b'\n');
            if had_eol {
                out.pop();
            }
            if keep_eol && had_eol {
                out.push(b'\n');
            }
            Ok(Some(out))
        }
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "Bad file descriptor",
        )),
    }
}

fn read_all(h: &mut Handle) -> std::io::Result<Vec<u8>> {
    read_chars(h, u64::MAX)
}

fn read_chars(h: &mut Handle, n: u64) -> std::io::Result<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    let mut remaining = n;
    let mut chunk = [0u8; 8192];
    while remaining > 0 {
        let want = remaining.min(chunk.len() as u64) as usize;
        let got = handle_read(h, &mut chunk[..want])?;
        if got == 0 {
            break;
        }
        out.extend_from_slice(&chunk[..got]);
        remaining -= got as u64;
    }
    Ok(out)
}

/// `test_eof`: true when the stream is not at EOF (reads then pushes back).
fn test_eof(h: &mut Handle) -> std::io::Result<bool> {
    match handle_read(h, &mut [0u8; 1])? {
        0 => Ok(false),
        _ => {
            unread_byte(h);
            Ok(true)
        }
    }
}

fn is_num_start(c: u8) -> bool {
    c.is_ascii_digit() || c == b'+' || c == b'-' || c == b'.'
}

fn num_char_ok(token: &[u8], c: u8) -> bool {
    if token.is_empty() {
        return is_num_start(c);
    }
    let has_digit = token.iter().any(|b| b.is_ascii_digit());
    let has_dot = token.contains(&b'.');
    let has_exp = token.iter().any(|&b| b == b'e' || b == b'E');
    if c.is_ascii_digit() {
        return true;
    }
    if c == b'.' {
        return !has_dot && !has_exp;
    }
    if c == b'e' || c == b'E' {
        return !has_exp && has_digit;
    }
    if c == b'+' || c == b'-' {
        return matches!(token.last(), Some(b'e') | Some(b'E'));
    }
    false
}

/// `read_number`: skip spaces, read a numeric token (`fscanf("%lf")`-style).
fn read_number(h: &mut Handle) -> std::io::Result<Option<f64>> {
    let mut c = loop {
        match read_byte(h)? {
            None => return Ok(None),
            Some(c) if crate::clib::isspace(c) => continue,
            Some(c) => break c,
        }
    };
    let mut token: Vec<u8> = Vec::new();
    loop {
        if num_char_ok(&token, c) {
            token.push(c);
        } else {
            unread_byte(h);
            break;
        }
        match read_byte(h)? {
            Some(nc) => c = nc,
            None => break,
        }
    }
    // The core `lua_str2number` currently ignores a leading sign, so strip it
    // here and re-apply it: this keeps `file:read("*n")` correct either way.
    let (negative, body) = match token.first() {
        Some(b'-') => (true, &token[1..]),
        Some(b'+') => (false, &token[1..]),
        _ => (false, &token[..]),
    };
    let (v, consumed) = crate::lua_conf::lua_str2number(body);
    if consumed == 0 || consumed != body.len() {
        return Ok(None);
    }
    Ok(Some(if negative { -v } else { v }))
}

// ** }======================================================================

// ** {======================================================================
// ** Result helpers
// ** =======================================================================

fn pushresult(
    L: &mut LuaState,
    ok: bool,
    filename: Option<&str>,
    err: Option<&std::io::Error>,
) -> i32 {
    if ok {
        lua_pushboolean(L, true);
        return 1;
    }
    let (msg, en) = match err {
        Some(e) => (e.to_string(), e.raw_os_error().unwrap_or(0)),
        None => ("unknown error".to_string(), 0),
    };
    lua_pushnil(L);
    match filename {
        Some(f) => lua_pushstring(L, &format!("{}: {}", f, msg)),
        None => lua_pushstring(L, &msg),
    }
    lua_pushinteger(L, en);
    3
}

fn fileerror(L: &mut LuaState, arg: i32, filename: &str, e: &std::io::Error) -> LuaError {
    let msg = format!("{}: {}", filename, e);
    lua_l_argerror(L, arg, &msg)
}

// ** }======================================================================

// ** {======================================================================
// ** File userdata creation / checking
// ** =======================================================================

fn newfile(L: &mut LuaState) -> LuaResult<Rc<RefCell<UserData>>> {
    // Always create a *closed* file first, like the C/Java implementations.
    let ud = lua_newuserdata_any(L, Box::new(Handle::Closed));
    // `lua_newuserdata_any` captures the current closure environment; give the
    // handle a private empty one instead.  The io library's private
    // environment references its std handles, so sharing it here would create
    // an `Rc` cycle and keep buffers from being flushed when the state is
    // dropped at program exit.
    lua_createtable(L, 0, 0);
    lua_setfenv(L, -2)?;
    lua_l_getmetatable(L, FILE_HANDLE)?;
    lua_setmetatable(L, -2);
    Ok(ud)
}

fn tofilep(L: &mut LuaState, idx: i32) -> LuaResult<Rc<RefCell<UserData>>> {
    lua_l_checkudata(L, idx, FILE_HANDLE)
}

fn tofile(L: &mut LuaState, idx: i32) -> LuaResult<Rc<RefCell<UserData>>> {
    let ud = tofilep(L, idx)?;
    if is_closed(&ud) {
        return Err(lua_l_error_msg(L, "attempt to use a closed file"));
    }
    Ok(ud)
}

fn getiofile(L: &mut LuaState, findex: i32) -> LuaResult<Rc<RefCell<UserData>>> {
    let pos = lua_gettop(L) + 1;
    lua_rawgeti(L, LUA_ENVIRONINDEX, findex)?;
    let ud = lua_l_checkudata(L, pos, FILE_HANDLE)?;
    lua_pop(L, 1); // remove the temporary value pushed by `lua_rawgeti`
    if is_closed(&ud) {
        return Err(lua_l_error_msg(
            L,
            &format!(
                "standard {} file is closed",
                FNAMES[(findex - 1) as usize]
            ),
        ));
    }
    Ok(ud)
}

/// Whether a C `fopen`-style mode string grants write access.
fn mode_writable(mode: &[u8]) -> bool {
    match mode.first() {
        Some(b'w') | Some(b'a') => true,
        Some(b'r') => mode[1..].contains(&b'+'),
        _ => false,
    }
}

/// Opens a file using a C `fopen`-style mode string.
fn open_options(mode: &[u8]) -> Option<OpenOptions> {
    if mode.is_empty() {
        return None;
    }
    let base = mode[0];
    let mut plus = false;
    for &c in &mode[1..] {
        match c {
            b'+' => plus = true,
            b'b' => {} // binary mode: irrelevant on this port
            _ => return None,
        }
    }
    let mut o = OpenOptions::new();
    match base {
        b'r' => {
            o.read(true);
            if plus {
                o.write(true);
            }
        }
        b'w' => {
            o.write(true).create(true).truncate(true);
            if plus {
                o.read(true);
            }
        }
        b'a' => {
            o.append(true).create(true);
            if plus {
                o.read(true);
            }
        }
        _ => return None,
    }
    Some(o)
}

// ** }======================================================================

// ** {======================================================================
// ** Close / flush / gc / tostring
// ** =======================================================================

fn close_ud(L: &mut LuaState, ud: &Rc<RefCell<UserData>>) -> LuaResult<i32> {
    if is_regular_file(ud) {
        // flush the stdio-like buffer, then drop the `File` (closing it)
        let res = {
            let mut u = ud.borrow_mut();
            match handle_mut(&mut u) {
                Some(Handle::File(fs)) => fs.flush_buf(),
                _ => Ok(()),
            }
        };
        set_handle(ud, Handle::Closed);
        match res {
            Ok(()) => Ok(pushresult(L, true, None, None)),
            Err(e) => Ok(pushresult(L, false, None, Some(&e))),
        }
    } else {
        // standard files (or, defensively, already closed ones)
        lua_pushnil(L);
        lua_pushstring(L, "cannot close standard file");
        Ok(2)
    }
}

fn io_close(L: &mut LuaState) -> LuaResult<i32> {
    if lua_isnone(L, 1) {
        lua_rawgeti(L, LUA_ENVIRONINDEX, IO_OUTPUT)?;
    }
    let ud = tofile(L, 1)?; // make sure argument is a file
    close_ud(L, &ud)
}

fn io_gc(L: &mut LuaState) -> LuaResult<i32> {
    let ud = tofilep(L, 1)?;
    if is_regular_file(&ud) {
        set_handle(&ud, Handle::Closed);
    }
    Ok(0)
}

fn io_tostring(L: &mut LuaState) -> LuaResult<i32> {
    let ud = tofilep(L, 1)?;
    if is_closed(&ud) {
        lua_pushstring(L, "file (closed)");
    } else {
        let p = Rc::as_ptr(&ud) as *const u8 as usize;
        lua_pushstring(L, &format!("file (0x{:08x})", p));
    }
    Ok(1)
}

fn io_fclose(L: &mut LuaState) -> LuaResult<i32> {
    // used as `__close` in the private environment
    let ud = tofilep(L, 1)?;
    set_handle(&ud, Handle::Closed);
    Ok(pushresult(L, true, None, None))
}

fn io_noclose(L: &mut LuaState) -> LuaResult<i32> {
    lua_pushnil(L);
    lua_pushstring(L, "cannot close standard file");
    Ok(2)
}

fn flush_ud(L: &mut LuaState, ud: &Rc<RefCell<UserData>>) -> LuaResult<i32> {
    let res = {
        let mut u = ud.borrow_mut();
        match handle_mut(&mut u) {
            Some(h) => handle_flush(h),
            None => Err(einval()),
        }
    };
    match res {
        Ok(()) => Ok(pushresult(L, true, None, None)),
        Err(e) => Ok(pushresult(L, false, None, Some(&e))),
    }
}

fn io_flush(L: &mut LuaState) -> LuaResult<i32> {
    let ud = getiofile(L, IO_OUTPUT)?;
    flush_ud(L, &ud)
}

fn f_flush(L: &mut LuaState) -> LuaResult<i32> {
    let ud = tofile(L, 1)?;
    flush_ud(L, &ud)
}

// ** }======================================================================

// ** {======================================================================
// ** READ
// ** =======================================================================

enum ReadSpec {
    Number,
    All,
    Line,
    LineKeep,
    Chars(u64),
}

enum ReadOut {
    Num(f64),
    Str(Vec<u8>),
    Nil,
}

fn parse_read_spec(L: &mut LuaState, idx: i32) -> LuaResult<ReadSpec> {
    if lua_type(L, idx) == LUA_TNUMBER {
        let n = lua_tointeger(L, idx);
        if n < 0 {
            Ok(ReadSpec::Chars(u64::MAX))
        } else {
            Ok(ReadSpec::Chars(n as u64))
        }
    } else {
        if !lua_isstring(L, idx) {
            return Err(lua_l_argerror(L, idx, "invalid option"));
        }
        let s = lua_l_checkstring(L, idx)?;
        lua_l_argcheck(L, s.bytes.first() == Some(&b'*'), idx, "invalid option")?;
        match s.bytes.get(1).copied() {
            Some(b'n') => Ok(ReadSpec::Number),
            Some(b'a') => Ok(ReadSpec::All),
            Some(b'l') => Ok(ReadSpec::Line),
            Some(b'L') => Ok(ReadSpec::LineKeep),
            _ => Err(lua_l_argerror(L, idx, "invalid format")),
        }
    }
}

fn g_read(L: &mut LuaState, ud: &Rc<RefCell<UserData>>, first: i32) -> LuaResult<i32> {
    let top = lua_gettop(L);
    let mut specs: Vec<ReadSpec> = Vec::new();
    let mut n = first;
    while n <= top {
        specs.push(parse_read_spec(L, n)?);
        n += 1;
    }
    if specs.is_empty() {
        specs.push(ReadSpec::Line);
    }
    let mut outs: Vec<ReadOut> = Vec::new();
    let mut io_err: Option<std::io::Error> = None;
    {
        let mut u = ud.borrow_mut();
        let h = match handle_mut(&mut u) {
            Some(h) => h,
            None => return Err(lua_l_error_msg(L, "attempt to use a closed file")),
        };
        for spec in specs {
            match spec {
                ReadSpec::Number => match read_number(h) {
                    Ok(Some(v)) => outs.push(ReadOut::Num(v)),
                    Ok(None) => {
                        outs.push(ReadOut::Nil);
                        break;
                    }
                    Err(e) => {
                        io_err = Some(e);
                        break;
                    }
                },
                ReadSpec::All => match read_all(h) {
                    Ok(v) => outs.push(ReadOut::Str(v)),
                    Err(e) => {
                        io_err = Some(e);
                        break;
                    }
                },
                ReadSpec::Line => match read_line_impl(h, false) {
                    Ok(Some(v)) => outs.push(ReadOut::Str(v)),
                    Ok(None) => {
                        outs.push(ReadOut::Nil);
                        break;
                    }
                    Err(e) => {
                        io_err = Some(e);
                        break;
                    }
                },
                ReadSpec::LineKeep => match read_line_impl(h, true) {
                    Ok(Some(v)) => outs.push(ReadOut::Str(v)),
                    Ok(None) => {
                        outs.push(ReadOut::Nil);
                        break;
                    }
                    Err(e) => {
                        io_err = Some(e);
                        break;
                    }
                },
                ReadSpec::Chars(0) => match test_eof(h) {
                    Ok(true) => outs.push(ReadOut::Str(Vec::new())),
                    Ok(false) => {
                        outs.push(ReadOut::Nil);
                        break;
                    }
                    Err(e) => {
                        io_err = Some(e);
                        break;
                    }
                },
                ReadSpec::Chars(cnt) => match read_chars(h, cnt) {
                    Ok(v) => {
                        if v.is_empty() {
                            outs.push(ReadOut::Nil);
                            break;
                        }
                        outs.push(ReadOut::Str(v));
                    }
                    Err(e) => {
                        io_err = Some(e);
                        break;
                    }
                },
            }
        }
    }
    if let Some(e) = io_err {
        return Ok(pushresult(L, false, None, Some(&e)));
    }
    let count = outs.len() as i32;
    for o in outs {
        match o {
            ReadOut::Num(v) => lua_pushnumber(L, v),
            ReadOut::Str(b) => lua_pushlstring(L, &b),
            ReadOut::Nil => lua_pushnil(L),
        }
    }
    Ok(count)
}

fn io_read(L: &mut LuaState) -> LuaResult<i32> {
    let ud = getiofile(L, IO_INPUT)?;
    g_read(L, &ud, 1)
}

fn f_read(L: &mut LuaState) -> LuaResult<i32> {
    let ud = tofile(L, 1)?;
    g_read(L, &ud, 2)
}

fn aux_lines(L: &mut LuaState, idx: i32, toclose: bool) -> LuaResult<()> {
    lua_pushvalue(L, idx);
    lua_pushboolean(L, toclose); // close/not close file when finished
    lua_pushcclosure(L, io_readline, 2);
    Ok(())
}

fn io_readline(L: &mut LuaState) -> LuaResult<i32> {
    let ud = match lua_touserdata(L, lua_upvalueindex(1)) {
        Some(u) => u,
        None => return Err(lua_l_error_msg(L, "file is already closed")),
    };
    if is_closed(&ud) {
        return Err(lua_l_error_msg(L, "file is already closed"));
    }
    let res = {
        let mut u = ud.borrow_mut();
        match handle_mut(&mut u) {
            Some(h) => read_line_impl(h, false),
            None => Ok(None),
        }
    };
    match res {
        Ok(Some(line)) => {
            lua_pushlstring(L, &line);
            Ok(1)
        }
        Ok(None) => {
            // EOF
            if lua_toboolean(L, lua_upvalueindex(2)) {
                // generator created the file? close it
                set_handle(&ud, Handle::Closed);
            }
            Ok(0)
        }
        Err(e) => Err(lua_l_error_msg(L, &e.to_string())),
    }
}

// ** }======================================================================

// ** {======================================================================
// ** WRITE
// ** =======================================================================

fn g_write(L: &mut LuaState, ud: &Rc<RefCell<UserData>>, first: i32) -> LuaResult<i32> {
    let top = lua_gettop(L);
    let mut data: Vec<u8> = Vec::new();
    let mut n = first;
    while n <= top {
        if lua_type(L, n) == LUA_TNUMBER {
            data.extend_from_slice(crate::lua_conf::lua_number2str(lua_tonumber(L, n)).as_bytes());
        } else {
            let s = lua_l_checkstring(L, n)?;
            data.extend_from_slice(&s.bytes);
        }
        n += 1;
    }
    let res = {
        let mut u = ud.borrow_mut();
        match handle_mut(&mut u) {
            Some(h) => handle_write_all(h, &data),
            None => Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "attempt to use a closed file",
            )),
        }
    };
    match res {
        Ok(()) => Ok(pushresult(L, true, None, None)),
        Err(e) => Ok(pushresult(L, false, None, Some(&e))),
    }
}

fn io_write(L: &mut LuaState) -> LuaResult<i32> {
    let ud = getiofile(L, IO_OUTPUT)?;
    g_write(L, &ud, 1)
}

fn f_write(L: &mut LuaState) -> LuaResult<i32> {
    let ud = tofile(L, 1)?;
    g_write(L, &ud, 2)
}

// ** }======================================================================

// ** {======================================================================
// ** open / close / lines / seek / setvbuf
// ** =======================================================================

fn io_open(L: &mut LuaState) -> LuaResult<i32> {
    let filename = lua_l_checkstring(L, 1)?;
    let mode = lua_l_optstring(L, 2, "r")?;
    let name = filename.to_string_lossy().into_owned();
    let ud = newfile(L)?;
    let opts = match open_options(&mode.bytes) {
        Some(o) => o,
        None => return Ok(pushresult(L, false, Some(&name), Some(&einval()))),
    };
    match opts.open(&name) {
        Ok(f) => {
            install_file(&ud, FileState::new(f, mode_writable(&mode.bytes)));
            Ok(1)
        }
        Err(e) => Ok(pushresult(L, false, Some(&name), Some(&e))),
    }
}

fn io_popen(L: &mut LuaState) -> LuaResult<i32> {
    // `popen` is not supported by this port.  C Lua does not register
    // `io.popen` at all when the platform lacks it, so callers detect the
    // feature with `pcall(io.popen, ...)`; raise an error to keep that idiom
    // working instead of returning `nil` (which would look like a successful
    // call returning no stream).
    let filename = lua_l_checkstring(L, 1)?;
    let _mode = lua_l_optstring(L, 2, "r")?;
    let name = filename.to_string_lossy().into_owned();
    Err(lua_l_error_msg(
        L,
        &format!("{}: popen not supported", name),
    ))
}

static TMP_COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_candidate(dir: &std::path::Path) -> std::path::PathBuf {
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    dir.join(format!("lua_{}_{}_{}", std::process::id(), nanos, n))
}

fn temp_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = vec![std::env::temp_dir()];
    if let Ok(cwd) = std::env::current_dir() {
        if !dirs.contains(&cwd) {
            dirs.push(cwd);
        }
    }
    dirs
}

fn make_temp_file() -> std::io::Result<File> {
    let mut last_err: Option<std::io::Error> = None;
    for dir in temp_dirs() {
        for _ in 0..50 {
            let path = temp_candidate(&dir);
            match OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(f) => {
                    // Unlink immediately: the open handle keeps working, which
                    // mirrors C's `tmpfile`.
                    let _ = std::fs::remove_file(&path);
                    return Ok(f);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    last_err = Some(e);
                    break;
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not create temporary file",
        )
    }))
}

fn io_tmpfile(L: &mut LuaState) -> LuaResult<i32> {
    let ud = newfile(L)?;
    match make_temp_file() {
        Ok(f) => {
            install_file(&ud, FileState::new(f, true));
            Ok(1)
        }
        Err(e) => Ok(pushresult(L, false, None, Some(&e))),
    }
}

fn g_iofile(L: &mut LuaState, f: i32, mode: &[u8]) -> LuaResult<i32> {
    if lua_type(L, 1) > LUA_TNIL {
        // not none/nil
        if lua_isstring(L, 1) {
            let filename = lua_l_checkstring(L, 1)?;
            let name = filename.to_string_lossy().into_owned();
            let ud = newfile(L)?;
            let opts = match open_options(mode) {
                Some(o) => o,
                None => return Err(lua_l_error_msg(L, "invalid mode")),
            };
            match opts.open(&name) {
                Ok(file) => install_file(&ud, FileState::new(file, mode_writable(mode))),
                Err(e) => {
                    lua_pop(L, 1); // remove the closed file userdata
                    return Err(fileerror(L, 1, &name, &e));
                }
            }
            lua_rawseti(L, LUA_ENVIRONINDEX, f)?;
        } else {
            tofile(L, 1)?; // check that it's a valid file
            lua_pushvalue(L, 1);
            lua_rawseti(L, LUA_ENVIRONINDEX, f)?;
        }
    }
    // return current value
    lua_rawgeti(L, LUA_ENVIRONINDEX, f)?;
    Ok(1)
}

fn io_input(L: &mut LuaState) -> LuaResult<i32> {
    g_iofile(L, IO_INPUT, b"r")
}

fn io_output(L: &mut LuaState) -> LuaResult<i32> {
    g_iofile(L, IO_OUTPUT, b"w")
}

fn f_lines(L: &mut LuaState) -> LuaResult<i32> {
    tofile(L, 1)?; // check that it's a valid file
    aux_lines(L, 1, false)?;
    Ok(1)
}

fn io_lines(L: &mut LuaState) -> LuaResult<i32> {
    if lua_type(L, 1) <= LUA_TNIL {
        // no arguments: iterate over the default input
        lua_rawgeti(L, LUA_ENVIRONINDEX, IO_INPUT)?;
        f_lines(L)
    } else {
        let filename = lua_l_checkstring(L, 1)?;
        let name = filename.to_string_lossy().into_owned();
        let ud = newfile(L)?;
        match OpenOptions::new().read(true).open(&name) {
            Ok(f) => install_file(&ud, FileState::new(f, false)),
            Err(e) => {
                lua_pop(L, 1);
                return Err(fileerror(L, 1, &name, &e));
            }
        }
        let idx = lua_gettop(L);
        aux_lines(L, idx, true)?;
        Ok(1)
    }
}

fn f_seek(L: &mut LuaState) -> LuaResult<i32> {
    let ud = tofile(L, 1)?;
    let modenames = ["set", "cur", "end"];
    let op = lua_l_checkoption(L, 2, Some("cur"), &modenames)?;
    let offset = lua_l_optinteger(L, 3, 0)? as i64;
    let res = {
        let mut u = ud.borrow_mut();
        match handle_mut(&mut u) {
            Some(h) => handle_seek(h, op, offset),
            None => Err(einval()),
        }
    };
    match res {
        Ok(pos) => {
            lua_pushnumber(L, pos as f64);
            Ok(1)
        }
        Err(e) => Ok(pushresult(L, false, None, Some(&e))),
    }
}

fn f_setvbuf(L: &mut LuaState) -> LuaResult<i32> {
    let ud = tofile(L, 1)?;
    let modenames = ["no", "full", "line"];
    let op = lua_l_checkoption(L, 2, None, &modenames)?;
    let sz = lua_l_optinteger(L, 3, crate::lua_conf::LUAL_BUFFERSIZE as i32)?;
    let res = {
        let mut u = ud.borrow_mut();
        match handle_mut(&mut u) {
            Some(Handle::File(fs)) => {
                // Flush whatever is already buffered before changing modes
                // (C requires setvbuf to be called before any I/O, but being
                // lenient here is harmless).
                let r = fs.flush_buf();
                fs.mode = match op {
                    0 => BufMode::No,
                    1 => BufMode::Full,
                    _ => BufMode::Line,
                };
                fs.size = if sz > 0 {
                    sz as usize
                } else {
                    crate::lua_conf::LUAL_BUFFERSIZE
                };
                r
            }
            // Standard streams do not have a Rust-side buffer to configure.
            Some(_) => Ok(()),
            None => Err(einval()),
        }
    };
    match res {
        Ok(()) => Ok(pushresult(L, true, None, None)),
        Err(e) => Ok(pushresult(L, false, None, Some(&e))),
    }
}

// ** }======================================================================

// ** {======================================================================
// ** io.type
// ** =======================================================================

fn io_type(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checkany(L, 1)?;
    let ud = lua_touserdata(L, 1);
    lua_l_getmetatable(L, FILE_HANDLE)?; // get correct metatable
    let mut is_file = false;
    if ud.is_some() && lua_getmetatable(L, 1) {
        is_file = lua_rawequal(L, -2, -1) != 0;
        lua_pop(L, 1); // pop the argument's metatable
    }
    lua_pop(L, 1); // pop the registry metatable
    if !is_file {
        lua_pushnil(L); // not a file
    } else if ud.map(|u| is_closed(&u)).unwrap_or(true) {
        lua_pushstring(L, "closed file");
    } else {
        lua_pushstring(L, "file");
    }
    Ok(1)
}

// ** }======================================================================

// ** {======================================================================
// ** Registration
// ** =======================================================================

static FLIB: &[(&str, CFunction)] = &[
    ("close", io_close),
    ("flush", f_flush),
    ("lines", f_lines),
    ("read", f_read),
    ("seek", f_seek),
    ("setvbuf", f_setvbuf),
    ("write", f_write),
    ("__gc", io_gc),
    ("__tostring", io_tostring),
];

static IOLIB: &[(&str, CFunction)] = &[
    ("close", io_close),
    ("flush", io_flush),
    ("input", io_input),
    ("lines", io_lines),
    ("open", io_open),
    ("output", io_output),
    ("popen", io_popen),
    ("read", io_read),
    ("tmpfile", io_tmpfile),
    ("type", io_type),
    ("write", io_write),
];

fn createmeta(L: &mut LuaState) -> LuaResult<()> {
    // create metatable for file handles
    lua_l_newmetatable(L, FILE_HANDLE)?;
    lua_pushvalue(L, -1); // push metatable
    lua_setfield(L, -2, "__index")?; // metatable.__index = metatable
    lua_l_register(L, None, FLIB)?; // file methods
    Ok(())
}

fn createstdfile(L: &mut LuaState, h: Handle, k: i32, fname: &str) -> LuaResult<()> {
    let ud = newfile(L)?;
    set_handle(&ud, h);
    if k > 0 {
        lua_pushvalue(L, -1);
        lua_rawseti(L, LUA_ENVIRONINDEX, k)?;
    }
    lua_setfield(L, -2, fname)?;
    Ok(())
}

pub fn luaopen_io(L: &mut LuaState) -> LuaResult<i32> {
    // Use a private "dummy" environment while creating the file metatable so
    // that the file methods capture it rather than the globals table.  Keeping
    // the global table out of the metatable's closure chain avoids a strong
    // `Rc` cycle (globals -> io -> handles -> metatable -> methods -> globals)
    // that would leak open handles and prevent their buffers from being
    // flushed when the interpreter state is dropped at exit.
    lua_createtable(L, 0, 1); // dummy environment
    lua_replace(L, LUA_ENVIRONINDEX)?;

    createmeta(L)?;
    lua_pop(L, 1); // pop the file metatable

    // create (private) environment (with fields IO_INPUT, IO_OUTPUT, __close)
    lua_createtable(L, 0, 3);
    lua_pushcfunction(L, io_fclose); // captures the dummy environment
    lua_setfield(L, -2, "__close")?;
    lua_replace(L, LUA_ENVIRONINDEX)?;

    // open library
    lua_l_register(L, Some("io"), IOLIB)?;

    // create (and set) default files
    createstdfile(L, Handle::Stdin, IO_INPUT, "stdin")?;
    createstdfile(L, Handle::Stdout, IO_OUTPUT, "stdout")?;
    createstdfile(L, Handle::Stderr, 0, "stderr")?;

    // `io_noclose` is the `__close` used by the default files; keep the symbol
    // referenced even though closing is dispatched on the handle kind.
    let _ = io_noclose;
    Ok(1)
}
