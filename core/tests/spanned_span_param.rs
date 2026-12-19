//! `#[derive(Spanned)]` on a span-generic node.
//!
//! The derive used to bound every unbounded type parameter on `Spanned`, the span parameter too.
//! A span type is a `Span`, not a `Spanned`, so the impl could never be called. Now only the field
//! types are bounded.
#![allow(dead_code)]

use syan::parse::Parse;
use syan::source::string::Span;
use syan::span::{Spanned, WithSpan};
use syan::symbol::chars;

/// The span parameter has no bound.
#[derive(Parse, Spanned)]
struct Pair<S> {
    open: WithSpan<chars::OpenBracket, S>,
    close: WithSpan<chars::CloseBracket, S>,
}

#[test]
fn an_unbounded_span_parameter_derives_and_is_callable() {
    let p: Pair<Span> = Parse::parse("[ ]").unwrap();
    let s = p.span();
    assert_eq!((s.line, s.col, s.loc), (1, 1, 0), "the start");
    assert_eq!((s.end_line, s.end_col, s.end_loc), (1, 3, 2), "the end");
}

/// A bounded span parameter still works.
#[derive(Parse, Spanned)]
struct PairBounded<S: syan::span::Span> {
    open: WithSpan<chars::OpenBracket, S>,
    close: WithSpan<chars::CloseBracket, S>,
}

#[test]
fn a_bounded_span_parameter_still_derives() {
    let p: PairBounded<Span> = Parse::parse("[ ]").unwrap();
    assert_eq!((p.span().col, p.span().end_col), (1, 3));
}

/// `P` is a field type, so it is bounded; `S` is not.
#[derive(Parse, Spanned)]
struct Sigil<P, S> {
    sigil: P,
    name: WithSpan<chars::OpenBracket, S>,
}

#[test]
fn an_element_parameter_is_still_constrained_where_it_is_used() {
    let s: Sigil<WithSpan<chars::Commat, Span>, Span> = Parse::parse("@[").unwrap();
    assert_eq!((s.span().col, s.span().end_col), (1, 2));
}

/// `T` is reached only through `Vec<T>`, whose own `Spanned` impl bounds it.
#[derive(Spanned)]
struct Many<T> {
    items: Vec<T>,
}

#[test]
fn a_parameter_behind_a_container_is_constrained_through_the_container() {
    let m = Many {
        items: vec![
            WithSpan::<chars::OpenBracket, Span>::default(),
            WithSpan::<chars::OpenBracket, Span>::default(),
        ],
    };
    assert!(m.span().is_unset());
}
