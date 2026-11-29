//! Parsing atoms that something else has already produced, typically the tokens of your own lexer.
//!
//! The other sources each fix an atom type (a `char`, a `u8`, a `TokenTree`) and cut the input up
//! themselves. This one takes the atoms as they come: [`Stream`] wraps any iterator, and its atom
//! type is whatever the iterator yields. A `Vec` of atoms converts directly, so `T::parse(tokens)`
//! works on a lexer's output as it stands. Any other iterator goes through [`Stream::new`].
//!
//! Most of syan's combinators ask the atom to be [`Spanned`](crate::span::Spanned), so a token type
//! is usually wrapped as [`WithSpan<Tok, Sp>`](crate::span::WithSpan) with whatever position the
//! lexer recorded, or implements `Spanned` itself. The atom must also be `Clone`: an open transaction
//! keeps a copy of every atom it could rewind onto.
//!
//! ```
//! use syan::error::ParseError;
//! use syan::parse::{Parse, ParseStream};
//! use syan::source::string::Span;
//! use syan::span::WithSpan;
//!
//! #[derive(Clone, Debug)]
//! enum Tok {
//!     Num(i64),
//!     Plus,
//! }
//! type Atom = WithSpan<Tok, Span>;
//!
//! /// A leaf: one `Num` token.
//! struct Num(i64);
//!
//! impl Parse<Atom> for Num {
//!     type Error = ParseError<Span>;
//!
//!     fn parse_stream<S: ParseStream<Atom = Atom>>(stream: &mut S) -> Result<Self, Self::Error> {
//!         match stream.next() {
//!             Some(WithSpan { slot: Tok::Num(n), .. }) => Ok(Num(n)),
//!             Some(atom) => {
//!                 let span = atom.span.clone();
//!                 stream.push(atom);
//!                 Err(ParseError::expected(span, "a number"))
//!             }
//!             None => Err(ParseError::eof(Span::default())),
//!         }
//!     }
//! }
//!
//! let at = |col| Span { line: 1, col, loc: col - 1 };
//! let tokens: Vec<Atom> = vec![
//!     WithSpan { slot: Tok::Num(1), span: at(1) },
//!     WithSpan { slot: Tok::Num(2), span: at(3) },
//!     WithSpan { slot: Tok::Plus, span: at(5) },
//! ];
//!
//! // `Vec<Num>` stops at the first atom it cannot read, which here is the `Plus`.
//! let nums: Vec<Num> = Parse::parse(tokens).unwrap();
//! assert_eq!(nums.iter().map(|n| n.0).collect::<Vec<_>>(), [1, 2]);
//! ```
//!
//! # A lazy iterator is fine
//!
//! The iterator does not have to be a collection. [`Stream`] is a [`Tape`] around it, so an atom is
//! pulled only when the parser asks for it, and a rollback re-serves the atoms the tape kept rather
//! than pulling them again. The iterator is asked for each atom once, in order, however much the
//! grammar backtracks, so a lexer can run alongside the parse instead of ahead of it.
//!
//! What the iterator must not do is depend on the parser's state. An atom is fixed the moment it is
//! pulled: a `peek` pulls one atom ahead of what has been consumed, and a rollback replays atoms that
//! were cut before the parse turned back. A lexer that consults what the parser has decided so far,
//! as a context-sensitive lexer does, would have those decisions replayed under a context they were
//! not made in.
//!
//! # Separators
//!
//! [`skip_sep`](ParseStream::skip_sep) is how a derived parser learns whether two atoms were apart.
//! A stream built with [`Stream::new`] has no separators: `skip_sep` consumes nothing and reports
//! `false`, every time. That is right for a lexer that has already dropped its whitespace, and for
//! one that keeps whitespace as an atom the grammar reads like any other. It does mean the gap
//! between two atoms cannot be seen, so a `#[joint]` field always succeeds and an `#[alone]` field
//! always fails.
//!
//! A lexer that keeps whitespace or comment tokens and wants them to count as gaps builds the stream
//! with [`Stream::with_separator`] instead, passing a predicate that picks them out. `skip_sep` then
//! consumes the run of atoms the predicate accepts and reports whether there was one. The separator
//! atoms never reach a leaf, and `#[joint]` and `#[alone]` mean what they mean on text.
//!
//! # Why a `Vec` converts and a slice does not
//!
//! `impl IntoParseStream for &[A]` would overlap the byte source's `impl IntoParseStream for &[u8]`,
//! so there is none. Hand a borrowed slice over as `slice.to_vec()`, or as
//! `Stream::new(slice.iter().cloned())`, which clones each atom as it is pulled rather than all of
//! them up front.
//!
//! The `Vec` conversion is the same for every atom type, so a `Vec<u8>` becomes a stream of bare
//! `u8` atoms, not the byte source's spanned ones: bytes reach [`bytes`](super::bytes) only as a
//! `&[u8]`. Mixing the two up is a type mismatch at compile time, not a silent change of source.
//!
//! Nor does every iterator convert. `impl<I: Iterator> IntoParseStream for I` would overlap the
//! blanket impl that lets a [`ParseStream`] stand for itself, because nothing stops one type from
//! being both. So an iterator takes one extra call: hand it to [`Stream::new`] first.

use crate::parse::{IntoParseStream, ParseStream, Tape};
use core::convert::Infallible;

/// A [`ParseStream`] over the atoms an iterator yields. The atom type is `I::Item`.
///
/// See the [module docs](self) for what it is for, how laziness behaves, and what counts as a
/// separator.
pub struct Stream<I: Iterator> {
    tape: Tape<I>,
    /// Picks out the separator atoms. `None` means there are none.
    is_sep: Option<fn(&I::Item) -> bool>,
}

impl<I: Iterator> Stream<I> {
    /// Starts a stream at the first atom of `atoms`, with no separators:
    /// [`skip_sep`](ParseStream::skip_sep) always reports `false`.
    ///
    /// Nothing is pulled from the iterator until the parser asks for an atom.
    pub fn new(atoms: impl IntoIterator<IntoIter = I>) -> Self {
        Self {
            tape: Tape::new(atoms.into_iter()),
            is_sep: None,
        }
    }

    /// Starts a stream at the first atom of `atoms`, treating every atom `is_sep` accepts as a
    /// separator. [`skip_sep`](ParseStream::skip_sep) consumes a run of them and reports whether it
    /// found any, so separator atoms are skipped between fields rather than handed to a leaf.
    ///
    /// `is_sep` is a plain function pointer, so a closure passed here must not capture anything.
    pub fn with_separator(
        atoms: impl IntoIterator<IntoIter = I>,
        is_sep: fn(&I::Item) -> bool,
    ) -> Self {
        Self {
            tape: Tape::new(atoms.into_iter()),
            is_sep: Some(is_sep),
        }
    }
}

impl<I: Iterator> ParseStream for Stream<I>
where
    I::Item: Clone,
{
    type Atom = I::Item;
    type Error = Infallible;

    fn next(&mut self) -> Option<Self::Atom> {
        self.tape.next()
    }

    fn peek(&mut self) -> Option<&Self::Atom> {
        self.tape.peek()
    }

    fn push(&mut self, atom: Self::Atom) {
        self.tape.push(atom)
    }

    fn checkpoint_raw(&mut self) -> u64 {
        self.tape.checkpoint()
    }

    fn rollback_raw(&mut self, raw: u64) {
        self.tape.rollback(raw)
    }

    fn commit_raw(&mut self, raw: u64) {
        self.tape.commit(raw)
    }

    fn get_error(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Consumes a run of the atoms the separator predicate accepts and reports whether there was
    /// any. Without a predicate (a stream from [`Stream::new`]) there is nothing to skip, so this
    /// always reports `false`.
    fn skip_sep(&mut self) -> bool {
        let Some(is_sep) = self.is_sep else {
            return false;
        };
        let mut skipped = false;
        while self.tape.peek().is_some_and(is_sep) {
            self.tape.next();
            skipped = true;
        }
        skipped
    }
}

/// A `Vec` of atoms, such as a lexer's output, parses as it stands: it becomes a [`Stream`] with no
/// separators. Use [`Stream::with_separator`] when some of the atoms are separators.
impl<A: Clone> IntoParseStream for Vec<A> {
    type Atom = A;
    type Output = Stream<std::vec::IntoIter<A>>;

    fn into_parse_stream(self) -> Self::Output {
        Stream::new(self)
    }
}
