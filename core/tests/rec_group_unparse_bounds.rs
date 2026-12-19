// Parses `proc_macro2` tokens throughout; the whole suite is skipped without the optional
// dependency that provides them.
#![cfg(feature = "proc_macro2")]

//! Regression: the `Unparse` where-predicate synthesized for a `#[group(..)]` holder — §0(a) of
//! `known-gaps-rustyfi-port.md`, found porting a 173-type grammar.
//!
//! `extract_unparse` pushed `FieldTy: Unparse<Atom>` for **every** field, including the holder. A
//! holder never leaves through `Unparse` — `GroupedUnparse::unparse_with` writes its delimiters
//! around the content, and the two predicates covering that are pushed on the substruct branch. The
//! extra bound is not merely redundant: a holder does not have to be `Unparse` itself, so a holder
//! with delimiters of its own and no `Unparse` impl could not satisfy it at any atom.
//!
//! `Angle` below stands in for the port's `ParenGroup<()>`: a holder implementing `Grouped` and
//! nothing else. Its delimiters, `AngleOpen` and `AngleClose`, are `Parse` and `Unparse` at ONE
//! CONCRETE atom, and the derive's group traits come from them. Before the fix this file does not
//! compile. `AngleFilled` is a group type of its own too, used as a `#[propagate(group)]` field: the
//! derive writes any `Grouped` type there, not only `Group`.
//!
//! A group type of your own is written, and has a span, but it is not parsed: parsing has to make
//! the group, and `Grouped` cannot build one, so the derive only ever parses a `Group`. The types
//! that hold an `Angle` or an `AngleFilled` therefore derive `Unparse` alone, and the tests build
//! their values by hand. `AngleGroup` is the same delimiters in a `Group`, which is parsed as well,
//! with the same shapes.

use syan::error::ParseError;
use syan::nested::group::{Group, Grouped};
use syan::parse::unparse::Emitter;
use syan::parse::{Parse, ParseStream, Unparse};
use syan::source::proc_macro2::Span;
use template_quote::quote;

use proc_macro2::TokenTree;

/// `<`, one `Punct`.
#[derive(Debug, Default, Clone)]
pub struct AngleOpen;

/// `>`, one `Punct`.
#[derive(Debug, Default, Clone)]
pub struct AngleClose;

/// A `< … >`-delimited holder. Deliberately implements `Grouped` **only** — no `Parse`, no
/// `Unparse`, exactly like a consumer-defined delimiter pair.
#[derive(Debug, Default, Clone)]
pub struct Angle;

/// `Angle` filled with a `T`: a group type of its own, with the same delimiters.
pub struct AngleFilled<T>(pub T);

/// The same delimiters in a `Group`: parsed as well as written.
pub type AngleGroup<T> = Group<T, AngleOpen, AngleClose>;

fn punct_is(tt: &TokenTree, ch: char) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == ch)
}

/// Read the punctuation `ch`, or put back what is there instead.
fn expect_punct<S: ParseStream<Atom = TokenTree, Span = Span>>(
    stream: &mut S,
    ch: char,
) -> Result<(), ParseError<Span>> {
    match stream.next() {
        Some(tt) if punct_is(&tt, ch) => Ok(()),
        Some(tt) => {
            stream.push(tt);
            Err(ParseError::other(
                Span::default(),
                format!("expected `{ch}`"),
            ))
        }
        None => Err(ParseError::other(Span::default(), "eof")),
    }
}

fn write_punct<E: Emitter<TokenTree>>(sink: &mut E, ch: char) -> Result<(), E::Error> {
    sink.write_one(TokenTree::Punct(proc_macro2::Punct::new(
        ch,
        proc_macro2::Spacing::Alone,
    )))
}

impl Parse<TokenTree, Span> for AngleOpen {
    type Error = ParseError<Span>;

    fn parse_stream<S: ParseStream<Atom = TokenTree, Span = Span>>(
        stream: &mut S,
    ) -> Result<Self, Self::Error> {
        expect_punct(stream, '<').map(|()| AngleOpen)
    }
}

impl Parse<TokenTree, Span> for AngleClose {
    type Error = ParseError<Span>;

    fn parse_stream<S: ParseStream<Atom = TokenTree, Span = Span>>(
        stream: &mut S,
    ) -> Result<Self, Self::Error> {
        expect_punct(stream, '>').map(|()| AngleClose)
    }
}

impl Unparse<TokenTree> for AngleOpen {
    fn unparse<E: Emitter<TokenTree>>(&self, sink: &mut E) -> Result<(), E::Error> {
        write_punct(sink, '<')
    }
}

impl Unparse<TokenTree> for AngleClose {
    fn unparse<E: Emitter<TokenTree>>(&self, sink: &mut E) -> Result<(), E::Error> {
        write_punct(sink, '>')
    }
}

// `Angle` holds nothing, and its delimiters are always the same, so it does not store them.
impl Grouped for Angle {
    type Open = AngleOpen;
    type Close = AngleClose;
    type Slot = ();
    type With<T> = AngleFilled<T>;

    fn open(&self) -> &AngleOpen {
        &AngleOpen
    }

    fn close(&self) -> &AngleClose {
        &AngleClose
    }

    fn slot(&self) -> &() {
        &()
    }

    fn replace_slot<T>(self, slot: T) -> ((), AngleFilled<T>) {
        ((), AngleFilled(slot))
    }
}

impl<U> Grouped for AngleFilled<U> {
    type Open = AngleOpen;
    type Close = AngleClose;
    type Slot = U;
    type With<T> = AngleFilled<T>;

    fn open(&self) -> &AngleOpen {
        &AngleOpen
    }

    fn close(&self) -> &AngleClose {
        &AngleClose
    }

    fn slot(&self) -> &U {
        &self.0
    }

    fn replace_slot<T>(self, slot: T) -> (U, AngleFilled<T>) {
        (self.0, AngleFilled(slot))
    }
}

/// The same holder outside any cycle.
#[derive(Unparse)]
pub struct Angled {
    angle: Angle,
    #[group(self.angle)]
    inner: syan_literal::Integer,
}

#[syan::parse::recurse]
mod g {
    use syan::parse::Unparse;
    use syan_literal::Integer;

    // `inner` is a cycle member reached ONLY through the `angle` substruct.
    #[derive(Unparse)]
    pub enum Pat {
        Int(Integer),
        Angled {
            angle: super::Angle,
            #[group(self.angle)]
            inner: Box<Pat>,
        },
    }
}

/// A two-member SCC reached through the group substruct — the shape §0(b) is about, where the
/// substruct's field is `&'syan_substruct_ref Box<Body>` and `Body` is a *different* cycle member.
///
/// NOT A REGRESSION TEST for §0(b): this passes with or without the `peel_refs` half of the fix.
/// The port hit it on a 173-type grammar where the un-peeled spelling made `decycle` classify the
/// member as an outside leaf, so its premises were never hoisted and `SomeLeaf: Unparse<A>` was left
/// at a universally quantified atom. I could not shrink that to a minimal case — this module is the
/// closest shape that compiles, and it is kept as a smoke test of the two-member-through-a-group
/// path. `peel_refs` is retained on the strength of the port's evidence plus the fact that the two
/// spellings are equivalent as bounds (`&T: Unparse<A>` ⇐ `T: Unparse<A>`, `parse/unparse.rs:6`), so
/// it cannot weaken anything.
#[syan::parse::recurse]
mod m {
    use syan::parse::Unparse;
    use syan_literal::Integer;

    #[derive(Unparse)]
    pub enum PatBot {
        Int(Integer),
        Angled {
            angle: super::Angle,
            #[group(self.angle)]
            inner: Box<Body>,
        },
    }

    #[derive(Unparse)]
    pub struct Body {
        pub pat: Box<PatBot>,
    }
}

/// `AngleFilled` as a `#[propagate(group)]` field type: a group type that is not `Group`, and
/// implements only `Grouped`. The derive bounds the field on `GroupedUnparse`, and writes the
/// field's own content, `Grouped::slot`, between its delimiters.
#[syan::parse::recurse]
mod p {
    use syan::parse::Unparse;
    use syan_literal::Integer;

    #[derive(Unparse)]
    pub struct List {
        #[propagate(group)]
        pub items: super::AngleFilled<Vec<Item>>,
    }

    #[derive(Unparse)]
    pub enum Item {
        Int(Integer),
        List(List),
    }
}

/// The same under the structural engine.
#[syan::parse::recurse(structural)]
mod p_structural {
    use syan::parse::Unparse;
    use syan_literal::Integer;

    #[derive(Unparse)]
    pub struct List {
        #[propagate(group)]
        pub items: super::AngleFilled<Vec<Item>>,
    }

    #[derive(Unparse)]
    pub enum Item {
        Int(Integer),
        List(List),
    }
}

/// The shapes above with `AngleGroup` for `Angle` and `AngleFilled`, parsed as well as written.
#[derive(Parse, Unparse)]
pub struct GroupAngled {
    angle: AngleGroup<()>,
    #[group(self.angle)]
    inner: syan_literal::Integer,
}

#[syan::parse::recurse]
mod group_g {
    use syan::parse::{Parse, Unparse};
    use syan_literal::Integer;

    #[derive(Parse, Unparse)]
    pub enum Pat {
        Int(Integer),
        Angled {
            angle: super::AngleGroup<()>,
            #[group(self.angle)]
            inner: Box<Pat>,
        },
    }
}

#[syan::parse::recurse]
mod group_m {
    use syan::parse::{Parse, Unparse};
    use syan_literal::Integer;

    #[derive(Parse, Unparse)]
    pub enum PatBot {
        Int(Integer),
        Angled {
            angle: super::AngleGroup<()>,
            #[group(self.angle)]
            inner: Box<Body>,
        },
    }

    #[derive(Parse, Unparse)]
    pub struct Body {
        pub pat: Box<PatBot>,
    }
}

#[syan::parse::recurse]
mod group_p {
    use syan::parse::{Parse, Unparse};
    use syan_literal::Integer;

    #[derive(Parse, Unparse)]
    pub struct List {
        #[propagate(group)]
        pub items: super::AngleGroup<Vec<Item>>,
    }

    #[derive(Parse, Unparse)]
    pub enum Item {
        Int(Integer),
        List(List),
    }
}

#[syan::parse::recurse(structural)]
mod group_p_structural {
    use syan::parse::{Parse, Unparse};
    use syan_literal::Integer;

    #[derive(Parse, Unparse)]
    pub struct List {
        #[propagate(group)]
        pub items: super::AngleGroup<Vec<Item>>,
    }

    #[derive(Parse, Unparse)]
    pub enum Item {
        Int(Integer),
        List(List),
    }
}

fn int(n: u32) -> syan_literal::Integer {
    syan_literal::Integer {
        value: n.to_string(),
        suffix: None,
    }
}

/// `value` written to tokens, as a string.
fn written<T: Unparse<TokenTree>>(value: &T) -> String {
    let mut out = Vec::<TokenTree>::new();
    value.unparse(&mut (&mut out)).unwrap();
    out.into_iter()
        .collect::<proc_macro2::TokenStream>()
        .to_string()
}

/// `src` parsed as a `T` and written back.
fn round_trip<T: Parse<TokenTree, Span> + Unparse<TokenTree>>(
    src: &proc_macro2::TokenStream,
) -> String
where
    T::Error: std::fmt::Debug,
{
    written(&T::parse(src.clone()).unwrap())
}

/// `< 1 < 2 3 > < > 4 >`
fn propagated_src() -> proc_macro2::TokenStream {
    quote! { < 1 < 2 3 > < > 4 > }
}

#[test]
fn a_group_type_of_its_own_as_a_propagated_field() {
    use p::{Item, List};
    let list = List {
        items: AngleFilled(vec![
            Item::Int(int(1)),
            Item::List(List {
                items: AngleFilled(vec![Item::Int(int(2)), Item::Int(int(3))]),
            }),
            Item::List(List {
                items: AngleFilled(vec![]),
            }),
            Item::Int(int(4)),
        ]),
    };
    assert_eq!(written(&list), propagated_src().to_string());

    use p_structural::{Item as SItem, List as SList};
    let list = SList {
        items: AngleFilled(vec![
            SItem::Int(int(1)),
            SItem::List(SList {
                items: AngleFilled(vec![SItem::Int(int(2)), SItem::Int(int(3))]),
            }),
            SItem::List(SList {
                items: AngleFilled(vec![]),
            }),
            SItem::Int(int(4)),
        ]),
    };
    assert_eq!(written(&list), propagated_src().to_string());
}

#[test]
fn a_group_as_a_propagated_field() {
    let src = propagated_src();
    let list: group_p::List = Parse::parse(src.clone()).unwrap();
    assert_eq!(list.items.slot.len(), 4);
    let group_p::Item::List(inner) = &list.items.slot[1] else {
        panic!("the second item is the nested list");
    };
    assert_eq!(inner.items.slot.len(), 2);
    assert_eq!(written(&list), src.to_string());

    assert_eq!(
        round_trip::<group_p_structural::List>(&src),
        src.to_string()
    );
}

#[test]
fn a_second_cycle_member_behind_a_group_substruct_keeps_its_premises() {
    let src = quote! { < < 7 > > };
    let p = m::PatBot::Angled {
        angle: Angle,
        inner: Box::new(m::Body {
            pat: Box::new(m::PatBot::Angled {
                angle: Angle,
                inner: Box::new(m::Body {
                    pat: Box::new(m::PatBot::Int(int(7))),
                }),
            }),
        }),
    };
    assert_eq!(written(&p), src.to_string());

    assert_eq!(round_trip::<group_m::PatBot>(&src), src.to_string());
}

/// `depth` angle groups around `7`, as `g::Pat`.
fn nested_pat(depth: usize) -> g::Pat {
    let mut pat = g::Pat::Int(int(7));
    for _ in 0..depth {
        pat = g::Pat::Angled {
            angle: Angle,
            inner: Box::new(pat),
        };
    }
    pat
}

/// `depth` angle groups around `7`, as tokens.
fn nested_src(depth: usize) -> proc_macro2::TokenStream {
    let mut src = quote! { 7 };
    for _ in 0..depth {
        src = quote! { < #src > };
    }
    src
}

#[test]
fn a_group_holder_needs_no_unparse_impl() {
    assert_eq!(written(&nested_pat(2)), nested_src(2).to_string());
    let src = nested_src(2);
    assert_eq!(round_trip::<group_g::Pat>(&src), src.to_string());
}

#[test]
fn deeply_nested_round_trips() {
    assert_eq!(written(&nested_pat(40)), nested_src(40).to_string());
    let src = nested_src(40);
    assert_eq!(round_trip::<group_g::Pat>(&src), src.to_string());
}

#[test]
fn a_group_holder_outside_a_cycle_round_trips() {
    let src = quote! { < 7 > };
    let p = Angled {
        angle: Angle,
        inner: int(7),
    };
    assert_eq!(written(&p), src.to_string());
    assert_eq!(round_trip::<GroupAngled>(&src), src.to_string());
}
