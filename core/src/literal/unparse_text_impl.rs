//! `Unparse` for the literal types over *text* atoms — any [`FromText`] atom, so `char`, `u8` and a
//! `String` token sink alike.
//!
//! Only the literals that parse from text get one, so that what is printed can be read back.

use super::Integer;
use crate::parse::unparse::{Emitter, FromText};
use crate::parse::Unparse;

/// Writes the digits as they were read, underscores and suffix included.
impl<Atom: FromText> Unparse<Atom> for Integer {
    fn unparse<S: Emitter<Atom>>(&self, sink: &mut S) -> Result<(), S::Error> {
        Atom::write_text(&self.to_string(), sink)
    }
}
