//! The stream owns the span: an error at the end of the input is reported where the input ended,
//! not at the default span, and a `WithSpan` records where its value starts.
// The nodes are read for where they fail, not for every field.
#![allow(dead_code)]

use syan::error::ParseError;
use syan::parse::Parse;
use syan::source::string::Span;
use syan::span::WithSpan;
use syan::symbol::{chars, Token};
use syan_literal::Integer;

/// A text (or byte) position.
fn at(line: usize, col: usize, loc: usize) -> Span {
    Span { line, col, loc }
}

/// `[` an integer `]`.
#[derive(Parse, Debug)]
struct Pair<S> {
    open: WithSpan<chars::OpenBracket, S>,
    n: Integer,
    close: WithSpan<chars::CloseBracket, S>,
}

#[test]
fn a_missing_closer_at_the_end_of_text_points_past_the_last_char() {
    let e = Pair::<Span>::parse("[7").unwrap_err();
    assert!(matches!(e, ParseError::Eof { .. }), "{e:?}");
    assert_eq!(e.span(), &at(1, 3, 2));
}

#[test]
fn a_missing_closer_at_the_end_of_bytes_points_past_the_last_byte() {
    let e = Pair::<syan::source::bytes::Span>::parse(&b"[7"[..]).unwrap_err();
    assert!(matches!(e, ParseError::Eof { .. }), "{e:?}");
    assert_eq!(e.span(), &at(1, 3, 2));
}

/// A toy instruction: an opcode and a register.
#[derive(Parse)]
struct Op<S> {
    op: Token![S => ADD],
    reg: Token![S => r0],
}

#[test]
fn with_span_records_where_a_multi_char_symbol_starts() {
    let o: Op<Span> = Parse::parse("  ADD r0").unwrap();
    // `ADD` is at column 3: not the end of the word (5), and not the spaces before it (1).
    assert_eq!(o.op.span, at(1, 3, 2));
    assert_eq!(o.reg.span, at(1, 7, 6));
}

#[cfg(feature = "proc_macro2")]
mod tokens {
    use super::*;
    use proc_macro2::{LineColumn, TokenStream};
    use syan::nested::group::GroupParen;
    use syan::source::proc_macro2::Span;

    fn stream(src: &str) -> TokenStream {
        src.parse().unwrap()
    }

    /// Where `span` starts. `None` for the default span, which has no position at all.
    fn start(span: &Span) -> Option<LineColumn> {
        Option::<proc_macro2::Span>::from(span.clone()).map(|span| span.start())
    }

    #[test]
    fn the_end_of_a_group_is_its_closer() {
        // The second integer is missing. The last token inside is `1` at column 1; the closer is at
        // column 4, and that is where the error is.
        let e = <GroupParen<(Integer, Integer), Span> as Parse<_, Span>>::parse(stream("(1  )"))
            .unwrap_err();
        assert!(matches!(e, ParseError::Eof { .. }), "{e:?}");
        assert_eq!(start(e.span()), Some(LineColumn { line: 1, column: 4 }));
    }

    #[test]
    fn the_end_of_a_token_stream_is_its_last_token() {
        let e =
            <(Integer, Integer, Integer) as Parse<_, Span>>::parse(stream("1   2")).unwrap_err();
        assert!(matches!(e, ParseError::Eof { .. }), "{e:?}");
        // Not the default span: there is a position, and it is the last token's, `2`.
        assert_eq!(start(e.span()), Some(LineColumn { line: 1, column: 4 }));
    }
}
