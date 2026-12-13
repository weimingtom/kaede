//! `lua_math_lib.rs` -- port of `java/src/kurumi/LuaMathLib.java`
//!
//! Standard mathematical library.  Lua numbers are `f64`, so the functions are
//! directly implemented with Rust's `f64` methods (plus small local ports of
//! the C library helpers `frexp`/`ldexp`, which Rust does not provide).

use std::cell::Cell;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::lua::*;
use crate::lua_api::*;
use crate::lua_aux_lib::*;
use crate::lua_do::LuaResult;
use crate::lua_state::LuaState;

pub const PI: f64 = 3.14159265358979323846;
pub const RADIANS_PER_DEGREE: f64 = PI / 180.0;

fn math_abs(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.abs());
    Ok(1)
}

fn math_sin(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.sin());
    Ok(1)
}

fn math_sinh(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.sinh());
    Ok(1)
}

fn math_cos(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.cos());
    Ok(1)
}

fn math_cosh(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.cosh());
    Ok(1)
}

fn math_tan(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.tan());
    Ok(1)
}

fn math_tanh(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.tanh());
    Ok(1)
}

fn math_asin(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.asin());
    Ok(1)
}

fn math_acos(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.acos());
    Ok(1)
}

fn math_atan(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.atan());
    Ok(1)
}

fn math_atan2(L: &mut LuaState) -> LuaResult<i32> {
    let y = lua_l_checknumber(L, 1)?;
    let x = lua_l_checknumber(L, 2)?;
    lua_pushnumber(L, y.atan2(x));
    Ok(1)
}

fn math_ceil(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.ceil());
    Ok(1)
}

fn math_floor(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.floor());
    Ok(1)
}

fn math_fmod(L: &mut LuaState) -> LuaResult<i32> {
    let a = lua_l_checknumber(L, 1)?;
    let b = lua_l_checknumber(L, 2)?;
    // C `fmod`: the remainder has the sign of the dividend (Rust's `%` on
    // floats has the same semantics).
    lua_pushnumber(L, a % b);
    Ok(1)
}

/// Port of the C library function `modf`: pushes the integral part, then the
/// fractional part (both with the sign of `x`).
fn math_modf(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    let (ip, fp) = if x == 0.0 || x.is_nan() {
        (x, x)
    } else if x.is_infinite() {
        (x, 0.0 * x.signum())
    } else {
        let ip = x.trunc();
        (ip, x - ip)
    };
    lua_pushnumber(L, ip);
    lua_pushnumber(L, fp);
    Ok(2)
}

fn math_sqrt(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.sqrt());
    Ok(1)
}

fn math_pow(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    let y = lua_l_checknumber(L, 2)?;
    lua_pushnumber(L, x.powf(y));
    Ok(1)
}

fn math_log(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.ln());
    Ok(1)
}

fn math_log10(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.log10());
    Ok(1)
}

fn math_exp(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x.exp());
    Ok(1)
}

fn math_deg(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x / RADIANS_PER_DEGREE);
    Ok(1)
}

fn math_rad(L: &mut LuaState) -> LuaResult<i32> {
    let x = lua_l_checknumber(L, 1)?;
    lua_pushnumber(L, x * RADIANS_PER_DEGREE);
    Ok(1)
}

/// Port of C `frexp`: splits `x` into a normalized fraction in `[0.5, 1)` (in
/// magnitude) and an exponent, such that `x = m * 2^e`.
fn frexp(x: f64) -> (f64, i32) {
    if x == 0.0 || !x.is_finite() {
        return (x, 0);
    }
    const MANT_MASK: u64 = (1u64 << 52) - 1;
    let bits = x.to_bits();
    let mut exp = ((bits >> 52) & 0x7ff) as i32;
    let sign = bits & (1u64 << 63);
    if exp == 0 {
        // subnormal: normalize by scaling with 2^54 and correcting the exponent
        let (m, e) = frexp(x * 18014398509481984.0); // 2^54
        return (m, e - 54);
    }
    let mant = bits & MANT_MASK;
    // 1022 as the biased exponent means an unbiased exponent of -1, i.e. the
    // resulting magnitude is in [0.5, 1).
    let m = f64::from_bits(sign | (1022u64 << 52) | mant);
    exp -= 1022;
    (m, exp)
}

fn math_frexp(L: &mut LuaState) -> LuaResult<i32> {
    let (m, e) = frexp(lua_l_checknumber(L, 1)?);
    lua_pushnumber(L, m);
    lua_pushinteger(L, e);
    Ok(2)
}

/// Port of C `ldexp`: returns `x * 2^e`.
fn ldexp(mut x: f64, mut e: i32) -> f64 {
    if x == 0.0 || x.is_nan() || x.is_infinite() || e == 0 {
        return x;
    }
    // Scale in chunks so intermediate factors never overflow/underflow.
    while e > 1023 {
        x *= 8.98846567431158e307; // 2^1023
        e -= 1023;
        if x.is_infinite() {
            return x;
        }
    }
    while e < -1022 {
        x *= 2.2250738585072014e-308; // 2^-1022
        e += 1022;
        if x == 0.0 {
            return x;
        }
    }
    x * 2f64.powi(e)
}

fn math_ldexp(L: &mut LuaState) -> LuaResult<i32> {
    let m = lua_l_checknumber(L, 1)?;
    let e = lua_l_checkinteger(L, 2)?;
    lua_pushnumber(L, ldexp(m, e));
    Ok(1)
}

fn math_min(L: &mut LuaState) -> LuaResult<i32> {
    let n = lua_gettop(L);
    let mut dmin = lua_l_checknumber(L, 1)?;
    for i in 2..=n {
        let d = lua_l_checknumber(L, i)?;
        if d < dmin {
            dmin = d;
        }
    }
    lua_pushnumber(L, dmin);
    Ok(1)
}

fn math_max(L: &mut LuaState) -> LuaResult<i32> {
    let n = lua_gettop(L);
    let mut dmax = lua_l_checknumber(L, 1)?;
    for i in 2..=n {
        let d = lua_l_checknumber(L, i)?;
        if d > dmax {
            dmax = d;
        }
    }
    lua_pushnumber(L, dmax);
    Ok(1)
}

// ** Random numbers
//
// The Java implementation uses `java.util.Random`; the same 48-bit linear
// congruential generator and `nextDouble` formula are reproduced here so that
// `math.randomseed(n)` gives the same sequence as the Java port.

const RNG_MULTIPLIER: u64 = 0x5DEECE66D;
const RNG_ADDEND: u64 = 0xB;
const RNG_MASK: u64 = (1u64 << 48) - 1;

thread_local! {
    static RNG_STATE: Cell<u64> = Cell::new(0);
    static RNG_INITIALIZED: Cell<bool> = Cell::new(false);
}

fn rng_set_seed(seed: u64) {
    let state = (seed ^ RNG_MULTIPLIER) & RNG_MASK;
    RNG_STATE.with(|c| c.set(state));
    RNG_INITIALIZED.with(|c| c.set(true));
}

fn rng_ensure_initialized() {
    if !RNG_INITIALIZED.with(|c| c.get()) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        rng_set_seed(nanos);
    }
}

/// Port of `java.util.Random.next(int)`: returns the top `bits` bits of the
/// next 48-bit state.
fn rng_next(bits: u32) -> u32 {
    rng_ensure_initialized();
    let mut state = RNG_STATE.with(|c| c.get());
    state = state
        .wrapping_mul(RNG_MULTIPLIER)
        .wrapping_add(RNG_ADDEND)
        & RNG_MASK;
    RNG_STATE.with(|c| c.set(state));
    (state >> (48 - bits)) as u32
}

/// Port of `java.util.Random.nextDouble`.
fn rng_next_double() -> f64 {
    let hi = rng_next(26) as u64;
    let lo = rng_next(27) as u64;
    ((hi << 27) + lo) as f64 / 9007199254740992.0 // 2^53
}

fn math_random(L: &mut LuaState) -> LuaResult<i32> {
    let r = rng_next_double();
    match lua_gettop(L) {
        // no arguments: number between 0 and 1
        0 => {
            lua_pushnumber(L, r);
        }
        // only upper limit: integer between 1 and `u`
        1 => {
            let u = lua_l_checkinteger(L, 1)?;
            lua_l_argcheck(L, 1 <= u, 1, "interval is empty")?;
            lua_pushnumber(L, (r * u as f64).floor() + 1.0);
        }
        // lower and upper limits: integer between `l` and `u`
        2 => {
            let l = lua_l_checkinteger(L, 1)?;
            let u = lua_l_checkinteger(L, 2)?;
            lua_l_argcheck(L, l <= u, 2, "interval is empty")?;
            // `u - l + 1` can exceed the i32 range (e.g. the full interval).
            let span = u as i64 - l as i64 + 1;
            lua_pushnumber(L, (r * span as f64).floor() + l as f64);
        }
        _ => return Err(lua_l_error_msg(L, "wrong number of arguments")),
    }
    Ok(1)
}

fn math_randomseed(L: &mut LuaState) -> LuaResult<i32> {
    let seed = lua_l_checkinteger(L, 1)?;
    // `java.util.Random(int)` sign-extends the int before scrambling the seed.
    rng_set_seed(seed as i64 as u64);
    Ok(0)
}

static MATH_FUNCS: &[(&str, CFunction)] = &[
    ("abs", math_abs),
    ("acos", math_acos),
    ("asin", math_asin),
    ("atan2", math_atan2),
    ("atan", math_atan),
    ("ceil", math_ceil),
    ("cosh", math_cosh),
    ("cos", math_cos),
    ("deg", math_deg),
    ("exp", math_exp),
    ("floor", math_floor),
    ("fmod", math_fmod),
    ("frexp", math_frexp),
    ("ldexp", math_ldexp),
    ("log10", math_log10),
    ("log", math_log),
    ("max", math_max),
    ("min", math_min),
    ("modf", math_modf),
    ("pow", math_pow),
    ("rad", math_rad),
    ("random", math_random),
    ("randomseed", math_randomseed),
    ("sinh", math_sinh),
    ("sin", math_sin),
    ("sqrt", math_sqrt),
    ("tanh", math_tanh),
    ("tan", math_tan),
];

pub fn luaopen_math(L: &mut LuaState) -> LuaResult<i32> {
    lua_l_register(L, Some("math"), MATH_FUNCS)?;
    lua_pushnumber(L, PI);
    lua_setfield(L, -2, "pi")?;
    // CLib.HUGE_VAL in the Java port
    lua_pushnumber(L, f64::MAX);
    lua_setfield(L, -2, "huge")?;
    // LUA_COMPAT_MOD: `math.mod` is an alias for `math.fmod`
    lua_getfield(L, -1, "fmod")?;
    lua_setfield(L, -2, "mod")?;
    Ok(1)
}
