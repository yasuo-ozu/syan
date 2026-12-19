//! A text span covers the input a value was parsed from, both ends of it.
//!
//! `string::Span::migrate` used to keep whichever span had the larger `loc`, so a span folded over
//! a word ended up on its last character. Now it widens, as the `Span` trait says.
#![allow(dead_code)]

use syan::parse::Parse;
use syan::source::string::Span;
use syan::span::{Spanned, WithSpan};
use syan::symbol::{chars, Token};
use syan_literal::Integer;

#[derive(Parse)]
struct Op<S> {
    word: Token![S => LOAD],
}

#[test]
fn a_multi_character_leaf_covers_itself() {
    let o: Op<Span> = Parse::parse("  LOAD r1").unwrap();
    let s = o.word.span();
    assert_eq!((s.line, s.col, s.loc), (1, 3, 2), "starts at the `L`");
    assert_eq!(
        (s.end_line, s.end_col, s.end_loc),
        (1, 6, 5),
        "ends at the `D`"
    );
}

#[test]
fn a_single_atom_is_a_point() {
    let w: WithSpan<chars::OpenBracket, Span> = Parse::parse("[").unwrap();
    let s = w.span();
    assert_eq!((s.line, s.col, s.loc), (1, 1, 0));
    assert_eq!((s.end_line, s.end_col, s.end_loc), (1, 1, 0));
}

#[test]
fn an_extent_can_span_lines() {
    #[derive(Parse)]
    struct Two<S> {
        a: WithSpan<chars::OpenBracket, S>,
        b: WithSpan<chars::CloseBracket, S>,
    }
    #[derive(Parse)]
    struct Wrap<S> {
        inner: WithSpan<Two<S>, S>,
    }

    let w: Wrap<Span> = Parse::parse("[\n]").unwrap();
    let s = w.inner.span();
    assert_eq!((s.line, s.col), (1, 1), "opens on line 1");
    assert_eq!((s.end_line, s.end_col), (2, 1), "closes on line 2");
}

/// The derived fold starts from `Span::default()`, which must not pull the start back to 0.
#[test]
fn a_derived_span_covers_the_node() {
    #[derive(Parse, Spanned)]
    struct Pair<S> {
        open: WithSpan<chars::OpenBracket, S>,
        n: WithSpan<Integer, S>,
        close: WithSpan<chars::CloseBracket, S>,
    }

    let p: Pair<Span> = Parse::parse("  [ 7 ]").unwrap();
    let s = p.span();
    assert_eq!((s.line, s.col, s.loc), (1, 3, 2), "the open bracket");
    assert_eq!(
        (s.end_line, s.end_col, s.end_loc),
        (1, 7, 6),
        "the close bracket"
    );
}
