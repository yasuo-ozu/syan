//! Parsing straight from a [`String`], one [`char`] per atom.
//!
//! The atom type is [`WithSpan<char, Span>`](WithSpan), so every character carries the line and
//! column it came from. Reach for this when the input is plain text rather than Rust tokens.

use crate::parse::IntoParseStream;
use crate::span::WithSpan;

/// The stretch of source text a value was parsed from. Both ends are inclusive.
///
/// `line`/`col`/`loc` are the first character and `end_line`/`end_col`/`end_loc` the last one, not
/// one past it. A single character has the same start and end; [`Span::at`] builds one.
/// [`migrate`](crate::span::Span::migrate) widens, so a span folded over a word covers the word.
///
/// [`Default`] is the unset span. Its `line` is 0, which no real position has, since lines start at
/// 1, and `migrate` treats it as no position at all.
///
/// The counters are `u32`, so this is as big as the old one-ended span of three `usize`s and
/// `ParseError` does not grow (see `tests/error_span.rs`). A source over 4 GiB is not supported.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Span {
    /// 1-based line of the first character.
    pub line: u32,
    /// 1-based column of the first character.
    pub col: u32,
    /// 0-based `char` offset of the first character, unlike the 1-based `line` and `col`.
    pub loc: u32,
    /// 1-based line of the last character, inclusive.
    pub end_line: u32,
    /// 1-based column of the last character, inclusive.
    pub end_col: u32,
    /// 0-based `char` offset of the last character, inclusive.
    pub end_loc: u32,
}

impl Span {
    /// The span of a single character: start and end are the same position.
    pub fn at(line: u32, col: u32, loc: u32) -> Self {
        Span {
            line,
            col,
            loc,
            end_line: line,
            end_col: col,
            end_loc: loc,
        }
    }

    /// Whether this is the [`Default`] span, which has no position.
    pub fn is_unset(&self) -> bool {
        self.line == 0
    }
}

impl crate::span::Span for Span {
    /// The one whose end is further into the input; `self` wins a tie.
    fn farthest(self, other: Self) -> Self {
        if self.is_unset() {
            return other;
        }
        if other.end_loc > self.end_loc {
            other
        } else {
            self
        }
    }

    /// Covers both: the earlier start and the later end.
    fn migrate(self, other: Self) -> Self {
        if self.is_unset() {
            return other;
        }
        if other.is_unset() {
            return self;
        }
        let (line, col, loc) = if other.loc < self.loc {
            (other.line, other.col, other.loc)
        } else {
            (self.line, self.col, self.loc)
        };
        let (end_line, end_col, end_loc) = if other.end_loc > self.end_loc {
            (other.end_line, other.end_col, other.end_loc)
        } else {
            (self.end_line, self.end_col, self.end_loc)
        };
        Span {
            line,
            col,
            loc,
            end_line,
            end_col,
            end_loc,
        }
    }
}

/// A [`ParseStream`](crate::parse::ParseStream) over the `char`s of a [`String`].
///
/// `Stream::new(string)` starts one at line 1, column 1. Unicode whitespace is the separator.
pub type Stream = super::text::Stream<String>;

impl IntoParseStream for String {
    type Atom = WithSpan<char, Span>;
    type Output = Stream;

    fn into_parse_stream(self) -> Self::Output {
        Stream::new(self)
    }
}

impl IntoParseStream for &str {
    type Atom = WithSpan<char, Span>;
    type Output = Stream;

    fn into_parse_stream(self) -> Self::Output {
        Stream::new(self.to_owned())
    }
}
