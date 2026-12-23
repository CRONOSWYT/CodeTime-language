//! `texto` — immutable UTF-8 byte string.
//!
//! CodeTime semantics: `texto` is immutable, `+` concatenates into a new
//! value, `len()` counts **bytes**, indexing and slicing are **byte**
//! offsets (not chars), and comparisons are by content.
//!
//! The backing store is `Vec<u8>` so byte indexing never has to worry about
//! UTF-8 boundaries.

use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::fmt;
use core::ops::{Add, Index, Range};

/// Immutable UTF-8 text. Constructed from literals by the frontend.
#[derive(Clone, Default)]
pub struct Texto {
    bytes: Vec<u8>,
}

impl Texto {
    #[inline]
    pub const fn new() -> Self {
        Self { bytes: Vec::new() }
    }

    #[inline]
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }

    #[inline]
    pub fn from_str(s: &str) -> Self {
        Self { bytes: s.as_bytes().to_vec() }
    }

    /// Byte length — what `len(texto)` returns.
    #[inline]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// View as UTF-8 str when valid; used by `presi` formatting.
    #[inline]
    pub fn as_str(&self) -> Option<&str> {
        core::str::from_utf8(&self.bytes).ok()
    }

    /// Slice by byte range, clamped like Rust ranges on strings would panic —
    /// here we return `None` on out-of-bounds instead of panicking, matching
    /// the low-level byte philosophy.
    pub fn slice(&self, range: Range<usize>) -> Option<Texto> {
        if range.start > range.end || range.end > self.bytes.len() {
            return None;
        }
        Some(Texto { bytes: self.bytes[range].to_vec() })
    }

    /// Byte at index — what `texto[i]` yields (a `char`/`u8` in .cdt).
    #[inline]
    pub fn byte(&self, i: usize) -> Option<u8> {
        self.bytes.get(i).copied()
    }
}

impl From<&str> for Texto {
    #[inline]
    fn from(s: &str) -> Self {
        Self::from_str(s)
    }
}

impl From<String> for Texto {
    #[inline]
    fn from(s: String) -> Self {
        Self::from_bytes(s.into_bytes())
    }
}

impl Add for Texto {
    type Output = Texto;

    #[inline]
    fn add(mut self, rhs: Texto) -> Texto {
        self.bytes.extend_from_slice(&rhs.bytes);
        self
    }
}

impl Add<&str> for Texto {
    type Output = Texto;

    #[inline]
    fn add(mut self, rhs: &str) -> Texto {
        self.bytes.extend_from_slice(rhs.as_bytes());
        self
    }
}

impl PartialEq for Texto {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.bytes == other.bytes
    }
}
impl Eq for Texto {}

impl PartialOrd for Texto {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.bytes.cmp(&other.bytes))
    }
}
impl Ord for Texto {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.bytes.cmp(&other.bytes)
    }
}

impl Index<usize> for Texto {
    type Output = u8;

    #[inline]
    fn index(&self, i: usize) -> &u8 {
        &self.bytes[i]
    }
}

impl Index<Range<usize>> for Texto {
    type Output = [u8];

    #[inline]
    fn index(&self, range: Range<usize>) -> &[u8] {
        &self.bytes[range]
    }
}

impl fmt::Display for Texto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Lossy UTF-8: `presi` never fails on arbitrary bytes.
        f.write_str(&String::from_utf8_lossy(&self.bytes))
    }
}

impl fmt::Debug for Texto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.bytes, f)
    }
}

