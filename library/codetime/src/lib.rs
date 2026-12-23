//! CodeTime runtime — primitive layer for `.cdt` sources.
//!
//! This crate holds what the language frontend cannot express on its own:
//! the `texto` byte-string type, RAII tracking for `alocar`/`liberar`/`fijar`,
//! raw Linux syscalls behind `sisc`, and pointer/text conversion helpers.
//!
//! Everything here is `unsafe`-adjacent by design: CodeTime's `unsafe { }`
//! blocks lower to the unsafe items in this crate.

#![no_std]

extern crate alloc;

pub mod fs;
pub mod io;
pub mod math;
pub mod memoria;
pub mod mem;
pub mod sys;
pub mod texto;
pub mod time;
pub mod txt;

pub use memoria::{Alocado, alocar, liberar};
pub use sys::{cstr, datos, lee, pint, pptr, sisc0, sisc1, sisc2, sisc3, sisc4, sisc5, sisc6};
// `fijar` is `Alocado::fijar` — a method on the hidden guard, emitted by
// the frontend; there is intentionally no free function.
pub use texto::Texto;
