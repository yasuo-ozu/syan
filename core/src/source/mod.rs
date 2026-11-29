//! Ready-made input sources. Each submodule supplies a [`ParseStream`](crate::parse::ParseStream)
//! that feeds atoms to a parser. [`bytes`], [`string`] and `proc_macro2` also supply the atom type
//! and the span type; [`iter`] takes both from the caller, since its atoms come from a lexer of your
//! own.

pub mod bytes;

pub mod iter;

#[cfg(feature = "proc_macro2")]
pub mod proc_macro2;

pub mod string;
