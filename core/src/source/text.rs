//! The code [`string`](super::string) and [`bytes`](super::bytes) share: one stream, generic over
//! what it reads.

use super::string::Span;
use crate::error::ParseError;
use crate::parse::{Parse, ParseStream, Tape};
use crate::span::WithSpan;
use crate::symbol::chars;
use core::convert::Infallible;

/// What a [`Stream`] reads: a `String` as `char`s, or a byte slice as `u8`s.
///
/// Only this crate can implement it, because this module is private.
pub trait Source {
    /// One atom of input: `char` or `u8`.
    type Unit: Copy + Into<char>;

    /// The unit at byte `at` and its length in bytes, or `None` at the end.
    fn unit_at(&self, at: usize) -> Option<(Self::Unit, usize)>;

    /// Whether `unit` is a separator.
    fn is_sep(unit: Self::Unit) -> bool;
}

impl Source for String {
    type Unit = char;

    fn unit_at(&self, at: usize) -> Option<(char, usize)> {
        let ch = self[at..].chars().next()?;
        Some((ch, ch.len_utf8()))
    }

    /// Unicode whitespace.
    fn is_sep(ch: char) -> bool {
        ch.is_whitespace()
    }
}

impl Source for &[u8] {
    type Unit = u8;

    fn unit_at(&self, at: usize) -> Option<(u8, usize)> {
        Some((*self.get(at)?, 1))
    }

    /// ASCII whitespace.
    fn is_sep(b: u8) -> bool {
        b.is_ascii_whitespace()
    }
}

/// Walks the input one unit at a time, attaching the position it was at. Indexes into the input
/// rather than collecting it up front, which is what lets a checkpoint be a plain index.
struct Units<Src> {
    src: Src,
    byte: usize,
    line: u32,
    col: u32,
    loc: u32,
}

impl<Src: Source> Iterator for Units<Src> {
    type Item = WithSpan<Src::Unit, Span>;

    fn next(&mut self) -> Option<Self::Item> {
        let (unit, len) = self.src.unit_at(self.byte)?;
        self.byte += len;
        let span = Span::at(self.line, self.col, self.loc);
        if unit.into() == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        self.loc += 1;
        Some(WithSpan { slot: unit, span })
    }
}

/// A [`ParseStream`] over the units of `Src`.
pub struct Stream<Src: Source>(Tape<Units<Src>>);

impl<Src: Source> Stream<Src> {
    /// Starts a stream at the beginning of `src` (line 1, column 1).
    pub fn new(src: Src) -> Self {
        Self(Tape::new(Units {
            src,
            byte: 0,
            line: 1,
            col: 1,
            loc: 0,
        }))
    }
}

impl<Src: Source> ParseStream for Stream<Src> {
    type Atom = WithSpan<Src::Unit, Span>;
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

    /// Whitespace is the separator: Unicode whitespace in text, ASCII whitespace in bytes. Consumes
    /// a run of it and reports whether there was any, which is what tells
    /// [`Joint`](crate::nested::Joint) the atoms around it were not adjacent.
    fn skip_sep(&mut self) -> bool {
        let mut skipped = false;
        while self.0.peek().is_some_and(|a| Src::is_sep(a.slot)) {
            self.0.next();
            skipped = true;
        }
        skipped
    }
}

/// `Parse` for each `chars::*` symbol, over `char` atoms and over `u8` atoms, with any span. The
/// unit is a macro argument, not a type parameter, because `concat!` needs its name as a literal.
macro_rules! impl_parse_for_chars {
    ($($name:ident),* $(,)?) => {$(
        impl_parse_for_chars!(@ $name char "character");
        impl_parse_for_chars!(@ $name u8 "byte");
    )*};
    (@ $name:ident $unit:ident $word:literal) => {
        impl<Sp: crate::span::Span> Parse<WithSpan<$unit, Sp>> for chars::$name {
            type Error = ParseError<Sp>;

            fn parse_stream<P: ParseStream<Atom = WithSpan<$unit, Sp>>>(
                stream: &mut P,
            ) -> Result<Self, Self::Error> {
                // Every symbol is ASCII, so a byte equals it exactly when its `char` does.
                let want = chars::$name.to_string().chars().next().unwrap();
                match stream.next() {
                    Some(atom) if char::from(atom.slot) == want => Ok(chars::$name),
                    Some(atom) => {
                        let span = atom.span.clone();
                        stream.push(atom);
                        let what = concat!("the ", $word, " `", stringify!($name), "`");
                        Err(ParseError::expected(span, what))
                    }
                    None => Err(ParseError::eof(Sp::default())),
                }
            }
        }
    };
}

impl_parse_for_chars! {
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
