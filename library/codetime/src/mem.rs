//! `mem` — raw memory ops over `ptr` (always inside `unsafe` in .cdt).
//!
//! `copiar` is memmove (overlap-safe), `cero` is memset(0).

use core::ptr;

/// `mem.copiar(dst, src, n)` — copy `n` bytes, overlap-safe. Returns `dst`.
///
/// # Safety
/// `dst` must be writable for `n` bytes, `src` readable for `n` bytes.
#[inline]
pub unsafe fn copiar(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    unsafe { ptr::copy(src, dst, n) };
    dst
}

/// `mem.cero(p, n)` — zero `n` bytes at `p`.
///
/// # Safety
/// `p` must be writable for `n` bytes.
#[inline]
pub unsafe fn cero(p: *mut u8, n: usize) {
    unsafe { ptr::write_bytes(p, 0, n) };
}
