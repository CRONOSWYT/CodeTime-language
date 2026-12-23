//! `math` — numeric helpers. `min`/`max`/`pot` are `int` (i64),
//! `fmin`/`fmax`/`fpot`/`fabs`/`raiz` are `float` (f64).
//!
//! `powf`/`sqrt` come from libm (core has no float intrinsics for them).

#[link(name = "m")]
unsafe extern "C" {
    fn pow(x: f64, y: f64) -> f64;
    fn sqrt(x: f64) -> f64;
}

/// `math.abs(x)` — absolute value of an `int`.
#[inline]
pub fn abs(x: i64) -> i64 {
    x.wrapping_abs()
}

/// `math.fabs(x)` — absolute value of a `float`.
#[inline]
pub fn fabs(x: f64) -> f64 {
    x.abs()
}

/// `math.min(a, b)` — smaller `int`.
#[inline]
pub fn min(a: i64, b: i64) -> i64 {
    a.min(b)
}

/// `math.max(a, b)` — larger `int`.
#[inline]
pub fn max(a: i64, b: i64) -> i64 {
    a.max(b)
}

/// `math.fmin(a, b)` — smaller `float` (NaN propagates like fmin? we use
/// total ordering via `min` which returns the non-NaN operand).
#[inline]
pub fn fmin(a: f64, b: f64) -> f64 {
    a.min(b)
}

/// `math.fmax(a, b)` — larger `float`.
#[inline]
pub fn fmax(a: f64, b: f64) -> f64 {
    a.max(b)
}

/// `math.pot(base, exp)` — `base^exp` for `int` (wrapping on overflow).
#[inline]
pub fn pot(base: i64, exp: i64) -> i64 {
    if exp < 0 {
        return 0;
    }
    base.wrapping_pow(exp as u32)
}

/// `math.fpot(base, exp)` — `base^exp` for `float`.
#[inline]
pub fn fpot(base: f64, exp: f64) -> f64 {
    unsafe { pow(base, exp) }
}

/// `math.raiz(x)` — square root of a `float`.
#[inline]
pub fn raiz(x: f64) -> f64 {
    unsafe { sqrt(x) }
}
