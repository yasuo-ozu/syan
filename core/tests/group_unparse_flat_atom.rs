//! The type form `Group<T, O, C>` unparses over any atom whose delimiters are atoms of their own,
//! not only over `proc_macro2::TokenTree`.
//!
//! `Group` has always had a flat `Parse` impl (open, content, close read one after another), but its
//! only `Unparse` impls were the per-delimiter ones for the token source, where a group is a single
//! `TokenTree::Group`. A grammar over any other atom could parse a `Group` and not write it back, and
//! it could not add the impl itself: `Group` and `Unparse` are both foreign to it.
//!
//! The atom here is the text source's `WithSpan<char, Span>`. The delimiters are this file's own
//! leaves rather than `chars::OpenParen`/`CloseParen`, because the built-in punctuation has no
//! `Unparse` impl over text atoms; this file defines no `Group` impl of its own.

use syan::error::ParseError;
use syan::nested::group::Group;
use syan::parse::unparse::Emitter;
use syan::parse::{Parse, ParseStream, Unparse};
use syan::source::string::Span;
use syan::span::WithSpan;

type Atom = WithSpan<char, Span>;

/// An atom written back out. The span is not part of the round trip, so any one will do.
fn atom(c: char) -> Atom {
    WithSpan {
        slot: c,
        span: Span::default(),
    }
}

#[derive(Debug, PartialEq)]
struct LParen;

#[derive(Debug, PartialEq)]
struct RParen;

/// A run of alphanumeric characters.
#[derive(Debug, PartialEq)]
struct Word(String);

macro_rules! delimiter_leaf {
    ($ty:ident, $ch:literal) => {
        impl Parse<Atom> for $ty {
            type Error = ParseError<Span>;

            fn parse_stream<S: ParseStream<Atom = Atom>>(
                stream: &mut S,
            ) -> Result<Self, Self::Error> {
                match stream.next() {
                    Some(a) if a.slot == $ch => Ok($ty),
                    Some(a) => {
                        let span = a.span.clone();
                        stream.push(a);
                        Err(ParseError::expected(span, concat!("`", $ch, "`")))
                    }
                    None => Err(ParseError::eof(Span::default())),
                }
            }
        }

        impl Unparse<Atom> for $ty {
            fn unparse<E: Emitter<Atom>>(&self, sink: &mut E) -> Result<(), E::Error> {
                sink.write_one(atom($ch))
            }
        }
    };
}

delimiter_leaf!(LParen, '(');
delimiter_leaf!(RParen, ')');

impl Parse<Atom> for Word {
    type Error = ParseError<Span>;

    fn parse_stream<S: ParseStream<Atom = Atom>>(stream: &mut S) -> Result<Self, Self::Error> {
        let span = stream.peek().map(|a| a.span.clone()).unwrap_or_default();
        let mut word = String::new();
        while let Some(c) = stream.peek().map(|a| a.slot) {
            if !c.is_alphanumeric() {
                break;
            }
            stream.next();
            word.push(c);
        }
        if word.is_empty() {
            Err(ParseError::expected(span, "a word"))
        } else {
            Ok(Word(word))
        }
    }
}

impl Unparse<Atom> for Word {
    fn unparse<E: Emitter<Atom>>(&self, sink: &mut E) -> Result<(), E::Error> {
        self.0.chars().try_for_each(|c| sink.write_one(atom(c)))
    }
}

/// A parenthesised `T` over text atoms. Both `Parse` and `Unparse` come from `Group`'s own impls.
type FlatParen<T> = Group<T, LParen, RParen>;

fn unparse_to_string<T: Unparse<Atom>>(value: &T) -> String {
    let mut out: Vec<Atom> = Vec::new();
    value.unparse(&mut (&mut out)).unwrap();
    out.into_iter().map(|a| a.slot).collect()
}

#[test]
fn a_group_round_trips_through_text_atoms() {
    let g: FlatParen<Word> = Parse::parse("( hello )").unwrap();
    assert_eq!(g.open, LParen);
    assert_eq!(g.slot, Word("hello".to_string()));
    assert_eq!(g.close, RParen);

    // Open, content, close, one after another. The separators are not written back: no derived or
    // built-in `Unparse` emits them, which is a property of the sink, not of `Group`.
    assert_eq!(unparse_to_string(&g), "(hello)");
}

#[test]
fn nested_groups_round_trip() {
    let g: FlatParen<FlatParen<Word>> = Parse::parse("(( inner ))").unwrap();
    assert_eq!(g.slot.slot, Word("inner".to_string()));
    assert_eq!(unparse_to_string(&g), "((inner))");
}

/// A derived node reaches the impl through its field's `Unparse<Atom>` bound.
#[derive(Parse, Unparse)]
struct Call {
    name: Word,
    args: FlatParen<Word>,
}

#[test]
fn a_derived_node_unparses_its_group_field() {
    let c: Call = Parse::parse("f ( x )").unwrap();
    assert_eq!(c.name, Word("f".to_string()));
    assert_eq!(c.args.slot, Word("x".to_string()));
    assert_eq!(unparse_to_string(&c), "f(x)");
}

/// The token source still writes a group as one `TokenTree::Group`, not as three tokens: its
/// per-delimiter impls are the ones that apply there, since the built-in punctuation is not
/// `Unparse` over a `TokenTree` either.
#[cfg(feature = "proc_macro2")]
#[test]
fn the_token_source_still_writes_one_group_token() {
    use proc_macro2::{Delimiter, TokenTree};
    use syan::literal::Integer;
    use syan::nested::group::GroupParen;
    use template_quote::quote;

    let g: GroupParen<Integer, syan::source::proc_macro2::Span> =
        Parse::parse(quote! { ( 42 ) }).unwrap();
    assert_eq!(g.slot.value, "42");

    let mut out = Vec::<TokenTree>::new();
    g.unparse(&mut (&mut out)).unwrap();
    assert_eq!(out.len(), 1, "a group is one token: {out:?}");
    match &out[0] {
        TokenTree::Group(group) => {
            assert_eq!(group.delimiter(), Delimiter::Parenthesis);
            assert_eq!(group.stream().to_string(), "42");
        }
        other => panic!("expected a group token, got {other:?}"),
    }
}
