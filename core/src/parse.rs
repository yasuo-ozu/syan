pub mod into_parse_stream;

/// The [`Parse`] trait: building a value by consuming a [`ParseStream`].
#[allow(clippy::module_inception)]
pub mod parse;
pub mod parse_stream;
pub mod tape;
pub mod unparse;

mod tuple;

pub use into_parse_stream::IntoParseStream;
pub use parse::Parse;
pub use parse_stream::ParseStream;
pub use syan_macro::recurse;
pub use tape::Tape;
pub use unparse::Unparse;

use crate::span::Span;

macro_rules! impl_for_collection {
    () => {};
    ([$item:ident $($p:tt)*] $self:ty, $($t:tt)*) => {
        impl<Atom: Clone + crate::span::Spanned, $item $($p)*> Parse<Atom> for $self
        where
            $item: Parse<Atom>,
        {
            type Error = $item::Error;
            fn parse_stream<__S: crate::parse::parse_stream::ParseStream<Atom = Atom>>(stream: &mut __S) -> Result<Self, Self::Error> {
                let mut v: Self = Default::default();
                let mut first = true;
                while let Ok(item) = stream.dup(|stream| {
                    if !first {
                        crate::parse::parse_stream::ParseStream::skip_sep(&mut *stream);
                    }
                    $item::parse_stream(&mut *stream)
                }) {
                    first = false;
                    v.extend(std::iter::once(item));
                }
                Ok(v)
            }
        }

        impl<Atom, $item $($p)*> Unparse<Atom> for $self
        where
            $item: Unparse<Atom>,
        {
            fn unparse<E: unparse::Emitter<Atom>>(&self, emitter: &mut E) -> Result<(), E::Error> {
                // A separator between items, where the parse loop above skips one.
                for (n, item) in self.into_iter().enumerate() {
                    if n > 0 {
                        emitter.write_sep()?;
                    }
                    item.unparse(emitter)?;
                }
                Ok(())
            }
        }

        impl<$item $($p)*> crate::span::Spanned for $self
        where
            $item: crate::span::Spanned,
        {
            type Span = $item::Span;

            fn span(&self) -> Self::Span {
                self.iter()
                    .fold(Default::default(), |acc, item| {
                        acc.migrate(item.span())
                    })
            }
        }

        impl_for_collection!($($t)*);
    };
}

impl_for_collection!(
    [Item] Vec<Item>,
    [Item] std::collections::VecDeque<Item>,
    [Item: std::hash::Hash + Eq] std::collections::HashSet<Item>,
    [Item: std::cmp::Ord] std::collections::BTreeSet<Item>,
);
