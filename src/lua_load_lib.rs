//! `lua_load_lib.rs` -- port of `java/src/kurumi/LuaLoadLib.java`
//!
//! The `package` library and `require`.  Dynamic library loading (`loadlib`)
//! is not supported in this port: `package.loadlib` returns `nil` plus an
//! error message and the C searchers fail cleanly.  Lua files are loaded from
//! disk with `std::fs`, using the templates of `package.path`.

use crate::lua::*;
use crate::lua_api::*;
use crate::lua_aux_lib::*;
use crate::lua_conf;
use crate::lua_debug::{lua_getinfo, lua_getstack};
use crate::lua_do::{LuaError, LuaResult};
use crate::lua_object::Value;
use crate::lua_state::LuaState;

pub const LUA_LOADLIBNAME: &str = "package";

/// prefix for open functions in C libraries (kept for parity with the Java
/// source even though C libraries cannot be loaded in this port)
#[allow(dead_code)]
pub const LUA_POF: &str = "luaopen_";

/// separator for open functions in C libraries
#[allow(dead_code)]
pub const LUA_OFSEP: &str = "_";

/// prefix of the registry keys of loaded C libraries
#[allow(dead_code)]
pub const LIBPREFIX: &str = "LOADLIB: ";

/// `LIB_FAIL` of the "other systems" fallback
pub const LIB_FAIL: &str = "open";

/// message used when dynamic libraries are not available
pub const DLMSG: &str = "dynamic libraries not enabled; check your Lua installation";

/// auxiliary mark (for internal use)
const AUXMARK: &str = "\u{1}";

/// A unique light userdata value used to mark a module currently being loaded.
static SENTINEL: u8 = 0;

fn sentinel_id() -> usize {
    &SENTINEL as *const u8 as usize
}

/// Reads a light userdata value from the stack (the port of `lua_touserdata`
/// only handles full userdata, so light userdata is read directly).
fn lightuserdata_at(L: &LuaState, idx: i32) -> Option<usize> {
    if idx == 0 {
        return None;
    }
    let pos = if idx > 0 {
        L.base + (idx - 1) as usize
    } else {
        (L.top as i32 + idx) as usize
    };
    match L.stack_ref(pos) {
        Value::LightUserData(p) => Some(*p),
        _ => None,
    }
}

fn is_sentinel(L: &LuaState, idx: i32) -> bool {
    lightuserdata_at(L, idx) == Some(sentinel_id())
}

// ** {======================================================================
// ** File searching
// ** =======================================================================

/// Port of `readable`: can the file be opened for reading?
fn readable(filename: &str) -> bool {
    std::fs::File::open(filename).is_ok()
}

/// Port of `pushnexttemplate`: pushes the next template of `path` and returns
/// the rest of the path (or `None` when there are no more templates).
fn pushnexttemplate(L: &mut LuaState, path: &str) -> Option<String> {
    let mut p = path;
    while let Some(rest) = p.strip_prefix(lua_conf::LUA_PATHSEP) {
        p = rest; // skip separators
    }
    if p.is_empty() {
        return None; // no more templates
    }
    let (templ, rest) = match p.find(lua_conf::LUA_PATHSEP) {
        Some(i) => (&p[..i], &p[i..]),
        None => (p, ""),
    };
    lua_pushlstring(L, templ.as_bytes());
    Some(rest.to_string())
}

/// Port of `searchpath` (the file search used by `findfile`): pushes the file
/// name and returns `true` when the file was found, otherwise pushes the
/// accumulated error message and returns `false`.
fn searchpath(L: &mut LuaState, name: &str, path: &str, sep: &str, dirsep: &str) -> bool {
    let mut msg = String::new();
    let name = if sep.is_empty() {
        name.to_string()
    } else {
        let s = lua_l_gsub(L, name, sep, dirsep)
            .to_string_lossy()
            .into_owned();
        lua_pop(L, 1); // keep only the Rust copy of the result
        s
    };
    let mut path = path.to_string();
    while let Some(rest) = pushnexttemplate(L, &path) {
        path = rest;
        let templ = lua_tolstring(L, -1)
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let filename = lua_l_gsub(L, &templ, lua_conf::LUA_PATH_MARK, &name)
            .to_string_lossy()
            .into_owned();
        lua_remove(L, -2); // remove path template
        if readable(&filename) {
            // does file exist and is readable?
            return true;
        }
        msg.push_str(&format!("\n\tno file '{}'", filename));
        lua_remove(L, -1); // remove file name
    }
    lua_pushstring(L, &msg);
    false
}

/// Port of `findfile`: leaves the file name on the stack top when found,
/// otherwise leaves the accumulated error message there.
fn findfile(L: &mut LuaState, name: &str, pname: &str) -> LuaResult<Option<String>> {
    lua_getfield(L, LUA_ENVIRONINDEX, pname)?;
    let path = match lua_tolstring(L, -1) {
        Some(s) => s.to_string_lossy().into_owned(),
        None => {
            return Err(lua_l_error_msg(
                L,
                &format!(
                    "{} must be a string",
                    lua_conf::lua_ql(&format!("package.{}", pname))
                ),
            ));
        }
    };
    if searchpath(L, name, &path, ".", lua_conf::LUA_DIRSEP) {
        Ok(Some(
            lua_tolstring(L, -1)
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ))
    } else {
        Ok(None) // not found
    }
}

fn loaderror(L: &mut LuaState, filename: &str) -> LuaError {
    let name = lua_tolstring(L, 1)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let err = lua_tolstring(L, -1)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    lua_l_error_msg(
        L,
        &format!(
            "error loading module '{}' from file '{}':\n\t{}",
            name, filename, err
        ),
    )
}

// ** }======================================================================

// ** {======================================================================
// ** Loaders
// ** =======================================================================

fn loader_preload(L: &mut LuaState) -> LuaResult<i32> {
    let name = lua_l_checkstring(L, 1)?.to_string_lossy().into_owned();
    lua_getfield(L, LUA_ENVIRONINDEX, "preload")?;
    if !lua_istable(L, -1) {
        return Err(lua_l_error_msg(
            L,
            &format!("{} must be a table", lua_conf::lua_ql("package.preload")),
        ));
    }
    lua_getfield(L, -1, &name)?;
    if lua_isnil(L, -1) {
        // not found?
        lua_pushstring(L, &format!("\n\tno field package.preload['{}']", name));
    }
    Ok(1)
}

fn loader_lua(L: &mut LuaState) -> LuaResult<i32> {
    let name = lua_l_checkstring(L, 1)?.to_string_lossy().into_owned();
    let filename = match findfile(L, &name, "path")? {
        None => return Ok(1), // library not found in this path
        Some(f) => f,
    };
    if lua_l_loadfile(L, Some(&filename)) != 0 {
        return Err(loaderror(L, &filename));
    }
    Ok(1) // library loaded successfully
}

fn loader_c(L: &mut LuaState) -> LuaResult<i32> {
    let name = lua_l_checkstring(L, 1)?.to_string_lossy().into_owned();
    match findfile(L, &name, "cpath")? {
        None => Ok(1), // library not found in this path
        Some(filename) => {
            // C libraries cannot be loaded by this port: report it cleanly
            lua_pushstring(
                L,
                &format!("\n\tcannot load C module '{}': {}", filename, DLMSG),
            );
            Ok(1)
        }
    }
}

fn loader_croot(L: &mut LuaState) -> LuaResult<i32> {
    let name = lua_l_checkstring(L, 1)?.to_string_lossy().into_owned();
    let root = match name.find('.') {
        None => return Ok(0), // is root
        Some(i) => name[..i].to_string(),
    };
    match findfile(L, &root, "cpath")? {
        None => Ok(1), // root not found
        Some(filename) => {
            lua_pushstring(
                L,
                &format!(
                    "\n\tno module '{}' in file '{}' (C modules are not supported)",
                    name, filename
                ),
            );
            Ok(1) // function not found
        }
    }
}

// ** }======================================================================

// ** {======================================================================
// ** `require'
// ** =======================================================================

pub fn ll_require(L: &mut LuaState) -> LuaResult<i32> {
    let name = lua_l_checkstring(L, 1)?.to_string_lossy().into_owned();
    lua_settop(L, 1); // _LOADED table will be at index 2
    lua_getfield(L, LUA_REGISTRYINDEX, "_LOADED")?;
    lua_getfield(L, 2, &name)?;
    if lua_toboolean(L, -1) {
        // is it there?
        if is_sentinel(L, -1) {
            // check loops
            return Err(lua_l_error_msg(
                L,
                &format!(
                    "loop or previous error loading module {}",
                    lua_conf::lua_ql(&name)
                ),
            ));
        }
        return Ok(1); // package is already loaded
    }
    // else must load it; iterate over available loaders
    lua_getfield(L, LUA_ENVIRONINDEX, "loaders")?;
    if !lua_istable(L, -1) {
        return Err(lua_l_error_msg(
            L,
            &format!("{} must be a table", lua_conf::lua_ql("package.loaders")),
        ));
    }
    lua_pushstring(L, ""); // error message accumulator
    let mut i = 1;
    loop {
        lua_rawgeti(L, -2, i)?; // get a loader
        if lua_isnil(L, -1) {
            let msg = lua_tolstring(L, -2)
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            return Err(lua_l_error_msg(
                L,
                &format!("module {} not found:{}", lua_conf::lua_ql(&name), msg),
            ));
        }
        lua_pushstring(L, &name);
        lua_call(L, 1, 1)?; // call it
        if lua_isfunction(L, -1) {
            break; // module loaded successfully
        } else if lua_isstring(L, -1) {
            // loader returned error message?
            lua_concat(L, 2)?; // accumulate it
        } else {
            lua_pop(L, 1);
        }
        i += 1;
    }
    lua_pushlightuserdata(L, sentinel_id());
    lua_setfield(L, 2, &name)?; // _LOADED[name] = sentinel
    lua_pushstring(L, &name); // pass name as argument to module
    lua_call(L, 1, 1)?; // run loaded module
    if !lua_isnil(L, -1) {
        // non-nil return?
        lua_setfield(L, 2, &name)?; // _LOADED[name] = returned value
    }
    lua_getfield(L, 2, &name)?;
    if is_sentinel(L, -1) {
        // module did not set a value?
        lua_pushboolean(L, true); // use true as result
        lua_pushvalue(L, -1); // extra copy to be returned
        lua_setfield(L, 2, &name)?; // _LOADED[name] = true
    }
    Ok(1)
}

// ** }======================================================================

// ** {======================================================================
// ** `module'
// ** =======================================================================

/// Port of the `setfenv` helper of `ll_module`: sets the environment of the
/// function that called `module`.
fn module_setfenv(L: &mut LuaState) -> LuaResult<()> {
    let mut ar = LuaDebug::default();
    if lua_getstack(L, 1, &mut ar) == 0
        || lua_getinfo(L, "f", &mut ar) == 0
        || lua_iscfunction(L, -1)
    {
        // get calling function
        return Err(lua_l_error_msg(
            L,
            &format!(
                "{} not called from a Lua function",
                lua_conf::lua_ql("module")
            ),
        ));
    }
    lua_pushvalue(L, -2);
    lua_setfenv(L, -2)?;
    lua_pop(L, 1);
    Ok(())
}

/// Port of `modinit`.
fn modinit(L: &mut LuaState, modname: &str) -> LuaResult<()> {
    lua_pushvalue(L, -1);
    lua_setfield(L, -2, "_M")?; // module._M = module
    lua_pushstring(L, modname);
    lua_setfield(L, -2, "_NAME")?;
    // set _PACKAGE as package name (full module name minus last part)
    let pkg = match modname.rfind('.') {
        None => "",
        Some(i) => &modname[..i + 1], // _PACKAGE keeps the trailing dot
    };
    lua_pushlstring(L, pkg.as_bytes());
    lua_setfield(L, -2, "_PACKAGE")
}

/// Port of `dooptions`.
fn dooptions(L: &mut LuaState, n: i32) -> LuaResult<()> {
    for i in 2..=n {
        lua_pushvalue(L, i); // get option (a function)
        lua_pushvalue(L, -2); // module
        lua_call(L, 1, 0)?;
    }
    Ok(())
}

fn ll_module(L: &mut LuaState) -> LuaResult<i32> {
    let modname = lua_l_checkstring(L, 1)?.to_string_lossy().into_owned();
    let loaded = lua_gettop(L) + 1; // index of _LOADED table
    lua_getfield(L, LUA_REGISTRYINDEX, "_LOADED")?;
    lua_getfield(L, loaded, &modname)?; // get _LOADED[modname]
    if !lua_istable(L, -1) {
        // not found?
        lua_pop(L, 1); // remove previous result
        // try global variable (and create one if it does not exist)
        if lua_l_findtable(L, LUA_GLOBALSINDEX, &modname, 1)?.is_some() {
            return Err(lua_l_error_msg(
                L,
                &format!("name conflict for module '{}'", modname),
            ));
        }
        lua_pushvalue(L, -1);
        lua_setfield(L, loaded, &modname)?; // _LOADED[modname] = new table
    }
    // check whether table already has a _NAME field
    lua_getfield(L, -1, "_NAME")?;
    if !lua_isnil(L, -1) {
        // is table an initialized module?
        lua_pop(L, 1);
    } else {
        // no; initialize it
        lua_pop(L, 1);
        modinit(L, &modname)?;
    }
    lua_pushvalue(L, -1);
    module_setfenv(L)?;
    dooptions(L, loaded - 1)?;
    Ok(0)
}

fn ll_seeall(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    if !lua_getmetatable(L, 1) {
        lua_createtable(L, 0, 1); // create new metatable
        lua_pushvalue(L, -1);
        lua_setmetatable(L, 1);
    }
    lua_pushvalue(L, LUA_GLOBALSINDEX);
    lua_setfield(L, -2, "__index")?; // mt.__index = _G
    Ok(0)
}

// ** }======================================================================

// ** {======================================================================
// ** `loadlib' (stub: dynamic libraries are not supported)
// ** =======================================================================

fn ll_loadlib(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checkstring(L, 1)?; // path
    lua_l_checkstring(L, 2)?; // init function
    // `ll_load' always fails, pushing DLMSG; return nil + message + where
    lua_pushstring(L, DLMSG);
    lua_pushnil(L);
    lua_insert(L, -2);
    lua_pushstring(L, LIB_FAIL);
    Ok(3)
}

// ** }======================================================================

/// Port of `setprogdir`: replaces every `!` in the string on top of the stack
/// by the current directory.
fn setprogdir(L: &mut LuaState) -> LuaResult<()> {
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| ".".to_string());
    let path = lua_tolstring(L, -1)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    lua_l_gsub(L, &path, lua_conf::LUA_EXECDIR, &cwd);
    lua_remove(L, -2); // remove original string
    Ok(())
}

/// Port of `setpath`.
fn setpath(L: &mut LuaState, fieldname: &str, envname: &str, def: &str) -> LuaResult<()> {
    match std::env::var(envname).ok() {
        None => lua_pushstring(L, def), // no environment variable? use default
        Some(path) => {
            // replace ";;" by ";AUXMARK;" and then AUXMARK by default path
            let sep = lua_conf::LUA_PATHSEP;
            lua_l_gsub(
                L,
                &path,
                &format!("{}{}", sep, sep),
                &format!("{}{}{}", sep, AUXMARK, sep),
            );
            let marked = lua_tolstring(L, -1)
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            lua_l_gsub(L, &marked, AUXMARK, def);
            lua_remove(L, -2);
        }
    }
    setprogdir(L)?;
    lua_setfield(L, -2, fieldname)
}

static PK_FUNCS: &[(&str, CFunction)] = &[
    ("loadlib", ll_loadlib),
    ("seeall", ll_seeall),
];

static LL_FUNCS: &[(&str, CFunction)] = &[("module", ll_module), ("require", ll_require)];

static LOADERS: &[CFunction] = &[loader_preload, loader_lua, loader_c, loader_croot];

pub fn luaopen_package(L: &mut LuaState) -> LuaResult<i32> {
    // create `package' table
    lua_l_register(L, Some(LUA_LOADLIBNAME), PK_FUNCS)?;
    lua_pushvalue(L, -1);
    lua_replace(L, LUA_ENVIRONINDEX)?;
    // create `loaders' table
    lua_createtable(L, 0, LOADERS.len() as i32);
    // fill it with pre-defined loaders
    for (i, loader) in LOADERS.iter().enumerate() {
        lua_pushcfunction(L, *loader);
        lua_rawseti(L, -2, i as i32 + 1)?;
    }
    lua_setfield(L, -2, "loaders")?; // put it in field `loaders'
    // set field `path'
    setpath(
        L,
        "path",
        &lua_conf::LUA_PATH,
        lua_conf::LUA_PATH_DEFAULT,
    )?;
    // set field `cpath'
    setpath(
        L,
        "cpath",
        &lua_conf::LUA_CPATH,
        lua_conf::LUA_CPATH_DEFAULT,
    )?;
    // store config information
    lua_pushstring(
        L,
        &format!(
            "{}\n{}\n{}\n{}\n{}",
            lua_conf::LUA_DIRSEP,
            lua_conf::LUA_PATHSEP,
            lua_conf::LUA_PATH_MARK,
            lua_conf::LUA_EXECDIR,
            lua_conf::LUA_IGMARK
        ),
    );
    lua_setfield(L, -2, "config")?;
    // set field `loaded'
    lua_l_findtable(L, LUA_REGISTRYINDEX, "_LOADED", 2)?;
    lua_setfield(L, -2, "loaded")?;
    // set field `preload'
    lua_newtable(L);
    lua_setfield(L, -2, "preload")?;
    lua_pushvalue(L, LUA_GLOBALSINDEX);
    lua_l_register(L, None, LL_FUNCS)?; // open lib into global table
    lua_pop(L, 1);
    Ok(1) // return 'package' table
}
