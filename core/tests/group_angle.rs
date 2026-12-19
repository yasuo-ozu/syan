//! `GroupAngle<T, S>`: a `T` between `<` and `>`.
//!
//! Unlike the other group aliases, `<` and `>` are ordinary punctuation on both sources: characters
//! on the text source, and two `Punct` tokens on the token source, never one `TokenTree::Group`. So
//! the alias has no impl of its own. `Group`'s generic `Parse` and flat `Unparse` impls cover the
//! type form, and the derives' blanket group traits cover a `#[group(..)]` holder and a
//! `#[propagate(group)]` field. Each shape runs on both sources: the type form outside a cycle, a
//! holder outside and inside a cycle, and a `#[propagate(group)]` field inside a cycle, under both
//! `#[recurse]` engines.
//!
//! `Unparse` runs on the token source only. The delimiters are `Symbol`s, and a `Symbol` is
//! `Unparse` over a text atom only if the atom is `From<String>`, which `WithSpan<char, Span>` is
//! not. So no `GroupAngle` is `Unparse` over text. The derived `Unparse` impls below still compile;
//! they just do not apply to the text atom.

use syan::error::ParseError;
use syan::nested::group::GroupAngle;
use syan::parse::Parse;
use syan::source::string::Span;
use syan::span::{Spanned, WithSpan};
use syan_literal::Integer;

/// A node written back as the text it was read from, without the spaces.
trait Render {
    fn render(&self) -> String;
}

/// `Render` for a grammar module's `Item` and `List`, given the path from a `List` to its items.
macro_rules! render {
    ($m:ident, $($items:ident).+) => {
        impl<S: syan::span::Span> Render for $m::Item<S> {
            fn render(&self) -> String {
                match self {
                    $m::Item::Num(n) => n.slot.value.clone(),
                    $m::Item::List(l) => l.render(),
                }
            }
        }

        impl<S: syan::span::Span> Render for $m::List<S> {
            fn render(&self) -> String {
                let items: Vec<String> = self.$($items).+.iter().map(Render::render).collect();
                format!("<{}>", items.join(" "))
            }
        }
    };
}

/// `7` inside `n` pairs of angle brackets, the closers written together.
fn nested(n: usize) -> String {
    format!("{}7{}", "<".repeat(n), ">".repeat(n))
}

// ── The type form, outside a cycle ───────────────────────────────────────────────────────────────

#[test]
fn text_type_form() {
    let g: GroupAngle<Integer, Span> = Parse::parse("<1>").unwrap();
    assert_eq!(g.slot.value, "1");
    assert_eq!((g.open.span.loc, g.close.span.loc), (0, 2));
    // A group's span is its delimiters', and `migrate` on the text source keeps the later one.
    assert_eq!(g.span().loc, 2);

    let g: GroupAngle<Integer, Span> = Parse::parse("< 1 >").unwrap();
    assert_eq!(g.slot.value, "1");
    assert_eq!((g.open.span.loc, g.close.span.loc), (0, 4));
    assert_eq!(g.span().loc, 4);

    // Openers and closers written together are still one character each.
    let g: GroupAngle<GroupAngle<Integer, Span>, Span> = Parse::parse("<<1>>").unwrap();
    assert_eq!(g.slot.slot.value, "1");
    assert_eq!((g.open.span.loc, g.slot.open.span.loc), (0, 1));
    assert_eq!((g.slot.close.span.loc, g.close.span.loc), (3, 4));
}

#[test]
fn text_type_form_rejects() {
    // Another delimiter fails where it is.
    let err = <GroupAngle<Integer, Span>>::parse("(1)").unwrap_err();
    assert!(matches!(err, ParseError::Symbol { .. }), "{err:?}");
    assert_eq!(err.to_string(), "1:1: expected `<`");

    // A missing closer fails at the end of the input.
    let err = <GroupAngle<Integer, Span>>::parse("<1").unwrap_err();
    assert!(matches!(err, ParseError::Eof { .. }), "{err:?}");
}

// ── A `#[group(..)]` holder, outside a cycle ─────────────────────────────────────────────────────

mod holder_plain {
    use syan::nested::group::GroupAngle;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan_literal::Integer;

    #[derive(Parse, Unparse, Spanned)]
    pub struct Args<S: syan::span::Span> {
        pub angle: GroupAngle<(), S>,
        #[group(self.angle)]
        pub items: Vec<WithSpan<Integer, S>>,
    }
}

#[test]
fn text_holder_outside_a_cycle() {
    const SRC: &str = "<1 2 3>";
    let args: holder_plain::Args<Span> = Parse::parse(SRC).unwrap();
    let items: Vec<&str> = args.items.iter().map(|n| n.slot.value.as_str()).collect();
    assert_eq!(items, ["1", "2", "3"]);
    assert_eq!(
        (args.angle.open.span.loc, args.angle.close.span.loc),
        (0, 6)
    );
    assert_eq!(args.span().loc, SRC.len() - 1);

    assert!(holder_plain::Args::<Span>::parse("[1 2 3]").is_err());
    assert!(holder_plain::Args::<Span>::parse("<1 2 3").is_err());
}

// ── A `#[group(..)]` holder, inside a cycle ──────────────────────────────────────────────────────
//
// `List` reaches itself through the `Vec<Item>` in its holder.

#[syan::parse::recurse]
mod holder_ranked {
    use syan::nested::group::GroupAngle;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan_literal::Integer;

    #[derive(Parse, Unparse, Spanned)]
    pub struct List<S: syan::span::Span> {
        pub angle: GroupAngle<(), S>,
        #[group(self.angle)]
        pub items: Vec<Item<S>>,
    }

    #[derive(Parse, Unparse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        List(List<S>),
    }
}

#[syan::parse::recurse(structural)]
mod holder_structural {
    use syan::nested::group::GroupAngle;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan_literal::Integer;

    #[derive(Parse, Unparse, Spanned)]
    pub struct List<S: syan::span::Span> {
        pub angle: GroupAngle<(), S>,
        #[group(self.angle)]
        pub items: Vec<Item<S>>,
    }

    #[derive(Parse, Unparse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        List(List<S>),
    }
}

render!(holder_ranked, items);
render!(holder_structural, items);

// ── A `#[propagate(group)]` field, inside a cycle ────────────────────────────────────────────────

#[syan::parse::recurse]
mod propagated_ranked {
    use syan::nested::group::GroupAngle;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan_literal::Integer;

    #[derive(Parse, Unparse, Spanned)]
    pub struct List<S: syan::span::Span> {
        #[propagate(group)]
        pub items: GroupAngle<Vec<Item<S>>, S>,
    }

    #[derive(Parse, Unparse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Num(WithSpan<Integer, S>),
        List(List<S>),
    }
}

// The bound on `S` is written twice here, and has to be. Under the structural engine, the bounds of
// a `#[propagate(group)]` field whose content names a cycle member mention that member, `Item<S>`.
// The engine copies the where-clause bounds onto a helper trait of its own, but not the inline ones,
// and there `Item<S>` needs `S: Span`. With the inline bound alone, the expansion fails with E0277,
// "`S: Span` is not satisfied" (pinned in `ui.rs`). With the where-clause alone, the derived
// `Spanned` asks `S: Spanned`, which no span type is: it leaves a type parameter alone only when the
// parameter has an inline bound. `GroupBracket` needs the same; the ranked engine, above, needs the
// inline bound only.
#[syan::parse::recurse(structural)]
mod propagated_structural {
    use syan::nested::group::GroupAngle;
    use syan::parse::{Parse, Unparse};
    use syan::span::{Spanned, WithSpan};
    use syan_literal::Integer;

    #[derive(Parse, Unparse, Spanned)]
    pub struct List<S: syan::span::Span>
    where
        S: syan::span::Span,
    {
        #[propagate(group)]
        pub items: GroupAngle<Vec<Item<S>>, S>,
    }

    #[derive(Parse, Unparse, Spanned)]
    pub enum Item<S: syan::span::Span>
    where
        S: syan::span::Span,
    {
        Num(WithSpan<Integer, S>),
        List(List<S>),
    }
}

render!(propagated_ranked, items.slot);
render!(propagated_structural, items.slot);

/// Parse each source as a `List` and an `Item` and check what was read, on the text source.
fn text_cycle<L, I>()
where
    L: Parse<WithSpan<char, Span>> + Render + Spanned<Span = Span>,
    I: Parse<WithSpan<char, Span>> + Render + Spanned<Span = Span>,
    L::Error: std::fmt::Debug,
    I::Error: std::fmt::Debug,
{
    for src in ["<1 <2> 3>", "<1 <2 <3 <4>>> 5>", "<<1>>", "<>"] {
        let list = L::parse(src).unwrap();
        assert_eq!(list.render(), src);
        assert_eq!(list.span().loc, src.len() - 1, "{src}");
    }
    let src = nested(40);
    let item = I::parse(&*src).unwrap();
    assert_eq!(item.render(), src);
    assert_eq!(item.span().loc, src.len() - 1);

    // A missing closer, deep inside.
    assert!(L::parse("<1 <2 <3> 4>").is_err());
    // Another delimiter.
    assert!(L::parse("[1]").is_err());
}

#[test]
fn text_holder_in_a_cycle() {
    text_cycle::<holder_ranked::List<Span>, holder_ranked::Item<Span>>();
    text_cycle::<holder_structural::List<Span>, holder_structural::Item<Span>>();
}

#[test]
fn text_propagated_group_in_a_cycle() {
    text_cycle::<propagated_ranked::List<Span>, propagated_ranked::Item<Span>>();
    text_cycle::<propagated_structural::List<Span>, propagated_structural::Item<Span>>();
}

// ── The token source ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "proc_macro2")]
mod tokens {
    use super::*;
    use proc_macro2::{Spacing, TokenStream, TokenTree};
    use syan::parse::Unparse;
    use syan::source::proc_macro2::Span;

    fn stream(src: &str) -> TokenStream {
        src.parse().unwrap()
    }

    /// Write `value` out as tokens.
    fn unparse<T: Unparse<TokenTree>>(value: &T) -> Vec<TokenTree> {
        let mut out = Vec::<TokenTree>::new();
        value.unparse(&mut (&mut out)).unwrap();
        out
    }

    /// Whitespace-free rendering of tokens, so two streams compare by their tokens alone.
    fn text(tokens: impl IntoIterator<Item = TokenTree>) -> String {
        let stream: TokenStream = tokens.into_iter().collect();
        stream.to_string().split_whitespace().collect()
    }

    /// The punctuation in `tokens`, with its spacing.
    fn puncts(tokens: impl IntoIterator<Item = TokenTree>) -> Vec<(char, Spacing)> {
        tokens
            .into_iter()
            .filter_map(|tt| match tt {
                TokenTree::Punct(p) => Some((p.as_char(), p.spacing())),
                _ => None,
            })
            .collect()
    }

    /// A span read from a token is a real one, not the default.
    fn is_real(span: Span) -> bool {
        Option::<proc_macro2::Span>::from(span).is_some()
    }

    #[test]
    fn closers_written_together_are_two_puncts() {
        // What the rest of this module relies on: `>>` is two `>`, the first joint to the second.
        assert_eq!(
            puncts(stream("<1 <2>>")),
            [
                ('<', Spacing::Alone),
                ('<', Spacing::Alone),
                ('>', Spacing::Joint),
                ('>', Spacing::Alone),
            ]
        );
        assert_eq!(
            puncts(stream("<<1>>")),
            [
                ('<', Spacing::Joint),
                ('<', Spacing::Alone),
                ('>', Spacing::Joint),
                ('>', Spacing::Alone),
            ]
        );
    }

    #[test]
    fn type_form() {
        for src in ["<1>", "< 1 >"] {
            let g: GroupAngle<Integer, Span> = Parse::parse(stream(src)).unwrap();
            assert_eq!(g.slot.value, "1");
            assert!(is_real(g.open.span.clone()) && is_real(g.close.span.clone()));
            assert!(is_real(g.span()));

            // Written back as three tokens, not one group token.
            let out = unparse(&g);
            assert_eq!(out.len(), 3, "{out:?}");
            assert!(matches!(&out[0], TokenTree::Punct(p) if p.as_char() == '<'));
            assert!(matches!(&out[2], TokenTree::Punct(p) if p.as_char() == '>'));
            assert_eq!(text(out), "<1>");
        }

        // Openers and closers written together.
        let g: GroupAngle<GroupAngle<Integer, Span>, Span> = Parse::parse(stream("<<1>>")).unwrap();
        assert_eq!(g.slot.slot.value, "1");
        let out = unparse(&g);
        assert_eq!(text(out.clone()), "<<1>>");
        // Each delimiter is written alone, so the closers are no longer joint. They read the same.
        assert_eq!(
            puncts(out.clone()),
            [
                ('<', Spacing::Alone),
                ('<', Spacing::Alone),
                ('>', Spacing::Alone),
                ('>', Spacing::Alone),
            ]
        );
        let again: GroupAngle<GroupAngle<Integer, Span>, Span> =
            Parse::parse(out.into_iter().collect::<TokenStream>()).unwrap();
        assert_eq!(again.slot.slot.value, "1");
    }

    #[test]
    fn type_form_rejects() {
        // `(1)` is one group token, not a `<`.
        let err = <GroupAngle<Integer, Span>>::parse(stream("(1)")).unwrap_err();
        assert!(matches!(err, ParseError::Symbol { .. }), "{err:?}");
        let err = <GroupAngle<Integer, Span>>::parse(stream("<1")).unwrap_err();
        assert!(matches!(err, ParseError::Eof { .. }), "{err:?}");
    }

    #[test]
    fn holder_outside_a_cycle() {
        let src = stream("<1 2 3>");
        let args: holder_plain::Args<Span> = Parse::parse(src.clone()).unwrap();
        let items: Vec<&str> = args.items.iter().map(|n| n.slot.value.as_str()).collect();
        assert_eq!(items, ["1", "2", "3"]);
        assert!(is_real(args.span()));
        assert_eq!(text(unparse(&args)), text(src));

        assert!(holder_plain::Args::<Span>::parse(stream("[1 2 3]")).is_err());
        assert!(holder_plain::Args::<Span>::parse(stream("<1 2 3")).is_err());
    }

    /// Parse each source as a `List` and an `Item`, check what was read, and write it back.
    fn token_cycle<L, I>()
    where
        L: Parse<TokenTree> + Unparse<TokenTree> + Render + Spanned<Span = Span>,
        I: Parse<TokenTree> + Unparse<TokenTree> + Render + Spanned<Span = Span>,
        L::Error: std::fmt::Debug,
        I::Error: std::fmt::Debug,
    {
        for src in ["<1 <2> 3>", "<1 <2>>", "<1 <2 <3 <4>>> 5>", "<<1>>", "<>"] {
            let list = L::parse(stream(src)).unwrap();
            assert_eq!(list.render(), src);
            assert!(is_real(list.span()), "{src}");
            let out = unparse(&list);
            assert_eq!(text(out.clone()), text(stream(src)));
            // What is written reads back as the same tree.
            let again = L::parse(out.into_iter().collect::<TokenStream>()).unwrap();
            assert_eq!(again.render(), src);
        }
        let src = nested(40);
        let item = I::parse(stream(&src)).unwrap();
        assert_eq!(item.render(), src);
        assert_eq!(text(unparse(&item)), src);

        assert!(L::parse(stream("<1 <2 <3> 4>")).is_err());
        assert!(L::parse(stream("[1]")).is_err());
    }

    #[test]
    fn holder_in_a_cycle() {
        token_cycle::<holder_ranked::List<Span>, holder_ranked::Item<Span>>();
        token_cycle::<holder_structural::List<Span>, holder_structural::Item<Span>>();
    }

    #[test]
    fn propagated_group_in_a_cycle() {
        token_cycle::<propagated_ranked::List<Span>, propagated_ranked::Item<Span>>();
        token_cycle::<propagated_structural::List<Span>, propagated_structural::Item<Span>>();
    }
}
