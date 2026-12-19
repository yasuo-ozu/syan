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
/// Its `Parse::Error` is a plain `ParseError`. `Punctuated` and tuples, below, are the wrappers whose
/// error type is computed from their parameters' errors.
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

/// Where a text span starts and ends, as `char` offsets.
fn ends(span: Span) -> (u32, u32) {
    (span.loc, span.end_loc)
}

/// The text of an integer leaf.
fn int<S>(n: &syan::span::WithSpan<syan_literal::Integer, S>) -> &str {
    &n.slot.value
}

/// Whitespace-free rendering of a token stream, so two streams compare by their tokens alone.
#[cfg(feature = "proc_macro2")]
fn tokens(stream: impl IntoIterator<Item = proc_macro2::TokenTree>) -> String {
    let stream: proc_macro2::TokenStream = stream.into_iter().collect();
    stream.to_string().split_whitespace().collect()
}

// ── `Group<T, O, C>` written out, by position ────────────────────────────────────────────────────
//
// Splitting a group into its content and delimiters works on the text source, where the delimiters
// are characters, and only there; `#[propagate(group)]` (at the end of this file) is the spelling
// that also works on a token source. These pin that positions and types reach a group's parts.

#[syan::parse::recurse]
mod group_type {
    use syan::nested::group::Group;
    use syan::parse::Parse;
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::chars;
    use syan_literal::Integer;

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
    // `Group`'s span runs from its opener to its closer.
    assert_eq!(ends(list.span()), (0, 12));
    assert_eq!(ends(nested.span()), (3, 9));
}

// ── An alias, by type ────────────────────────────────────────────────────────────────────────────

#[syan::parse::recurse]
mod group_alias {
    use syan::nested::group::GroupParen;
    use syan::parse::Parse;
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::chars;
    use syan_literal::Integer;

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
    assert_eq!(ends(list.span()), (0, 10));
}

// ── Positions and types mixed in one attribute ───────────────────────────────────────────────────

#[syan::parse::recurse]
mod mixed {
    use syan::nested::group::Group;
    use syan::parse::Parse;
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::chars;
    use syan_literal::Integer;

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
    assert_eq!(ends(list.span()), (0, 6));
}

// ── `#[propagate]` alone is position 0 ───────────────────────────────────────────────────────────

#[syan::parse::recurse]
mod default_position {
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::Token;
    use syan_literal::Integer;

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
    assert_eq!(ends(list.span()), (0, 10));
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
    use syan::nested::group::GroupBracket;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::Token;
    use syan_literal::Integer;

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
    assert_eq!(ends(list.span()), (0, 21));
    let pair_positions::Item::Angle(angle) = &list.items[1].item else {
        panic!("the second item is `<[2, 3]>`");
    };
    assert_eq!(ends(angle.span()), (4, 11));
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
    use syan::nested::group::GroupBracket;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::Token;
    use syan_literal::Integer;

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
    assert_eq!(ends(list.span()), (0, 21));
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

// ── `Punctuated` (plain field and `#[group]`) ───────────────────────────────────────────────────
//
// `Punctuated`'s `Parse::Error` is `<Item::Error as UnionWith<Punct::Error>>::Output`. Once the
// separator's bound is a where-clause premise, its `Error` is a rigid projection, known only by its
// bounds. The item is a cycle member, whose error is the cycle's leaf fold `U`, and every member
// carries `U: UnionWith<E_comma>` for the `#[propagate]`d comma, so the union still resolves.

#[syan::parse::recurse]
mod punctuated {
    use syan::nested::group::GroupBracket;
    use syan::nested::punctuated::Punctuated;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::Token;
    use syan_literal::Integer;

    #[derive(Parse, Unparse, Spanned)]
    pub struct List<S: syan::span::Span> {
        pub lt: Token![S => <],
        #[propagate(0, 1)]
        pub items: Punctuated<Item<S>, Token![S => ,]>,
        pub gt: Token![S => >],
    }

    #[derive(Parse, Unparse, Spanned)]
    pub struct Bracketed<S: syan::span::Span> {
        pub bracket: GroupBracket<(), S>,
        #[group(self.bracket)]
        #[propagate(Item<S>, Token![S => ,])]
        pub items: Punctuated<Item<S>, Token![S => ,]>,
    }

    #[derive(Parse, Unparse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        List(List<S>),
        Bracketed(Bracketed<S>),
    }
}

fn render_punctuated_item<S: syan::span::Span>(item: &punctuated::Item<S>) -> String {
    let join = |items: &syan::nested::punctuated::Punctuated<punctuated::Item<S>, _>| {
        items
            .iter()
            .map(render_punctuated_item)
            .collect::<Vec<_>>()
            .join(", ")
    };
    match item {
        punctuated::Item::Num(n) => int(n).to_owned(),
        punctuated::Item::List(l) => format!("<{}>", join(&l.items)),
        punctuated::Item::Bracketed(b) => format!("[{}]", join(&b.items)),
    }
}

const PUNCTUATED_SRC: &str = "<1, [2, <3>]>";

#[test]
fn punctuated_parse_and_span() {
    let list: punctuated::List<Span> = Parse::parse(PUNCTUATED_SRC).unwrap();
    assert_eq!(list.items.len(), 2);
    let item = punctuated::Item::List(list);
    assert_eq!(render_punctuated_item(&item), PUNCTUATED_SRC);
    let punctuated::Item::List(list) = item else {
        unreachable!()
    };
    assert_eq!(ends(list.span()), (0, 12));
    let punctuated::Item::Bracketed(b) = list.items.get(1).unwrap() else {
        panic!("the second item is the bracketed list");
    };
    assert_eq!(b.items.len(), 2);
    assert_eq!(ends(b.span()), (4, 11));
}

#[cfg(feature = "proc_macro2")]
#[test]
fn punctuated_unparse() {
    use syan::parse::Unparse;
    let src = template_quote::quote! { <1, [2, <3>]> };
    let list: punctuated::List<syan::source::proc_macro2::Span> =
        Parse::parse(src.clone()).unwrap();
    let mut out = Vec::<proc_macro2::TokenTree>::new();
    list.unparse(&mut (&mut out)).unwrap();
    assert_eq!(tokens(out), tokens(src));
}

// ── `Punctuated` with the cycle in its separators (plain field and `#[group]`) ──────────────────────
//
// The other way round: the item is the non-cycle part and the separator is a cycle node, so the
// item's rigid error is on the LEFT of `Punctuated`'s `UnionWith`. No impl can match an unknown type
// there. What makes it resolve is the cycle's own error type: every member's `Parse::Error` is the
// `UnionWith` fold `U` of the cycle's leaves (the non-member types it parses: the brackets, the
// comma and the item), and every member carries `E_item: UnionWith<U>` for the `#[propagate]`d item,
// which is exactly what `Punctuated<Leaf, Member>` asks.

#[syan::parse::recurse]
mod punctuated_leaf_item {
    use syan::nested::group::GroupBracket;
    use syan::nested::punctuated::Punctuated;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::Token;
    use syan_literal::Integer;

    #[derive(Parse, Unparse, Spanned)]
    pub struct List<S: syan::span::Span> {
        pub lt: Token![S => <],
        #[propagate(0, 1)]
        pub items: Punctuated<WithSpan<Integer, S>, Sep<S>>,
        pub gt: Token![S => >],
    }

    #[derive(Parse, Unparse, Spanned)]
    pub struct Bracketed<S: syan::span::Span> {
        pub bracket: GroupBracket<(), S>,
        #[group(self.bracket)]
        #[propagate(WithSpan<Integer, S>, Sep<S>)]
        pub items: Punctuated<WithSpan<Integer, S>, Sep<S>>,
    }

    /// Between two numbers: a comma, or a whole list.
    #[derive(Parse, Unparse, Spanned)]
    pub enum Sep<S: syan::span::Span> {
        Comma(Token![S => ,]),
        List(List<S>),
        Bracketed(Bracketed<S>),
    }
}

/// The numbers of a list, its separators' numbers left out.
fn leaf_item_numbers<S: syan::span::Span>(
    items: &syan::nested::punctuated::Punctuated<
        syan::span::WithSpan<syan_literal::Integer, S>,
        punctuated_leaf_item::Sep<S>,
    >,
) -> Vec<&str> {
    items.iter().map(int).collect()
}

const PUNCTUATED_LEAF_ITEM_SRC: &str = "<1, 2 <3, 4> 5 [6 <7> 8] 9>";

#[test]
fn punctuated_leaf_item_parse_and_span() {
    let list: punctuated_leaf_item::List<Span> = Parse::parse(PUNCTUATED_LEAF_ITEM_SRC).unwrap();
    // `<3, 4>` and `[6 <7> 8]` are separators, so the top list holds only these four.
    assert_eq!(leaf_item_numbers(&list.items), ["1", "2", "5", "9"]);
    let end = PUNCTUATED_LEAF_ITEM_SRC.len() as u32 - 1;
    assert_eq!(ends(list.span()), (0, end));
}

#[test]
fn punctuated_leaf_item_rejects_a_bad_separator() {
    // `;` is no separator, so the list ends after `1` and `>` is missing.
    assert!(punctuated_leaf_item::List::<Span>::parse("<1; 2>").is_err());
}

#[cfg(feature = "proc_macro2")]
#[test]
fn punctuated_leaf_item_tokens() {
    use syan::parse::Unparse;
    let src = template_quote::quote! { <1, 2 <3, 4> 5 [6 <7> 8] 9> };
    let list: punctuated_leaf_item::List<syan::source::proc_macro2::Span> =
        Parse::parse(src.clone()).unwrap();
    assert_eq!(leaf_item_numbers(&list.items), ["1", "2", "5", "9"]);
    let mut out = Vec::<proc_macro2::TokenTree>::new();
    list.unparse(&mut (&mut out)).unwrap();
    assert_eq!(tokens(out), tokens(src));
}

// ── Tuples, separator after and separator before (plain field and `#[group]`) ────────────────────
//
// A tuple of two or more lifts each element's error into `ParseError`, so a separator whose error
// is a rigid projection works at either end of it.

#[syan::parse::recurse]
mod tuples {
    use syan::nested::group::GroupBracket;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::Token;
    use syan_literal::Integer;

    /// `<1, 2,>`: every item followed by its comma.
    #[derive(Parse, Unparse, Spanned)]
    pub struct Trailing<S: syan::span::Span> {
        pub lt: Token![S => <],
        #[propagate(0.0, 0.1)]
        pub items: Vec<(Item<S>, Token![S => ,])>,
        pub gt: Token![S => >],
    }

    /// `[;1 ;2]`: every item preceded by `;`, the separator first this time.
    #[derive(Parse, Unparse, Spanned)]
    pub struct Leading<S: syan::span::Span> {
        pub bracket: GroupBracket<(), S>,
        #[group(self.bracket)]
        #[propagate(Token![S => ;], Item<S>)]
        pub items: Vec<(Token![S => ;], Item<S>)>,
    }

    #[derive(Parse, Unparse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        Trailing(Trailing<S>),
        Leading(Leading<S>),
    }
}

fn render_tuple_item<S: syan::span::Span>(item: &tuples::Item<S>) -> String {
    match item {
        tuples::Item::Num(n) => int(n).to_owned(),
        tuples::Item::Trailing(t) => {
            let items: Vec<String> = t
                .items
                .iter()
                .map(|(item, _)| format!("{},", render_tuple_item(item)))
                .collect();
            format!("<{}>", items.join(" "))
        }
        tuples::Item::Leading(l) => {
            let items: Vec<String> = l
                .items
                .iter()
                .map(|(_, item)| format!(";{}", render_tuple_item(item)))
                .collect();
            format!("[{}]", items.join(" "))
        }
    }
}

const TUPLE_SRC: &str = "<1, [;2 ;<3,>],>";

#[test]
fn tuples_parse_and_span() {
    let list: tuples::Trailing<Span> = Parse::parse(TUPLE_SRC).unwrap();
    assert_eq!(list.items.len(), 2);
    assert_eq!(ends(list.span()), (0, 15));
    let tuples::Item::Leading(leading) = &list.items[1].0 else {
        panic!("the second item is the `;`-led list");
    };
    assert_eq!(leading.items.len(), 2);
    assert_eq!(ends(leading.span()), (4, 13));
    let item = tuples::Item::Trailing(list);
    assert_eq!(render_tuple_item(&item), TUPLE_SRC);
}

#[test]
fn tuples_stop_at_a_missing_separator() {
    // `2` has no comma after it, so its pair fails and the `Vec` stops before it: `>` is expected
    // where `2` is.
    let Err(err) = tuples::Trailing::<Span>::parse("<1, 2>") else {
        panic!("`2` has no comma");
    };
    assert_eq!(err.span().loc, 4);
}

#[cfg(feature = "proc_macro2")]
#[test]
fn tuples_unparse() {
    use syan::parse::Unparse;
    let src = template_quote::quote! { <1, [;2 ;<3,>],> };
    let list: tuples::Trailing<syan::source::proc_macro2::Span> =
        Parse::parse(src.clone()).unwrap();
    let mut out = Vec::<proc_macro2::TokenTree>::new();
    list.unparse(&mut (&mut out)).unwrap();
    assert_eq!(tokens(out), tokens(src));
}

// ── A whole group: `#[propagate(group)]` ─────────────────────────────────────────────────────────
//
// Splitting a group into its content and its two delimiters only works where the delimiters are
// atoms. A token source holds `[..]` as one `TokenTree::Group`, which only the group's own impls
// read and write, so `group` bounds the field type on each derive's group trait instead
// (`GroupedParse`, `GroupedUnparse`, `GroupedSpanned`). These ask nothing of the content and name no
// hidden delimiter, so it works written out, through an alias, and around content that needs
// splitting itself. Every shape below derives all three traits and runs on both sources.

#[syan::parse::recurse]
mod whole_group {
    use syan::nested::group::{Group, GroupBrace, GroupBracket, GroupParen};
    use syan::nested::punctuated::Punctuated;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::{chars, Token};
    use syan_literal::Integer;

    /// `[1 2]`: the group type written out.
    #[derive(Parse, Unparse, Spanned)]
    pub struct Written<S: syan::span::Span> {
        #[propagate(group)]
        pub items:
            Group<Vec<Item<S>>, WithSpan<chars::OpenBracket, S>, WithSpan<chars::CloseBracket, S>>,
    }

    /// `(1 2)`: through an alias that hides the delimiters.
    #[derive(Parse, Unparse, Spanned)]
    pub struct Aliased<S: syan::span::Span> {
        #[propagate(group)]
        pub items: GroupParen<Vec<Item<S>>, S>,
    }

    /// `{1, 2}`: content that needs splitting too, so its parts are listed after `group`.
    #[derive(Parse, Unparse, Spanned)]
    pub struct Listed<S: syan::span::Span> {
        #[propagate(group, 0.0, 0.1)]
        pub items: GroupBrace<Punctuated<Item<S>, Token![S => ,]>, S>,
    }

    /// `@[(1 2)]`: a group as the content of a `#[group]` field, where `group` travels into the
    /// generated substruct.
    #[derive(Parse, Unparse, Spanned)]
    pub struct Nested<S: syan::span::Span> {
        pub at: Token![S => @],
        pub bracket: GroupBracket<(), S>,
        #[group(self.bracket)]
        #[propagate(group)]
        pub inner: GroupParen<Vec<Item<S>>, S>,
    }

    #[derive(Parse, Unparse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        Written(Written<S>),
        Aliased(Aliased<S>),
        Listed(Listed<S>),
        Nested(Nested<S>),
    }
}

fn render_whole_group<S: syan::span::Span>(item: &whole_group::Item<S>) -> String {
    let seq = |items: &[whole_group::Item<S>], sep: &str| {
        items
            .iter()
            .map(render_whole_group)
            .collect::<Vec<_>>()
            .join(sep)
    };
    match item {
        whole_group::Item::Num(n) => int(n).to_owned(),
        whole_group::Item::Written(w) => format!("[{}]", seq(&w.items.slot, " ")),
        whole_group::Item::Aliased(a) => format!("({})", seq(&a.items.slot, " ")),
        whole_group::Item::Listed(l) => {
            let items: Vec<String> = l.items.slot.iter().map(render_whole_group).collect();
            format!("{{{}}}", items.join(", "))
        }
        whole_group::Item::Nested(n) => format!("@[({})]", seq(&n.inner.slot, " ")),
    }
}

const WHOLE_GROUP_SRC: &str = "[1 (2 {3, [4]}) @[(5 6)] 7]";

#[test]
fn whole_group_parse_and_span() {
    let item: whole_group::Item<Span> = Parse::parse(WHOLE_GROUP_SRC).unwrap();
    assert_eq!(render_whole_group(&item), WHOLE_GROUP_SRC);
    // A group's span runs from its opener to its closer.
    let at = |s: &str| WHOLE_GROUP_SRC.find(s).unwrap() as u32;
    let end = WHOLE_GROUP_SRC.len() as u32 - 1;
    assert_eq!(ends(item.span()), (0, end));
    let whole_group::Item::Written(top) = &item else {
        panic!("the outermost group is the written-out one");
    };
    let [_, whole_group::Item::Aliased(aliased), whole_group::Item::Nested(nested), _] =
        &top.items.slot[..]
    else {
        panic!("expected `1 (..) @[..] 7` inside the outer group");
    };
    assert_eq!(ends(aliased.span()), (at("(2"), at(") @")));
    let whole_group::Item::Listed(listed) = &aliased.items.slot[1] else {
        panic!("the parenthesised group holds `2 {{..}}`");
    };
    assert_eq!(listed.items.slot.len(), 2);
    assert_eq!(ends(listed.span()), (at("{"), at("}")));
    assert_eq!(nested.inner.slot.len(), 2);
    assert_eq!(ends(nested.span()), (at("@"), at(")] ") + 1));
}

#[test]
fn whole_group_rejects_the_wrong_delimiter() {
    let Err(err) = whole_group::Written::<Span>::parse("(1 2)") else {
        panic!("a written-out bracket group does not take parentheses");
    };
    assert_eq!(err.span().loc, 0);
}

#[cfg(feature = "proc_macro2")]
#[test]
fn whole_group_unparse() {
    use syan::parse::Unparse;
    let src = template_quote::quote! { [1 (2 {3, [4]}) @[(5 6)] 7] };
    let item: whole_group::Item<syan::source::proc_macro2::Span> =
        Parse::parse(src.clone()).unwrap();
    assert_eq!(render_whole_group(&item), WHOLE_GROUP_SRC);
    let mut out = Vec::<proc_macro2::TokenTree>::new();
    item.unparse(&mut (&mut out)).unwrap();
    // One `TokenTree::Group` per group, as the token source reads them.
    assert_eq!(out.len(), 1);
    assert!(matches!(&out[0], proc_macro2::TokenTree::Group(g)
        if g.delimiter() == proc_macro2::Delimiter::Bracket));
    assert_eq!(tokens(out), tokens(src));
}
