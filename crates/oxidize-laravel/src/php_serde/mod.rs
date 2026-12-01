//! PHP's `serialize()` / `unserialize()` format.
//!
//! [`unserialize`] parses untrusted input into a [`PhpValue`] within [`Limits`], and
//! [`serialize`] writes it back. Serializing what PHP produced gives back the same bytes:
//! objects, enums and references are kept as they are, never instantiated or resolved.
//! `fixtures/php-serialize.json` holds PHP's own output for the edge cases.
//!
//! Differences from PHP's `unserialize()`, all of which reject input PHP would accept:
//! integers outside `i64` (PHP saturates), trailing bytes after the value (PHP warns),
//! and custom-serialized objects (`C:`, the deprecated `Serializable` interface).

mod json;
mod parse;
mod write;

pub use json::{JsonError, array_key};
pub use write::serialize;

/// A value in PHP's serialization format.
#[derive(Debug, Clone, PartialEq)]
pub enum PhpValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// PHP strings are bytes.
    String(Vec<u8>),
    /// An ordered map, in PHP's order. Keys are kept exactly as serialized.
    Array(Vec<(PhpKey, PhpValue)>),
    Object(PhpObject),
    /// A backed or pure enum case, `E:len:"Class:Case";`.
    Enum {
        class: Vec<u8>,
        case: Vec<u8>,
    },
    /// `R:n;`, a PHP reference (`&$x`) to the n-th value, counting from 1.
    Reference(u64),
    /// `r:n;`, the same object instance as the n-th value, counting from 1.
    ObjectReference(u64),
}

/// An array key, or an object property name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PhpKey {
    Int(i64),
    /// Property names keep PHP's visibility mangling: `\0*\0name` for protected and
    /// `\0Class\0name` for private properties.
    String(Vec<u8>),
}

/// `O:len:"Class":count:{...}`, kept opaque.
#[derive(Debug, Clone, PartialEq)]
pub struct PhpObject {
    pub class: Vec<u8>,
    pub properties: Vec<(PhpKey, PhpValue)>,
}

/// Bounds for parsing untrusted input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Deepest nesting of arrays and objects. The top level counts as 1.
    pub max_depth: usize,
    /// Largest input, in bytes.
    pub max_size: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_depth: 128,
            max_size: 8 * 1024 * 1024,
        }
    }
}

/// Parses PHP-serialized bytes with [`Limits::default`].
pub fn unserialize(input: &[u8]) -> Result<PhpValue, Error> {
    unserialize_with_limits(input, Limits::default())
}

/// Parses PHP-serialized bytes within the given limits.
pub fn unserialize_with_limits(input: &[u8], limits: Limits) -> Result<PhpValue, Error> {
    parse::Parser::new(input, limits)?.parse()
}

/// The input isn't valid PHP-serialized data. Messages give the offset, never the input.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind} at byte {offset}")]
pub struct Error {
    pub offset: usize,
    pub kind: ErrorKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ErrorKind {
    #[error("input is larger than the limit")]
    TooLarge,
    #[error("nesting is deeper than the limit")]
    TooDeep,
    #[error("unexpected end of input")]
    UnexpectedEnd,
    #[error("unexpected byte")]
    UnexpectedByte,
    #[error("invalid number")]
    InvalidNumber,
    #[error("invalid array key")]
    InvalidKey,
    #[error("invalid reference")]
    InvalidReference,
    #[error("custom-serialized objects (C:) aren't supported")]
    CustomObject,
    #[error("unexpected data after the value")]
    TrailingData,
}
