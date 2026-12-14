//! A `#[group(..)]` field is written back out by filling its holder: the derived `Unparse` puts the
//! content between the holder's delimiters with `EmptyGroup::fill` and writes the result with
//! `Unparse`. For a `Group` holder the result is `Group<Content, &O, &C>`, written by the group's
//! own impls: atom by atom on the text source, as one `TokenTree::Group` on the token source.
//!
//! Each shape runs outside a cycle and inside one, where the group's content reaches the type that
//! holds it, under both `#[recurse]` engines. A group-typed cycle field marked
//! `#[propagate(group)]` is written the same way, filling its own delimiters. The text cases use
//! this file's own delimiters, which are `Unparse` over text atoms and deliberately not `Clone`:
//! filling borrows them. A custom holder is covered in `rec_group_unparse_bounds.rs`.

use syan::error::ParseError;
use syan::parse::unparse::Emitter;
use syan::parse::{Parse, ParseStream, Unparse};
use syan::source::string::Span;
use syan::span::WithSpan;

type Atom = WithSpan<char, Span>;

/// An atom written back out. The span is not part of the round trip, so any one will do.
fn atom(c: char) -> Atom {
    WithSpan {
        slot: c,
        span: Span::default(),
    }
}

#[derive(Debug, PartialEq)]
pub struct LBr;

#[derive(Debug, PartialEq)]
pub struct RBr;

/// A run of alphanumeric characters.
#[derive(Debug, PartialEq)]
pub struct Word(pub String);

macro_rules! delimiter_leaf {
    ($ty:ident, $ch:literal) => {
        impl Parse<Atom> for $ty {
            type Error = ParseError<Span>;

            fn parse_stream<S: ParseStream<Atom = Atom>>(
                stream: &mut S,
            ) -> Result<Self, Self::Error> {
                match stream.next() {
                    Some(a) if a.slot == $ch => Ok($ty),
                    Some(a) => {
                        let span = a.span.clone();
                        stream.push(a);
                        Err(ParseError::expected(span, concat!("`", $ch, "`")))
                    }
                    None => Err(ParseError::eof(Span::default())),
                }
            }
        }

        impl Unparse<Atom> for $ty {
            fn unparse<E: Emitter<Atom>>(&self, sink: &mut E) -> Result<(), E::Error> {
                sink.write_one(atom($ch))
            }
        }
    };
}

delimiter_leaf!(LBr, '[');
delimiter_leaf!(RBr, ']');

impl Parse<Atom> for Word {
    type Error = ParseError<Span>;

    fn parse_stream<S: ParseStream<Atom = Atom>>(stream: &mut S) -> Result<Self, Self::Error> {
        let span = stream.peek().map(|a| a.span.clone()).unwrap_or_default();
        let mut word = String::new();
        while let Some(c) = stream.peek().map(|a| a.slot) {
            if !c.is_alphanumeric() {
                break;
            }
            stream.next();
            word.push(c);
        }
        if word.is_empty() {
            Err(ParseError::expected(span, "a word"))
        } else {
            Ok(Word(word))
        }
    }
}

impl Unparse<Atom> for Word {
    fn unparse<E: Emitter<Atom>>(&self, sink: &mut E) -> Result<(), E::Error> {
        self.0.chars().try_for_each(|c| sink.write_one(atom(c)))
    }
}

/// Parse `src` as a `T` and write it back out. The separators are not written back: no derived or
/// built-in `Unparse` emits them on the text source.
fn text<T: Parse<Atom> + Unparse<Atom>>(src: &str) -> String
where
    T::Error: std::fmt::Debug,
{
    let value = T::parse(src).unwrap();
    let mut out: Vec<Atom> = Vec::new();
    value.unparse(&mut (&mut out)).unwrap();
    out.into_iter().map(|a| a.slot).collect()
}

/// Parse `src` as a `T` and write it back out as a token stream's text.
#[cfg(feature = "proc_macro2")]
fn tokens<T>(src: &proc_macro2::TokenStream) -> String
where
    T: Parse<proc_macro2::TokenTree> + Unparse<proc_macro2::TokenTree>,
    T::Error: std::fmt::Debug,
{
    let value = T::parse(src.clone()).unwrap();
    let mut out = Vec::<proc_macro2::TokenTree>::new();
    value.unparse(&mut (&mut out)).unwrap();
    out.into_iter()
        .collect::<proc_macro2::TokenStream>()
        .to_string()
}

/// `x` inside `n` brackets.
fn nested_text(n: usize) -> String {
    format!("{}x{}", "[".repeat(n), "]".repeat(n))
}

/// `7` inside `n` brackets.
#[cfg(feature = "proc_macro2")]
fn nested_tokens(n: usize) -> proc_macro2::TokenStream {
    let mut src = template_quote::quote! { 7 };
    for _ in 0..n {
        src = template_quote::quote! { [ #src ] };
    }
    src
}

// ── Outside a cycle ──────────────────────────────────────────────────────────────────────────────

mod text_plain {
    use syan::nested::group::Group;
    use syan::parse::{Parse, Unparse};

    #[derive(Parse, Unparse)]
    pub struct List {
        pub b: Group<(), super::LBr, super::RBr>,
        #[group(self.b)]
        pub items: Vec<super::Word>,
    }

    /// The holder after another field.
    #[derive(Parse, Unparse)]
    pub struct Call {
        pub name: super::Word,
        pub b: Group<(), super::LBr, super::RBr>,
        #[group(self.b)]
        pub arg: super::Word,
    }
}

#[test]
fn text_outside_a_cycle() {
    assert_eq!(text::<text_plain::List>("[a b c]"), "[abc]");
    assert_eq!(text::<text_plain::Call>("f[x]"), "f[x]");
}

#[cfg(feature = "proc_macro2")]
mod tokens_plain {
    use syan::nested::group::{GroupBracket, GroupParen};
    use syan::parse::{Parse, Unparse};
    use syan_literal::Integer;

    #[derive(Parse, Unparse)]
    pub struct List<S> {
        pub b: GroupBracket<(), S>,
        #[group(self.b)]
        pub items: Vec<Integer>,
    }

    /// The holder after another field.
    #[derive(Parse, Unparse)]
    pub struct Call<S> {
        pub name: Integer,
        pub p: GroupParen<(), S>,
        #[group(self.p)]
        pub arg: Integer,
    }
}

#[cfg(feature = "proc_macro2")]
#[test]
fn tokens_outside_a_cycle() {
    use syan::source::proc_macro2::Span;
    let src = template_quote::quote! { [1 2 3] };
    assert_eq!(tokens::<tokens_plain::List<Span>>(&src), src.to_string());
    let src = template_quote::quote! { 7 (8) };
    assert_eq!(tokens::<tokens_plain::Call<Span>>(&src), src.to_string());
}

// ── Inside a cycle: the group's content reaches its holder's type ────────────────────────────────
//
// `List` reaches itself through `Vec<Item>` in its group, and `Pat` through `Box<Pat>` in its own.
// The two engines get the same grammar.

#[syan::parse::recurse]
mod text_ranked {
    use syan::nested::group::Group;
    use syan::parse::{Parse, Unparse};

    #[derive(Parse, Unparse)]
    pub struct List {
        pub b: Group<(), super::LBr, super::RBr>,
        #[group(self.b)]
        pub items: Vec<Item>,
    }

    #[derive(Parse, Unparse)]
    pub enum Item {
        Word(super::Word),
        List(List),
    }

    #[derive(Parse, Unparse)]
    pub enum Pat {
        Leaf(super::Word),
        Nest {
            b: Group<(), super::LBr, super::RBr>,
            #[group(self.b)]
            inner: Box<Pat>,
        },
    }
}

#[syan::parse::recurse(structural)]
mod text_structural {
    use syan::nested::group::Group;
    use syan::parse::{Parse, Unparse};

    #[derive(Parse, Unparse)]
    pub struct List {
        pub b: Group<(), super::LBr, super::RBr>,
        #[group(self.b)]
        pub items: Vec<Item>,
    }

    #[derive(Parse, Unparse)]
    pub enum Item {
        Word(super::Word),
        List(List),
    }

    #[derive(Parse, Unparse)]
    pub enum Pat {
        Leaf(super::Word),
        Nest {
            b: Group<(), super::LBr, super::RBr>,
            #[group(self.b)]
            inner: Box<Pat>,
        },
    }
}

#[test]
fn text_in_a_cycle_ranked() {
    assert_eq!(text::<text_ranked::List>("[a [b] c]"), "[a[b]c]");
    assert_eq!(text::<text_ranked::Pat>("[[x]]"), "[[x]]");
    let src = nested_text(60);
    assert_eq!(text::<text_ranked::Pat>(&src), src);
}

#[test]
fn text_in_a_cycle_structural() {
    assert_eq!(text::<text_structural::List>("[a [b] c]"), "[a[b]c]");
    assert_eq!(text::<text_structural::Pat>("[[x]]"), "[[x]]");
    let src = nested_text(60);
    assert_eq!(text::<text_structural::Pat>(&src), src);
}

#[cfg(feature = "proc_macro2")]
#[syan::parse::recurse]
mod tokens_ranked {
    use syan::nested::group::GroupBracket;
    use syan::parse::{Parse, Unparse};
    use syan_literal::Integer;

    #[derive(Parse, Unparse)]
    pub struct List<S> {
        pub b: GroupBracket<(), S>,
        #[group(self.b)]
        pub items: Vec<Item<S>>,
    }

    #[derive(Parse, Unparse)]
    pub enum Item<S> {
        Num(Integer),
        List(List<S>),
    }
}

#[cfg(feature = "proc_macro2")]
#[syan::parse::recurse(structural)]
mod tokens_structural {
    use syan::nested::group::GroupBracket;
    use syan::parse::{Parse, Unparse};
    use syan_literal::Integer;

    #[derive(Parse, Unparse)]
    pub struct List<S> {
        pub b: GroupBracket<(), S>,
        #[group(self.b)]
        pub items: Vec<Item<S>>,
    }

    #[derive(Parse, Unparse)]
    pub enum Item<S> {
        Num(Integer),
        List(List<S>),
    }
}

#[cfg(feature = "proc_macro2")]
#[test]
fn tokens_in_a_cycle_ranked() {
    use syan::source::proc_macro2::Span;
    let src = template_quote::quote! { [1 [2] 3] };
    assert_eq!(tokens::<tokens_ranked::List<Span>>(&src), src.to_string());
    let src = nested_tokens(60);
    assert_eq!(tokens::<tokens_ranked::List<Span>>(&src), src.to_string());
}

#[cfg(feature = "proc_macro2")]
#[test]
fn tokens_in_a_cycle_structural() {
    use syan::source::proc_macro2::Span;
    let src = template_quote::quote! { [1 [2] 3] };
    assert_eq!(
        tokens::<tokens_structural::List<Span>>(&src),
        src.to_string()
    );
    let src = nested_tokens(60);
    assert_eq!(
        tokens::<tokens_structural::List<Span>>(&src),
        src.to_string()
    );
}

// ── `#[propagate(group)]`: a group-typed cycle field ─────────────────────────────────────────────
//
// The field fills its own delimiters with its content, so they need not be `Clone`. `Nested` takes
// such a field as the content of a `#[group]` holder.

#[syan::parse::recurse]
mod propagated_ranked {
    use syan::nested::group::Group;
    use syan::parse::{Parse, Unparse};

    #[derive(Parse, Unparse)]
    pub struct List {
        #[propagate(group)]
        pub items: Group<Vec<Item>, super::LBr, super::RBr>,
    }

    #[derive(Parse, Unparse)]
    pub struct Nested {
        pub b: Group<(), super::LBr, super::RBr>,
        #[group(self.b)]
        #[propagate(group)]
        pub inner: Group<Vec<Item>, super::LBr, super::RBr>,
    }

    #[derive(Parse, Unparse)]
    pub enum Item {
        Word(super::Word),
        Nested(Nested),
        List(List),
    }
}

#[syan::parse::recurse(structural)]
mod propagated_structural {
    use syan::nested::group::Group;
    use syan::parse::{Parse, Unparse};

    #[derive(Parse, Unparse)]
    pub struct List {
        #[propagate(group)]
        pub items: Group<Vec<Item>, super::LBr, super::RBr>,
    }

    #[derive(Parse, Unparse)]
    pub struct Nested {
        pub b: Group<(), super::LBr, super::RBr>,
        #[group(self.b)]
        #[propagate(group)]
        pub inner: Group<Vec<Item>, super::LBr, super::RBr>,
    }

    #[derive(Parse, Unparse)]
    pub enum Item {
        Word(super::Word),
        Nested(Nested),
        List(List),
    }
}

#[test]
fn propagated_group_ranked() {
    assert_eq!(
        text::<propagated_ranked::List>("[a [b c] [[d]]]"),
        "[a[bc][[d]]]"
    );
    let src = nested_text(60);
    assert_eq!(text::<propagated_ranked::Item>(&src), src);
}

#[test]
fn propagated_group_structural() {
    assert_eq!(
        text::<propagated_structural::List>("[a [b c] [[d]]]"),
        "[a[bc][[d]]]"
    );
    let src = nested_text(60);
    assert_eq!(text::<propagated_structural::Item>(&src), src);
}
