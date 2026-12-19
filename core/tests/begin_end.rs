//! The edges of the input and of a line: [`Begin`], [`End`], [`EndLine`] and [`Parse::parse_all`].
//!
//! `parse` never asks whether anything is left, so a top-level `Vec<T>` matches a prefix and
//! reports success — a grammar that cannot fail. `End` and `parse_all` are the two ways to require
//! the whole input.

use syan::error::ParseError;
use syan::nested::{Begin, End, EndLine};
use syan::parse::{Parse, ParseStream, Tape, Unparse};
use syan::source::string::Stream;
use syan::span::WithSpan;
use syan::symbol::Token;
use syan_literal::Integer;

type Text = syan::source::string::Span;
type CharAtom = WithSpan<char, Text>;
type ByteAtom = WithSpan<u8, syan::source::bytes::Span>;

fn at(e: &ParseError<Text>) -> (usize, usize) {
    (e.span().line, e.span().col)
}

// ── End ──────────────────────────────────────────────────────────────────────────────────────────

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
            ParseError::Expected {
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

/// `End` in a field is the other half: it makes "the whole input" part of the grammar itself.
#[derive(Parse, Debug)]
struct AllInts(Vec<Integer>, End);

#[test]
fn end_as_a_field() {
    let AllInts(v, _) = <AllInts as Parse<CharAtom>>::parse("1 2 3").unwrap();
    assert_eq!(v.len(), 3);
    assert!(<AllInts as Parse<CharAtom>>::parse("1 2 )").is_err());
}

#[test]
fn end_over_bytes() {
    <End as Parse<ByteAtom>>::parse(&b"   "[..]).unwrap();
    assert!(<End as Parse<ByteAtom>>::parse(&b"x"[..]).is_err());
}

#[cfg(feature = "proc_macro2")]
#[test]
fn end_over_tokens() {
    use proc_macro2::TokenStream;
    <End as Parse<proc_macro2::TokenTree>>::parse(TokenStream::new()).unwrap();
    assert!(
        <End as Parse<proc_macro2::TokenTree>>::parse("x".parse::<TokenStream>().unwrap()).is_err()
    );
}

// ── Begin ────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn begin_skips_leading_separators() {
    let mut s = Stream::new(" \n\t x".into());
    let Ok(Begin) = Begin::parse_stream(&mut s);
    assert_eq!(s.next().map(|a| a.slot), Some('x'));
    let Ok(Begin) = <Begin as Parse<CharAtom>>::parse("");
    let Ok(Begin) = <Begin as Parse<ByteAtom>>::parse(&b"  x"[..]);
}

#[derive(Parse)]
struct Late<S> {
    _x: Token![S => x],
    _begin: Begin,
}

/// `Begin` checks nothing, so in the middle it only skips.
#[test]
fn begin_in_the_middle_only_skips() {
    assert!(<Late<Text> as Parse<CharAtom>>::parse("x  y").is_ok());
}

#[test]
fn parse_all_skips_leading_separators() {
    let v = <Vec<Integer> as Parse<CharAtom>>::parse_all("  \n 1 2").unwrap();
    assert_eq!(v.len(), 2);
}

#[cfg(feature = "proc_macro2")]
#[test]
fn begin_over_tokens() {
    use proc_macro2::{TokenStream, TokenTree};
    let tokens = |s: &str| s.parse::<TokenStream>().unwrap();
    let Ok(Begin) = <Begin as Parse<TokenTree>>::parse(tokens("x"));
    assert_eq!(
        <Vec<Integer> as Parse<TokenTree>>::parse_all(tokens("1 2"))
            .unwrap()
            .len(),
        2
    );
}

// ── EndLine ──────────────────────────────────────────────────────────────────────────────────────

#[derive(Parse)]
struct Reg<S> {
    _r: Token![S => r],
    #[joint]
    n: Integer,
}

#[derive(Parse)]
struct Line<S> {
    _op: Token![S => ADD],
    a: Reg<S>,
    b: Reg<S>,
    #[joint]
    _end: EndLine,
}

fn lines(src: &str) -> Result<Vec<(String, String)>, ParseError<Text>> {
    let v = <Vec<Line<Text>> as Parse<CharAtom>>::parse_all(src)?;
    Ok(v.into_iter().map(|l| (l.a.n.value, l.b.n.value)).collect())
}

#[test]
fn end_line_ends_each_line() {
    let two = vec![("0".into(), "1".into()), ("2".into(), "3".into())];
    assert_eq!(lines("ADD r0 r1\nADD r2 r3\n").unwrap(), two);
    assert_eq!(
        lines("ADD r0 r1\nADD r2 r3").unwrap(),
        two,
        "no final newline"
    );
    assert_eq!(lines("ADD r0 r1\r\nADD r2 r3\r\n").unwrap(), two);
    assert_eq!(
        lines("ADD r0 r1 \t\nADD r2 r3 \t").unwrap(),
        two,
        "spaces and tabs before a newline and before the end"
    );
    assert_eq!(
        lines("\n  ADD r0 r1\n\n\n  ADD r2 r3\n\n").unwrap(),
        two,
        "blank lines are skipped between items and around the whole"
    );
}

#[test]
fn end_line_rejects_two_on_one_line() {
    let e = <Line<Text> as Parse<CharAtom>>::parse("ADD r0 r1 ADD r2 r3")
        .err()
        .unwrap();
    assert!(
        matches!(
            e,
            ParseError::Expected {
                what: "end of line",
                ..
            }
        ),
        "{e:?}"
    );
    assert_eq!(at(&e), (1, 11), "at the second `ADD`");

    // The first line fails, so the `Vec` stops before it, and `End` fails at the start.
    let v: Vec<Line<Text>> = Parse::parse("ADD r0 r1 ADD r2 r3").unwrap();
    assert!(v.is_empty());
    let e = lines("ADD r0 r1 ADD r2 r3").unwrap_err();
    assert_eq!(at(&e), (1, 1));
    assert!(lines("ADD r0 r1\nADD r2 r3 ADD r4 r5\n").is_err());
}

#[derive(Parse)]
struct Loose<S> {
    _op: Token![S => ADD],
    _a: Reg<S>,
    _end: EndLine,
}

/// Without `#[joint]` the derive skips the newline, so `EndLine` sees the next line and fails.
#[test]
fn end_line_needs_joint() {
    let e = <Loose<Text> as Parse<CharAtom>>::parse("ADD r0\nADD r1")
        .err()
        .unwrap();
    assert_eq!(at(&e), (2, 1));
}

/// It takes one newline, and on failure gives back the spaces it skipped.
#[test]
fn end_line_consumes_only_on_success() {
    let mut s = Stream::new(" \n\nx".into());
    EndLine::parse_stream(&mut s).unwrap();
    assert_eq!(s.next().map(|a| a.slot), Some('\n'));
    let mut s = Stream::new(" \t x".into());
    assert!(EndLine::parse_stream(&mut s).is_err());
    assert_eq!(s.next().map(|a| a.slot), Some(' '));
    <EndLine as Parse<CharAtom>>::parse("").unwrap();
    <EndLine as Parse<CharAtom>>::parse("  \r").unwrap();
}

#[test]
fn end_line_over_bytes() {
    let v = <Vec<Line<syan::source::bytes::Span>> as Parse<ByteAtom>>::parse_all(
        &b"ADD r0 r1\r\nADD r2 r3"[..],
    )
    .unwrap();
    assert_eq!(v.len(), 2);
    assert!(
        <Vec<Line<syan::source::bytes::Span>> as Parse<ByteAtom>>::parse_all(
            &b"ADD r0 r1 ADD r2 r3"[..]
        )
        .is_err()
    );
}

/// A stream of bare atoms, with no span.
struct Bare<T>(Tape<std::vec::IntoIter<T>>);

impl<T> Bare<T> {
    fn new(src: impl IntoIterator<Item = T>) -> Self {
        Self(Tape::new(src.into_iter().collect::<Vec<_>>().into_iter()))
    }
}

impl<T: Copy + Into<char>> ParseStream for Bare<T> {
    type Atom = T;
    type Error = std::convert::Infallible;
    fn next(&mut self) -> Option<T> {
        self.0.next()
    }
    fn peek(&mut self) -> Option<&T> {
        self.0.peek()
    }
    fn push(&mut self, atom: T) {
        self.0.push(atom)
    }
    fn checkpoint_raw(&mut self) -> u64 {
        self.0.checkpoint()
    }
    fn rollback_raw(&mut self, raw: u64) {
        self.0.rollback(raw)
    }
    fn commit_raw(&mut self, raw: u64) {
        self.0.commit(raw)
    }
    fn get_error(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn skip_sep(&mut self) -> bool {
        let mut skipped = false;
        while self.0.peek().is_some_and(|&a| a.into().is_whitespace()) {
            self.0.next();
            skipped = true;
        }
        skipped
    }
}

#[test]
fn end_line_over_bare_atoms() {
    let mut s = Bare::new(" \t\r\nx".chars());
    EndLine::parse_stream(&mut s).unwrap();
    assert_eq!(s.next(), Some('x'));
    let mut s = Bare::new(" x".chars());
    assert!(EndLine::parse_stream(&mut s).is_err());
    assert_eq!(s.next(), Some(' '));

    let mut s = Bare::new(b" \r\nx".iter().copied());
    EndLine::parse_stream(&mut s).unwrap();
    assert_eq!(s.next(), Some(b'x'));
    assert!(EndLine::parse_stream(&mut Bare::new(*b"\t")).is_ok());
    assert!(EndLine::parse_stream(&mut Bare::new(*b" x")).is_err());
}

/// No text sink can print a `Token!` here, so only `EndLine` itself is round-tripped.
#[test]
fn end_line_unparses_to_a_newline() {
    let mut out: Vec<CharAtom> = Vec::new();
    (Begin, EndLine, End).unparse(&mut (&mut out)).unwrap();
    let text: String = out.iter().map(|a| a.slot).collect();
    assert_eq!(text, "\n");
    <(Begin, EndLine, End) as Parse<CharAtom>>::parse_all(text).unwrap();

    let mut out: Vec<ByteAtom> = Vec::new();
    EndLine.unparse(&mut (&mut out)).unwrap();
    assert_eq!(out.iter().map(|a| a.slot).collect::<Vec<_>>(), b"\n");

    let mut out: Vec<char> = Vec::new();
    Unparse::<char>::unparse(&EndLine, &mut (&mut out)).unwrap();
    assert_eq!(out, ['\n']);
    let mut out: Vec<u8> = Vec::new();
    Unparse::<u8>::unparse(&EndLine, &mut (&mut out)).unwrap();
    assert_eq!(out, b"\n");
}
