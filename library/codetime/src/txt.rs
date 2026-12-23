//! `txt` — text utilities written for CodeTime (spec §4).
//!
//! All functions accept `impl Borrow<Texto>` so both owned values and
//! `&t` borrows work. They operate on the text's UTF-8 bytes when the
//! content is valid UTF-8 (`as_str`), else on raw bytes.

use crate::texto::Texto;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::borrow::Borrow;

fn bytes<T: Borrow<Texto>>(t: T) -> Vec<u8> {
    t.borrow().as_bytes().to_vec()
}

fn str_of<T: Borrow<Texto>>(t: T) -> Option<String> {
    t.borrow().as_str().map(|s| s.to_string())
}

/// `txt.atoi(t)` — parse the leading integer (optional sign + digits).
/// Stops at the first non-digit; returns 0 when there is no number.
#[inline]
pub fn atoi<T: Borrow<Texto>>(t: T) -> i64 {
    let b = bytes(t);
    let mut i = 0usize;
    let mut neg = false;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        neg = b[i] == b'-';
        i += 1;
    }
    let mut n: i64 = 0;
    let mut any = false;
    while i < b.len() && b[i].is_ascii_digit() {
        n = n.wrapping_mul(10).wrapping_add((b[i] - b'0') as i64);
        i += 1;
        any = true;
    }
    if !any {
        return 0;
    }
    if neg { -n } else { n }
}

/// `txt.contiene(t, sub)` — true if `t` contains `sub` (bytes).
#[inline]
pub fn contiene<T: Borrow<Texto>, U: Borrow<Texto>>(t: T, sub: U) -> bool {
    let hay = bytes(t);
    let needle = bytes(sub);
    if needle.is_empty() {
        return true;
    }
    hay.windows(needle.len()).any(|w| w == needle)
}

/// `txt.empieza(t, sub)` — true if `t` starts with `sub`.
#[inline]
pub fn empieza<T: Borrow<Texto>, U: Borrow<Texto>>(t: T, sub: U) -> bool {
    let hay = bytes(t);
    let needle = bytes(sub);
    hay.len() >= needle.len() && &hay[..needle.len()] == needle
}

/// `txt.termina(t, sub)` — true if `t` ends with `sub`.
#[inline]
pub fn termina<T: Borrow<Texto>, U: Borrow<Texto>>(t: T, sub: U) -> bool {
    let hay = bytes(t);
    let needle = bytes(sub);
    hay.len() >= needle.len() && &hay[hay.len() - needle.len()..] == needle
}

/// `txt.veces(t, sub)` — count of non-overlapping occurrences of `sub`.
#[inline]
pub fn veces<T: Borrow<Texto>, U: Borrow<Texto>>(t: T, sub: U) -> i64 {
    let hay = bytes(t);
    let needle = bytes(sub);
    if needle.is_empty() {
        return 0;
    }
    let mut count = 0i64;
    let mut i = 0usize;
    while i + needle.len() <= hay.len() {
        if &hay[i..i + needle.len()] == needle {
            count += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    count
}

/// `txt.mayusculas(t)` / `txt.minusculas(t)` — ASCII case conversion.
#[inline]
pub fn mayusculas<T: Borrow<Texto>>(t: T) -> Texto {
    let s = str_of(t).unwrap_or_default();
    Texto::from(s.to_uppercase())
}

/// ASCII lowercase.
#[inline]
pub fn minusculas<T: Borrow<Texto>>(t: T) -> Texto {
    let s = str_of(t).unwrap_or_default();
    Texto::from(s.to_lowercase())
}
