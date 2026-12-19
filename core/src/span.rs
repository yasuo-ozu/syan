//! Source positions: the [`Span`] trait, the [`Spanned`] trait for values that carry one, and
//! [`WithSpan`] for attaching one to a value that has none of its own.

use crate::parse::{Parse, Unparse};
use newer_type::{implement, traits};
pub use syan_macro::Spanned;

/// A source position that can grow to cover more input.
///
/// Implement it for your source's position type; `()` and `Option<S>` already implement it, so use
/// `()` when you want no span tracking at all.
pub trait Span: Clone + core::fmt::Debug + Default {
    /// Widens `self` to also cover `other`.
    fn migrate(self, other: Self) -> Self;
}

impl Span for () {
    fn migrate(self, _: Self) -> Self {}
}

impl<S> Span for Option<S>
where
    S: Span,
{
    fn migrate(self, other: Self) -> Self {
        match (self, other) {
            (None, rhs) => rhs,
            (Some(lhs), None) => Some(lhs),
            (Some(lhs), Some(rhs)) => Some(lhs.migrate(rhs)),
        }
    }
}

// Defined (and announced for `#[decycle] use`) in `crate::decycle_traits` — see that module's docs.
pub use crate::decycle_traits::Spanned;

impl<T: Spanned> Spanned for &'_ T {
    type Span = T::Span;

    fn span(&self) -> Self::Span {
        T::span(self)
    }
}

impl<T: Spanned> Spanned for &'_ mut T {
    type Span = T::Span;

    fn span(&self) -> Self::Span {
        T::span(self)
    }
}

/// A value paired with the span of the input it was parsed from.
///
/// Wrap a field in this when the value's own type carries no position — parsing a
/// `WithSpan<T, S>` parses a `T` and records the span of the stream where the `T` starts.
#[derive(Default, Clone, Debug)]
#[implement]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WithSpan<T, S> {
    #[implement(
        traits::PartialEq,
        traits::Eq,
        traits::Hash,
        traits::PartialOrd,
        traits::Ord,
        traits::Display
    )]
    pub slot: T,
    pub span: S,
}

impl<T, S: Span> Spanned for WithSpan<T, S> {
    type Span = S;

    fn span(&self) -> Self::Span {
        self.span.clone()
    }
}

impl<T, S, Atom> Unparse<Atom> for WithSpan<T, S>
where
    T: Unparse<Atom>,
{
    fn unparse<SS: crate::parse::unparse::Emitter<Atom>>(
        &self,
        sink: &mut SS,
    ) -> Result<(), SS::Error> {
        self.slot.unparse(sink)
    }
}

impl<Atom, S: Span, T> Parse<Atom, S> for WithSpan<T, S>
where
    T: Parse<Atom, S>,
{
    type Error = T::Error;
    fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = Atom, Span = S>>(
        stream: &mut __S,
    ) -> Result<Self, Self::Error> {
        // Where `T` starts: past any separator, skipped in a transaction that is always rolled
        // back, so `T` still sees the stream exactly as it was handed over.
        let span = match stream.dup(|stream| {
            stream.skip_sep();
            Err::<core::convert::Infallible, S>(stream.span())
        }) {
            Ok(never) => match never {},
            Err(span) => span,
        };
        let slot = T::parse_stream(&mut *stream)?;
        Ok(WithSpan { slot, span })
    }
}

impl<T> Spanned for Option<T>
where
    T: Spanned,
{
    type Span = T::Span;

    fn span(&self) -> Self::Span {
        self.as_ref().map(|item| item.span()).unwrap_or_default()
    }
}

impl<T, E> Spanned for Result<T, E>
where
    T: Spanned,
{
    type Span = T::Span;

    fn span(&self) -> Self::Span {
        self.as_ref()
            .ok()
            .map(|item| item.span())
            .unwrap_or_default()
    }
}

impl<T> Spanned for [T]
where
    T: Spanned,
{
    type Span = T::Span;

    fn span(&self) -> Self::Span {
        self.iter()
            .fold(T::Span::default(), |acc, item| acc.migrate(item.span()))
    }
}

impl<T, const N: usize> Spanned for [T; N]
where
    T: Spanned,
{
    type Span = T::Span;

    fn span(&self) -> Self::Span {
        self.iter()
            .fold(T::Span::default(), |acc, item| acc.migrate(item.span()))
    }
}

macro_rules! impl_for_tup {
    (@impl $($a:ident $A:ident)*) => {
        impl<S: Span$(,$A)*> Spanned for ($($A,)*)
        where
            $($A: Spanned<Span = S>,)*
        {
            type Span = S;

            fn span(&self) -> Self::Span {
                let ($($a,)*) = self;
                let span = S::default();
                $(
                    let span = span.migrate($a.span());
                )*
                span
            }
        }
    };
    () => {};
    ($a:ident $A:ident $($t:tt)*) => {
        impl_for_tup!(@impl $a $A $($t)*);
        impl_for_tup!($($t)*);
    };
}
impl_for_tup!(a0 A0 a1 A1 a2 A2 a3 A3 a4 A4 a5 A5 a6 A6 a7 A7 a8 A8 a9 A9 a10 A10 a11 A11 a12 A12 a13 A13);

impl<T: Spanned> Spanned for Box<T> {
    type Span = T::Span;

    fn span(&self) -> Self::Span {
        self.as_ref().span()
    }
}

impl Spanned for core::convert::Infallible {
    type Span = ();

    fn span(&self) -> Self::Span {
        match *self {}
    }
}

impl<T> Spanned for core::marker::PhantomData<T> {
    type Span = ();

    fn span(&self) -> Self::Span {}
}
