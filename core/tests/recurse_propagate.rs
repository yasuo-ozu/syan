//! `#[propagate(..)]` on a `#[recurse]` cycle field.
//!
//! The derive bounds every field by its own type. When that type is a wrapper with a cycle member
//! inside, decycle's peel keeps only the member (`Wrapper<Member, X>: Tr` becomes `Member: Tr`) and
//! drops `X: Tr`, so a wrapper with a second, non-recursive parameter no longer satisfies its own
//! impl. `#[propagate]` writes the bound on the listed types instead — positions into the field type,
//! or types spelled out — so the peel has nothing left to drop.
//!
//! Every grammar here is a cycle (`Item` reaches its container and back), and every one of them
//! fails to compile without the attribute. Parse and `Spanned` run on the text source, which needs no
//! feature; `Unparse` runs on the token source, which is the one with an emitter for these leaves.
#![allow(dead_code)]
// The field types are spelled out on purpose: positions count a type's arguments as written, so an
// alias would hide exactly what the attribute is about.
#![allow(clippy::type_complexity)]

use syan::parse::Parse;
use syan::source::string::Span;
use syan::span::Spanned;

/// A two-parameter wrapper with a plain error type: an item and an optional trailing separator.
///
/// Its `Parse::Error` is `ParseError`, not a projection of its parameters' errors, which is what lets
/// its impl be proved from split bounds (see `punctuated` below for the shape that cannot).
pub mod pair {
    use syan::error::ParseError;
    use syan::parse::unparse::Emitter;
    use syan::parse::{Parse, ParseStream, Unparse};
    use syan::span::{SpanOf, Spanned};

    pub struct Pair<T, P> {
        pub item: T,
        pub punct: Option<P>,
    }

    impl<Atom: Spanned + Clone, T: Parse<Atom>, P: Parse<Atom>> Parse<Atom> for Pair<T, P> {
        type Error = ParseError<SpanOf<Atom>>;
        fn parse_stream<St: ParseStream<Atom = Atom>>(
            stream: &mut St,
        ) -> Result<Self, Self::Error> {
            let item = T::parse_stream(&mut *stream).map_err(Into::into)?;
            let punct = stream
                .dup(|stream| {
                    stream.skip_sep();
                    P::parse_stream(&mut *stream)
                })
                .ok();
            Ok(Pair { item, punct })
        }
    }

    impl<Atom, T: Unparse<Atom>, P: Unparse<Atom>> Unparse<Atom> for Pair<T, P> {
        fn unparse<E: Emitter<Atom>>(&self, sink: &mut E) -> Result<(), E::Error> {
            self.item.unparse(sink)?;
            match &self.punct {
                Some(punct) => punct.unparse(sink),
                None => Ok(()),
            }
        }
    }

    impl<T: Spanned, P: Spanned<Span = T::Span>> Spanned for Pair<T, P> {
        type Span = T::Span;
        fn span(&self) -> Self::Span {
            match &self.punct {
                Some(punct) => syan::span::Span::migrate(self.item.span(), punct.span()),
                None => self.item.span(),
            }
        }
    }
}

/// The text of an integer leaf.
fn int<S>(n: &syan::span::WithSpan<syan::literal::Integer, S>) -> &str {
    &n.slot.value
}

/// Whitespace-free rendering of a token stream, so two streams compare by their tokens alone.
#[cfg(feature = "proc_macro2")]
fn tokens(stream: impl IntoIterator<Item = proc_macro2::TokenTree>) -> String {
    let stream: proc_macro2::TokenStream = stream.into_iter().collect();
    stream.to_string().split_whitespace().collect()
}

// ── `Group<T, O, C>` written out, by position ────────────────────────────────────────────────────

#[syan::parse::recurse]
mod group_type {
    use syan::literal::Integer;
    use syan::nested::group::Group;
    use syan::parse::Parse;
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::chars;

    #[derive(Parse, Spanned)]
    pub struct List<S: syan::span::Span> {
        // Without the attribute decycle keeps `Item<S>: Parse` and drops both delimiters' bounds.
        #[propagate(0, 1, 2)]
        pub items:
            Group<Vec<Item<S>>, WithSpan<chars::OpenBracket, S>, WithSpan<chars::CloseBracket, S>>,
    }

    #[derive(Parse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        List(List<S>),
    }
}

fn render_group_type<S: syan::span::Span>(list: &group_type::List<S>) -> String {
    let items: Vec<String> = list
        .items
        .slot
        .iter()
        .map(|item| match item {
            group_type::Item::Num(n) => int(n).to_owned(),
            group_type::Item::List(l) => render_group_type(l),
        })
        .collect();
    format!("[{}]", items.join(" "))
}

#[test]
fn written_out_group_by_position() {
    let list: group_type::List<Span> = Parse::parse("[1 [2 [3]] 4]").unwrap();
    assert_eq!(render_group_type(&list), "[1 [2 [3]] 4]");
    let group_type::Item::List(nested) = &list.items.slot[1] else {
        panic!("the second item is the nested list");
    };
    assert_eq!(nested.items.slot.len(), 2);
    // `Group`'s span is its delimiters'; `migrate` on the text source keeps the later one.
    assert_eq!(list.span().loc, 12);
    assert_eq!(nested.span().loc, 9);
}

// ── An alias, by type ────────────────────────────────────────────────────────────────────────────

#[syan::parse::recurse]
mod group_alias {
    use syan::literal::Integer;
    use syan::nested::group::GroupParen;
    use syan::parse::Parse;
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::chars;

    #[derive(Parse, Spanned)]
    pub struct List<S: syan::span::Span> {
        // `GroupParen<T, S>` exposes `T` and `S` only; the delimiters it hides are named here.
        #[propagate(
            Vec<Item<S>>,
            WithSpan<chars::OpenParen, S>,
            WithSpan<chars::CloseParen, S>
        )]
        pub items: GroupParen<Vec<Item<S>>, S>,
    }

    #[derive(Parse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        List(List<S>),
    }
}

fn render_group_alias<S: syan::span::Span>(list: &group_alias::List<S>) -> String {
    let items: Vec<String> = list
        .items
        .slot
        .iter()
        .map(|item| match item {
            group_alias::Item::Num(n) => int(n).to_owned(),
            group_alias::Item::List(l) => render_group_alias(l),
        })
        .collect();
    format!("({})", items.join(" "))
}

#[test]
fn alias_by_type() {
    let list: group_alias::List<Span> = Parse::parse("(1 (2 3) 4)").unwrap();
    assert_eq!(render_group_alias(&list), "(1 (2 3) 4)");
    assert_eq!(list.span().loc, 10);
}

// ── Positions and types mixed in one attribute ───────────────────────────────────────────────────

#[syan::parse::recurse]
mod mixed {
    use syan::literal::Integer;
    use syan::nested::group::Group;
    use syan::parse::Parse;
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::chars;

    #[derive(Parse, Spanned)]
    pub struct List<S: syan::span::Span> {
        #[propagate(0, WithSpan<chars::OpenBracket, S>, 2)]
        pub items:
            Group<Vec<Item<S>>, WithSpan<chars::OpenBracket, S>, WithSpan<chars::CloseBracket, S>>,
    }

    #[derive(Parse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        List(List<S>),
    }
}

#[test]
fn positions_and_types_mixed() {
    let list: mixed::List<Span> = Parse::parse("[[1] 2]").unwrap();
    assert_eq!(list.items.slot.len(), 2);
    assert!(matches!(&list.items.slot[0], mixed::Item::List(l) if l.items.slot.len() == 1));
    assert_eq!(list.span().loc, 6);
}

// ── `#[propagate]` alone is position 0 ───────────────────────────────────────────────────────────

#[syan::parse::recurse]
mod default_position {
    use syan::literal::Integer;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::Token;

    #[derive(Parse, Unparse, Spanned)]
    pub struct List<S: syan::span::Span> {
        pub lt: Token![S => <],
        // `Item<S>: Tr` — the same bound decycle's peel would have produced from `Vec<Item<S>>`.
        #[propagate]
        pub items: Vec<Item<S>>,
        pub gt: Token![S => >],
    }

    #[derive(Parse, Unparse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        List(List<S>),
    }
}

fn render_default_position<S: syan::span::Span>(list: &default_position::List<S>) -> String {
    let items: Vec<String> = list
        .items
        .iter()
        .map(|item| match item {
            default_position::Item::Num(n) => int(n).to_owned(),
            default_position::Item::List(l) => render_default_position(l),
        })
        .collect();
    format!("<{}>", items.join(" "))
}

#[test]
fn bare_attribute_is_position_zero() {
    let list: default_position::List<Span> = Parse::parse("<1 <2 3> 4>").unwrap();
    assert_eq!(render_default_position(&list), "<1 <2 3> 4>");
    assert_eq!(list.span().loc, 10);
}

#[cfg(feature = "proc_macro2")]
#[test]
fn bare_attribute_is_position_zero_unparse() {
    use syan::parse::Unparse;
    let src = template_quote::quote! { < 1 < 2 3 > 4 > };
    let list: default_position::List<syan::source::proc_macro2::Span> =
        Parse::parse(src.clone()).unwrap();
    let mut out = Vec::<proc_macro2::TokenTree>::new();
    list.unparse(&mut (&mut out)).unwrap();
    assert_eq!(tokens(out), tokens(src));
}

// ── A user-defined two-parameter wrapper, by position (plain field and `#[group]`) ─────────────────

#[syan::parse::recurse]
mod pair_positions {
    use crate::pair::Pair;
    use syan::literal::Integer;
    use syan::nested::group::GroupBracket;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::Token;

    /// `<item;>`, the `;` optional. `Pair` is the field type, so its positions are the boxed child
    /// and the separator.
    #[derive(Parse, Unparse, Spanned)]
    pub struct Angle<S: syan::span::Span> {
        pub lt: Token![S => <],
        #[propagate(0, 1)]
        pub inner: Pair<Box<Item<S>>, Token![S => ;]>,
        pub gt: Token![S => >],
    }

    /// `[item, item, …]`. The content field moves into a generated substruct, and the attribute
    /// moves with it; the dotted positions reach through the `Vec`.
    #[derive(Parse, Unparse, Spanned)]
    pub struct List<S: syan::span::Span> {
        pub bracket: GroupBracket<(), S>,
        #[group(self.bracket)]
        #[propagate(0.0, 0.1)]
        pub items: Vec<Pair<Item<S>, Token![S => ,]>>,
    }

    #[derive(Parse, Unparse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        Angle(Angle<S>),
        List(List<S>),
    }
}

fn render_pair_item<S: syan::span::Span>(item: &pair_positions::Item<S>) -> String {
    match item {
        pair_positions::Item::Num(n) => int(n).to_owned(),
        pair_positions::Item::Angle(a) => {
            let semi = if a.inner.punct.is_some() { ";" } else { "" };
            format!("<{}{semi}>", render_pair_item(&a.inner.item))
        }
        pair_positions::Item::List(l) => render_pair_list(l),
    }
}

fn render_pair_list<S: syan::span::Span>(list: &pair_positions::List<S>) -> String {
    let items: Vec<String> = list
        .items
        .iter()
        .map(|pair| {
            let comma = if pair.punct.is_some() { "," } else { "" };
            format!("{}{comma}", render_pair_item(&pair.item))
        })
        .collect();
    format!("[{}]", items.join(" "))
}

const PAIR_SRC: &str = "[1, <[2, 3]>, <4;>, 5]";

#[test]
fn user_wrapper_by_position() {
    let list: pair_positions::List<Span> = Parse::parse(PAIR_SRC).unwrap();
    assert_eq!(render_pair_list(&list), PAIR_SRC);
    assert_eq!(list.span().loc, 21);
    let pair_positions::Item::Angle(angle) = &list.items[1].item else {
        panic!("the second item is `<[2, 3]>`");
    };
    assert_eq!(angle.span().loc, 11);
}

#[cfg(feature = "proc_macro2")]
#[test]
fn user_wrapper_by_position_unparse() {
    use syan::parse::Unparse;
    let src = template_quote::quote! { [1, <[2, 3]>, <4;>, 5] };
    let list: pair_positions::List<syan::source::proc_macro2::Span> =
        Parse::parse(src.clone()).unwrap();
    let mut out = Vec::<proc_macro2::TokenTree>::new();
    list.unparse(&mut (&mut out)).unwrap();
    assert_eq!(tokens(out), tokens(src));
}

// ── The same grammar by type (plain field and `#[group]`) ─────────────────────────────────────────

#[syan::parse::recurse]
mod pair_types {
    use crate::pair::Pair;
    use syan::literal::Integer;
    use syan::nested::group::GroupBracket;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::Token;

    #[derive(Parse, Unparse, Spanned)]
    pub struct Angle<S: syan::span::Span> {
        pub lt: Token![S => <],
        #[propagate(Box<Item<S>>, Token![S => ;])]
        pub inner: Pair<Box<Item<S>>, Token![S => ;]>,
        pub gt: Token![S => >],
    }

    /// The listed types name `S`, and land in the generated substruct's impl, which takes every
    /// generic parameter of `List`.
    #[derive(Parse, Unparse, Spanned)]
    pub struct List<S: syan::span::Span> {
        pub bracket: GroupBracket<(), S>,
        #[group(self.bracket)]
        #[propagate(Item<S>, Token![S => ,])]
        pub items: Vec<Pair<Item<S>, Token![S => ,]>>,
    }

    #[derive(Parse, Unparse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        Angle(Angle<S>),
        List(List<S>),
    }
}

#[test]
fn user_wrapper_by_type() {
    let list: pair_types::List<Span> = Parse::parse(PAIR_SRC).unwrap();
    assert_eq!(list.items.len(), 4);
    assert!(list.items[..3].iter().all(|pair| pair.punct.is_some()));
    assert!(list.items[3].punct.is_none());
    let pair_types::Item::Angle(angle) = &list.items[2].item else {
        panic!("the third item is `<4;>`");
    };
    assert!(angle.inner.punct.is_some());
    assert!(matches!(&*angle.inner.item, pair_types::Item::Num(n) if int(n) == "4"));
    assert_eq!(list.span().loc, 21);
}

#[cfg(feature = "proc_macro2")]
#[test]
fn user_wrapper_by_type_unparse() {
    use syan::parse::Unparse;
    let src = template_quote::quote! { [1, <[2, 3]>, <4;>, 5] };
    let list: pair_types::List<syan::source::proc_macro2::Span> =
        Parse::parse(src.clone()).unwrap();
    let mut out = Vec::<proc_macro2::TokenTree>::new();
    list.unparse(&mut (&mut out)).unwrap();
    assert_eq!(tokens(out), tokens(src));
}

// ── `Punctuated`: `Unparse` and `Spanned` (plain field and `#[group]`) ───────────────────────────
//
// `Parse` is NOT derived here, because it does not compile: `Punctuated`'s impl needs
// `Item::Error: UnionWith<Punct::Error>`, and once the separator's bound is a where-clause premise
// its `Error` is a rigid projection that no `UnionWith` impl covers. `Unparse` and `Spanned` have no
// error type in the way, so the split bounds prove `Punctuated`'s impls directly.

#[syan::parse::recurse]
mod punctuated {
    use syan::literal::Integer;
    use syan::nested::group::GroupBracket;
    use syan::nested::punctuated::Punctuated;
    use syan::parse::Unparse;
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::Token;

    #[derive(Unparse, Spanned)]
    pub struct List<S: syan::span::Span> {
        pub lt: Token![S => <],
        #[propagate(0, 1)]
        pub items: Punctuated<Item<S>, Token![S => ,]>,
        pub gt: Token![S => >],
    }

    #[derive(Unparse, Spanned)]
    pub struct Bracketed<S: syan::span::Span> {
        pub bracket: GroupBracket<(), S>,
        #[group(self.bracket)]
        #[propagate(Item<S>, Token![S => ,])]
        pub items: Punctuated<Item<S>, Token![S => ,]>,
    }

    #[derive(Unparse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        List(List<S>),
        Bracketed(Bracketed<S>),
    }
}

/// `<1, [2, <3>]>`, built by hand since `Parse` is not derived; every token sits at the `loc` it
/// would have in that text.
fn punctuated_tree<S: syan::span::Span>(at: impl Fn(usize) -> S) -> punctuated::List<S> {
    use punctuated::{Bracketed, Item, List};
    use syan::literal::Integer;
    use syan::nested::group::Group;
    use syan::span::WithSpan;
    fn tok<T: Default, S>(span: S) -> WithSpan<T, S> {
        WithSpan {
            slot: T::default(),
            span,
        }
    }
    let num = |value: &str, loc| {
        Item::Num(WithSpan {
            slot: Integer {
                value: value.into(),
                suffix: None,
            },
            span: at(loc),
        })
    };
    let innermost = List {
        lt: tok(at(8)),
        items: [num("3", 9)].into_iter().collect(),
        gt: tok(at(10)),
    };
    let bracketed = Bracketed {
        bracket: Group {
            open: tok(at(4)),
            slot: (),
            close: tok(at(11)),
        },
        items: [num("2", 5), Item::List(innermost)].into_iter().collect(),
    };
    List {
        lt: tok(at(0)),
        items: [num("1", 1), Item::Bracketed(bracketed)]
            .into_iter()
            .collect(),
        gt: tok(at(12)),
    }
}

#[test]
fn punctuated_spanned() {
    let at = |loc| Span {
        line: 1,
        col: loc + 1,
        loc,
    };
    let list = punctuated_tree(at);
    assert_eq!(list.span().loc, 12);
    let punctuated::Item::Bracketed(b) = list.items.get(1).unwrap() else {
        panic!("the second item is the bracketed list");
    };
    assert_eq!(b.span().loc, 11);
}

#[cfg(feature = "proc_macro2")]
#[test]
fn punctuated_unparse() {
    use syan::parse::Unparse;
    let list = punctuated_tree(|_| syan::source::proc_macro2::Span::default());
    let mut out = Vec::<proc_macro2::TokenTree>::new();
    list.unparse(&mut (&mut out)).unwrap();
    assert_eq!(tokens(out), "<1,[2,<3>]>");
}
