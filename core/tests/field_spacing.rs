//! Separator handling between derived fields.
//!
//! A plain field skips whatever separator the source reports; `#[joint]` skips nothing, and
//! `#[alone]` demands there was one. On text the separator is whitespace; on a `TokenStream` it is
//! the spacing the lexer recorded.

use syan::error::ParseError;
use syan::parse::Parse;
use syan::symbol::Token;

type Text = syan::source::string::Span;

#[derive(Parse)]
struct Plain<S> {
    _a: Token![S => x],
    _b: Token![S => y],
}

#[derive(Parse)]
struct Adjacent<S> {
    _a: Token![S => x],
    #[joint]
    _b: Token![S => y],
}

#[derive(Parse)]
struct Separated<S> {
    _a: Token![S => x],
    #[alone]
    _b: Token![S => y],
}

fn plain(src: &str) -> bool {
    Parse::parse(src).map(|_: Plain<Text>| ()).is_ok()
}
fn adjacent(src: &str) -> bool {
    Parse::parse(src).map(|_: Adjacent<Text>| ()).is_ok()
}
fn separated(src: &str) -> bool {
    Parse::parse(src).map(|_: Separated<Text>| ()).is_ok()
}

#[test]
fn plain_field_accepts_either_spacing() {
    assert!(plain("xy"));
    assert!(plain("x y"));
    assert!(plain("x    y"));
    assert!(plain("x\n\ty"));
}

/// `#[joint]` skips nothing, so a leaf after a space fails at the space, with its own error.
#[test]
fn joint_field_skips_nothing() {
    assert!(adjacent("xy"));
    let e = Parse::parse("x y").map(|_: Adjacent<Text>| ()).unwrap_err();
    assert!(matches!(e, ParseError::Expected { .. }), "{e:?}");
    assert_eq!((e.span().line, e.span().col), (1, 2), "at the space");
    assert!(!adjacent("x\ny"), "a newline too");
}

#[derive(Parse)]
struct Inner<S> {
    _b: Token![S => y],
}

#[derive(Parse)]
struct JointInner<S> {
    _a: Token![S => x],
    #[joint]
    _inner: Inner<S>,
}

/// A derived node skips before its own first field, so after `#[joint]` it still accepts a space.
#[test]
fn joint_node_skips_for_itself() {
    let joint_inner = |src| Parse::parse(src).map(|_: JointInner<Text>| ()).is_ok();
    assert!(joint_inner("xy"));
    assert!(joint_inner("x y"));
}

#[test]
fn alone_field_demands_a_separator() {
    assert!(separated("x y"));
    assert!(separated("x   y"));
    assert!(!separated("xy"), "#[alone] must reject adjacency");
}

#[derive(Parse)]
struct AloneEnd<S> {
    _a: Token![S => x],
    #[alone]
    _end: syan::nested::End,
}

#[derive(Parse)]
struct JointEnd<S> {
    _a: Token![S => x],
    #[joint]
    _end: syan::nested::End,
}

/// The end of input counts as a separator for `#[alone]`. After `#[joint]`, `End` skips the space
/// itself.
#[test]
fn end_of_input_is_a_separator() {
    let alone = |src| Parse::parse(src).map(|_: AloneEnd<Text>| ()).is_ok();
    let joint = |src| Parse::parse(src).map(|_: JointEnd<Text>| ()).is_ok();
    assert!(alone("x"));
    assert!(alone("x "));
    assert!(!alone("xy"), "an atom right after still needs a separator");
    assert!(joint("x"));
    assert!(joint("x "));
    assert!(!joint("x y"));
}

/// Leading whitespace is a separator like any other, so the first field skips it too.
#[test]
fn leading_whitespace_is_skipped() {
    assert!(plain("  x y"));
}

#[cfg(feature = "proc_macro2")]
mod over_tokens {
    use super::*;

    type Tokens = syan::source::proc_macro2::Span;

    fn parse<T: Parse<proc_macro2::TokenTree>>(src: &str) -> bool {
        let ts: proc_macro2::TokenStream = src.parse().unwrap();
        T::parse(ts).is_ok()
    }

    /// A `TokenStream` carries no whitespace atoms, so a plain field is unaffected either way.
    #[test]
    fn plain_field_over_tokens() {
        assert!(parse::<Plain<Tokens>>("x y"));
        assert!(!parse::<Plain<Tokens>>("xy"), "`xy` lexes as one ident");
    }
}

/// A group and a `Punctuated` skip separators between their own parts, as a struct does between
/// fields. `Vec<T>` is plain repetition and has no such boundary.
mod combinator_boundaries {
    // `paren` is read by `#[group(self.paren)]`, which clippy cannot see.
    #![allow(dead_code, clippy::type_complexity)]

    use super::*;
    use syan::nested::group::GroupParen;
    use syan::nested::Punctuated;
    use syan_literal::Integer;

    #[derive(Parse)]
    struct Call<S> {
        _name: Token![S => f],
        paren: GroupParen<(), S>,
        #[group(self.paren)]
        args: Punctuated<Integer, Token![S => ,]>,
    }

    fn args(src: &str) -> Option<usize> {
        Parse::parse(src).ok().map(|c: Call<Text>| c.args.len())
    }

    #[test]
    fn group_and_punctuated_skip_between_parts() {
        assert_eq!(args("f(1,2,3)"), Some(3));
        assert_eq!(args("f(1, 2, 3)"), Some(3));
        assert_eq!(args("f( 1 , 2 , 3 )"), Some(3));
        assert_eq!(args("f(\n  1,\n  2\n)"), Some(2));
    }

    #[test]
    fn empty_group_tolerates_a_separator() {
        assert_eq!(args("f()"), Some(0));
        assert_eq!(args("f( )"), Some(0));
    }

    #[test]
    fn a_trailing_separator_does_not_invent_an_item() {
        assert_eq!(args("f(1,)"), None, "trailing comma is not a valid item");
    }

    #[derive(Parse)]
    struct Reps<S> {
        items: Vec<Integer>,
        _end: Token![S => ;],
    }

    fn reps(src: &str) -> Option<usize> {
        Parse::parse(src).ok().map(|r: Reps<Text>| r.items.len())
    }

    #[test]
    fn vec_skips_between_items() {
        assert_eq!(reps("1 2;"), Some(2));
        assert_eq!(reps("1  2   3;"), Some(3));
        assert_eq!(reps("12;"), Some(1));
        assert_eq!(reps(";"), Some(0));
    }
}
