//! Parsing straight from a [`String`], one [`char`] per atom.
//!
//! The atom type is plain `char`; the stream reports the line and column of its cursor as its
//! [`ParseStream::span`]. Reach for this when the input is plain text rather than Rust tokens.

use crate::error::ParseError;
use crate::parse::{IntoParseStream, Parse, ParseStream, Tape};
use core::convert::Infallible;

/// Where a `char` sits in the source text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Span {
    pub line: usize,
    pub col: usize,
    /// 0-based `char` offset from the start of the text, unlike the 1-based `line` and `col`.
    pub loc: usize,
}

impl crate::span::Span for Span {
    fn migrate(self, other: Self) -> Self {
        if other.loc > self.loc {
            other
        } else {
            self
        }
    }
}

/// A character, where it is, and its byte offset into the source.
#[derive(Clone)]
struct Located {
    slot: char,
    span: Span,
    byte: usize,
}

/// Walks the source text one `char` at a time, attaching the position it was at. Owns the `String`
/// and indexes into it rather than collecting up front, which is what lets a checkpoint be a plain
/// index.
struct SpannedChars {
    src: String,
    byte: usize,
    line: usize,
    col: usize,
    loc: usize,
}

impl Iterator for SpannedChars {
    type Item = Located;

    fn next(&mut self) -> Option<Self::Item> {
        let ch = self.src[self.byte..].chars().next()?;
        let byte = self.byte;
        self.byte += ch.len_utf8();
        let span = Span {
            line: self.line,
            col: self.col,
            loc: self.loc,
        };
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        self.loc += 1;
        Some(Located {
            slot: ch,
            span,
            byte,
        })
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

    /// The position of the cursor, with its byte offset.
    fn front(&mut self) -> (Span, usize) {
        if let Some(next) = self.0.peek() {
            return (next.span.clone(), next.byte);
        }
        // `peek` found nothing, so the iterator has run out and its position is the end.
        let end = self.0.get_ref();
        let span = Span {
            line: end.line,
            col: end.col,
            loc: end.loc,
        };
        (span, end.byte)
    }
}

/// The position of the character just before `byte`, given that `byte` is at `span`; `None` at the
/// start of the text.
fn step_back(src: &str, span: &Span, byte: usize) -> Option<(Span, usize)> {
    let prev = src[..byte].chars().next_back()?;
    let byte = byte - prev.len_utf8();
    let span = if prev == '\n' {
        // The newline ends the line before, so its column is that line's length plus one.
        let line_start = src[..byte].rfind('\n').map_or(0, |i| i + 1);
        Span {
            line: span.line - 1,
            col: src[line_start..byte].chars().count() + 1,
            loc: span.loc - 1,
        }
    } else {
        Span {
            line: span.line,
            col: span.col - 1,
            loc: span.loc - 1,
        }
    };
    Some((span, byte))
}

impl ParseStream for Stream {
    type Atom = char;
    type Span = Span;
    type Error = Infallible;

    fn next(&mut self) -> Option<Self::Atom> {
        self.0.next().map(|a| a.slot)
    }

    fn peek(&mut self) -> Option<&Self::Atom> {
        self.0.peek().map(|a| &a.slot)
    }

    fn push(&mut self, atom: Self::Atom) {
        let (span, byte) = self.front();
        let (span, byte) = step_back(&self.0.get_ref().src, &span, byte).unwrap_or((span, byte));
        self.0.push(Located {
            slot: atom,
            span,
            byte,
        })
    }

    fn span(&mut self) -> Self::Span {
        self.front().0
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
    type Atom = char;
    type Span = Span;
    type Output = Stream;

    fn into_parse_stream(self) -> Self::Output {
        Stream::new(self)
    }
}

impl IntoParseStream for &str {
    type Atom = char;
    type Span = Span;
    type Output = Stream;

    fn into_parse_stream(self) -> Self::Output {
        Stream::new(self.to_owned())
    }
}

macro_rules! impl_parse_for_char {
    ($($name:ident),* $(,)?) => {
        $(
            impl Parse<char, Span> for crate::symbol::chars::$name {
                type Error = ParseError<Span>;

                fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = char, Span = Span>>(
                    stream: &mut __S,
                ) -> Result<Self, Self::Error> {
                    match stream.peek().copied() {
                        Some(ch)
                            if ch == crate::symbol::chars::$name.to_string().chars().next().unwrap() =>
                        {
                            stream.next();
                            Ok(Default::default())
                        }
                        Some(_) => {
                            let span = stream.span();
                            Err(ParseError::expected(span, concat!("the character `", stringify!($name), "`")))
                        }
                        None => Err(ParseError::eof(stream.span())),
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
