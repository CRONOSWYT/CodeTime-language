//! `alocar` / `liberar` / `fijar` — manual memory with RAII tracking.
//!
//! `alocar(n)` mmaps `n` bytes and returns a raw pointer. The *frontend*
//! wraps the result in a hidden `Alocado` guard so the block is released
//! when the owning scope exits — CodeTime's "possession" is compiler
//! tracking on top of this registry, not a language type.
//!
//! `liberar(p)` frees explicitly. `fijar(x)` disarms the guard (`forget`),
//! letting the block escape its scope (return it, store it, or leak on
//! purpose).
//!
//! `__liberar(p)` is what generated drop code calls: it ignores pointers
//! that were never registered (literals, rodata, C memory) and silently
//! ignores double frees.

use alloc::collections::BTreeMap;
use core::cell::UnsafeCell;
use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::sys::syscall6;

// Linux x86_64 syscall numbers.
const SYS_MMAP: i64 = 9;
const SYS_MUNMAP: i64 = 11;

const PROT_READ_WRITE: i64 = 3; // PROT_READ | PROT_WRITE
const MAP_PRIVATE_ANON: i64 = 0x22; // MAP_PRIVATE | MAP_ANONYMOUS

struct Registry {
    map: BTreeMap<usize, usize>, // ptr -> len
}

struct SyncRegistry(UnsafeCell<Option<Registry>>);
unsafe impl Sync for SyncRegistry {}

static LOCK: AtomicBool = AtomicBool::new(false);
static REGISTRY: SyncRegistry = SyncRegistry(UnsafeCell::new(None));

#[inline]
fn lock() {
    while LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
}

#[inline]
fn unlock() {
    LOCK.store(false, Ordering::Release);
}

/// Caller must hold `LOCK`.
#[inline]
unsafe fn registry() -> &'static mut Registry {
    let slot = unsafe { &mut *REGISTRY.0.get() };
    if slot.is_none() {
        *slot = Some(Registry { map: BTreeMap::new() });
    }
    slot.as_mut().unwrap()
}

/// `alocar(n)` — allocate `n` bytes via `mmap`. Returns a raw pointer or
/// null on failure.
///
/// # Safety
/// The returned pointer is only valid until `liberar`/guard drop; writing
/// through it is the caller's responsibility (CodeTime: inside `unsafe`).
#[inline]
pub unsafe fn alocar(n: usize) -> *mut u8 {
    // Page-align length; mmap requires it.
    let len = (n + 4095) & !4095;
    let p = unsafe { syscall6(
        SYS_MMAP,
        0,               // addr = NULL → kernel chooses
        len as i64,      // length
        PROT_READ_WRITE, // prot
        MAP_PRIVATE_ANON, // flags
        -1,              // fd = -1 (anonymous)
        0,               // offset
    ) };
    if p < 0 || p == -1 {
        return ptr::null_mut();
    }
    // Track ownership: the hidden guard (or explicit liberar) removes this.
    lock();
    unsafe { registry() }.map.insert(p as usize, len);
    unlock();
    p as *mut u8
}

/// Register an externally-obtained pointer as owned (used when the
/// frontend materializes the guard for pointers not from `alocar`).
#[doc(hidden)]
pub fn registrar(p: *mut u8, len: usize) {
    lock();
    unsafe { registry() }.map.insert(p as usize, len);
    unlock();
}

/// `__liberar(p)` — release a tracked block. Unregistered pointers
/// (string literals, rodata, foreign memory) are ignored; a second call
/// on the same pointer is also ignored (double-free safe).
///
/// # Safety
/// `p` must have come from `alocar` (or `registrar`) and not be in use.
#[doc(hidden)]
pub unsafe fn __liberar(p: *mut u8) {
    if p.is_null() {
        return;
    }
    lock();
    let len = unsafe { registry() }.map.remove(&(p as usize));
    unlock();
    if let Some(len) = len {
        unsafe { syscall6(SYS_MUNMAP, p as usize as i64, len as i64, 0, 0, 0, 0) };
    }
}

/// `liberar(p)` — explicit free of an `alocar`'d block. Equivalent to
/// dropping the hidden guard early.
///
/// # Safety
/// `p` must not be used afterwards.
#[inline]
pub unsafe fn liberar(p: *mut u8) {
    unsafe { __liberar(p) };
}

/// RAII guard the frontend emits alongside `x = alocar(n)`:
/// `let mut _poseido_N = Alocado::nuevo(ptr, len);`
/// Dropping it (scope exit, reassignment, `return`) frees the block.
pub struct Alocado {
    ptr: *mut u8,
    armado: bool,
}

impl Alocado {
    #[doc(hidden)]
    #[inline]
    pub fn nuevo(ptr: *mut u8, _len: usize) -> Self {
        // Length is already tracked in the registry by `alocar`;
        // the guard only needs the pointer.
        Self { ptr, armado: !ptr.is_null() }
    }

    /// Raw pointer still owned by this guard.
    #[inline]
    pub fn ptr(&self) -> *mut u8 {
        self.ptr
    }

    /// `fijar(x)` — disarm: the block survives the scope (escape/leak).
    #[inline]
    pub fn fijar(&mut self) {
        self.armado = false;
    }
}

impl Drop for Alocado {
    #[inline]
    fn drop(&mut self) {
        if self.armado {
            unsafe { __liberar(self.ptr) };
        }
    }
}
