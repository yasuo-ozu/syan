use syan::parse::{IntoParseStream, Parse, ParseStream};
use syan::source::string::{Span, Stream};
use syan::span::{Span as SpanTrait, WithSpan};
use syan::symbol::{chars, Symbol};

/// `migrate` covers both, in either order: the earlier start and the later end.
#[test]
fn test_span_migrate() {
    let span1 = Span::at(1, 5, 5);
    let span2 = Span::at(2, 3, 10);

    for result in [
        span1.clone().migrate(span2.clone()),
        span2.clone().migrate(span1.clone()),
    ] {
        assert_eq!(
            (result.line, result.col, result.loc),
            (1, 5, 5),
            "the start"
        );
        assert_eq!(
            (result.end_line, result.end_col, result.end_loc),
            (2, 3, 10),
            "the end"
        );
    }
}

/// The unset span is no position, so `migrate` ignores it. The derived `Spanned` fold starts from it.
#[test]
fn test_span_migrate_with_the_unset_span() {
    let real = Span::at(3, 7, 42);
    for result in [
        Span::default().migrate(real.clone()),
        real.clone().migrate(Span::default()),
    ] {
        assert_eq!((result.line, result.col, result.loc), (3, 7, 42));
        assert_eq!(
            (result.end_line, result.end_col, result.end_loc),
            (3, 7, 42)
        );
    }
    assert!(Span::default().is_unset());
    assert!(!real.is_unset());
}

/// `farthest` keeps the one that got further, and the first on a tie. `ParseError` uses it.
#[test]
fn test_span_farthest() {
    let span1 = Span::at(1, 5, 5);
    let span2 = Span::at(2, 3, 10);
    assert_eq!(span1.clone().farthest(span2.clone()).loc, 10);
    assert_eq!(span2.farthest(span1).loc, 10);

    let a = Span::at(1, 5, 10);
    let b = Span::at(2, 3, 10);
    assert_eq!(
        a.clone().farthest(b.clone()).col,
        5,
        "a tie keeps the first"
    );
    assert_eq!(b.farthest(a).col, 3);
}

#[test]
fn test_stream_empty_string() {
    let mut stream = Stream::new("".to_string());
    assert!(stream.next().is_none());
    assert!(stream.peek().is_none());
}

#[test]
fn test_stream_multiple_chars() {
    let mut stream = Stream::new("abc".to_string());

    let atom1 = stream.next().unwrap();
    assert_eq!(atom1.slot, 'a');
    assert_eq!(atom1.span.line, 1);
    assert_eq!(atom1.span.col, 1);
    assert_eq!(atom1.span.loc, 0);

    let atom2 = stream.next().unwrap();
    assert_eq!(atom2.slot, 'b');
    assert_eq!(atom2.span.line, 1);
    assert_eq!(atom2.span.col, 2);
    assert_eq!(atom2.span.loc, 1);

    let atom3 = stream.next().unwrap();
    assert_eq!(atom3.slot, 'c');
    assert_eq!(atom3.span.line, 1);
    assert_eq!(atom3.span.col, 3);
    assert_eq!(atom3.span.loc, 2);

    assert!(stream.next().is_none());
}

#[test]
fn test_stream_peek() {
    let mut stream = Stream::new("abc".to_string());

    // Peek should show first char without consuming
    let peeked = stream.peek().unwrap();
    assert_eq!(peeked.slot, 'a');
    assert_eq!(peeked.span.line, 1);
    assert_eq!(peeked.span.col, 1);
    assert_eq!(peeked.span.loc, 0);

    // Peek again should show same char
    let peeked2 = stream.peek().unwrap();
    assert_eq!(peeked2.slot, 'a');

    // Next should return the peeked char
    let atom = stream.next().unwrap();
    assert_eq!(atom.slot, 'a');

    // Now peek should show next char
    let peeked3 = stream.peek().unwrap();
    assert_eq!(peeked3.slot, 'b');
}

#[test]
fn test_stream_push() {
    let mut stream = Stream::new("bc".to_string());

    let pushed_atom = WithSpan {
        slot: 'a',
        span: Span::at(1, 0, 0),
    };

    stream.push(pushed_atom);

    // Should get the pushed atom first
    let atom = stream.next().unwrap();
    assert_eq!(atom.slot, 'a');
    assert_eq!(atom.span.line, 1);
    assert_eq!(atom.span.col, 0);
    assert_eq!(atom.span.loc, 0);

    // Then the original string chars
    let atom2 = stream.next().unwrap();
    assert_eq!(atom2.slot, 'b');

    let atom3 = stream.next().unwrap();
    assert_eq!(atom3.slot, 'c');
}

#[test]
fn test_stream_skip_sep() {
    // Text has no separator atoms, so `skip_sep` skips nothing and reports nothing skipped.
    let mut stream = Stream::new("test".to_string());
    assert!(!stream.skip_sep());
    assert_eq!(stream.next().unwrap().slot, 't');
}

#[test]
fn test_parse_char_classes() {
    // One ok + one err assert per token class (all share one `impl_parse_for_char!`-generated
    // body), plus two empty-string errors.
    assert!(Symbol::<chars::_a>::parse("a".to_string()).is_ok());
    assert!(Symbol::<chars::_a>::parse("b".to_string()).is_err());

    assert!(Symbol::<chars::_A>::parse("A".to_string()).is_ok());
    assert!(Symbol::<chars::_A>::parse("B".to_string()).is_err());

    assert!(Symbol::<chars::_0>::parse("0".to_string()).is_ok());
    assert!(Symbol::<chars::_0>::parse("1".to_string()).is_err());

    assert!(Symbol::<chars::Plus>::parse("+".to_string()).is_ok());
    assert!(Symbol::<chars::Plus>::parse("-".to_string()).is_err());

    assert!(Symbol::<chars::OpenParen>::parse("(".to_string()).is_ok());
    assert!(Symbol::<chars::OpenParen>::parse(")".to_string()).is_err());

    assert!(Symbol::<chars::__>::parse("_".to_string()).is_ok());
    assert!(Symbol::<chars::__>::parse("a".to_string()).is_err());

    assert!(Symbol::<chars::_a>::parse("".to_string()).is_err());
    assert!(Symbol::<chars::Plus>::parse("".to_string()).is_err());
}

#[test]
fn test_parse_with_newlines_and_spaces() {
    // Test parsing chars from multi-line strings
    let mut stream = Stream::new("a\n b\tc".to_string());

    // Parse 'a'
    let result = Symbol::<chars::_a>::parse_stream(&mut stream);
    assert!(result.is_ok());

    // Parse newline
    let atom = stream.next().unwrap();
    assert_eq!(atom.slot, '\n');

    // Parse space
    let result = Symbol::<chars::Space>::parse_stream(&mut stream);
    assert!(result.is_ok());

    // Parse 'b'
    let result = Symbol::<chars::_b>::parse_stream(&mut stream);
    assert!(result.is_ok());
}

#[test]
fn test_parse_pushback_functionality() {
    let input = "abc".to_string();
    let mut stream = input.into_parse_stream();

    // Try to parse 'b' (should fail)
    let result = Symbol::<chars::_b>::parse_stream(&mut stream);
    assert!(result.is_err());

    // The 'a' should have been pushed back, so we can parse it now
    let result = Symbol::<chars::_a>::parse_stream(&mut stream);
    assert!(result.is_ok());

    // Now we can parse 'b'
    let result = Symbol::<chars::_b>::parse_stream(&mut stream);
    assert!(result.is_ok());

    // And finally 'c'
    let result = Symbol::<chars::_c>::parse_stream(&mut stream);
    assert!(result.is_ok());
}

#[test]
fn test_multiline_position_tracking() {
    let input = "line1\nline2\n\nline4".to_string();
    let mut stream = input.into_parse_stream();

    // First line
    let atom = stream.next().unwrap(); // 'l'
    assert_eq!(atom.span.line, 1);
    assert_eq!(atom.span.col, 1);
    assert_eq!(atom.span.loc, 0);

    stream.next(); // 'i'
    stream.next(); // 'n'
    stream.next(); // 'e'

    let atom = stream.next().unwrap(); // '1'
    assert_eq!(atom.span.line, 1);
    assert_eq!(atom.span.col, 5);
    assert_eq!(atom.span.loc, 4);

    let atom = stream.next().unwrap(); // '\n'
    assert_eq!(atom.span.line, 1);
    assert_eq!(atom.span.col, 6);
    assert_eq!(atom.span.loc, 5);

    // Second line
    let atom = stream.next().unwrap(); // 'l'
    assert_eq!(atom.span.line, 2);
    assert_eq!(atom.span.col, 1);
    assert_eq!(atom.span.loc, 6);

    stream.next(); // 'i'
    stream.next(); // 'n'
    stream.next(); // 'e'
    stream.next(); // '2'
    stream.next(); // '\n'

    // Empty line (just newline)
    let atom = stream.next().unwrap(); // '\n'
    assert_eq!(atom.span.line, 3);
    assert_eq!(atom.span.col, 1);
    assert_eq!(atom.span.loc, 12);

    // Fourth line
    let atom = stream.next().unwrap(); // 'l'
    assert_eq!(atom.span.line, 4);
    assert_eq!(atom.span.col, 1);
    assert_eq!(atom.span.loc, 13);
}

#[test]
fn test_skip_sep_consumes_whitespace_run() {
    let mut stream = Stream::new("  \t\n x".to_string());
    assert!(stream.skip_sep(), "a run of whitespace is a separator");
    assert_eq!(stream.next().unwrap().slot, 'x');
    // nothing left to skip before EOF
    assert!(!stream.skip_sep());
}

#[test]
fn test_skip_sep_is_idempotent_when_adjacent() {
    let mut stream = Stream::new("ab".to_string());
    assert!(!stream.skip_sep());
    assert!(!stream.skip_sep());
    assert_eq!(stream.next().unwrap().slot, 'a');
}

#[test]
fn test_into_parse_stream_for_str() {
    assert!(Symbol::<chars::_a>::parse("a").is_ok());
    assert!(Symbol::<chars::_a>::parse("b").is_err());
}
