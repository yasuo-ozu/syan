//! Parsing from a [`proc_macro2::TokenStream`], one [`proc_macro2::TokenTree`] per atom.
//!
//! Reach for this when writing a procedural macro: spans are proc-macro2's own, so diagnostics
//! point back at the caller's source.

use crate::_imp::group::{GroupedParse, GroupedUnparse};
use crate::error::ParseError;
use crate::nested::group::{Group, GroupBrace, GroupBracket, GroupParen};
use crate::parse::{unparse::Emitter, Parse, ParseStream, Tape, Unparse};
use crate::span::WithSpan;
use crate::symbol::chars as punct;
use crate::symbol::Symbol;

/// Wrapper around proc_macro2::Span that implements syan's Span trait
#[derive(Clone, Debug, Default)]
pub struct Span(Option<(proc_macro2::Span, proc_macro2::Span)>);

/// A `proc_macro2::Span` is an opaque handle into the compiler's source map, so it cannot survive
/// the process. The span is written as unit and read back as [`Span::default`] -- an AST round-trips
/// structurally, but its token-source positions do not. Text and byte sources keep real positions.
#[cfg(feature = "serde")]
impl serde::Serialize for Span {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_unit()
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Span {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        <() as serde::Deserialize>::deserialize(deserializer)?;
        Ok(Span(None))
    }
}

impl crate::span::Span for Span {
    fn migrate(self, other: Self) -> Self {
        match (self.0, other.0) {
            (None, other) => Span(other),
            (span @ Some(_), None) => Span(span),
            (Some((lhs_start, lhs_end)), Some((rhs_start, rhs_end))) => {
                let joined_start = lhs_start.join(rhs_start).unwrap_or(lhs_start);
                let joined_end = lhs_end.join(rhs_end).unwrap_or(rhs_end);
                Span(Some((joined_start, joined_end)))
            }
        }
    }

    // `cmp_pos` stays `None`: a `proc_macro2::Span` cannot be ordered, so no alternative is dropped.

    /// The start span's own `Debug` form, or nothing for a default span.
    fn fmt_pos(&self, f: &mut dyn core::fmt::Write) -> core::fmt::Result {
        match &self.0 {
            Some((start, _)) => write!(f, "{start:?}"),
            None => Ok(()),
        }
    }
}

impl From<proc_macro2::Span> for Span {
    fn from(span: proc_macro2::Span) -> Self {
        Span(Some((span, span)))
    }
}

impl From<Span> for Option<proc_macro2::Span> {
    fn from(span: Span) -> Self {
        span.0.map(|(start, _end)| start)
    }
}

/// Wrapper around proc_macro2::TokenStream that implements syan's ParseStream trait
pub struct Stream {
    tape: Tape<proc_macro2::token_stream::IntoIter>,
    /// Spacing of the last atom served — read by `skip_sep`, so it is *derived* state that must be
    /// restored alongside the tape, via the parallel `joint_saves` stack.
    is_joint: bool,
    joint_saves: Vec<bool>,
}

impl Stream {
    /// Starts a stream at the first token of `tokens`.
    pub fn new(tokens: proc_macro2::TokenStream) -> Self {
        Self {
            tape: Tape::new(tokens.into_iter()),
            is_joint: false,
            joint_saves: Vec::new(),
        }
    }
}

impl ParseStream for Stream {
    type Atom = proc_macro2::TokenTree;
    type Error = core::convert::Infallible;

    fn next(&mut self) -> Option<Self::Atom> {
        let token = self.tape.next()?;
        self.is_joint = match token {
            proc_macro2::TokenTree::Punct(ref punct) => {
                punct.spacing() == proc_macro2::Spacing::Joint
            }
            _ => false,
        };
        Some(token)
    }

    fn peek(&mut self) -> Option<&Self::Atom> {
        self.tape.peek()
    }

    fn push(&mut self, atom: Self::Atom) {
        self.tape.push(atom)
    }

    fn checkpoint_raw(&mut self) -> u64 {
        self.joint_saves.push(self.is_joint);
        self.tape.checkpoint()
    }

    fn rollback_raw(&mut self, raw: u64) {
        self.tape.rollback(raw);
        if let Some(&saved) = self.joint_saves.get(raw as usize) {
            self.is_joint = saved;
        }
        self.joint_saves.truncate(raw as usize);
    }

    fn commit_raw(&mut self, raw: u64) {
        self.tape.commit(raw);
        self.joint_saves.truncate(raw as usize);
    }

    fn get_error(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn skip_sep(&mut self) -> bool {
        !self.is_joint
    }
}

impl From<proc_macro2::TokenStream> for Stream {
    fn from(tokens: proc_macro2::TokenStream) -> Self {
        Stream::new(tokens)
    }
}

impl crate::parse::into_parse_stream::IntoParseStream for proc_macro2::TokenStream {
    type Atom = proc_macro2::TokenTree;
    type Output = Stream;

    fn into_parse_stream(self) -> Self::Output {
        Stream::new(self)
    }
}

impl crate::span::Spanned for proc_macro2::TokenTree {
    type Span = Span;
    fn span(&self) -> Self::Span {
        let span = self.span();
        Span(Some((span, span)))
    }
}

impl crate::parse::unparse::Emitter<proc_macro2::TokenTree> for proc_macro2::TokenStream {
    type Error = core::convert::Infallible;
    fn write_one(&mut self, atom: proc_macro2::TokenTree) -> Result<(), Self::Error> {
        self.extend(std::iter::once(atom));
        Ok(())
    }

    // `#[alone]` re-spaces the trailing punct as Alone, which is what the parser checks there. This
    // rebuilds the stream, so it is kept to the fields that ask for it.
    fn write_alone(&mut self) -> Result<(), Self::Error> {
        let tokens: Vec<proc_macro2::TokenTree> = std::mem::take(self).into_iter().collect();

        if let Some((last_token, rest)) = tokens.split_last() {
            self.extend(rest.iter().cloned());

            match last_token {
                proc_macro2::TokenTree::Punct(punct) => {
                    let mut new_punct =
                        proc_macro2::Punct::new(punct.as_char(), proc_macro2::Spacing::Alone);
                    new_punct.set_span(punct.span());
                    self.extend(std::iter::once(proc_macro2::TokenTree::Punct(new_punct)));
                }
                other => {
                    self.extend(std::iter::once(other.clone()));
                }
            }
        }

        Ok(())
    }
}

impl<T: Default + core::fmt::Display> Parse<proc_macro2::TokenTree> for Symbol<T> {
    type Error = ParseError<Span>;

    fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = proc_macro2::TokenTree>>(
        stream: &mut __S,
    ) -> Result<Self, Self::Error> {
        match stream.next() {
            Some(proc_macro2::TokenTree::Ident(ident)) if ident == Self::default().to_string() => {
                Ok(Default::default())
            }
            Some(proc_macro2::TokenTree::Punct(punct))
                if format!("{}", punct.as_char()) == Self::default().to_string() =>
            {
                Ok(Default::default())
            }
            // The same error as the text source's: the whole symbol, named, at the token.
            Some(token) => {
                let __span = crate::span::Spanned::span(&token);
                stream.push(token);
                Err(ParseError::symbol(__span, |f| {
                    core::fmt::Display::fmt(&T::default(), f)
                }))
            }
            None => Err(ParseError::eof(Span::default())),
        }
    }
}

impl<T: Default + core::fmt::Display> Unparse<proc_macro2::TokenTree> for Symbol<T> {
    fn unparse<S: Emitter<proc_macro2::TokenTree>>(&self, sink: &mut S) -> Result<(), S::Error> {
        // A symbol may be a keyword (`let`) OR punctuation (`=`, `::`, `->`), so let proc-macro2's
        // own lexer pick the right token(s) rather than `Ident::new`, which panics on punctuation.
        let text = Self::default().to_string();
        let stream: proc_macro2::TokenStream = text
            .parse()
            .expect("symbol text is not a valid Rust token sequence");
        for tt in stream {
            sink.write_one(tt)?;
        }
        Ok(())
    }
}

macro_rules! impl_for_group {
    ($($t0:ident $(:: $t:ident)*, $delim:path),* $(,)?) => {
        $(
            impl<T: Parse<proc_macro2::TokenTree>> Parse<proc_macro2::TokenTree> for $t0 $(::$t)*<T, Span> {
                type Error = ParseError<Span>;

                fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = proc_macro2::TokenTree>>(
                    stream: &mut __S,
                ) -> Result<Self, Self::Error> {
                    match stream.next() {
                        Some(proc_macro2::TokenTree::Group(group)) if group.delimiter() == $delim => {
                            let mut inner_stream = Stream::new(group.stream());
                            let slot = T::parse_stream(&mut inner_stream).map_err(Into::into)?;
                            Ok(Group {
                                open: WithSpan { span: group.span_open().into(), slot: Default::default() },
                                slot,
                                close: WithSpan { span: group.span_close().into(), slot: Default::default() },
                            })
                        }
                        Some(token) => {
                            let __span = crate::span::Spanned::span(&token);
                            stream.push(token);
                            Err(ParseError::group(__span))
                        }
                        None => Err(ParseError::eof(Span::default())),
                    }
                }
            }

            impl GroupedParse<proc_macro2::TokenTree> for $t0 $(::$t)*<(), Span> {
                fn parse_holder<T, __S>(stream: &mut __S) -> Result<(T, Self), ParseError<Span>>
                where
                    T: Parse<proc_macro2::TokenTree>,
                    __S: crate::parse::parse_stream::ParseStream<Atom = proc_macro2::TokenTree>,
                {
                    <$t0 $(::$t)*<T, Span> as Parse<proc_macro2::TokenTree>>::parse_stream(stream)
                        .map(|group| crate::nested::group::Grouped::replace_slot(group, ()))
                }
            }
        )*
    };
}

impl_for_group! {
    GroupParen, proc_macro2::Delimiter::Parenthesis,
    GroupBrace, proc_macro2::Delimiter::Brace,
    GroupBracket, proc_macro2::Delimiter::Bracket,
}

macro_rules! impl_group_unparse_tt {
    ($open:ident, $close:ident, $delim:ident) => {
        impl<T, S> Unparse<proc_macro2::TokenTree>
            for Group<T, WithSpan<punct::$open, S>, WithSpan<punct::$close, S>>
        where
            T: Unparse<proc_macro2::TokenTree>,
        {
            fn unparse<E: crate::parse::unparse::Emitter<proc_macro2::TokenTree>>(
                &self,
                sink: &mut E,
            ) -> Result<(), E::Error> {
                emit_tt_group(&self.slot, proc_macro2::Delimiter::$delim, sink)
            }
        }

        impl<'a, T, S> Unparse<proc_macro2::TokenTree>
            for Group<T, &'a WithSpan<punct::$open, S>, &'a WithSpan<punct::$close, S>>
        where
            T: Unparse<proc_macro2::TokenTree>,
        {
            fn unparse<E: crate::parse::unparse::Emitter<proc_macro2::TokenTree>>(
                &self,
                sink: &mut E,
            ) -> Result<(), E::Error> {
                emit_tt_group(&self.slot, proc_macro2::Delimiter::$delim, sink)
            }
        }

        impl<U, S> GroupedUnparse<proc_macro2::TokenTree>
            for Group<U, WithSpan<punct::$open, S>, WithSpan<punct::$close, S>>
        {
            fn unparse_with<T, E>(&self, slot: &T, sink: &mut E) -> Result<(), E::Error>
            where
                T: Unparse<proc_macro2::TokenTree>,
                E: crate::parse::unparse::Emitter<proc_macro2::TokenTree>,
            {
                Group {
                    open: &self.open,
                    slot,
                    close: &self.close,
                }
                .unparse(sink)
            }
        }
    };
}

/// Emit `slot` into a sub-stream and write it as one delimited `TokenTree::Group`.
fn emit_tt_group<T, E>(
    slot: &T,
    delim: proc_macro2::Delimiter,
    sink: &mut E,
) -> Result<(), E::Error>
where
    T: Unparse<proc_macro2::TokenTree>,
    E: crate::parse::unparse::Emitter<proc_macro2::TokenTree>,
{
    let mut inner = Vec::<proc_macro2::TokenTree>::new();
    // The sub-emitter (`&mut Vec`) is `Infallible`, so this never errors.
    slot.unparse(&mut (&mut inner)).unwrap();
    let stream: proc_macro2::TokenStream = inner.into_iter().collect();
    sink.write_one(proc_macro2::TokenTree::Group(proc_macro2::Group::new(
        delim, stream,
    )))
}
impl_group_unparse_tt!(OpenParen, CloseParen, Parenthesis);
impl_group_unparse_tt!(OpenBrace, CloseBrace, Brace);
impl_group_unparse_tt!(OpenBracket, CloseBracket, Bracket);
