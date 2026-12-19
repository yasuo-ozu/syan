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

/// What the tree has asked for since the last atom was written. `Alone` beats `Joint`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Gap {
    /// Nothing asked: the sink chooses.
    None,
    /// [`Emitter::write_joint`]: no space.
    Joint,
    /// [`Emitter::write_alone`]: one space, even if `Joint` was asked.
    Alone,
}

/// Whether `c` is a word character: a letter, a digit or `_`.
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// An [`Emitter`] that prints a tree over the text source back to text, each `char` atom as itself.
///
/// It writes one space between two atoms only when both are word characters (letters, digits, `_`).
/// `write_joint` removes that space and `write_alone` forces it, even at the start or, through
/// [`finish`](Self::finish), at the end. So `a , b` prints as `a,b`, and the parser accepts it.
///
/// The leaves write the characters. `Token!`, the [`chars`](crate::symbol::chars) types and
/// `syan-literal`'s `Integer` have no `Unparse` over text atoms, so each leaf of a text grammar
/// prints itself, as `Reg` does here. A leaf calls `write_joint` between its own characters, so
/// that `r0` stays one word. The nodes above the leaves derive `Unparse`:
///
/// ```
/// # use syan_literal::Integer;
/// # use syan::parse::unparse::Emitter;
/// # use syan::parse::{Parse, Unparse};
/// # use syan::source::string::TextSink;
/// # use syan::span::{Span, WithSpan};
/// # use syan::symbol::Token;
/// /// A register: `r0`, `r1`, ….
/// #[derive(Parse)]
/// struct Reg<S> {
///     r: Token![S => r],
///     #[joint]
///     index: Integer,
/// }
///
/// impl<S, Sp: Span> Unparse<WithSpan<char, Sp>> for Reg<S> {
///     fn unparse<E: Emitter<WithSpan<char, Sp>>>(&self, sink: &mut E) -> Result<(), E::Error> {
///         for (n, slot) in format!("r{}", self.index).chars().enumerate() {
///             if n > 0 {
///                 sink.write_joint()?;
///             }
///             sink.write_one(WithSpan { slot, span: Sp::default() })?;
///         }
///         Ok(())
///     }
/// }
///
/// #[derive(Parse, Unparse)]
/// struct Operands<S> {
///     dst: Reg<S>,
///     src: Reg<S>,
/// }
///
/// let ops: Operands<_> = Parse::parse("r0 \t r1").unwrap();
/// let mut sink = TextSink::new(String::new());
/// ops.unparse(&mut sink).unwrap();
/// assert_eq!(sink.finish().unwrap(), "r0 r1");
/// ```
///
/// [`Text`] wraps this for `Display`.
pub struct TextSink<W> {
    out: W,
    gap: Gap,
    /// The last character written, if any.
    last: Option<char>,
}

impl<W: fmt::Write> TextSink<W> {
    /// A sink that writes into `out`: a `String`, or the `Formatter` of a `Display` impl.
    pub fn new(out: W) -> Self {
        Self {
            out,
            gap: Gap::None,
            last: None,
        }
    }

    /// Write a separator that is still owed and hand the writer back. Only an `#[alone]` field
    /// that printed nothing at the very end leaves one owing.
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
            Gap::Joint => false,
            Gap::None => self.last.is_some_and(is_word) && is_word(atom.slot),
        };
        self.gap = Gap::None;
        self.last = Some(atom.slot);
        if space {
            self.out.write_char(' ')?;
        }
        self.out.write_char(atom.slot)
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
/// # use syan_literal::Integer;
/// # use syan::parse::unparse::Emitter;
/// # use syan::parse::{Parse, Unparse};
/// # use syan::source::string::{Span, Text};
/// # use syan::span::WithSpan;
/// # use syan::symbol::Token;
/// # #[derive(Parse)]
/// # struct Reg<S> {
/// #     r: Token![S => r],
/// #     #[joint]
/// #     index: Integer,
/// # }
/// # impl<S, Sp: syan::span::Span> Unparse<WithSpan<char, Sp>> for Reg<S> {
/// #     fn unparse<E: Emitter<WithSpan<char, Sp>>>(&self, sink: &mut E) -> Result<(), E::Error> {
/// #         for (n, slot) in format!("r{}", self.index).chars().enumerate() {
/// #             if n > 0 {
/// #                 sink.write_joint()?;
/// #             }
/// #             sink.write_one(WithSpan { slot, span: Sp::default() })?;
/// #         }
/// #         Ok(())
/// #     }
/// # }
/// // `Reg` is the leaf from `TextSink`'s example, which prints itself.
/// #[derive(Parse, Unparse)]
/// struct Operands<S> {
///     dst: Reg<S>,
///     src: Reg<S>,
/// }
///
/// impl<S> fmt::Display for Operands<S>
/// where
///     Self: Unparse<WithSpan<char, Span>>,
/// {
///     fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
///         Text(self).fmt(f)
///     }
/// }
///
/// let ops: Operands<Span> = Parse::parse("r0\tr1").unwrap();
/// assert_eq!(ops.to_string(), "r0 r1");
/// assert_eq!(format!("[{}]", Text(&ops)), "[r0 r1]");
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
