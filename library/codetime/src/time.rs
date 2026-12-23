//! `time` — clock and sleep, over raw syscalls.
//!
//! `ahora()`/`ahora_ms()` return Unix time (CLOCK_REALTIME).
//! `dormir_ms(ms)` sleeps for at least `ms` milliseconds.

use crate::sys::syscall6;

/// `time.ahora()` — seconds since the Unix epoch.
#[inline]
pub fn ahora() -> i64 {
    unsafe {
        let mut ts = [0i64; 2];
        // clock_gettime(CLOCK_REALTIME=0, &ts)
        syscall6(228, 0, ts.as_mut_ptr() as i64, 0, 0, 0, 0);
        ts[0]
    }
}

/// `time.ahora_ms()` — milliseconds since the Unix epoch.
#[inline]
pub fn ahora_ms() -> i64 {
    unsafe {
        let mut ts = [0i64; 2];
        syscall6(228, 0, ts.as_mut_ptr() as i64, 0, 0, 0, 0);
        ts[0] * 1000 + ts[1] / 1_000_000
    }
}

/// `time.dormir_ms(ms)` — sleep `ms` milliseconds (may sleep longer).
#[inline]
pub fn dormir_ms(ms: i64) -> i64 {
    if ms <= 0 {
        return 0;
    }
    let ts = [ms / 1000, (ms % 1000) * 1_000_000];
    unsafe {
        // nanosleep(&req, NULL)
        syscall6(35, ts.as_ptr() as i64, 0, 0, 0, 0, 0)
    }
}
