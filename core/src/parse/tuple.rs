use super::Parse;
use crate::error::ParseError;
use crate::parse::unparse::{Emitter, Unparse};
use crate::span::Span;

// A tuple of two or more parses its elements in order and fails with the universal error, each
// element's own error lifted by the `Into` that `Parse::Error` already guarantees. It used to fold
// the element errors with `UnionWith`, right to left, which needs every element's error but the
// last to be a known type on the left of a union. Inside a `#[recurse]` cycle a non-member
// element's error is a where-clause projection — rigid, known only by its bounds — so whichever
// end of `(Item, Comma)` or `(Comma, Item)` it sat at, some union had it on the left and no impl
// applied. Lifting each error into `ParseError` needs nothing but the bound every `Parse::Error`
// carries, so any element order works, and so does an element with an error type of its own.
//
// `()` stays `Infallible` and `(T,)` keeps `T`'s error: neither has two failure sources to merge.
#[doc(hidden)]
macro_rules! __syan_tuple_impl_one {
    (($($A:ident),+), ($($a:ident),+)) => {
        impl<
            $($A,)+
            __SyanMacroAtom, __SyanMacroSpan: Span,
        > crate::parse::parse::Parse<__SyanMacroAtom, __SyanMacroSpan> for ( $($A),+ )
        where
            $( $A: crate::parse::parse::Parse<__SyanMacroAtom, __SyanMacroSpan>, )+
        {
            type Error = ParseError<__SyanMacroSpan>;
            fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = __SyanMacroAtom, Span = __SyanMacroSpan>>(__syan_stream: &mut __S) -> ::core::result::Result<Self, Self::Error> {
                $(
                    let $a = ::core::result::Result::map_err(
                        <$A as crate::parse::parse::Parse<__SyanMacroAtom, __SyanMacroSpan>>::parse_stream(&mut *__syan_stream),
                        ::core::convert::Into::into,
                    )?;
                )+
                ::core::result::Result::Ok( ( $($a),+ ) )
            }
        }
        impl<
            $($A,)+
            __SyanMacroAtom,
        > crate::parse::unparse::Unparse<__SyanMacroAtom> for ( $($A),+ )
        where
            $( $A: crate::parse::unparse::Unparse<__SyanMacroAtom>, )+
        {
            fn unparse<__SyanMacroS: crate::parse::unparse::Emitter<__SyanMacroAtom>>(&self, sink: &mut __SyanMacroS) -> ::core::result::Result<(), __SyanMacroS::Error> {
                let ($($a),+) = self;
                $(
                    $A::unparse($a, sink)?;
                )*
                Ok(())
            }
        }
    };
}
macro_rules! impl_for_tup {
    ([$a:ident] [$A:ident]) => {};
    ([$a:ident $($as:ident)+] [$A:ident $($As:ident)+]) => {
        impl_for_tup!([$($as)+] [$($As)+]);
        __syan_tuple_impl_one! { ($A $(, $As)+), ($a $(, $as)+) }
    };
}
impl_for_tup!(
    [a0 a1 a2 a3 a4 a5 a6 a7 a8 a9 a10 a11 a12 a13]
    [A0 A1 A2 A3 A4 A5 A6 A7 A8 A9 A10 A11 A12 A13]
);

impl<Atom, S: Span> Parse<Atom, S> for () {
    type Error = core::convert::Infallible;
    fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = Atom, Span = S>>(
        _: &mut __S,
    ) -> Result<Self, Self::Error> {
        Ok(())
    }
}

impl<Atom> Unparse<Atom> for () {
    fn unparse<S: Emitter<Atom>>(&self, _sink: &mut S) -> Result<(), S::Error> {
        Ok(())
    }
}

impl<T, Atom, S: Span> Parse<Atom, S> for (T,)
where
    T: Parse<Atom, S>,
{
    type Error = T::Error;
    fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = Atom, Span = S>>(
        stream: &mut __S,
    ) -> Result<Self, Self::Error> {
        Ok((T::parse_stream(&mut *stream)?,))
    }
}

impl<T, Atom> Unparse<Atom> for (T,)
where
    T: Unparse<Atom>,
{
    fn unparse<S: Emitter<Atom>>(&self, sink: &mut S) -> Result<(), S::Error> {
        self.0.unparse(sink)
    }
}
