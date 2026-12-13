//! `lua_table_lib.rs` -- port of `java/src/kurumi/LuaTableLib.java`
//!
//! Library for table manipulation, including the Lua 5.1 quicksort (ported
//! from the Java source, which follows `ltablib.c`).

use crate::lua::*;
use crate::lua_api::*;
use crate::lua_aux_lib::*;
use crate::lua_conf::lua_ql;
use crate::lua_do::LuaResult;
use crate::lua_state::LuaState;

fn aux_getn(L: &mut LuaState, n: i32) -> LuaResult<i32> {
    lua_l_checktype(L, n, LUA_TTABLE)?;
    // luaL_getn is `lua_objlen` in Lua 5.1 (LUA_COMPAT_GETN is not defined)
    Ok(lua_objlen(L, n))
}

fn foreachi(L: &mut LuaState) -> LuaResult<i32> {
    let n = aux_getn(L, 1)?;
    lua_l_checktype(L, 2, LUA_TFUNCTION)?;
    for i in 1..=n {
        lua_pushvalue(L, 2); // function
        lua_pushinteger(L, i); // 1st argument
        lua_rawgeti(L, 1, i)?; // 2nd argument
        lua_call(L, 2, 1)?;
        if !lua_isnil(L, -1) {
            return Ok(1);
        }
        lua_pop(L, 1); // remove nil result
    }
    Ok(0)
}

fn table_foreach(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    lua_l_checktype(L, 2, LUA_TFUNCTION)?;
    lua_pushnil(L); // first key
    while lua_next(L, 1)? != 0 {
        lua_pushvalue(L, 2); // function
        lua_pushvalue(L, -3); // key
        lua_pushvalue(L, -3); // value
        lua_call(L, 2, 1)?;
        if !lua_isnil(L, -1) {
            return Ok(1);
        }
        lua_pop(L, 2); // remove value and result
    }
    Ok(0)
}

fn maxn(L: &mut LuaState) -> LuaResult<i32> {
    let mut max = 0.0;
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    lua_pushnil(L); // first key
    while lua_next(L, 1)? != 0 {
        lua_pop(L, 1); // remove value
        if lua_type(L, -1) == LUA_TNUMBER {
            let v = lua_tonumber(L, -1);
            if v > max {
                max = v;
            }
        }
    }
    lua_pushnumber(L, max);
    Ok(1)
}

fn getn(L: &mut LuaState) -> LuaResult<i32> {
    let n = aux_getn(L, 1)?;
    lua_pushinteger(L, n);
    Ok(1)
}

fn setn(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    // `luaL_setn' is obsolete in Lua 5.1, and the Java port always errors.
    Err(lua_l_error_msg(
        L,
        &format!("{} is obsolete", lua_ql("setn")),
    ))
}

fn tinsert(L: &mut LuaState) -> LuaResult<i32> {
    let mut e = aux_getn(L, 1)? + 1; // first empty element
    let pos;
    match lua_gettop(L) {
        // called with only 2 arguments: insert new element at the end
        2 => {
            pos = e;
        }
        // 2nd argument is the position
        3 => {
            pos = lua_l_checkinteger(L, 2)?;
            if pos > e {
                e = pos; // `grow' array if necessary
            }
            let mut i = e;
            while i > pos {
                // move up elements
                lua_rawgeti(L, 1, i - 1)?;
                lua_rawseti(L, 1, i)?; // t[i] = t[i-1]
                i -= 1;
            }
        }
        _ => {
            return Err(lua_l_error_msg(
                L,
                &format!("wrong number of arguments to {}", lua_ql("insert")),
            ));
        }
    }
    // luaL_setn is a no-op in this implementation.
    lua_rawseti(L, 1, pos)?; // t[pos] = v
    Ok(0)
}

fn tremove(L: &mut LuaState) -> LuaResult<i32> {
    let e = aux_getn(L, 1)?;
    let mut pos = lua_l_optinteger(L, 2, e)?;
    if !(1 <= pos && pos <= e) {
        // position is outside bounds?
        return Ok(0); // nothing to remove
    }
    // luaL_setn is a no-op in this implementation.
    lua_rawgeti(L, 1, pos)?; // result = t[pos]
    while pos < e {
        lua_rawgeti(L, 1, pos + 1)?;
        lua_rawseti(L, 1, pos)?; // t[pos] = t[pos+1]
        pos += 1;
    }
    lua_pushnil(L);
    lua_rawseti(L, 1, e)?; // t[e] = nil
    Ok(1)
}

fn addfield(L: &mut LuaState, b: &mut LuaLBuffer, i: i32) -> LuaResult<()> {
    lua_rawgeti(L, 1, i)?;
    if !lua_isstring(L, -1) {
        let tname = lua_l_typename(L, -1);
        return Err(lua_l_error_msg(
            L,
            &format!(
                "invalid value ({}) at index {} in table for {}",
                tname,
                i,
                lua_ql("concat")
            ),
        ));
    }
    b.add_value(L)?;
    Ok(())
}

fn tconcat(L: &mut LuaState) -> LuaResult<i32> {
    let mut b = lua_l_buffinit();
    let sep = lua_l_optstring(L, 2, "")?; // separator
    lua_l_checktype(L, 1, LUA_TTABLE)?;
    let mut i = lua_l_optinteger(L, 3, 1)?;
    let last = if lua_type(L, 4) <= 0 {
        lua_objlen(L, 1)
    } else {
        lua_l_checkinteger(L, 4)?
    };
    while i < last {
        addfield(L, &mut b, i)?;
        b.add_bytes(&sep.bytes);
        i += 1;
    }
    if i == last {
        // add last value (if interval was not empty)
        addfield(L, &mut b, i)?;
    }
    b.push_result(L);
    Ok(1)
}

// ** {======================================================
// ** Quicksort
// ** (based on `Algorithms in MODULA-3', Robert Sedgewick;
// **  Addison-Wesley, 1993.)
// ** =======================================================

fn set2(L: &mut LuaState, i: i32, j: i32) -> LuaResult<()> {
    // stack: ..., t[i], t[j] (t[j] on top)
    lua_rawseti(L, 1, i)?;
    lua_rawseti(L, 1, j)?;
    Ok(())
}

fn sort_comp(L: &mut LuaState, a: i32, b: i32) -> LuaResult<bool> {
    if !lua_isnil(L, 2) {
        // function?
        lua_pushvalue(L, 2);
        lua_pushvalue(L, a - 1); // -1 to compensate function
        lua_pushvalue(L, b - 2); // -2 to compensate function and `a'
        lua_call(L, 2, 1)?;
        let res = lua_toboolean(L, -1);
        lua_pop(L, 1);
        Ok(res)
    } else {
        // a < b?
        Ok(lua_lessthan(L, a, b)? != 0)
    }
}

fn auxsort(L: &mut LuaState, mut l: i32, mut u: i32) -> LuaResult<()> {
    while l < u {
        // for tail recursion
        // sort elements a[l], a[(l+u)/2] and a[u]
        lua_rawgeti(L, 1, l)?;
        lua_rawgeti(L, 1, u)?;
        if sort_comp(L, -1, -2)? {
            // a[u] < a[l]?
            set2(L, l, u)?; // swap a[l] - a[u]
        } else {
            lua_pop(L, 2);
        }
        if u - l == 1 {
            break; // only 2 elements
        }
        let mut i = l + (u - l) / 2; // avoids `l + u` overflowing on huge tables
        lua_rawgeti(L, 1, i)?;
        lua_rawgeti(L, 1, l)?;
        if sort_comp(L, -2, -1)? {
            // a[i] < a[l]?
            set2(L, i, l)?;
        } else {
            lua_pop(L, 1); // remove a[l]
            lua_rawgeti(L, 1, u)?;
            if sort_comp(L, -1, -2)? {
                // a[u] < a[i]?
                set2(L, i, u)?;
            } else {
                lua_pop(L, 2);
            }
        }
        if u - l == 2 {
            break; // only 3 elements
        }
        lua_rawgeti(L, 1, i)?; // Pivot
        lua_pushvalue(L, -1);
        lua_rawgeti(L, 1, u - 1)?;
        set2(L, i, u - 1)?;
        // a[l] <= P == a[u-1] <= a[u], only need to sort from l+1 to u-2
        i = l;
        let mut j = u - 1;
        loop {
            // invariant: a[l..i] <= P <= a[j..u]
            // repeat ++i until a[i] >= P
            loop {
                i += 1;
                lua_rawgeti(L, 1, i)?;
                if !sort_comp(L, -1, -2)? {
                    break;
                }
                if i > u {
                    return Err(lua_l_error_msg(L, "invalid order function for sorting"));
                }
                lua_pop(L, 1); // remove a[i]
            }
            // repeat --j until a[j] <= P
            loop {
                j -= 1;
                lua_rawgeti(L, 1, j)?;
                if !sort_comp(L, -3, -1)? {
                    break;
                }
                if j < l {
                    return Err(lua_l_error_msg(L, "invalid order function for sorting"));
                }
                lua_pop(L, 1); // remove a[j]
            }
            if j < i {
                lua_pop(L, 3); // pop pivot, a[i], a[j]
                break;
            }
            set2(L, i, j)?;
        }
        lua_rawgeti(L, 1, u - 1)?;
        lua_rawgeti(L, 1, i)?;
        set2(L, u - 1, i)?; // swap pivot (a[u-1]) with a[i]
        // a[l..i-1] <= a[i] == P <= a[i+1..u]
        // adjust so that smaller half is in [j..i] and larger one in [l..u]
        let (j2, i2);
        if i - l < u - i {
            j2 = l;
            i2 = i - 1;
            l = i + 1;
        } else {
            j2 = i + 1;
            i2 = u;
            u = i - 1;
        }
        auxsort(L, j2, i2)?; // call recursively the smaller one
    } // repeat the routine for the larger one
    Ok(())
}

fn sort(L: &mut LuaState) -> LuaResult<i32> {
    let n = aux_getn(L, 1)?;
    lua_l_checkstack(L, 40, "")?; // assume array is smaller than 2^40
    if lua_type(L, 2) > 0 && !lua_isnil(L, 2) {
        // is there a 2nd argument?
        lua_l_checktype(L, 2, LUA_TFUNCTION)?;
    }
    lua_settop(L, 2); // make sure there is two arguments
    auxsort(L, 1, n)?;
    Ok(0)
}

// }======================================================

static TABLE_FUNCS: &[(&str, CFunction)] = &[
    ("concat", tconcat),
    ("foreach", table_foreach),
    ("foreachi", foreachi),
    ("getn", getn),
    ("maxn", maxn),
    ("insert", tinsert),
    ("remove", tremove),
    ("setn", setn),
    ("sort", sort),
];

pub fn luaopen_table(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_register(L, Some("table"), TABLE_FUNCS)?;
    Ok(1)
}
