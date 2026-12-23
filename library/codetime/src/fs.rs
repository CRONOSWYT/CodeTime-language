//! `fs` — file operations over raw syscalls (open/read/write/close/stat).
//!
//! Paths are `texto`; fds are `int`. Errors surface as negative errno
//! (syscall return) or an empty `Texto` for `leer_archivo`.

use crate::memoria::alocar;
use crate::sys::{cstr, syscall6};
use crate::texto::Texto;
use core::borrow::Borrow;

// open(2) flags (Linux/generic)
pub const O_RDONLY: i64 = 0;
pub const O_WRONLY: i64 = 1;
pub const O_RDWR: i64 = 2;
pub const O_CREAT: i64 = 0o100;
pub const O_TRUNC: i64 = 0o1000;
pub const O_APPEND: i64 = 0o2000;

/// `fs.abrir(path, flags)` — open `path` with raw `open` flags
/// (O_RDONLY=0, O_WRONLY=1, O_RDWR=2, O_CREAT=64, O_TRUNC=512,
/// O_APPEND=1024 — combinables con `|`). Returns fd or negative errno.
#[inline]
pub fn abrir<T: Borrow<Texto>>(path: T, flags: i64) -> i64 {
    let t = path.borrow();
    unsafe {
        let p = cstr(t);
        let fd = syscall6(2, p as i64, flags, 0o644, 0, 0, 0);
        crate::memoria::liberar(p);
        fd
    }
}

/// `fs.crear(path)` — create/truncate `path` for writing. Returns fd.
#[inline]
pub fn crear<T: Borrow<Texto>>(path: T) -> i64 {
    abrir(path, O_WRONLY | O_CREAT | O_TRUNC)
}

/// `fs.cerrar(fd)` — close a file descriptor.
#[inline]
pub fn cerrar(fd: i64) -> i64 {
    unsafe { syscall6(3, fd, 0, 0, 0, 0, 0) }
}

/// `fs.tamano_archivo(path)` — file size in bytes, or negative errno.
#[inline]
pub fn tamano_archivo<T: Borrow<Texto>>(path: T) -> i64 {
    let t = path.borrow();
    unsafe {
        let p = cstr(t);
        // newfstatat(AT_FDCWD=-100, path, &stat, 0); st_size at offset 48
        let mut st = [0u8; 144];
        let r = syscall6(262, -100, p as i64, st.as_mut_ptr() as i64, 0, 0, 0);
        crate::memoria::liberar(p);
        if r < 0 {
            return r;
        }
        i64::from_ne_bytes(st[48..56].try_into().unwrap())
    }
}

/// `fs.leer_archivo(path)` — read the whole file into a `texto`.
/// Returns an empty `Texto` on any error.
pub fn leer_archivo<T: Borrow<Texto>>(path: T) -> Texto {
    let t = path.borrow();
    unsafe {
        let p = cstr(t);
        let fd = syscall6(2, p as i64, O_RDONLY, 0, 0, 0, 0);
        crate::memoria::liberar(p);
        if fd < 0 {
            return Texto::from_str("");
        }
        // size via fstat
        let mut st = [0u8; 144];
        syscall6(5, fd, st.as_mut_ptr() as i64, 0, 0, 0, 0);
        let size = i64::from_ne_bytes(st[48..56].try_into().unwrap()) as usize;
        let cap = if size > 0 { size } else { 4096 };
        let buf = alocar(cap + 1);
        let mut total = 0usize;
        while total < cap {
            let n = syscall6(0, fd, buf.add(total) as i64, (cap - total) as i64, 0, 0, 0);
            if n <= 0 {
                break;
            }
            total += n as usize;
        }
        syscall6(3, fd, 0, 0, 0, 0, 0);
        *buf.add(total) = 0;
        let bytes = core::slice::from_raw_parts(buf, total).to_vec();
        crate::memoria::liberar(buf);
        Texto::from_bytes(bytes)
    }
}

/// `fs.escribir_archivo(path, t)` — write `t`'s bytes to `path`
/// (create/truncate). Returns bytes written or negative errno.
#[inline]
pub fn escribir_archivo<T: Borrow<Texto>, U: Borrow<Texto>>(path: T, t: U) -> i64 {
    let path = path.borrow();
    let t = t.borrow();
    unsafe {
        let p = cstr(path);
        let fd = syscall6(2, p as i64, O_WRONLY | O_CREAT | O_TRUNC, 0o644, 0, 0, 0);
        crate::memoria::liberar(p);
        if fd < 0 {
            return fd;
        }
        let n = syscall6(1, fd, crate::sys::datos(t) as i64, t.len() as i64, 0, 0, 0);
        syscall6(3, fd, 0, 0, 0, 0, 0);
        n
    }
}
