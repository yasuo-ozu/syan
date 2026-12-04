//! Writing a value back out as atoms: the [`Unparse`] trait and the [`Emitter`] it writes into.

pub use syan_macro::Unparse;

// Defined (and announced for `#[decycle] use`) in `crate::decycle_traits` — see that module's docs.
pub use crate::decycle_traits::Unparse;

impl<Atom, T> Unparse<Atom> for &'_ T
where
    T: Unparse<Atom>,
{
    fn unparse<S: Emitter<Atom>>(&self, sink: &mut S) -> Result<(), S::Error> {
        (*self).unparse(sink)
    }
}

impl<Atom, T> Unparse<Atom> for &'_ mut T
where
    T: Unparse<Atom>,
{
    fn unparse<S: Emitter<Atom>>(&self, sink: &mut S) -> Result<(), S::Error> {
        (**self).unparse(sink)
    }
}

/// The sink [`Unparse`] writes atoms into, such as a `Vec<Atom>` or a token-stream builder.
///
/// Any `&mut T` where `T: Extend<Atom>` is one already. It keeps the atoms and drops the
/// separators, which suits a token sink; for text, where a separator is a space, use
/// [`TextSink`](crate::source::string::TextSink).
///
/// Besides atoms, `#[derive(Unparse)]` tells the sink where a separator goes, mirroring what
/// `#[derive(Parse)]` skips. Before each field other than a `#[group]` holder it calls exactly one of
/// [`write_sep`](Self::write_sep) (an ordinary field), [`write_joint`](Self::write_joint)
/// (`#[joint]`) or [`write_alone`](Self::write_alone) (`#[alone]`). These mark a position rather
/// than write anything themselves, so several can arrive between two atoms: the enclosing node asks
/// for a separator before a field, and the field's own first field asks again. A sink that writes
/// separators should therefore keep the request pending and settle it when the next atom arrives.
pub trait Emitter<Atom> {
    /// What writing can fail with; `Infallible` for a sink that cannot fail.
    type Error;
    /// Write one atom.
    fn write_one(&mut self, atom: Atom) -> Result<(), Self::Error>;
    /// A separator goes here: wherever the parser would skip one, such as before a field that is
    /// not `#[joint]` or between the items of a `Vec`. The parser accepts the input with or
    /// without it, so this is the canonical spacing rather than a requirement.
    fn write_sep(&mut self) -> Result<(), Self::Error>;
    /// No separator may go here: the next atom must follow the last one directly, as before a
    /// `#[joint]` field. It overrides a pending [`write_sep`](Self::write_sep) — the parser would
    /// have skipped nothing there — but not a pending [`write_alone`](Self::write_alone).
    ///
    /// Does nothing by default.
    fn write_joint(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    /// A separator is required here, as before an `#[alone]` field, and overrides a pending
    /// [`write_joint`](Self::write_joint).
    ///
    /// Defaults to [`write_sep`](Self::write_sep).
    fn write_alone(&mut self) -> Result<(), Self::Error> {
        self.write_sep()
    }
}

impl<Atom, T> Emitter<Atom> for &'_ mut T
where
    T: core::iter::Extend<Atom>,
{
    type Error = core::convert::Infallible;
    fn write_one(&mut self, atom: Atom) -> Result<(), Self::Error> {
        self.extend(core::iter::once(atom));
        Ok(())
    }

    fn write_sep(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// An atom type that text can be written out as. This is what lets a
/// [`Symbol!`](macro@crate::symbol::Symbol)/[`Token!`](macro@crate::symbol::Token), a
/// [`chars`](crate::symbol::chars) type or an [`Integer`](crate::literal::Integer) be unparsed into a
/// sink of that atom.
///
/// Implemented for the text source's `WithSpan<char, Sp>` (one atom per character) and the byte
/// source's `WithSpan<u8, Sp>` (one atom per byte), each with a default span, and for `String`,
/// which takes the whole text as one atom — for a sink that collects tokens and leaves spacing to
/// itself. Implement it for your own atom type to get the same impls.
///
/// `proc_macro2::TokenTree` is deliberately not one: a token source has its own impls, which lex
/// the text into tokens, and `Group`'s per-delimiter impls for it rely on no
/// [`chars`](crate::symbol::chars) type being `Unparse<TokenTree>`.
pub trait FromText: Sized {
    /// Write `text` into `sink` as atoms of this type.
    fn write_text<E: Emitter<Self>>(text: &str, sink: &mut E) -> Result<(), E::Error>;
}

impl<Sp: crate::span::Span> FromText for crate::span::WithSpan<char, Sp> {
    fn write_text<E: Emitter<Self>>(text: &str, sink: &mut E) -> Result<(), E::Error> {
        text.chars().try_for_each(|slot| {
            sink.write_one(crate::span::WithSpan {
                slot,
                span: Sp::default(),
            })
        })
    }
}

impl<Sp: crate::span::Span> FromText for crate::span::WithSpan<u8, Sp> {
    fn write_text<E: Emitter<Self>>(text: &str, sink: &mut E) -> Result<(), E::Error> {
        text.bytes().try_for_each(|slot| {
            sink.write_one(crate::span::WithSpan {
                slot,
                span: Sp::default(),
            })
        })
    }
}

impl FromText for String {
    fn write_text<E: Emitter<Self>>(text: &str, sink: &mut E) -> Result<(), E::Error> {
        sink.write_one(text.to_owned())
    }
}

impl<Atom, T: Unparse<Atom>> Unparse<Atom> for Box<T> {
    fn unparse<E: Emitter<Atom>>(&self, emitter: &mut E) -> Result<(), E::Error> {
        self.as_ref().unparse(emitter)
    }
}

impl<Atom, T: Unparse<Atom>> Unparse<Atom> for Option<T> {
    fn unparse<E: Emitter<Atom>>(&self, emitter: &mut E) -> Result<(), E::Error> {
        match self {
            Some(value) => value.unparse(emitter),
            None => Ok(()),
        }
    }
}

impl<const N: usize, Atom, T: Unparse<Atom>> Unparse<Atom> for [T; N] {
    fn unparse<E: Emitter<Atom>>(&self, emitter: &mut E) -> Result<(), E::Error> {
        for item in self {
            item.unparse(emitter)?;
        }
        Ok(())
    }
}

impl<Atom> Unparse<Atom> for core::convert::Infallible {
    fn unparse<E: Emitter<Atom>>(&self, _emitter: &mut E) -> Result<(), E::Error> {
        match *self {}
    }
}

impl<Atom, T> Unparse<Atom> for core::marker::PhantomData<T> {
    fn unparse<E: Emitter<Atom>>(&self, _emitter: &mut E) -> Result<(), E::Error> {
        Ok(())
    }
}
