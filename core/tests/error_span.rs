// Parses `proc_macro2` tokens in one test; the rest is atom-agnostic.
#![cfg(feature = "proc_macro2")]

//! `ParseError` carries the position **and the kind** of a failure, as data.
//!
//! History, because it explains the shape. Originally `ParseError::new(span, message)` *discarded*
//! the span, so every failure reported position zero (§3 of `known-gaps-rustyfi-port.md`). The first
//! fix stored the span's `Debug` rendering — which worked, and then turned out to be the single
//! largest cost in the parser: two eager `format!`s per failed alternative, 25–37% of runtime and
//! 35–81% of allocations (`perf-measurements.md` §4, §8).
//!
//! So the span is now held **by value**, in a `#[non_exhaustive]` enum whose variants *are* the error
//! kinds, and rendering happens once in `Display`. These tests pin both halves: the position is real,
//! and the kind is inspectable without parsing a string.

use syan::error::{LitKind, ParseError};
use syan::parse::Parse;
use syan::source::string::Span;
use syan::symbol::{chars, Symbol};

#[test]
fn a_span_is_kept_by_value() {
    let e = ParseError::expected(
        Span {
            line: 3,
            col: 7,
            loc: 42,
        },
        "a digit",
    );
    // No rendering and no allocation: the span is the span.
    assert_eq!(e.span().loc, 42);
    assert_eq!(e.span().line, 3);
    assert!(matches!(
        e,
        ParseError::Expected {
            what: "a digit",
            ..
        }
    ));
    // The position comes first, as the span's `fmt_pos` writes it: `line:col` for text.
    assert_eq!(e.to_string(), "3:7: expected a digit");
}

#[test]
fn the_unit_span_is_not_rendered() {
    // `()` carries no position; printing "()" would be noise on every message.
    let e: ParseError<()> = ParseError::expected((), "a digit");
    assert_eq!(e.to_string(), "expected a digit");
}

/// The half the original report missed: fixing the constructor is useless if the call sites pass
/// `Span::default()`. Three successful parses, then a failure ON THE FOURTH atom.
#[test]
fn a_leaf_failure_reports_where_it_failed_not_byte_zero() {
    let mut stream = syan::parse::IntoParseStream::into_parse_stream("aaab".to_string());
    for _ in 0..3 {
        Symbol::<chars::_a>::parse_stream(&mut stream).expect("the first three are `a`");
    }
    let e = Symbol::<chars::_a>::parse_stream(&mut stream).unwrap_err();
    assert_eq!(
        e.span().loc,
        3,
        "expected the failing atom's position, got {:?}",
        e.span()
    );
}

#[test]
fn eof_is_its_own_kind() {
    let mut stream = syan::parse::IntoParseStream::into_parse_stream(String::new());
    let e = Symbol::<chars::_a>::parse_stream(&mut stream).unwrap_err();
    assert!(matches!(e, ParseError::Eof { .. }), "{e:?}");
    assert!(e.to_string().contains("end of input"), "{e}");
}

/// The 16 sites that used to say `"parse failed"` now carry a `LitKind`.
#[test]
fn a_literal_failure_names_the_literal_kind() {
    use syan::literal::Integer;
    let ts = "oops".parse::<proc_macro2::TokenStream>().unwrap();
    let mut stream = syan::parse::IntoParseStream::into_parse_stream(ts);
    let e = Integer::parse_stream(&mut stream).unwrap_err();
    assert!(
        matches!(
            e,
            ParseError::Literal {
                kind: LitKind::Int,
                ..
            }
        ),
        "expected a LitKind::Int failure, got {e:?}"
    );
    assert!(e.to_string().contains("integer literal"), "{e}");
}

/// `Error::from_cause` builds an `Alternatives` aggregate. There is no separate expected-set: the
/// alternatives *are* the set, and `Display` joins them at print time — so nothing is rendered or
/// allocated for it during the parse. It prints one position and one `|`-separated list.
#[test]
fn an_aggregate_renders_its_alternatives() {
    use syan::error::Error;
    let a = ParseError::expected(
        Span {
            line: 1,
            col: 1,
            loc: 5,
        },
        "`x`",
    );
    let b = ParseError::expected(
        Span {
            line: 1,
            col: 1,
            loc: 9,
        },
        "`y`",
    );
    let agg = ParseError::from_cause(vec![a, b]);
    assert_eq!(agg.alternatives().len(), 2);
    // Was `expected expected `x` at Span { .. }, or expected `y` at Span { .. }`: one position per
    // alternative and the word "expected" repeated. Now one position, one list.
    assert_eq!(agg.to_string(), "1:1: expected `x` | `y`");
    // The aggregate takes the first alternative's span — see the note on `Error::from_cause`.
    assert_eq!(agg.span().loc, 5);
}

/// The escape hatch is the only allocating variant, and it is off the hot path.
#[test]
fn other_carries_an_owned_message() {
    let e = ParseError::other(
        Span {
            line: 2,
            col: 2,
            loc: 7,
        },
        "something bespoke",
    );
    assert!(matches!(e, ParseError::Other(..)));
    assert_eq!(e.to_string(), "2:2: something bespoke");
    assert_eq!(e.span().loc, 7);
}

/// Size is a *success*-path property: an error travels by value out of every field parse, so
/// `Result<T, ParseError<S>>` is at least as large as the error. The old struct was 72 bytes.
#[test]
fn the_error_is_small() {
    use std::mem::size_of;
    assert!(
        size_of::<ParseError<Span>>() <= 48,
        "ParseError<string::Span> grew to {} bytes",
        size_of::<ParseError<Span>>()
    );
    assert!(
        size_of::<ParseError<syan::source::proc_macro2::Span>>() <= 40,
        "ParseError<pm2::Span> grew to {} bytes",
        size_of::<ParseError<syan::source::proc_macro2::Span>>()
    );
}

// ── Ordered-choice localisation: only the alternatives that got FURTHEST are kept ──
//
// The alternatives of a derived `enum` all start at the same position, so their failures can be
// ranked: the one that got furthest is where the input actually goes wrong. `from_alternatives`
// keeps the failures at the furthest position (by `Span::cmp_pos`) and drops the rest; a single
// survivor is returned on its own rather than as a one-element aggregate.

/// `Deep` consumes three atoms before failing and `Shallow` fails on the very first. The error is
/// `Deep`'s, at the fourth atom.
///
/// This used to keep both — the aggregate listed `Shallow`'s failure at 0 and `Deep`'s at 3 and
/// printed both — so a reader saw the shallow alternative's complaint about the first atom next to
/// the real one. `Shallow` is now dropped, deliberately.
#[test]
fn an_aggregate_reports_the_farthest_alternatives_position() {
    use syan::parse::IntoParseStream;

    // A REAL ordered-choice enum, parsed by the derive — the symptom is only meaningful end to end.
    #[derive(Parse, Debug)]
    enum Alt {
        // Fails immediately: the input does not start with `x`.
        Shallow(Symbol<chars::_x>),
        // Consumes `a`, `a`, `a`, then fails looking for `z`.
        Deep(
            Symbol<chars::_a>,
            Symbol<chars::_a>,
            Symbol<chars::_a>,
            Symbol<chars::_z>,
        ),
    }

    let mut stream = IntoParseStream::into_parse_stream("aaab".to_string());
    let e = Alt::parse_stream(&mut stream).unwrap_err();

    assert!(
        e.alternatives().is_empty(),
        "only `Deep`'s failure is left, so it is not wrapped in an aggregate: {e:?}"
    );
    assert_eq!(
        e.span().loc,
        3,
        "the error should be at the FARTHEST alternative's position: `Deep` matched three atoms \
         and failed on the fourth, which is where the input actually goes wrong"
    );
    assert_eq!(e.to_string(), "1:4: expected `z`");
}
