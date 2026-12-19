//! The `Parse::Error` of a `#[recurse]` cycle: the `UnionWith` fold of the cycle's **leaves**.
//!
//! A leaf is a type the cycle's members parse that is not, and does not mention, a cycle member: a
//! plain field's type as much as a part a `#[propagate(..)]` lists. Every member of the cycle gets
//! the same error type, the left fold `<<E1 as UnionWith<E2>>::Output as UnionWith<E3>>::Output ..`
//! of the leaves' errors, members as declared and each one's fields in order, led by `ParseError`
//! when the cycle can raise one no leaf accounts for (an `#[alone]` field, a group, a tuple around
//! a member). A cycle without leaves keeps the universal `ParseError`.
//!
//! What comes out at a concrete atom is therefore decided by the leaves, and the first entry of the
//! fold decides most: `ParseError` on the left absorbs anything convertible into it, so a grammar
//! with `ParseError` first fails with `ParseError`, whatever the leaves after it bring. A grammar
//! whose leaves all fail with one error type of their own fails with that type, and one whose leaves
//! cannot fail cannot fail either.
#![allow(dead_code)]
// The field types are spelled out on purpose: the leaves are positions in them.
#![allow(clippy::type_complexity)]

use syan::error::{ParseError, UnionWith};
use syan::parse::{Parse, ParseStream};
use syan::source::string::Span;
use syan::span::{Spanned, WithSpan};

type Text = WithSpan<char, Span>;

/// Compiles only if `T` parses `A` and fails with `E`.
fn error_is<T: Parse<A, Error = E>, A: Spanned, E>() {}

/// The text of an integer leaf.
fn int<S>(n: &WithSpan<syan_literal::Integer, S>) -> &str {
    &n.slot.value
}

// ── Leaves with error types of their own ─────────────────────────────────────────────────────────

/// An error syan does not know. It unions with itself (the fold, and a wrapper of two members) and
/// with `ParseError` (a `#[propagate]`d leaf in a cycle whose error is `ParseError`). It does not
/// convert from `ParseError`: a cycle that raises no `ParseError` of its own never asks.
#[derive(Debug)]
pub struct NoBang<S>(pub S);

impl<S> syan::error::Error for NoBang<S> {
    fn from_cause(mut cause: Vec<Self>) -> Self {
        cause.pop().expect("at least one cause")
    }
}

impl<S: syan::span::Span> From<NoBang<S>> for ParseError<S> {
    fn from(e: NoBang<S>) -> Self {
        ParseError::expected(e.0, "a mark")
    }
}

impl<S> UnionWith<NoBang<S>> for NoBang<S> {
    type Output = NoBang<S>;
    fn use_left(self) -> Self::Output {
        self
    }
    fn use_right(rhs: NoBang<S>) -> Self::Output {
        rhs
    }
}

impl<S: syan::span::Span> UnionWith<ParseError<S>> for NoBang<S> {
    type Output = ParseError<S>;
    fn use_left(self) -> Self::Output {
        self.into()
    }
    fn use_right(rhs: ParseError<S>) -> Self::Output {
        rhs
    }
}

/// An error that only converts into `ParseError`, as every `Parse::Error` must, and nothing else.
#[derive(Debug)]
pub struct NoDot<S>(pub S);

impl<S> syan::error::Error for NoDot<S> {
    fn from_cause(mut cause: Vec<Self>) -> Self {
        cause.pop().expect("at least one cause")
    }
}

impl<S: syan::span::Span> From<NoDot<S>> for ParseError<S> {
    fn from(e: NoDot<S>) -> Self {
        ParseError::expected(e.0, "`.`")
    }
}

/// One punctuation character as a leaf, failing with `E`.
macro_rules! mark {
    ($name:ident, $ch:literal, $err:ident) => {
        #[derive(Debug)]
        pub struct $name;

        impl<S: syan::span::Span> Parse<WithSpan<char, S>> for $name {
            type Error = $err<S>;
            fn parse_stream<P: ParseStream<Atom = WithSpan<char, S>>>(
                stream: &mut P,
            ) -> Result<Self, Self::Error> {
                match stream.peek() {
                    Some(atom) if atom.slot == $ch => {
                        stream.next();
                        Ok($name)
                    }
                    Some(atom) => Err($err(atom.span.clone())),
                    None => Err($err(S::default())),
                }
            }
        }

        #[cfg(feature = "proc_macro2")]
        impl Parse<proc_macro2::TokenTree> for $name {
            type Error = $err<syan::source::proc_macro2::Span>;
            fn parse_stream<P: ParseStream<Atom = proc_macro2::TokenTree>>(
                stream: &mut P,
            ) -> Result<Self, Self::Error> {
                match stream.next() {
                    Some(proc_macro2::TokenTree::Punct(p)) if p.as_char() == $ch => Ok($name),
                    Some(token) => {
                        let span = Spanned::span(&token);
                        stream.push(token);
                        Err($err(span))
                    }
                    None => Err($err(Default::default())),
                }
            }
        }
    };
}

mark!(Bang, '!', NoBang);
mark!(Question, '?', NoBang);
mark!(Star, '*', NoBang);
mark!(Dot, '.', NoDot);

// ── Every leaf fails with `NoBang`: so does the cycle ────────────────────────────────────────────

/// `!*!**?*?`: `!` opens, `?` closes, `*` is an item. Leaves `Bang`, `Question`, `Star`.
#[syan::parse::recurse]
mod marks {
    use super::{Bang, Question, Star};
    use syan::parse::Parse;

    #[derive(Parse)]
    pub struct List {
        pub open: Bang,
        #[propagate]
        pub items: Vec<Item>,
        pub close: Question,
    }

    #[derive(Parse)]
    pub enum Item {
        List(List),
        Star(Star),
    }
}

fn marks_render(list: &marks::List) -> String {
    let items: String = list
        .items
        .iter()
        .map(|item| match item {
            marks::Item::List(l) => marks_render(l),
            marks::Item::Star(_) => "*".to_owned(),
        })
        .collect();
    format!("!{items}?")
}

#[test]
fn leaves_with_one_custom_error_make_it_the_cycle_error() {
    error_is::<marks::List, Text, NoBang<Span>>();
    error_is::<marks::Item, Text, NoBang<Span>>();
    let list: marks::List = Parse::parse("!*!**?*?").unwrap();
    assert_eq!(marks_render(&list), "!*!**?*?");
    // `.` is no item, so `?` is missing there: `Question`'s own `NoBang`, lifted unchanged.
    let Err(NoBang(span)) = marks::List::parse("!*.?") else {
        panic!("`.` is neither an item nor `?`");
    };
    assert_eq!(span.loc, 2);
}

#[cfg(feature = "proc_macro2")]
#[test]
fn leaves_with_one_custom_error_make_it_the_cycle_error_on_tokens() {
    type Pm2 = syan::source::proc_macro2::Span;
    error_is::<marks::List, proc_macro2::TokenTree, NoBang<Pm2>>();
    let list: marks::List = Parse::parse(template_quote::quote! { ! * ! * * ? * ? }).unwrap();
    assert_eq!(marks_render(&list), "!*!**?*?");
}

/// The same grammar through `#[recurse(structural)]`, whose engine keeps a bound on a member as
/// written: it is written with the cycle's error type, so `List` and `Item` still agree on `NoBang`.
#[syan::parse::recurse(structural)]
mod marks_structural {
    use super::{Bang, Question, Star};
    use syan::parse::Parse;

    #[derive(Parse)]
    pub struct List {
        pub open: Bang,
        #[propagate]
        pub items: Vec<Item>,
        pub close: Question,
    }

    #[derive(Parse)]
    pub enum Item {
        List(List),
        Star(Star),
    }
}

#[test]
fn the_structural_engine_agrees_on_the_custom_error() {
    error_is::<marks_structural::List, Text, NoBang<Span>>();
    error_is::<marks_structural::Item, Text, NoBang<Span>>();
    let list: marks_structural::List = Parse::parse("!*!**?*?").unwrap();
    assert_eq!(list.items.len(), 3);
    assert!(marks_structural::List::parse("!*.?").is_err());
}

// ── A `#[propagate]`d leaf with a custom error, next to `ParseError` leaves ──────────────────────

/// Leaves `Token![S => <]` first, so the cycle fails with `ParseError`. `Bang` sits in a
/// `Punctuated` next to the cycle's `Item`, so it has to union with `ParseError` both ways:
/// `NoBang: UnionWith<ParseError<S>>` is asked of it, which [`NoBang`] provides.
#[syan::parse::recurse]
mod separated {
    use super::Bang;
    use syan::nested::punctuated::Punctuated;
    use syan::parse::Parse;
    use syan::span::WithSpan;
    use syan::symbol::Token;
    use syan_literal::Integer;

    #[derive(Parse)]
    pub struct List<S: syan::span::Span> {
        pub lt: Token![S => <],
        #[propagate(0, 1)]
        pub items: Punctuated<Item<S>, Bang>,
        pub gt: Token![S => >],
    }

    #[derive(Parse)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        List(List<S>),
    }
}

fn separated_render<S: syan::span::Span>(list: &separated::List<S>) -> String {
    let items: Vec<String> = list
        .items
        .iter()
        .map(|item| match item {
            separated::Item::Num(n) => int(n).to_owned(),
            separated::Item::List(l) => separated_render(l),
        })
        .collect();
    format!("<{}>", items.join("!"))
}

#[test]
fn a_propagated_custom_leaf_after_a_parse_error_leaf() {
    error_is::<separated::List<Span>, Text, ParseError<Span>>();
    let list: separated::List<Span> = Parse::parse("<1 ! <2 ! 3> ! 4>").unwrap();
    assert_eq!(separated_render(&list), "<1!<2!3>!4>");
}

#[cfg(feature = "proc_macro2")]
#[test]
fn a_propagated_custom_leaf_after_a_parse_error_leaf_on_tokens() {
    type Pm2 = syan::source::proc_macro2::Span;
    error_is::<separated::List<Pm2>, proc_macro2::TokenTree, ParseError<Pm2>>();
    let list: separated::List<Pm2> =
        Parse::parse(template_quote::quote! { <1 ! <2 ! 3> ! 4> }).unwrap();
    assert_eq!(separated_render(&list), "<1!<2!3>!4>");
}

// ── A plain field with a custom error that only converts into `ParseError` ───────────────────────

/// `Dot` is a plain variant field failing with [`NoDot`], which has nothing but its `Into`. It comes
/// after `Token![S => <]` in the fold, and `ParseError` on the left takes anything convertible into
/// it, so the cycle fails with `ParseError` and nothing more is asked of `NoDot`.
#[syan::parse::recurse]
mod dotted {
    use super::Dot;
    use syan::parse::Parse;
    use syan::span::WithSpan;
    use syan::symbol::Token;
    use syan_literal::Integer;

    #[derive(Parse)]
    pub struct List<S: syan::span::Span> {
        pub lt: Token![S => <],
        #[propagate]
        pub items: Vec<Item<S>>,
        pub gt: Token![S => >],
    }

    #[derive(Parse)]
    pub enum Item<S: syan::span::Span> {
        List(List<S>),
        Num(WithSpan<Integer, S>),
        Dot(Dot),
    }
}

fn dotted_render<S: syan::span::Span>(list: &dotted::List<S>) -> String {
    let items: Vec<String> = list
        .items
        .iter()
        .map(|item| match item {
            dotted::Item::List(l) => dotted_render(l),
            dotted::Item::Num(n) => int(n).to_owned(),
            dotted::Item::Dot(_) => ".".to_owned(),
        })
        .collect();
    format!("<{}>", items.join(" "))
}

#[test]
fn a_plain_custom_leaf_after_a_parse_error_leaf() {
    error_is::<dotted::List<Span>, Text, ParseError<Span>>();
    let list: dotted::List<Span> = Parse::parse("<1 . <2 .> 3>").unwrap();
    assert_eq!(dotted_render(&list), "<1 . <2 .> 3>");
}

#[cfg(feature = "proc_macro2")]
#[test]
fn a_plain_custom_leaf_after_a_parse_error_leaf_on_tokens() {
    type Pm2 = syan::source::proc_macro2::Span;
    error_is::<dotted::List<Pm2>, proc_macro2::TokenTree, ParseError<Pm2>>();
    let list: dotted::List<Pm2> = Parse::parse(template_quote::quote! { <1 . <2 .> 3> }).unwrap();
    assert_eq!(dotted_render(&list), "<1 . <2 .> 3>");
}

// ── Several `ParseError` leaves ──────────────────────────────────────────────────────────────────

/// Leaves `WithSpan<Integer, S>` (the count, propagated), `Token![S => <]`, `Token![S => ,]`
/// (propagated) and `Token![S => >]`: all `ParseError`, and so is their union.
#[syan::parse::recurse]
mod two {
    use syan::nested::punctuated::Punctuated;
    use syan::parse::Parse;
    use syan::span::WithSpan;
    use syan::symbol::Token;
    use syan_literal::Integer;

    /// `2<..>`: a count, then the items.
    #[derive(Parse)]
    pub struct List<S: syan::span::Span> {
        #[propagate]
        pub count: Option<WithSpan<Integer, S>>,
        pub lt: Token![S => <],
        #[propagate(0, 1)]
        pub items: Punctuated<Item<S>, Token![S => ,]>,
        pub gt: Token![S => >],
    }

    #[derive(Parse)]
    pub enum Item<S: syan::span::Span> {
        List(List<S>),
        Num(WithSpan<Integer, S>),
    }
}

fn two_render<S: syan::span::Span>(list: &two::List<S>) -> String {
    let items: Vec<String> = list
        .items
        .iter()
        .map(|item| match item {
            two::Item::Num(n) => int(n).to_owned(),
            two::Item::List(l) => two_render(l),
        })
        .collect();
    let count = list.count.as_ref().map(int).unwrap_or("");
    format!("{count}<{}>", items.join(","))
}

#[test]
fn parse_error_leaves_give_parse_error() {
    error_is::<two::List<Span>, Text, ParseError<Span>>();
    error_is::<two::Item<Span>, Text, ParseError<Span>>();
    let list: two::List<Span> = Parse::parse("2<1, 1<5>>").unwrap();
    assert_eq!(two_render(&list), "2<1,1<5>>");
    assert!(two::List::<Span>::parse("2<1,").is_err());
}

#[cfg(feature = "proc_macro2")]
#[test]
fn parse_error_leaves_on_tokens() {
    type Pm2 = syan::source::proc_macro2::Span;
    error_is::<two::List<Pm2>, proc_macro2::TokenTree, ParseError<Pm2>>();
    let list: two::List<Pm2> = Parse::parse(template_quote::quote! { 2<1, 1<5>> }).unwrap();
    assert_eq!(two_render(&list), "2<1,1<5>>");
}

// ── `Infallible` leaves ──────────────────────────────────────────────────────────────────────────

/// The only `#[propagate]`d leaf is `Option<Token![S => ,]>`, which cannot fail. The plain fields'
/// leaves come first in the fold, so the cycle still fails with `ParseError`.
#[syan::parse::recurse]
mod optional_comma {
    use syan::nested::punctuated::Punctuated;
    use syan::parse::Parse;
    use syan::span::WithSpan;
    use syan::symbol::Token;
    use syan_literal::Integer;

    /// `<1 2, 3>`: the comma between items is optional.
    #[derive(Parse)]
    pub struct List<S: syan::span::Span> {
        pub lt: Token![S => <],
        #[propagate(0, 1)]
        pub items: Punctuated<Item<S>, Option<Token![S => ,]>>,
        pub gt: Token![S => >],
    }

    #[derive(Parse)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        List(List<S>),
    }
}

#[test]
fn an_infallible_propagated_leaf_after_parse_error_leaves() {
    error_is::<optional_comma::List<Span>, Text, ParseError<Span>>();
    let list: optional_comma::List<Span> = Parse::parse("<1, <2 3>, 4>").unwrap();
    assert_eq!(list.items.len(), 3);
    assert!(optional_comma::List::<Span>::parse("<1 2").is_err());
}

#[cfg(feature = "proc_macro2")]
#[test]
fn an_infallible_propagated_leaf_after_parse_error_leaves_on_tokens() {
    type Pm2 = syan::source::proc_macro2::Span;
    error_is::<optional_comma::List<Pm2>, proc_macro2::TokenTree, ParseError<Pm2>>();
    let list: optional_comma::List<Pm2> =
        Parse::parse(template_quote::quote! { <1, <2 3>, 4> }).unwrap();
    assert_eq!(list.items.len(), 3);
}

/// An `Infallible` leaf first (`Option<WithSpan<Integer, S>>`, plain), then `ParseError` ones:
/// `Infallible ∪ ParseError` is `ParseError`.
#[syan::parse::recurse]
mod infallible_first {
    use syan::parse::Parse;
    use syan::span::WithSpan;
    use syan::symbol::Token;
    use syan_literal::Integer;

    /// `2<..>`: an optional count, then the items.
    #[derive(Parse)]
    pub struct List<S: syan::span::Span> {
        pub count: Option<WithSpan<Integer, S>>,
        pub lt: Token![S => <],
        #[propagate]
        pub items: Vec<Item<S>>,
        pub gt: Token![S => >],
    }

    #[derive(Parse)]
    pub enum Item<S: syan::span::Span> {
        List(List<S>),
        Num(WithSpan<Integer, S>),
    }
}

#[test]
fn an_infallible_leaf_first_then_parse_error_leaves() {
    error_is::<infallible_first::List<Span>, Text, ParseError<Span>>();
    let list: infallible_first::List<Span> = Parse::parse("2<1 1<5>>").unwrap();
    assert_eq!(list.count.as_ref().map(int), Some("2"));
    assert_eq!(list.items.len(), 2);
}

// ── No leaves ────────────────────────────────────────────────────────────────────────────────────

/// Every field names the cycle, so there is no leaf and the error stays `ParseError`. A grammar
/// like this consumes nothing and recurses forever, so it is only ever checked, never run.
#[syan::parse::recurse]
mod no_leaves {
    use syan::parse::Parse;

    #[derive(Parse)]
    pub struct A {
        pub b: Box<B>,
    }

    #[derive(Parse)]
    pub enum B {
        A(A),
    }
}

#[test]
fn no_leaves_keep_parse_error() {
    error_is::<no_leaves::A, Text, ParseError<Span>>();
    error_is::<no_leaves::B, Text, ParseError<Span>>();
}

// ── A cycle that cannot fail ─────────────────────────────────────────────────────────────────────

/// Every leaf is `Option<..>`, and the members hold each other in `Box` and by value, so nothing in
/// the cycle can fail and its error is `Infallible`. (A grammar that cannot fail cannot decide to
/// recurse either: `Value::Mark` always matches, so a parse never builds `Value::Nested`.)
#[syan::parse::recurse]
mod cannot_fail {
    use syan::parse::Parse;
    use syan::symbol::Token;

    #[derive(Parse)]
    pub struct Holder<S: syan::span::Span> {
        pub value: Value<S>,
    }

    #[derive(Parse)]
    pub enum Value<S: syan::span::Span> {
        Mark(Option<Token![S => *]>),
        Nested(Box<Holder<S>>),
    }
}

#[test]
fn a_cycle_of_infallible_leaves_cannot_fail() {
    error_is::<cannot_fail::Holder<Span>, Text, std::convert::Infallible>();
    error_is::<cannot_fail::Value<Span>, Text, std::convert::Infallible>();
    // `Result<_, Infallible>`: `Ok` is the only pattern, so the binding needs no `else`.
    let Ok(holder) = cannot_fail::Holder::<Span>::parse("*");
    assert!(matches!(holder.value, cannot_fail::Value::Mark(Some(_))));
    let Ok(holder) = cannot_fail::Holder::<Span>::parse("");
    assert!(matches!(holder.value, cannot_fail::Value::Mark(None)));
}

#[cfg(feature = "proc_macro2")]
#[test]
fn a_cycle_of_infallible_leaves_cannot_fail_on_tokens() {
    error_is::<
        cannot_fail::Holder<syan::source::proc_macro2::Span>,
        proc_macro2::TokenTree,
        std::convert::Infallible,
    >();
    let Ok(holder) =
        cannot_fail::Holder::<syan::source::proc_macro2::Span>::parse(template_quote::quote! { * });
    assert!(matches!(holder.value, cannot_fail::Value::Mark(Some(_))));
}

/// The same, with a `#[joint]` field: the derive checks nothing before it, so the cycle still
/// cannot fail.
#[syan::parse::recurse]
mod joint_field {
    use syan::parse::Parse;
    use syan::symbol::Token;

    #[derive(Parse)]
    pub struct Holder<S: syan::span::Span> {
        #[joint]
        pub value: Value<S>,
    }

    #[derive(Parse)]
    pub enum Value<S: syan::span::Span> {
        Mark(Option<Token![S => *]>),
        Nested(Box<Holder<S>>),
    }
}

#[test]
fn a_joint_field_adds_no_error() {
    error_is::<joint_field::Holder<Span>, Text, std::convert::Infallible>();
    let Ok(holder) = joint_field::Holder::<Span>::parse("*");
    assert!(matches!(holder.value, joint_field::Value::Mark(Some(_))));
}

/// The same, with an `#[alone]` field: `validate_spacing` can fail with a `ParseError`, which then
/// leads the fold.
#[syan::parse::recurse]
mod alone_field {
    use syan::parse::Parse;
    use syan::symbol::Token;

    #[derive(Parse)]
    pub struct Holder<S: syan::span::Span> {
        #[alone]
        pub value: Value<S>,
    }

    #[derive(Parse)]
    pub enum Value<S: syan::span::Span> {
        Mark(Option<Token![S => *]>),
        Nested(Box<Holder<S>>),
    }
}

#[test]
fn an_alone_field_makes_it_parse_error() {
    error_is::<alone_field::Holder<Span>, Text, ParseError<Span>>();
    let holder: alone_field::Holder<Span> = Parse::parse(" *").unwrap();
    assert!(matches!(holder.value, alone_field::Value::Mark(Some(_))));
}

/// The same, holding a member in a tuple, whose error is `ParseError` whatever its elements'.
#[syan::parse::recurse]
mod tuple_field {
    use syan::parse::Parse;
    use syan::symbol::Token;

    #[derive(Parse)]
    pub struct Holder<S: syan::span::Span> {
        #[propagate(0.0, 0.1)]
        pub pair: Box<(Value<S>, Option<Token![S => ,]>)>,
    }

    #[derive(Parse)]
    pub enum Value<S: syan::span::Span> {
        Mark(Option<Token![S => *]>),
        Nested(Box<Holder<S>>),
    }
}

#[test]
fn a_tuple_around_a_member_makes_it_parse_error() {
    error_is::<tuple_field::Holder<Span>, Text, ParseError<Span>>();
    let holder: tuple_field::Holder<Span> = Parse::parse("*,").unwrap();
    assert!(matches!(holder.pair.0, tuple_field::Value::Mark(Some(_))));
    assert!(holder.pair.1.is_some());
}
