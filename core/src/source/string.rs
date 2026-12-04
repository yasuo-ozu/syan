//! Parsing straight from a [`String`], one [`char`] per atom, and printing a tree back to text.
//!
//! The atom type is [`WithSpan<char, Span>`](WithSpan), so every character carries the line and
//! column it came from. Reach for this when the input is plain text rather than Rust tokens.
//! [`TextSink`] and [`Text`] go the other way, writing a tree that derives
//! [`Unparse`](macro@crate::parse::Unparse) back out as text.

use crate::error::ParseError;
use crate::parse::unparse::Emitter;
use crate::parse::{IntoParseStream, Parse, ParseStream, Tape, Unparse};
use crate::span::WithSpan;
use core::convert::Infallible;
use core::fmt;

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

    fn cmp_pos(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.loc.cmp(&other.loc))
    }

    /// `line:col`, both 1-based.
    fn fmt_pos(&self, f: &mut dyn fmt::Write) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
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
    type Item = WithSpan<char, Span>;

    fn next(&mut self) -> Option<Self::Item> {
        let ch = self.src[self.byte..].chars().next()?;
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

/// What the tree has asked for since the last atom was written. The variants are in increasing
/// strength, and a request only ever raises the gap, so requests can arrive in any order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Gap {
    /// Nothing asked: the next atom follows the last one directly.
    None,
    /// [`Emitter::write_sep`]: one space, unless something stronger is asked.
    Sep,
    /// [`Emitter::write_joint`]: no space, even if a separator was asked.
    Joint,
    /// [`Emitter::write_alone`]: one space, even if `Joint` was asked.
    Alone,
}

/// An [`Emitter`] that prints a tree over the text source back to text: each `char` atom as itself,
/// and one space where the tree asks for a separator.
///
/// The spacing is canonical rather than the original: `#[derive(Unparse)]` asks for a separator
/// before every field, and the sink writes one space for it unless the field is `#[joint]`. So
/// `"x=1"` and `"x  =  1"` both print as `x = 1`, and a comma that is not `#[joint]` prints as
/// `a , b`. The parser accepts what is printed.
///
/// Requests are settled when the next atom arrives, which is what keeps the output tidy when
/// several of them land between the same two atoms:
///
/// - no space at the very start, and no doubled space where an enclosing node and its first field
///   both ask for one;
/// - `#[joint]` beats an ordinary separator, so a node whose first field is `#[joint]` sticks to
///   whatever precedes it, and a group prints as `[a b]` rather than `[ a b ]`;
/// - `#[alone]` beats `#[joint]`, and is honoured even at the start or, through
///   [`finish`](Self::finish), at the end, since the parser requires that separator.
///
/// ```
/// # use syan::literal::Integer;
/// # use syan::parse::{Parse, Unparse};
/// # use syan::source::string::TextSink;
/// # use syan::symbol::Token;
/// #[derive(Parse, Unparse)]
/// struct Assign<S> {
///     name: Token![S => x],
///     eq: Token![S => =],
///     value: Integer,
/// }
///
/// let a: Assign<_> = Parse::parse("x=1").unwrap();
/// let mut sink = TextSink::new(String::new());
/// a.unparse(&mut sink).unwrap();
/// assert_eq!(sink.finish().unwrap(), "x = 1");
/// ```
///
/// [`Text`] wraps this for `Display`.
pub struct TextSink<W> {
    out: W,
    gap: Gap,
    started: bool,
}

impl<W: fmt::Write> TextSink<W> {
    /// A sink that writes into `out`: a `String`, or the `Formatter` of a `Display` impl.
    pub fn new(out: W) -> Self {
        Self {
            out,
            gap: Gap::None,
            started: false,
        }
    }

    /// Write a separator that is still owed and hand the writer back.
    ///
    /// Only `#[alone]` leaves one owing: an `#[alone]` field that printed nothing, last in the tree,
    /// still needs its separator for the text to parse back. Everything else asked for at the end
    /// is dropped, so the output has no trailing space.
    pub fn finish(mut self) -> Result<W, fmt::Error> {
        if self.gap == Gap::Alone {
            self.out.write_char(' ')?;
        }
        Ok(self.out)
    }
}

impl<W: fmt::Write> Emitter<WithSpan<char, Span>> for TextSink<W> {
    type Error = fmt::Error;

    fn write_one(&mut self, atom: WithSpan<char, Span>) -> Result<(), Self::Error> {
        let space = match self.gap {
            Gap::Alone => true,
            Gap::Sep => self.started,
            Gap::None | Gap::Joint => false,
        };
        self.gap = Gap::None;
        self.started = true;
        if space {
            self.out.write_char(' ')?;
        }
        self.out.write_char(atom.slot)
    }

    fn write_sep(&mut self) -> Result<(), Self::Error> {
        self.gap = self.gap.max(Gap::Sep);
        Ok(())
    }

    fn write_joint(&mut self) -> Result<(), Self::Error> {
        self.gap = self.gap.max(Gap::Joint);
        Ok(())
    }

    fn write_alone(&mut self) -> Result<(), Self::Error> {
        self.gap = Gap::Alone;
        Ok(())
    }
}

/// Displays a tree over the text source as text, through its [`Unparse`] impl and a [`TextSink`].
///
/// This is the short way to give a node `Display` (and so `to_string`) without writing one by hand:
///
/// ```
/// # use core::fmt;
/// # use syan::literal::Integer;
/// # use syan::parse::{Parse, Unparse};
/// # use syan::source::string::{Span, Text};
/// # use syan::span::WithSpan;
/// # use syan::symbol::Token;
/// #[derive(Parse, Unparse)]
/// struct Reg<S> {
///     r: Token![S => r],
///     #[joint]
///     index: Integer,
/// }
///
/// impl<S> fmt::Display for Reg<S>
/// where
///     Self: Unparse<WithSpan<char, Span>>,
/// {
///     fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
///         Text(self).fmt(f)
///     }
/// }
///
/// let r: Reg<Span> = Parse::parse("r0").unwrap();
/// assert_eq!(r.to_string(), "r0");
/// assert_eq!(format!("[{}]", Text(&r)), "[r0]");
/// ```
pub struct Text<'a, T: ?Sized>(pub &'a T);

impl<T: ?Sized + Unparse<WithSpan<char, Span>>> fmt::Display for Text<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut sink = TextSink::new(f);
        self.0.unparse(&mut sink)?;
        sink.finish().map(drop)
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
                        Some(WithSpan { slot: ch, .. }) if ch == crate::symbol::chars::$name::CHAR => {
                            Ok(Default::default())
                        }
                        Some(atom) => {
                            let span = atom.span.clone();
                            stream.push(atom);
                            Err(ParseError::expected(span, crate::symbol::chars::$name::QUOTED))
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
