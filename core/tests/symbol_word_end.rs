//! A `Token!` that ends in a letter, a digit or `_` matches only a whole word on a text source:
//! `Token![S => ADD]` does not match the front of `ADDI`. `Symbol!` matches the characters only,
//! and a `Token!` that ends in punctuation has no check.

use syan::error::ParseError;
use syan::parse::Parse;
use syan::span::WithSpan;
use syan::symbol::chars::Char;
use syan::symbol::{Symbol, Token};
use syan_literal::Integer;

type Text = syan::source::string::Span;
type CharAtom = WithSpan<char, Text>;

/// A register such as `r0`: the `r` is a `Symbol!`, so it may touch the number after it.
#[derive(Parse)]
struct Reg<S> {
    _r: WithSpan<Symbol![r], S>,
    #[joint]
    n: Integer,
}

type Add = Token![Text => ADD];

/// `ADD` as characters only, with a span.
type PlainAdd<S> = WithSpan<Symbol![ADD], S>;

fn add(src: &str) -> Result<Add, ParseError<Text>> {
    Parse::parse(src)
}

/// The error a word end reports: the next atom should have been a space, not a word character.
fn wants_a_space<S>(e: &ParseError<S>) -> bool {
    matches!(
        e,
        ParseError::Spacing {
            want_joint: false,
            ..
        }
    )
}

#[test]
fn token_does_not_match_the_front_of_a_longer_word() {
    let e = add("ADDI").unwrap_err();
    assert!(wants_a_space(&e), "{e:?}");
    assert_eq!((e.span().line, e.span().col, e.span().loc), (1, 4, 3));
    assert!(add("ADD_").is_err(), "`_` continues a word");
    assert!(add("ADD0").is_err(), "a digit continues a word");
    assert!(add("ADDé").is_err(), "a non-ASCII letter continues a word");
}

#[test]
fn symbol_matches_the_front_of_a_longer_word() {
    #[derive(Parse)]
    struct AddThenI<S> {
        _add: PlainAdd<S>,
        #[joint]
        _i: WithSpan<Char!(I), S>,
    }

    assert!(Parse::parse("ADDI").map(|_: Symbol![ADD]| ()).is_ok());
    assert!(<AddThenI<Text> as Parse<CharAtom>>::parse_all("ADDI").is_ok());
    assert!(add("ADDI").is_err());
}

#[test]
fn token_matches_before_the_end_a_space_or_punctuation() {
    assert!(add("ADD").is_ok(), "end of input passes");
    assert!(add("ADD r0").is_ok());
    assert!(add("ADD,").is_ok());
    assert!(add("ADD+").is_ok());
}

/// The check looks at the next atom and consumes nothing, so the next field starts right there.
#[test]
fn the_check_consumes_nothing() {
    #[derive(Parse)]
    struct AddReg<S> {
        _op: Token![S => ADD],
        dst: Reg<S>,
    }

    #[derive(Parse)]
    struct AddComma<S> {
        _op: Token![S => ADD],
        #[joint]
        _comma: Token![S => ,],
    }

    let a = <AddReg<Text> as Parse<CharAtom>>::parse_all("ADD r0").unwrap();
    assert_eq!(a.dst.n.value, "0");
    assert!(<AddComma<Text> as Parse<CharAtom>>::parse_all("ADD,").is_ok());
    assert_eq!(add("ADD,").unwrap().span.col, 3, "the span ends at the `D`");
}

mod alternatives {
    use super::*;

    #[derive(Parse)]
    enum ShortFirst<S> {
        Add(Token![S => ADD]),
        Addi(Token![S => ADDI]),
    }

    #[derive(Parse)]
    enum LongFirst<S> {
        Addi(Token![S => ADDI]),
        Add(Token![S => ADD]),
    }

    /// The operand comes after the enum, so a variant that matched too little is never retried.
    #[derive(Parse)]
    struct Inst<Op, S> {
        op: Op,
        _dst: Reg<S>,
    }

    #[derive(Parse)]
    enum ShortFirstWithReg<S> {
        Add {
            _op: Token![S => ADD],
            _dst: Reg<S>,
        },
        Addi {
            _op: Token![S => ADDI],
            _dst: Reg<S>,
        },
    }

    #[derive(Parse)]
    enum LongFirstWithReg<S> {
        Addi {
            _op: Token![S => ADDI],
            _dst: Reg<S>,
        },
        Add {
            _op: Token![S => ADD],
            _dst: Reg<S>,
        },
    }

    fn parse<T: Parse<CharAtom>>(src: &str) -> T {
        T::parse_all(src).unwrap_or_else(|e| panic!("{src:?}: {e}"))
    }

    #[test]
    fn operand_after_the_enum() {
        let i: Inst<ShortFirst<Text>, Text> = parse("ADDI r0");
        assert!(matches!(i.op, ShortFirst::Addi(_)));
        let i: Inst<ShortFirst<Text>, Text> = parse("ADD r0");
        assert!(matches!(i.op, ShortFirst::Add(_)));

        let i: Inst<LongFirst<Text>, Text> = parse("ADDI r0");
        assert!(matches!(i.op, LongFirst::Addi(_)));
        let i: Inst<LongFirst<Text>, Text> = parse("ADD r0");
        assert!(matches!(i.op, LongFirst::Add(_)));
    }

    #[test]
    fn operand_in_the_same_variant() {
        use LongFirstWithReg as Long;
        use ShortFirstWithReg as Short;
        assert!(matches!(parse("ADDI r0"), Short::<Text>::Addi { .. }));
        assert!(matches!(parse("ADD r0"), Short::<Text>::Add { .. }));
        assert!(matches!(parse("ADDI r0"), Long::<Text>::Addi { .. }));
        assert!(matches!(parse("ADD r0"), Long::<Text>::Add { .. }));
    }
}

/// Only the last character of the whole token decides, so the check runs once, at its end.
#[test]
fn the_check_runs_after_the_whole_token() {
    fn r0(src: &str) -> bool {
        Parse::parse(src).map(|_: Token![Text => r 0]| ()).is_ok()
    }
    assert!(r0("r0"));
    assert!(r0("r0,"));
    assert!(!r0("r01"));

    fn dotted(src: &str) -> bool {
        Parse::parse(src).map(|_: Token![Text => a.b]| ()).is_ok()
    }
    assert!(dotted("a.b"));
    assert!(dotted("a.b c"));
    assert!(!dotted("a.bc"));
}

#[test]
fn punctuation_has_no_check() {
    #[derive(Parse)]
    struct Arrow<S> {
        _minus: Token![S => -],
        #[joint]
        _gt: Token![S => >],
    }

    #[derive(Parse)]
    struct Semis<S> {
        _a: Token![S => ;],
        #[joint]
        _b: Token![S => ;],
    }

    #[derive(Parse)]
    struct Assign<S> {
        _name: Token![S => x],
        #[joint]
        _eq: Token![S => =],
        #[joint]
        value: Integer,
    }

    assert!(<Arrow<Text> as Parse<CharAtom>>::parse_all("->").is_ok());
    assert!(<Semis<Text> as Parse<CharAtom>>::parse_all(";;").is_ok());
    assert!(Parse::parse("+x").map(|_: Token![Text => +]| ()).is_ok());
    assert!(Parse::parse("->x").map(|_: Token![Text => ->]| ()).is_ok());
    let a = <Assign<Text> as Parse<CharAtom>>::parse_all("x=1").unwrap();
    assert_eq!(a.value.value, "1");
}

#[test]
fn a_glued_letter_is_a_symbol() {
    let r = <Reg<Text> as Parse<CharAtom>>::parse_all("r0").unwrap();
    assert_eq!(r.n.value, "0");
    assert!(Parse::parse("r0").map(|_: Token![Text => r]| ()).is_err());
}

/// The wrapper is invisible in `Debug`: a word-ending `Token!` prints as the plain symbol does.
#[test]
fn debug_matches_the_plain_symbol() {
    let token = add("ADD").unwrap();
    let plain: PlainAdd<Text> = Parse::parse("ADD").unwrap();
    assert_eq!(format!("{token:?}"), format!("{plain:?}"));
}

#[cfg(feature = "serde")]
#[test]
fn serde_matches_the_plain_symbol() {
    let token = add("ADD").unwrap();
    let plain: PlainAdd<Text> = Parse::parse("ADD").unwrap();
    let json = serde_json::to_string(&token).unwrap();
    assert_eq!(json, serde_json::to_string(&plain).unwrap());
    let back: Add = serde_json::from_str(&json).unwrap();
    assert_eq!(back.span.col, 3);
}

#[test]
fn byte_source() {
    type Bytes = syan::source::bytes::Span;

    type Add = Token![Bytes => ADD];

    fn add(src: &[u8]) -> Result<Add, ParseError<Bytes>> {
        Parse::parse(src)
    }

    let e = add(b"ADDI").unwrap_err();
    assert!(wants_a_space(&e), "{e:?}");
    assert_eq!(e.span().col, 4);
    assert!(add(b"ADD_").is_err());
    assert!(add(b"ADD").is_ok());
    assert!(add(b"ADD r0").is_ok());
    assert!(add(b"ADD,").is_ok());
    assert!(add(b"ADD+").is_ok());
    assert!(
        add(b"ADD\xC3\xA9").is_ok(),
        "non-ASCII bytes do not continue a word"
    );

    assert!(Parse::parse(&b"ADDI"[..]).map(|_: Symbol![ADD]| ()).is_ok());
    assert!(Parse::parse(&b"r0"[..])
        .map(|_: Token![Bytes => r 0]| ())
        .is_ok());
    assert!(Parse::parse(&b"r01"[..])
        .map(|_: Token![Bytes => r 0]| ())
        .is_err());
    assert!(Parse::parse(&b"->"[..])
        .map(|_: Token![Bytes => -]| ())
        .is_ok());
}

#[cfg(feature = "proc_macro2")]
mod token_source {
    use super::*;
    use proc_macro2::{TokenStream, TokenTree};
    use syan::parse::Unparse;

    type Tokens = syan::source::proc_macro2::Span;

    fn parses<T: Parse<TokenTree>>(src: &str) -> bool {
        let ts: TokenStream = src.parse().unwrap();
        T::parse(ts).is_ok()
    }

    #[derive(Parse)]
    enum ShortFirst<S> {
        Add(Token![S => ADD]),
        Addi(Token![S => ADDI]),
    }

    #[derive(Parse)]
    enum LongFirst<S> {
        Addi(Token![S => ADDI]),
        Add(Token![S => ADD]),
    }

    /// A token atom is a whole `Ident` already, so the token compares whole tokens.
    #[test]
    fn token_compares_whole_tokens() {
        assert!(parses::<Token![Tokens => ADD]>("ADD"));
        assert!(parses::<Token![Tokens => ADD]>("ADD r0"));
        assert!(parses::<Token![Tokens => ADD]>("ADD,"));
        assert!(!parses::<Token![Tokens => ADD]>("ADDI"));
        assert!(parses::<Token![Tokens => r 0]>("r0"));
        assert!(!parses::<Token![Tokens => r 0]>("r01"));
    }

    #[test]
    fn alternatives_in_either_order() {
        let ts: TokenStream = "ADDI".parse().unwrap();
        assert!(matches!(
            ShortFirst::<Tokens>::parse(ts),
            Ok(ShortFirst::Addi(_))
        ));
        let ts: TokenStream = "ADD".parse().unwrap();
        assert!(matches!(
            ShortFirst::<Tokens>::parse(ts),
            Ok(ShortFirst::Add(_))
        ));
        let ts: TokenStream = "ADDI".parse().unwrap();
        assert!(matches!(
            LongFirst::<Tokens>::parse(ts),
            Ok(LongFirst::Addi(_))
        ));
        let ts: TokenStream = "ADD".parse().unwrap();
        assert!(matches!(
            LongFirst::<Tokens>::parse(ts),
            Ok(LongFirst::Add(_))
        ));
    }

    #[test]
    fn unparse_writes_the_token() {
        let ts: TokenStream = "ADD".parse().unwrap();
        let add: Token![Tokens => ADD] = Parse::parse(ts).unwrap();
        let mut out = TokenStream::new();
        add.unparse(&mut out).unwrap();
        assert_eq!(out.to_string(), "ADD");
    }
}
