pub use syan_macro::Parse;

// The trait itself is defined (and announced for `#[decycle] use`) in `crate::decycle_traits` — see
// that module's docs: its trampoline would otherwise collide with the derive re-export just above.
pub use crate::decycle_traits::Parse;

impl<Atom, S: crate::span::Span, Item> Parse<Atom, S> for Box<Item>
where
    Item: Parse<Atom, S>,
{
    type Error = Item::Error;
    fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = Atom, Span = S>>(
        stream: &mut __S,
    ) -> Result<Self, Self::Error> {
        Ok(Box::new(Item::parse_stream(&mut *stream)?))
    }
}

impl<Atom: Clone, S: crate::span::Span, Item> Parse<Atom, S> for Option<Item>
where
    Item: Parse<Atom, S>,
{
    type Error = core::convert::Infallible;
    fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = Atom, Span = S>>(
        stream: &mut __S,
    ) -> Result<Self, Self::Error> {
        Ok(stream.dup(|stream| Item::parse_stream(&mut *stream)).ok())
    }
}

impl<const N: usize, Atom, S: crate::span::Span, T> Parse<Atom, S> for [T; N]
where
    T: Parse<Atom, S>,
{
    type Error = T::Error;
    fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = Atom, Span = S>>(
        stream: &mut __S,
    ) -> Result<Self, Self::Error> {
        let mut v = Vec::new();
        for _ in 0..N {
            v.push(T::parse_stream(&mut *stream)?);
        }
        Ok(v.try_into().unwrap_or_else(|_| panic!()))
    }
}

impl<Atom, S: crate::span::Span, T, E> Parse<Atom, S> for Result<T, E>
where
    T: Parse<Atom, S, Error = E>,
{
    type Error = core::convert::Infallible;
    fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = Atom, Span = S>>(
        stream: &mut __S,
    ) -> Result<Self, Self::Error> {
        Ok(T::parse_stream(&mut *stream))
    }
}

impl<Atom, S: crate::span::Span, T> Parse<Atom, S> for core::marker::PhantomData<T> {
    type Error = core::convert::Infallible;
    fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = Atom, Span = S>>(
        _stream: &mut __S,
    ) -> Result<Self, Self::Error> {
        Ok(Default::default())
    }
}

impl<Atom, S: crate::span::Span> Parse<Atom, S> for core::convert::Infallible {
    type Error = crate::error::ParseError<S>;
    fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = Atom, Span = S>>(
        _stream: &mut __S,
    ) -> Result<Self, Self::Error> {
        panic!()
    }
}
