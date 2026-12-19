//! Parsing straight from a [`String`], one [`char`] per atom.
//!
//! The atom type is [`WithSpan<char, Span>`](WithSpan), so every character carries the line and
//! column it came from. Reach for this when the input is plain text rather than Rust tokens.

use crate::error::ParseError;
use crate::parse::{IntoParseStream, Parse, ParseStream, Tape};
use crate::span::WithSpan;
use core::convert::Infallible;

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

/// Walks the source text one `char` at a time, attaching the position it was at. Owns the `String`
/// and indexes into it rather than collecting up front, which is what lets a checkpoint be a plain
/// index.
struct SpannedChars {
    src: String,
    byte: usize,
    line: u32,
    col: u32,
    loc: u32,
}

impl Iterator for SpannedChars {
    type Item = WithSpan<char, Span>;

    fn next(&mut self) -> Option<Self::Item> {
        let ch = self.src[self.byte..].chars().next()?;
        self.byte += ch.len_utf8();
        let span = Span::at(self.line, self.col, self.loc);
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        self.loc += 1;
        Some(WithSpan { slot: ch, span })
    }
}

/// A [`ParseStream`] over the `char`s of a [`String`].
pub struct Stream(Tape<SpannedChars>);

impl Stream {
    /// Starts a stream at the beginning of `s` (line 1, column 1).
    pub fn new(s: String) -> Self {
        Self(Tape::new(SpannedChars {
            src: s,
            byte: 0,
            line: 1,
            col: 1,
            loc: 0,
        }))
    }
}

impl ParseStream for Stream {
    type Atom = WithSpan<char, Span>;
    type Error = Infallible;

    fn next(&mut self) -> Option<Self::Atom> {
        self.0.next()
    }

    fn peek(&mut self) -> Option<&Self::Atom> {
        self.0.peek()
    }

    fn push(&mut self, atom: Self::Atom) {
        self.0.push(atom)
    }

    fn checkpoint_raw(&mut self) -> u64 {
        self.0.checkpoint()
    }

    fn rollback_raw(&mut self, raw: u64) {
        self.0.rollback(raw)
    }

    fn commit_raw(&mut self, raw: u64) {
        self.0.commit(raw)
    }

    fn get_error(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Whitespace is the separator in text. Consumes a run of it and reports whether there was any,
    /// which is what tells [`Joint`](crate::nested::Joint) the atoms around it were not adjacent.
    fn skip_sep(&mut self) -> bool {
        let mut skipped = false;
        while self.0.peek().is_some_and(|a| a.slot.is_whitespace()) {
            self.0.next();
            skipped = true;
        }
        skipped
    }
}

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

macro_rules! impl_parse_for_char {
    ($($name:ident),* $(,)?) => {
        $(
            impl Parse<WithSpan<char, Span>> for crate::symbol::chars::$name {
                type Error = ParseError<Span>;

                fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = WithSpan<char, Span>>>(
                    stream: &mut __S,
                ) -> Result<Self, Self::Error> {
                    match stream.next() {
                        Some(WithSpan { slot: ch, .. })
                            if ch == crate::symbol::chars::$name.to_string().chars().next().unwrap() =>
                        {
                            Ok(Default::default())
                        }
                        Some(atom) => {
                            let span = atom.span.clone();
                            stream.push(atom);
                            Err(ParseError::expected(span, concat!("the character `", stringify!($name), "`")))
                        }
                        None => Err(ParseError::eof(Span::default())),
                    }
                }
            }
        )*
    };
}

impl_parse_for_char! {
    _a, _b, _c, _d, _e, _f, _g, _h, _i,
    _j, _k, _l, _m, _n, _o, _p, _q, _r,
    _s, _t, _u, _v, _w, _x, _y, _z, _A,
    _B, _C, _D, _E, _F, _G, _H, _I, _J,
    _K, _L, _M, _N, _O, _P, _Q, _R, _S,
    _T, _U, _V, _W, _X, _Y, _Z, _0, _1,
    _2, _3, _4, _5, _6, _7, _8, _9, __,
    Not, Quot, Pound, Dollar, Percnt, And, Apos, Star, Plus,
    Comma, Minus, Dot, Slash, Colon, Semi, Lt, Eq, Gt,
    Question, Commat, Backslash, Caret, Underscore, Grave, Or, Tilde, OpenParen,
    CloseParen, OpenBrace, CloseBrace, OpenBracket, CloseBracket, Space,
}
