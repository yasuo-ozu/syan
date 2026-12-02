//! The `Group<T, O, C>` type form, outside `#[recurse]`: what it reads and writes on each source.
//!
//! Its `Parse` and `Unparse` impls go through the empty shell `Group<(), O, C>` — `GroupShape` and
//! `UnparseDelimited` — so whichever shell impl the atom has decides the shape: delimiters as atoms
//! of their own on a text source or a custom atom, one `TokenTree::Group` on a token source.

use syan::literal::Integer;
use syan::nested::group::{Group, GroupBracket, GroupParen};
use syan::parse::{unparse::Emitter, Parse, Unparse};
use syan::source::string::Span;
use syan::span::{Spanned, WithSpan};

type Ints<S> = Vec<WithSpan<Integer, S>>;

#[test]
fn text_reads_the_delimiters_as_characters() {
    let g: GroupParen<Ints<Span>, Span> = Parse::parse("( 1 2 3 )").unwrap();
    let values: Vec<&str> = g.slot.iter().map(|n| n.slot.value.as_str()).collect();
    assert_eq!(values, ["1", "2", "3"]);
    assert_eq!(g.open.span.loc, 0);
    assert_eq!(g.span().loc, 8);
}

#[test]
fn text_rejects_the_wrong_delimiter() {
    let err = <GroupBracket<Ints<Span>, Span>>::parse("(1)").unwrap_err();
    assert_eq!(err.span().loc, 0);
}

/// A digit, written back as one `char` atom.
struct Digit(char);

impl Unparse<char> for Digit {
    fn unparse<E: Emitter<char>>(&self, sink: &mut E) -> Result<(), E::Error> {
        sink.write_one(self.0)
    }
}

/// Delimiters that are atoms of their own, as on any non-token source.
struct Lt;
struct Gt;

impl Unparse<char> for Lt {
    fn unparse<E: Emitter<char>>(&self, sink: &mut E) -> Result<(), E::Error> {
        sink.write_one('<')
    }
}

impl Unparse<char> for Gt {
    fn unparse<E: Emitter<char>>(&self, sink: &mut E) -> Result<(), E::Error> {
        sink.write_one('>')
    }
}

#[test]
fn a_group_whose_delimiters_are_atoms_writes_them_in_sequence() {
    let g = Group {
        open: Lt,
        slot: vec![Digit('1'), Digit('2')],
        close: Gt,
    };
    let mut out = String::new();
    g.unparse(&mut (&mut out)).unwrap();
    assert_eq!(out, "<12>");
}

#[cfg(feature = "proc_macro2")]
mod tokens {
    use super::*;
    use proc_macro2::{Delimiter, TokenTree};
    use syan::source::proc_macro2::Span;

    #[test]
    fn a_token_group_is_one_atom_both_ways() {
        let src = template_quote::quote! { [1 2 3] };
        let g: GroupBracket<Ints<Span>, Span> = Parse::parse(src.clone()).unwrap();
        assert_eq!(g.slot.len(), 3);
        let mut out = Vec::<TokenTree>::new();
        g.unparse(&mut (&mut out)).unwrap();
        assert_eq!(out.len(), 1);
        let TokenTree::Group(group) = &out[0] else {
            panic!("expected one group token, got {out:?}");
        };
        assert_eq!(group.delimiter(), Delimiter::Bracket);
        assert_eq!(group.stream().to_string(), "1 2 3");
    }

    #[test]
    fn a_token_group_with_the_wrong_delimiter_is_an_error() {
        let src = template_quote::quote! { (1) };
        assert!(<GroupBracket<Ints<Span>, Span>>::parse(src).is_err());
    }
}
