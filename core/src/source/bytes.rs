//! Parsing straight from a byte slice, one [`u8`] per atom.
//!
//! The atom type is [`WithSpan<u8, Span>`](WithSpan). Bytes are served as they are, with no UTF-8
//! decoding, so binary input and malformed text both survive the trip. Reach for
//! [`string`](super::string) instead when the input is text and you want `char`s.

use crate::parse::IntoParseStream;
use crate::span::WithSpan;

pub use super::string::Span;

/// A [`ParseStream`](crate::parse::ParseStream) over the bytes of a slice.
///
/// `Stream::new(slice)` starts one at line 1, column 1. ASCII whitespace is the separator.
pub type Stream<'a> = super::text::Stream<&'a [u8]>;

impl<'a> IntoParseStream for &'a [u8] {
    type Atom = WithSpan<u8, Span>;
    type Output = Stream<'a>;

    fn into_parse_stream(self) -> Self::Output {
        Stream::new(self)
    }
}
