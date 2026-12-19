use crate::parse::unparse::Emitter;
use crate::parse::{Parse, ParseStream, Unparse};
use crate::span::Spanned;
use core::convert::Infallible;

/// Skips the separators at the start of the input, and always succeeds.
///
/// [`Parse::parse_all`] puts one first. It does not check where it is, so anywhere else it only
/// skips separators.
///
/// It works over any atom family: `char`, `u8` and `TokenTree` alike. [`Unparse`] writes nothing.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Begin;

impl<Atom: Spanned> Parse<Atom> for Begin {
    type Error = Infallible;

    fn parse_stream<__S: ParseStream<Atom = Atom>>(stream: &mut __S) -> Result<Self, Self::Error> {
        stream.skip_sep();
        Ok(Begin)
    }
}

impl<Atom> Unparse<Atom> for Begin {
    fn unparse<S: Emitter<Atom>>(&self, _: &mut S) -> Result<(), S::Error> {
        Ok(())
    }
}
