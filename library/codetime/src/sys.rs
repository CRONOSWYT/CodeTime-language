//! `sisc` — raw Linux syscalls, and pointer/text conversion helpers.
//!
//! `sisc(n, a1, ..., a6)` issues syscall `n` with up to 6 args and returns
//! `rax`. Fixed-arity wrappers keep the frontend desugar trivial and avoid
//! C-variadic (unstable on Rust).
//!
//! `asm` (verbatim `.s` emission) is intentionally NOT here — it is a
//! compiler builtin handled by the frontend, not a library call.

use crate::memoria::alocar;
use crate::texto::Texto;
use core::arch::asm;
use core::ptr;

/// Raw syscall with all six argument registers populated.
///
/// # Safety
/// Arguments must satisfy the syscall's own contract; a bad `n` or args
/// can crash or corrupt the process. This is `unsafe` in CodeTime too.
#[inline]
pub unsafe fn syscall6(nr: i64, a1: i64, a2: i64, a3: i64, a4: i64, a5: i64, a6: i64) -> i64 {
    let ret: i64;
    unsafe {
        asm!(
        "syscall",
        inlateout("rax") nr => ret,
        in("rdi") a1,
        in("rsi") a2,
        in("rdx") a3,
        in("r10") a4,
        in("r8") a5,
        in("r9") a6,
        out("rcx") _,
        out("r11") _,
        options(nostack),
        );
    }
    ret
}

macro_rules! sisc_fn {
    ($name:ident, $($a:ident),*) => {
        #[doc = concat!("`sisc` with ", stringify!($($a),*), " arguments.")]
        #[inline]
        #[allow(unused_assignments)]
        pub unsafe fn $name(nr: i64, $($a: i64),*) -> i64 {
            let mut args = [0i64; 6];
            let mut i = 0usize;
            $(args[i] = $a; i += 1;)*
            unsafe { syscall6(nr, args[0], args[1], args[2], args[3], args[4], args[5]) }
        }
    };
}

// Pad missing args with 0 — syscall convention ignores extras per-nr anyway.
// `sisc` with 0 arguments — written out so the macro never sees an
// empty repetition (which would leave `args`/`i` unused).
#[doc = "`sisc` with 0 arguments."]
#[inline]
pub unsafe fn sisc0(nr: i64) -> i64 {
    unsafe { syscall6(nr, 0, 0, 0, 0, 0, 0) }
}
sisc_fn!(sisc1, a1);
sisc_fn!(sisc2, a1, a2);
sisc_fn!(sisc3, a1, a2, a3);
sisc_fn!(sisc4, a1, a2, a3, a4);
sisc_fn!(sisc5, a1, a2, a3, a4, a5);
sisc_fn!(sisc6, a1, a2, a3, a4, a5, a6);

/// `datos(t)` — pointer to the text's bytes. NOT NUL-terminated; the
/// pointer is only valid while `t` is alive (borrowed, not owned).
#[inline]
pub fn datos(t: &Texto) -> *const u8 {
    t.as_bytes().as_ptr()
}

/// `cstr(t)` — pointer to a NUL-terminated heap copy of `t`'s bytes,
/// allocated with `alocar` so it can be `liberar`'d like any other block.
///
/// # Safety
/// The returned pointer must be freed with `liberar`/`fijar` semantics;
/// leaking it is safe but wasteful.
pub unsafe fn cstr(t: &Texto) -> *mut u8 {
    let bytes = t.as_bytes();
    let p = unsafe { alocar(bytes.len() + 1) };
    if p.is_null() {
        return p;
    }
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        *p.add(bytes.len()) = 0;
    }
    p
}

/// `pint(p)` — pointer to integer, bit-for-bit (address value).
#[inline]
pub fn pint(p: *const u8) -> usize {
    p as usize
}

/// `pptr(n)` — integer to pointer, bit-for-bit.
#[inline]
pub fn pptr(n: usize) -> *mut u8 {
    n as *mut u8
}

/// `lee(buf)` — read stdin into `buf` until EOF/newline, at most 4096
/// bytes. Returns the number of bytes read (`-errno` on failure).
///
/// # Safety
/// `buf` must point to writable memory of at least 4096 bytes.
#[inline]
pub unsafe fn lee(buf: *mut u8) -> i64 {
    let mut total = 0usize;
    while total < 4096 {
        let n = unsafe {
            syscall6(0, 0, buf.add(total) as i64, (4096 - total) as i64, 0, 0, 0)
        };
        if n <= 0 {
            break;
        }
        total += n as usize;
        // stop after a newline so interactive use doesn't block
        let last = unsafe { *buf.add(total - 1) };
        if last == b'\n' {
            break;
        }
    }
    total as i64
}
