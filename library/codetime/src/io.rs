//! `io` — stdin/stdout/stderr helpers over raw syscalls.
//!
//! `escribir(t)` writes a `texto` to stdout; the `_fd` variants take an
//! explicit fd. `leer_fd` reads into a caller buffer.
//!
//! Text params are `impl Borrow<Texto>` so both `io.escribir("x")`
//! (owned literal) and `io.escribir(&t)` (explicit borrow) work.

use crate::sys::{datos, syscall6};
use crate::texto::Texto;
use core::borrow::Borrow;

/// `io.escribir(t)` — write `t`'s bytes to stdout. Returns bytes written.
#[inline]
pub fn escribir<T: Borrow<Texto>>(t: T) -> i64 {
    let t = t.borrow();
    unsafe { syscall6(1, 1, datos(t) as i64, t.len() as i64, 0, 0, 0) }
}

/// `io.escribir_fd(fd, t)` — write `t`'s bytes to `fd`.
#[inline]
pub fn escribir_fd<T: Borrow<Texto>>(fd: i64, t: T) -> i64 {
    let t = t.borrow();
    unsafe { syscall6(1, fd, datos(t) as i64, t.len() as i64, 0, 0, 0) }
}

/// `io.leer_fd(fd, buf, n)` — read up to `n` bytes into `buf`.
/// Returns bytes read, 0 on EOF, negative errno on error.
///
/// # Safety
/// `buf` must be writable for `n` bytes.
#[inline]
pub unsafe fn leer_fd(fd: i64, buf: *mut u8, n: usize) -> i64 {
    unsafe { syscall6(0, fd, buf as i64, n as i64, 0, 0, 0) }
}

/// `io.cerrar(fd)` — close a file descriptor.
#[inline]
pub fn cerrar(fd: i64) -> i64 {
    unsafe { syscall6(3, fd, 0, 0, 0, 0, 0) }
}
