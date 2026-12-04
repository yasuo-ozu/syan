//! What a failed parse says.
//!
//! A symbol fails as a whole, at its start. An enum whose alternatives all fail reports one flat
//! list of what it expected, keeping only the alternatives that got furthest in. `Display` prints one
//! position and that list, as in ``1:1: expected `ADD` | `SUB` | `MUL` | `LOAD_IMM` ``.

use syan::error::{Error, ParseError};
use syan::literal::Integer;
use syan::parse::Parse;
use syan::source::string::Span;
use syan::span::WithSpan;
use syan::symbol::{chars, Token};
use type_macro_derive_tricks::macro_derive;

#[macro_derive(Parse, Debug)]
pub enum Op<S> {
    Add(Token![S => ADD]),
    Sub(Token![S => SUB]),
    Mul(Token![S => MUL]),
    LoadImm(Token![S => LOAD_IMM]),
}

#[macro_derive(Parse, Debug)]
pub struct Inst<S> {
    pub op: Op<S>,
    pub operand: Integer,
}

fn error<T: Parse<WithSpan<char, Span>, Error = ParseError<Span>> + std::fmt::Debug>(
    src: &str,
) -> ParseError<Span> {
    T::parse(src).unwrap_err()
}

#[test]
fn a_keyword_that_matches_only_in_part_fails_at_its_start() {
    let e = error::<Inst<Span>>("LOAD_REG 1");
    assert_eq!(
        e.to_string(),
        "1:1: expected `ADD` | `SUB` | `MUL` | `LOAD_IMM`"
    );
    assert_eq!(e.span().loc, 0);
    // Every alternative is a whole-symbol failure, all at the start.
    assert_eq!(e.alternatives().len(), 4);
    assert!(e
        .alternatives()
        .iter()
        .all(|a| matches!(a, ParseError::Symbol { .. }) && a.span().loc == 0));
}

#[test]
fn no_keyword_matches() {
    assert_eq!(
        error::<Inst<Span>>("DIV 1").to_string(),
        "1:1: expected `ADD` | `SUB` | `MUL` | `LOAD_IMM`"
    );
}

#[test]
fn an_operand_failure_after_a_keyword_reports_only_the_operand() {
    let e = error::<Inst<Span>>("ADD x");
    assert_eq!(e.to_string(), "1:5: expected an integer literal");
    assert!(matches!(e, ParseError::Literal { .. }), "{e:?}");
}

/// The same, when the keyword and the operand are one alternative of a larger enum: the other
/// alternatives failed at the keyword, which is not as far in, so they are dropped.
#[macro_derive(Parse, Debug)]
pub enum Line<S> {
    Add {
        op: Token![S => ADD],
        dst: Integer,
        src: Integer,
    },
    Pop {
        op: Token![S => POP],
        dst: Integer,
    },
}

#[test]
fn the_furthest_alternative_wins() {
    let e = error::<Line<Span>>("POP x");
    assert_eq!(e.to_string(), "1:5: expected an integer literal");
    assert!(
        e.alternatives().is_empty(),
        "one survivor is unwrapped: {e:?}"
    );

    let e = error::<Line<Span>>("ADD 1 ;");
    assert_eq!(e.to_string(), "1:7: expected an integer literal");
}

#[macro_derive(Parse, Debug)]
pub enum Outer<S> {
    Op(Op<S>),
    Nop(Token![S => NOP]),
    // `ADD` again, through a different path: printed once.
    AlsoAdd(Token![S => ADD], Token![S => ADD]),
}

#[test]
fn a_nested_enum_is_flattened_and_repeats_dropped() {
    let e = error::<Outer<Span>>("DIV");
    assert_eq!(
        e.to_string(),
        "1:1: expected `ADD` | `SUB` | `MUL` | `LOAD_IMM` | `NOP`"
    );
    // One flat list: the nested `Op` contributed its four alternatives, not an aggregate.
    assert_eq!(e.alternatives().len(), 6);
    assert!(!e
        .alternatives()
        .iter()
        .any(|a| matches!(a, ParseError::Alternatives { .. })));
}

#[macro_derive(Parse, Debug)]
pub enum Mixed<S> {
    Semi(Token![S => ;]),
    Int(Integer),
}

#[test]
fn mixed_kinds_read_as_one_list() {
    assert_eq!(
        error::<Mixed<Span>>("x").to_string(),
        "1:1: expected `;` | an integer literal"
    );
}

#[test]
fn a_single_character_names_the_character() {
    let e = error::<WithSpan<chars::OpenBracket, Span>>("x");
    assert_eq!(e.to_string(), "1:1: expected `[`");
}

/// A span type that cannot order its positions: no alternative may be dropped.
#[derive(Clone, Debug, Default, PartialEq)]
struct Unordered(usize);

impl syan::span::Span for Unordered {
    fn migrate(self, other: Self) -> Self {
        if other.0 > self.0 {
            other
        } else {
            self
        }
    }
}

#[test]
fn a_span_without_cmp_pos_keeps_every_alternative() {
    let alts = vec![
        ParseError::expected(Unordered(0), "`a`"),
        ParseError::expected(Unordered(5), "`b`"),
    ];
    let e = ParseError::from_alternatives(alts);
    assert_eq!(e.alternatives().len(), 2);
    assert_eq!(e.to_string(), "Unordered(5): expected `a` | `b`");

    // The same two at text positions: only the further one is left, unwrapped.
    let at = |loc| Span {
        line: 1,
        col: loc + 1,
        loc,
    };
    let e = ParseError::from_alternatives(vec![
        ParseError::expected(at(0), "`a`"),
        ParseError::expected(at(5), "`b`"),
    ]);
    assert!(e.alternatives().is_empty());
    assert_eq!(e.to_string(), "1:6: expected `b`");
}

#[cfg(feature = "proc_macro2")]
#[test]
fn the_token_source_names_the_symbol_too() {
    type TokenSpan = syan::source::proc_macro2::Span;
    let tokens: proc_macro2::TokenStream = "LOAD_REG 1".parse().unwrap();
    let e = Inst::<TokenSpan>::parse(tokens).unwrap_err();
    // A token span cannot be ordered, so nothing is dropped; here every alternative failed on the
    // same token anyway.
    assert!(
        e.to_string()
            .ends_with(": expected `ADD` | `SUB` | `MUL` | `LOAD_IMM`"),
        "{e}"
    );
    assert!(e
        .alternatives()
        .iter()
        .all(|a| matches!(a, ParseError::Symbol { .. })));
}
