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

/// The sink [`Unparse`] writes atoms into, such as a `&mut Vec<Atom>` or a [`TextSink`].
/// Where neither method below is called, the parser accepts a separator or none: the sink chooses.
///
/// [`TextSink`]: crate::source::string::TextSink
pub trait Emitter<Atom> {
    /// What writing can fail with.
    type Error;
    /// Write one atom.
    fn write_one(&mut self, atom: Atom) -> Result<(), Self::Error>;
    /// No separator may go before the next atom, as before a `#[joint]` field.
    fn write_joint(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    /// A separator must go before the next atom, as before an `#[alone]` field.
    fn write_alone(&mut self) -> Result<(), Self::Error> {
        Ok(())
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
