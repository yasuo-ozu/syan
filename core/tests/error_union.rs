//! Error types an element brings with it: `Punctuated` merges its item's and separator's errors with
//! `UnionWith`, and a tuple of two or more lifts each element's error into `ParseError`.
//!
//! Either way, all that is asked of an element's error is the `Into<ParseError<..>>` every
//! `Parse::Error` carries. So an error type syan has never heard of works — and so does one known
//! only through a where-clause, which is what a `#[propagate]` field's separator has inside
//! `#[recurse]` (see `tests/recurse_propagate.rs`).

use std::convert::Infallible;

use syan::error::{ParseError, UnionWith};
use syan::nested::punctuated::Punctuated;
use syan::parse::{Parse, ParseStream};
use syan::source::string::Span;
use syan_literal::Integer;

type Atom = char;

/// A separator error syan does not know: where the `!` should have been.
#[derive(Debug, PartialEq)]
struct NoBang(Span);

impl syan::error::Error for NoBang {
    fn from_cause(mut cause: Vec<Self>) -> Self {
        cause.pop().expect("at least one cause")
    }
}

impl From<NoBang> for ParseError<Span> {
    fn from(e: NoBang) -> Self {
        ParseError::expected(e.0, "`!`")
    }
}

/// `!`, failing with [`NoBang`].
#[derive(Debug)]
struct Bang;

impl Parse<Atom, Span> for Bang {
    type Error = NoBang;
    fn parse_stream<P: ParseStream<Atom = Atom, Span = Span>>(
        stream: &mut P,
    ) -> Result<Self, NoBang> {
        match stream.peek() {
            Some(atom) if *atom == '!' => {
                stream.next();
                Ok(Bang)
            }
            Some(_) => Err(NoBang(stream.span())),
            None => Err(NoBang(Span::default())),
        }
    }
}

/// Compiles only if `T` parses the text source and fails with `E`.
fn error_is<T: Parse<Atom, Span, Error = E>, E>() {}

fn at(loc: usize) -> Span {
    Span {
        line: 1,
        col: loc + 1,
        loc,
    }
}

#[test]
fn union_takes_any_right_hand_side_that_fits() {
    // Next to a `ParseError`, the right-hand side is converted into it.
    let merged = <ParseError<Span> as UnionWith<NoBang>>::use_right(NoBang(at(3)));
    assert_eq!(merged.span(), &at(3));
    assert!(merged.to_string().contains("`!`"));
    // Next to `Infallible`, the union is the right-hand side, untouched.
    let kept: NoBang = <Infallible as UnionWith<NoBang>>::use_right(NoBang(at(3)));
    assert_eq!(kept, NoBang(at(3)));
}

#[test]
fn punctuated_with_a_foreign_separator_error() {
    error_is::<Punctuated<Integer, Bang>, ParseError<Span>>();
    let list = <Punctuated<Integer, Bang> as Parse<Atom, Span>>::parse("1!2 ! 3 4").unwrap();
    let values: Vec<&str> = list.iter().map(|n| n.value.as_str()).collect();
    // `4` has no `!` before it, so the list ends at `3`.
    assert_eq!(values, ["1", "2", "3"]);
}

#[test]
fn punctuated_with_an_infallible_item() {
    // `()` cannot fail, so the union is the separator's own error.
    error_is::<Punctuated<(), Bang>, NoBang>();
}

#[test]
fn tuple_with_a_foreign_error_either_way_round() {
    error_is::<(Integer, Bang), ParseError<Span>>();
    error_is::<(Bang, Integer), ParseError<Span>>();

    let (n, Bang) = <(Integer, Bang) as Parse<Atom, Span>>::parse("7!").unwrap();
    assert_eq!(n.value, "7");
    let (Bang, n) = <(Bang, Integer) as Parse<Atom, Span>>::parse("!8").unwrap();
    assert_eq!(n.value, "8");

    // The `!`'s own error, lifted.
    let Err(err) = <(Integer, Bang) as Parse<Atom, Span>>::parse("7?") else {
        panic!("`?` is not `!`");
    };
    assert_eq!(err.span(), &at(1));
    assert!(err.to_string().contains("`!`"));
}

#[test]
fn tuple_error_types() {
    // Two or more elements fail with the universal error, even when none of them can fail.
    error_is::<((), ()), ParseError<Span>>();
    // `()` and `(T,)` have nothing to merge, and keep their own.
    error_is::<(), Infallible>();
    error_is::<(Bang,), NoBang>();
}
