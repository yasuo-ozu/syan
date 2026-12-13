//! End of input: the [`Eof`] node and [`Parse::parse_all`].
//!
//! `parse` never asks whether anything is left, so a top-level `Vec<T>` matches a prefix and
//! reports success — a grammar that cannot fail. `Eof` and `parse_all` are the two ways to require
//! the whole input.

use syan::literal::Integer;
use syan::nested::Eof;
use syan::parse::Parse;
use syan::span::WithSpan;

type CharAtom = WithSpan<char, syan::source::string::Span>;
type ByteAtom = WithSpan<u8, syan::source::bytes::Span>;

/// The reported behaviour of `parse`, pinned as documented rather than fixed: it matches a prefix.
#[test]
fn parse_still_accepts_a_prefix() {
    let v: Vec<Integer> = Parse::parse("1 2 ) ) )").unwrap();
    assert_eq!(v.len(), 2);
}

#[test]
fn parse_all_rejects_what_parse_left_behind() {
    let e = <Vec<Integer> as Parse<CharAtom>>::parse_all("1 2 ) ) )").unwrap_err();
    let span = e.span();
    assert_eq!(
        (span.line, span.col, span.loc),
        (1, 5, 4),
        "the failure belongs at the first atom nothing could read"
    );
    assert!(
        matches!(
            e,
            syan::error::ParseError::Expected {
                what: "end of input",
                ..
            }
        ),
        "{e:?}"
    );
}

#[test]
fn parse_all_accepts_a_fully_consumed_input() {
    let v = <Vec<Integer> as Parse<CharAtom>>::parse_all("1 2 3  ").unwrap();
    assert_eq!(v.len(), 3, "trailing separators are still the end");
    let v = <Vec<Integer> as Parse<CharAtom>>::parse_all("").unwrap();
    assert!(v.is_empty());
}

/// `Eof` in a field is the other half: it makes "the whole input" part of the grammar itself.
#[derive(Parse, Debug)]
struct AllInts(Vec<Integer>, Eof);

#[test]
fn eof_as_a_field() {
    let AllInts(v, _) = <AllInts as Parse<CharAtom>>::parse("1 2 3").unwrap();
    assert_eq!(v.len(), 3);
    assert!(<AllInts as Parse<CharAtom>>::parse("1 2 )").is_err());
}

#[test]
fn eof_over_bytes() {
    <Eof as Parse<ByteAtom>>::parse(&b"   "[..]).unwrap();
    assert!(<Eof as Parse<ByteAtom>>::parse(&b"x"[..]).is_err());
}

#[cfg(feature = "proc_macro2")]
#[test]
fn eof_over_tokens() {
    use proc_macro2::TokenStream;
    <Eof as Parse<proc_macro2::TokenTree>>::parse(TokenStream::new()).unwrap();
    assert!(
        <Eof as Parse<proc_macro2::TokenTree>>::parse("x".parse::<TokenStream>().unwrap()).is_err()
    );
}
