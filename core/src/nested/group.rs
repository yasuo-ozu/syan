use crate::error::ParseError;
use crate::nested::Joint;
use crate::parse::parse_stream::ParseStream;
use crate::parse::{Parse, Unparse};
use crate::span::{Span, Spanned, WithSpan};
use crate::symbol::chars as punct;
use crate::symbol::Symbol;
/// Parses `T` between an opening and a closing delimiter. Reach for the [`GroupParen`],
/// [`GroupBrace`], [`GroupBracket`] and [`GroupAngle`] aliases rather than naming `O` and `C` by
/// hand.
///
/// The atom decides the shape, both ways. On a text source the delimiters are atoms of their own,
/// read and written around the content. On a token source a group in `()`, `{}` or `[]` is one
/// `TokenTree::Group`, with its own impls for each delimiter; `<` and `>` are two `Punct` tokens
/// there, read and written around the content as on text. Inside a `#[recurse]` cycle, mark a
/// field of this type `#[propagate(group)]`: the derives then bound the group on their own hidden
/// group traits instead of on `Parse`, `Unparse` or `Spanned`, bound the content on its own, and
/// go through [`Grouped`] to put a parsed content back between the delimiters.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Group<T, O, C> {
    pub open: O,
    pub slot: T,
    pub close: C,
}

impl<T, O, C> Spanned for Group<T, O, C>
where
    O: Spanned,
    C: Spanned<Span = O::Span>,
{
    type Span = O::Span;

    fn span(&self) -> Self::Span {
        crate::span::Span::migrate(self.open.span(), self.close.span())
    }
}

impl<Atom, Sp, T, O, C> Parse<Atom, Sp> for Group<T, O, C>
where
    Sp: Span,
    O: Parse<Atom, Sp>,
    T: Parse<Atom, Sp>,
    C: Parse<Atom, Sp>,
{
    type Error = ParseError<Sp>;

    fn parse_stream<S: ParseStream<Atom = Atom, Span = Sp>>(
        stream: &mut S,
    ) -> Result<Self, Self::Error> {
        let open = O::parse_stream(&mut *stream).map_err(Into::into)?;
        stream.skip_sep();
        let slot = T::parse_stream(&mut *stream).map_err(Into::into)?;
        stream.skip_sep();
        let close = C::parse_stream(&mut *stream).map_err(Into::into)?;
        Ok(Group { open, slot, close })
    }
}

impl<Atom, T, O, C> Unparse<Atom> for Group<T, O, C>
where
    T: Unparse<Atom>,
    O: Unparse<Atom>,
    C: Unparse<Atom>,
{
    fn unparse<E: crate::parse::unparse::Emitter<Atom>>(
        &self,
        sink: &mut E,
    ) -> Result<(), E::Error> {
        self.open.unparse(sink)?;
        self.slot.unparse(sink)?;
        self.close.unparse(sink)
    }
}

/// A delimited group: an opening delimiter, the content (the *slot*) and a closing delimiter.
///
/// [`Group`] implements it, and so can a group type of your own. The derives write a `Grouped`
/// type when its delimiters are `Unparse`, and give it a span when they are `Spanned`, but they
/// parse only a [`Group`]: this trait cannot build a group. On the token source, a group in `()`,
/// `{}` or `[]` has to be a [`GroupParen`], [`GroupBrace`] or [`GroupBracket`].
pub trait Grouped: Sized {
    /// The opening delimiter.
    type Open;
    /// The closing delimiter.
    type Close;
    /// What the group holds between its delimiters.
    type Slot;
    /// The same delimiters holding a `T` instead.
    type With<T>: Grouped<Open = Self::Open, Close = Self::Close, Slot = T>;

    /// The opening delimiter.
    fn open(&self) -> &Self::Open;

    /// The closing delimiter.
    fn close(&self) -> &Self::Close;

    /// What the group holds.
    fn slot(&self) -> &Self::Slot;

    /// Put `slot` between the delimiters, and give back what was there before.
    fn replace_slot<T>(self, slot: T) -> (Self::Slot, Self::With<T>);
}

impl<T, O, C> Grouped for Group<T, O, C> {
    type Open = O;
    type Close = C;
    type Slot = T;
    type With<U> = Group<U, O, C>;

    fn open(&self) -> &O {
        &self.open
    }

    fn close(&self) -> &C {
        &self.close
    }

    fn slot(&self) -> &T {
        &self.slot
    }

    fn replace_slot<U>(self, slot: U) -> (T, Group<U, O, C>) {
        let Group {
            open,
            slot: old,
            close,
        } = self;
        (old, Group { open, slot, close })
    }
}

// The traits the derives use for a group. Their one public path, `syan::_imp::group`, is hidden.
// The token source adds per-delimiter impls for `GroupParen`, `GroupBrace` and `GroupBracket` in
// `crate::source::proc_macro2`; they do not overlap with these, because no `punct::*` delimiter is
// `Parse` or `Unparse` for `TokenTree`. `GroupedParse` and `GroupedUnparse` are not subtraits of
// `Grouped`, so a derived impl has no `Field: Grouped` bound, and `replace_slot` can give back the
// field's own type.
pub(crate) mod derive_traits {
    use super::*;

    /// An empty group that `#[derive(Parse)]` parses around any content, for a `#[group(..)]`
    /// holder and a `#[propagate(group)]` field. Implemented for an empty [`Group`].
    ///
    /// The content is a generic of the method, so a bound on this trait never names it, and a
    /// `#[recurse]` cycle can pass through a group. Do not lift `T` to the trait.
    pub trait GroupedParse<Atom, Sp: Span>: Sized {
        /// Parse the delimiters of this group around a `T`, and give back the `T` and the group.
        fn parse_holder<T, S>(stream: &mut S) -> Result<(T, Self), ParseError<Sp>>
        where
            T: Parse<Atom, Sp>,
            S: ParseStream<Atom = Atom, Span = Sp>;
    }

    impl<Atom, Sp, O, C> GroupedParse<Atom, Sp> for Group<(), O, C>
    where
        Sp: Span,
        O: Parse<Atom, Sp>,
        C: Parse<Atom, Sp>,
    {
        fn parse_holder<T, S>(stream: &mut S) -> Result<(T, Self), ParseError<Sp>>
        where
            T: Parse<Atom, Sp>,
            S: ParseStream<Atom = Atom, Span = Sp>,
        {
            <Group<T, O, C> as Parse<Atom, Sp>>::parse_stream(stream)
                .map(|group| group.replace_slot(()))
        }
    }

    /// A group that `#[derive(Unparse)]` writes around any content, for a `#[group(..)]` holder
    /// and a `#[propagate(group)]` field. Only the delimiters are used, and nothing is cloned.
    ///
    /// The content is a generic of the method, as for [`GroupedParse`]. Do not lift `T` to the
    /// trait.
    pub trait GroupedUnparse<Atom> {
        /// Write the delimiters of this group around `slot`.
        fn unparse_with<T, E>(&self, slot: &T, sink: &mut E) -> Result<(), E::Error>
        where
            T: Unparse<Atom>,
            E: crate::parse::unparse::Emitter<Atom>;
    }

    impl<Atom, G> GroupedUnparse<Atom> for G
    where
        G: Grouped,
        G::Open: Unparse<Atom>,
        G::Close: Unparse<Atom>,
    {
        fn unparse_with<T, E>(&self, slot: &T, sink: &mut E) -> Result<(), E::Error>
        where
            T: Unparse<Atom>,
            E: crate::parse::unparse::Emitter<Atom>,
        {
            Group {
                open: self.open(),
                slot,
                close: self.close(),
            }
            .unparse(sink)
        }
    }

    /// The span of a group's delimiters, whatever it holds: what `#[derive(Spanned)]` uses for a
    /// `#[propagate(group)]` field.
    pub trait GroupedSpanned: Grouped {
        /// The type of the span.
        type Span: crate::span::Span;

        /// The span of the group.
        fn group_span(&self) -> Self::Span;
    }

    impl<G> GroupedSpanned for G
    where
        G: Grouped,
        G::Open: Spanned,
        G::Close: Spanned<Span = <G::Open as Spanned>::Span>,
    {
        type Span = <G::Open as Spanned>::Span;

        fn group_span(&self) -> Self::Span {
            crate::span::Span::migrate(Grouped::open(self).span(), Grouped::close(self).span())
        }
    }
}

/// A `T` in parentheses: `( T )`.
pub type GroupParen<T, S> = Group<T, WithSpan<punct::OpenParen, S>, WithSpan<punct::CloseParen, S>>;
/// A `T` in braces: `{ T }`.
pub type GroupBrace<T, S> = Group<T, WithSpan<punct::OpenBrace, S>, WithSpan<punct::CloseBrace, S>>;
/// A `T` in square brackets: `[ T ]`.
pub type GroupBracket<T, S> =
    Group<T, WithSpan<punct::OpenBracket, S>, WithSpan<punct::CloseBracket, S>>;
/// A `T` in angle brackets: `< T >`.
///
/// Unlike the other three, `<` and `>` are ordinary punctuation on both sources. On a text source
/// they are characters, as `(` is. On a token source they are two `Punct` tokens, not one group
/// token, so two closers written together, as in `<1 <2>>`, are still two `>`. They are also
/// comparison and shift operators, so whether a `<` opens a group is up to the grammar: this type
/// reads any `<` as an opener.
///
/// The delimiters are `Token![S => <]` and `Token![S => >]`. They are
/// [`Symbol`](enum@crate::symbol::Symbol)s, not bare [`chars`](crate::symbol::chars) types as in
/// the other three, because a token source reads a `Punct` as a `Symbol`.
pub type GroupAngle<T, S> =
    Group<T, WithSpan<Symbol<Joint<(punct::Lt,)>>, S>, WithSpan<Symbol<Joint<(punct::Gt,)>>, S>>;

impl<T, O, C> std::fmt::Display for Group<T, O, C>
where
    T: std::fmt::Display,
    O: std::fmt::Display,
    C: std::fmt::Display,
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.open.fmt(f)?;
        self.slot.fmt(f)?;
        self.close.fmt(f)
    }
}

impl<T, O, C> std::ops::Deref for Group<T, O, C> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.slot
    }
}
