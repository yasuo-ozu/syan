//! The iterator source: atoms an external lexer already produced, parsed as they stand.
//!
//! The atom here is a token enum of the test's own, carrying a text position, so nothing below can
//! lean on the `char` machinery the text source shares with `Symbol!`. Every leaf is hand-written in
//! the next-then-push-back-on-mismatch idiom a downstream lexer's leaves would use.

use std::cell::Cell;
use std::rc::Rc;

use syan::error::ParseError;
use syan::parse::{Parse, ParseStream};
use syan::source::iter::Stream;
use syan::source::string::Span;
use syan::span::WithSpan;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(&'static str),
    Num(i64),
    Eq,
    LParen,
    RParen,
    /// Whitespace a lexer chose to keep. Only a separator when the stream is told so.
    Ws,
}

type Atom = WithSpan<Tok, Span>;

/// Tokens on one line, each a column apart, so an error's span says which token it blames.
fn toks(tokens: impl IntoIterator<Item = Tok>) -> Vec<Atom> {
    tokens
        .into_iter()
        .enumerate()
        .map(|(i, slot)| WithSpan {
            slot,
            span: Span {
                line: 1,
                col: i + 1,
                loc: i,
            },
        })
        .collect()
}

fn is_ws(atom: &Atom) -> bool {
    atom.slot == Tok::Ws
}

/// Read one token with `pick`, or push it back and fail with `what`.
fn leaf<S, T>(
    stream: &mut S,
    what: &'static str,
    pick: impl FnOnce(&Tok) -> Option<T>,
) -> Result<T, ParseError<Span>>
where
    S: ParseStream<Atom = Atom>,
{
    match stream.next() {
        Some(atom) => match pick(&atom.slot) {
            Some(value) => Ok(value),
            None => {
                let span = atom.span.clone();
                stream.push(atom);
                Err(ParseError::expected(span, what))
            }
        },
        None => Err(ParseError::eof(Span::default())),
    }
}

#[derive(Debug, PartialEq)]
struct Ident(&'static str);

impl Parse<Atom> for Ident {
    type Error = ParseError<Span>;

    fn parse_stream<S: ParseStream<Atom = Atom>>(stream: &mut S) -> Result<Self, Self::Error> {
        leaf(stream, "an identifier", |t| match t {
            Tok::Ident(name) => Some(Ident(name)),
            _ => None,
        })
    }
}

#[derive(Debug, PartialEq)]
struct Num(i64);

impl Parse<Atom> for Num {
    type Error = ParseError<Span>;

    fn parse_stream<S: ParseStream<Atom = Atom>>(stream: &mut S) -> Result<Self, Self::Error> {
        leaf(stream, "a number", |t| match t {
            Tok::Num(n) => Some(Num(*n)),
            _ => None,
        })
    }
}

/// The punctuation tokens, one unit type each.
macro_rules! punct {
    ($($name:ident => $what:literal),* $(,)?) => {$(
        #[derive(Debug, PartialEq)]
        struct $name;

        impl Parse<Atom> for $name {
            type Error = ParseError<Span>;

            fn parse_stream<S: ParseStream<Atom = Atom>>(stream: &mut S) -> Result<Self, Self::Error> {
                leaf(stream, $what, |t| (*t == Tok::$name).then_some($name))
            }
        }
    )*};
}

punct! {
    Eq => "`=`",
    LParen => "`(`",
    RParen => "`)`",
}

// ---------------------------------------------------------------------------------------------
// A `Vec` parses as it stands
// ---------------------------------------------------------------------------------------------

#[test]
fn a_vec_of_atoms_parses_directly() {
    let n: Num = Parse::parse(toks([Tok::Num(7)])).unwrap();
    assert_eq!(n, Num(7));

    let names: Vec<Ident> = Parse::parse(toks([Tok::Ident("a"), Tok::Ident("b")])).unwrap();
    assert_eq!(names, [Ident("a"), Ident("b")]);
}

#[test]
fn a_mismatch_reports_the_token_it_found() {
    let err = Num::parse(toks([Tok::Ident("x")])).unwrap_err();
    assert_eq!(
        err,
        ParseError::expected(
            Span {
                line: 1,
                col: 1,
                loc: 0
            },
            "a number"
        )
    );
}

// ---------------------------------------------------------------------------------------------
// Backtracking rewinds through the tape
// ---------------------------------------------------------------------------------------------

#[derive(Parse, Debug, PartialEq)]
struct Call {
    name: Ident,
    _open: LParen,
    arg: Num,
    _close: RParen,
}

#[derive(Parse, Debug, PartialEq)]
struct Assign {
    name: Ident,
    _eq: Eq,
    value: Num,
}

/// `Call` comes first and shares its first token with `Assign`, so on an assignment it consumes the
/// identifier, fails on `=`, and has to hand the identifier back. That identifier was *consumed*,
/// not pushed back by a leaf, so only a real rollback returns it.
#[derive(Parse, Debug, PartialEq)]
enum Stmt {
    Call(Call),
    Assign(Assign),
}

fn assignment() -> Vec<Atom> {
    toks([Tok::Ident("x"), Tok::Eq, Tok::Num(1)])
}

#[test]
fn a_failed_alternative_is_rolled_back() {
    let stmt: Stmt = Parse::parse(assignment()).unwrap();
    assert_eq!(
        stmt,
        Stmt::Assign(Assign {
            name: Ident("x"),
            _eq: Eq,
            value: Num(1),
        })
    );

    let call = toks([Tok::Ident("f"), Tok::LParen, Tok::Num(2), Tok::RParen]);
    let stmt: Stmt = Parse::parse(call).unwrap();
    assert!(matches!(
        stmt,
        Stmt::Call(Call {
            name: Ident("f"),
            arg: Num(2),
            ..
        })
    ));
}

#[test]
fn a_repetition_rewinds_its_last_failed_item() {
    // The third statement starts like one and then breaks off. `Vec` keeps the two that parsed and
    // rewinds the third, so its tokens are still there for whatever reads next.
    let mut tokens = assignment();
    tokens.extend(assignment());
    tokens.extend(toks([Tok::Ident("y"), Tok::RParen]));
    let mut stream = Stream::new(tokens);

    let stmts = Vec::<Stmt>::parse_stream(&mut stream).unwrap();
    assert_eq!(stmts.len(), 2);
    assert_eq!(stream.next().map(|a| a.slot), Some(Tok::Ident("y")));
    assert_eq!(stream.next().map(|a| a.slot), Some(Tok::RParen));
    assert_eq!(stream.next(), None);
}

// ---------------------------------------------------------------------------------------------
// A lazy iterator is pulled once per atom
// ---------------------------------------------------------------------------------------------

/// An iterator over `tokens` that counts how many atoms have been pulled from it.
fn counted(tokens: Vec<Atom>) -> (Stream<impl Iterator<Item = Atom>>, Rc<Cell<usize>>) {
    let pulls = Rc::new(Cell::new(0));
    let seen = Rc::clone(&pulls);
    let iter = tokens
        .into_iter()
        .inspect(move |_| seen.set(seen.get() + 1));
    (Stream::new(iter), pulls)
}

#[test]
fn nothing_is_pulled_before_the_parser_asks() {
    let (mut stream, pulls) = counted(assignment());
    assert_eq!(pulls.get(), 0, "construction must not touch the iterator");
    stream.peek();
    assert_eq!(pulls.get(), 1, "peek pulls exactly one atom");
    stream.peek();
    assert_eq!(pulls.get(), 1, "and a second peek reuses it");
}

#[test]
fn a_rollback_does_not_pull_again() {
    let (mut stream, pulls) = counted(assignment());
    let raw = stream.checkpoint_raw();
    stream.next();
    stream.next();
    assert_eq!(pulls.get(), 2);
    stream.rollback_raw(raw);
    assert_eq!(stream.next().map(|a| a.slot), Some(Tok::Ident("x")));
    assert_eq!(stream.next().map(|a| a.slot), Some(Tok::Eq));
    assert_eq!(pulls.get(), 2, "the rewound atoms must come from the tape");
}

#[test]
fn a_backtracking_parse_pulls_each_atom_once() {
    // Trailing tokens the parse never reaches, so an overeager pull would show in the count.
    let mut tokens = assignment();
    tokens.extend(toks([Tok::Num(9), Tok::Num(9)]));
    let (mut stream, pulls) = counted(tokens);

    let stmt = Stmt::parse_stream(&mut stream).unwrap();
    assert!(matches!(stmt, Stmt::Assign(_)));
    // `Call` pulled `x` and `=` before failing; `Assign` re-read both from the tape and pulled only
    // the `1`. A source that replayed by pulling again would have counted five.
    assert_eq!(pulls.get(), 3);
}

// ---------------------------------------------------------------------------------------------
// Separators
// ---------------------------------------------------------------------------------------------

#[test]
fn new_reports_no_separators() {
    let mut stream = Stream::new(toks([Tok::Ws, Tok::Ident("a")]));
    assert!(!stream.skip_sep());
    assert_eq!(
        stream.next().map(|a| a.slot),
        Some(Tok::Ws),
        "a stream with no separator predicate must not consume anything"
    );
    assert!(!stream.skip_sep());
}

#[test]
fn with_separator_skips_a_run_and_reports_it() {
    // A closure works as the predicate as long as it captures nothing.
    let mut stream = Stream::with_separator(toks([Tok::Ws, Tok::Ws, Tok::Ident("a")]), |a| {
        a.slot == Tok::Ws
    });
    assert!(stream.skip_sep());
    assert!(!stream.skip_sep(), "the run is gone after the first skip");
    assert_eq!(stream.next().map(|a| a.slot), Some(Tok::Ident("a")));
}

#[test]
fn a_separator_is_rewound_like_any_other_atom() {
    let mut stream = Stream::with_separator(toks([Tok::Ws, Tok::Ident("a")]), is_ws);
    let r: Result<(), ()> = stream.dup(|s| {
        assert!(s.skip_sep());
        s.next();
        Err(())
    });
    assert!(r.is_err());
    assert!(
        stream.skip_sep(),
        "the rollback must restore the skipped separator"
    );
}

#[derive(Parse, Debug)]
struct Pair {
    a: Ident,
    b: Ident,
}

#[derive(Parse)]
struct Separated {
    _a: Ident,
    #[alone]
    _b: Ident,
}

#[derive(Parse)]
struct Adjacent {
    _a: Ident,
    #[joint]
    _b: Ident,
}

fn spaced() -> Vec<Atom> {
    toks([Tok::Ws, Tok::Ident("a"), Tok::Ws, Tok::Ws, Tok::Ident("b")])
}

fn tight() -> Vec<Atom> {
    toks([Tok::Ident("a"), Tok::Ident("b")])
}

#[test]
fn separator_atoms_are_skipped_between_fields() {
    let pair = Pair::parse(Stream::with_separator(spaced(), is_ws)).unwrap();
    assert_eq!((pair.a, pair.b), (Ident("a"), Ident("b")));

    // Without the predicate the whitespace is just another token, and no leaf here accepts it.
    assert!(Pair::parse(spaced()).is_err());
}

#[test]
fn separator_atoms_are_skipped_between_repetitions() {
    // Between items only: a `Vec` leaves a leading separator to whoever placed it, as on text.
    let tokens = toks([Tok::Ident("a"), Tok::Ws, Tok::Ws, Tok::Ident("b"), Tok::Ws]);
    let mut stream = Stream::with_separator(tokens, is_ws);
    let names = Vec::<Ident>::parse_stream(&mut stream).unwrap();
    assert_eq!(names, [Ident("a"), Ident("b")]);
    // The trailing separator belonged to an item that never came, so it was rewound with it.
    assert_eq!(stream.next().map(|a| a.slot), Some(Tok::Ws));
}

#[test]
fn alone_needs_a_separator_predicate_to_ever_succeed() {
    assert!(Separated::parse(Stream::with_separator(spaced(), is_ws)).is_ok());
    assert!(
        Separated::parse(Stream::with_separator(tight(), is_ws)).is_err(),
        "#[alone] must reject adjacent tokens"
    );
    // A stream from `new` never reports a gap, so `#[alone]` fails even where the lexer saw one.
    assert!(Separated::parse(tight()).is_err());
    assert!(Separated::parse(Stream::new(tight())).is_err());
}

#[test]
fn joint_rejects_a_separator() {
    assert!(Adjacent::parse(Stream::with_separator(tight(), is_ws)).is_ok());
    let err = Adjacent::parse(Stream::with_separator(
        toks([Tok::Ident("a"), Tok::Ws, Tok::Ident("b")]),
        is_ws,
    ))
    .err()
    .unwrap();
    assert!(
        matches!(
            err,
            ParseError::Spacing {
                want_joint: true,
                ..
            }
        ),
        "{err:?}"
    );
    // With no separators a gap cannot be seen, so `#[joint]` always holds.
    assert!(Adjacent::parse(tight()).is_ok());
}

// ---------------------------------------------------------------------------------------------
// End of input
// ---------------------------------------------------------------------------------------------

#[test]
fn the_end_of_input_stays_the_end() {
    let mut stream = Stream::new(toks([Tok::Num(1)]));
    assert!(stream.next().is_some());
    assert_eq!(stream.peek(), None);
    assert_eq!(stream.next(), None);
    assert_eq!(stream.next(), None, "the stream must stay exhausted");
    assert!(!stream.skip_sep());
}

#[test]
fn trailing_separators_are_skipped_at_the_end() {
    let mut stream = Stream::with_separator(toks([Tok::Num(1), Tok::Ws, Tok::Ws]), is_ws);
    stream.next();
    assert!(stream.skip_sep());
    assert_eq!(stream.peek(), None);
    assert!(!stream.skip_sep());
}

#[test]
fn parsing_past_the_end_fails_as_end_of_input() {
    assert!(matches!(
        Num::parse(Vec::<Atom>::new()),
        Err(ParseError::Eof { .. })
    ));

    // `x =` with the value missing: the struct runs out of tokens on its last field.
    let err = Assign::parse(toks([Tok::Ident("x"), Tok::Eq]))
        .err()
        .unwrap();
    assert!(matches!(err, ParseError::Eof { .. }), "{err:?}");

    // Repetition and option succeed on empty input, with nothing in them.
    let none: Vec<Num> = Parse::parse(Vec::<Atom>::new()).unwrap();
    assert!(none.is_empty());
    let none: Option<Num> = Parse::parse(Vec::<Atom>::new()).unwrap();
    assert!(none.is_none());
}
