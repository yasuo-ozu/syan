//! A `#[group(..)]` field goes through its holder both ways. The derived `Parse` parses the holder's
//! delimiters around the content with `GroupedParse::parse_holder`, which gives back the content
//! and the holder. The derived `Unparse` writes the holder's delimiters around the content with
//! `GroupedUnparse::unparse_with`. For a `Group`
//! holder these are `Group<Content, O, C>` and `Group<&Content, &O, &C>`, read and written by the
//! group's own impls: atom by atom on the text source, as one `TokenTree::Group` on the token
//! source. The last tests check that `GroupedUnparse` covers the token source's groups through
//! `Group`'s own impls, that what it writes is that plain `Group`, and that a sink's error comes
//! back out from inside a group's content.
//!
//! Each shape runs outside a cycle and inside one, where the group's content reaches the type that
//! holds it, under both `#[recurse]` engines. A group-typed cycle field marked
//! `#[propagate(group)]` is written the same way, around its own delimiters. The text cases use
//! this file's own delimiters, which are `Unparse` over text atoms and deliberately not `Clone`:
//! writing borrows them. A custom holder is covered in `rec_group_unparse_bounds.rs`.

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
// The field is written around its own borrowed delimiters, so they need not be `Clone`. `Nested`
// takes such a field as the content of a `#[group]` holder.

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

// ── A `#[propagate(group)]` field whose content names no cycle member ────────────────────────────
//
// `Tagged` is in a cycle through `body`, while its group holds only a leaf. The field is still
// parsed through `GroupedParse`, so it is not a leaf of the cycle itself; its content is.

#[syan::parse::recurse]
mod propagated_leaf_ranked {
    use syan::nested::group::Group;
    use syan::parse::{Parse, Unparse};

    #[derive(Parse, Unparse)]
    pub struct Tagged {
        #[propagate(group)]
        pub tag: Group<super::Word, super::LBr, super::RBr>,
        pub body: Box<Item>,
    }

    #[derive(Parse, Unparse)]
    pub enum Item {
        Word(super::Word),
        Tagged(Tagged),
    }
}

#[syan::parse::recurse(structural)]
mod propagated_leaf_structural {
    use syan::nested::group::Group;
    use syan::parse::{Parse, Unparse};

    #[derive(Parse, Unparse)]
    pub struct Tagged {
        #[propagate(group)]
        pub tag: Group<super::Word, super::LBr, super::RBr>,
        pub body: Box<Item>,
    }

    #[derive(Parse, Unparse)]
    pub enum Item {
        Word(super::Word),
        Tagged(Tagged),
    }
}

#[test]
fn propagated_group_of_a_leaf() {
    assert_eq!(text::<propagated_leaf_ranked::Item>("[a] [b] c"), "[a][b]c");
    assert_eq!(
        text::<propagated_leaf_structural::Item>("[a] [b] c"),
        "[a][b]c"
    );
    // A missing `]` fails inside the group, with the group's own error.
    assert!(propagated_leaf_ranked::Item::parse("[a b").is_err());
    assert!(propagated_leaf_structural::Item::parse("[a b").is_err());
}

// ── `#[propagate(group)]` and `Spanned`: the content needs no span ──────────────────────────────
//
// A group's span is its delimiters', so the derived `Spanned` bounds the field on `GroupedSpanned`
// alone and asks nothing of the content: `Word` has no `Spanned` impl. `Tagged` is in a cycle
// through `body`, and its group comes last, so its span is the group's closing bracket.

#[syan::parse::recurse]
mod propagated_spanned_ranked {
    use syan::nested::group::GroupBracket;
    use syan::parse::Parse;
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::chars;

    #[derive(Parse, Spanned)]
    pub struct Tagged<S: syan::span::Span> {
        pub at: WithSpan<chars::Commat, S>,
        pub body: Box<Item<S>>,
        #[propagate(group)]
        pub tag: GroupBracket<super::Word, S>,
    }

    #[derive(Parse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Dot(WithSpan<chars::Dot, S>),
        Tagged(Tagged<S>),
    }
}

#[syan::parse::recurse(structural)]
mod propagated_spanned_structural {
    use syan::nested::group::GroupBracket;
    use syan::parse::Parse;
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::chars;

    #[derive(Parse, Spanned)]
    pub struct Tagged<S: syan::span::Span> {
        pub at: WithSpan<chars::Commat, S>,
        pub body: Box<Item<S>>,
        #[propagate(group)]
        pub tag: GroupBracket<super::Word, S>,
    }

    #[derive(Parse, Spanned)]
    pub enum Item<S: syan::span::Span> {
        Dot(WithSpan<chars::Dot, S>),
        Tagged(Tagged<S>),
    }
}

#[test]
fn propagated_group_span_needs_no_content_span() {
    use syan::span::Spanned;
    const SRC: &str = "@ @ . [a] [bc]";
    let ends = |s: Span| (s.loc as usize, s.end_loc as usize);

    let outer: propagated_spanned_ranked::Tagged<Span> = Parse::parse(SRC).unwrap();
    assert_eq!(outer.tag.slot, Word("bc".into()));
    assert_eq!(ends(outer.span()), (0, SRC.rfind(']').unwrap()));
    let propagated_spanned_ranked::Item::Tagged(inner) = &*outer.body else {
        panic!("the body of the outer `@` is the inner one");
    };
    assert_eq!(ends(inner.span()), (2, SRC.find(']').unwrap()));

    let outer: propagated_spanned_structural::Tagged<Span> = Parse::parse(SRC).unwrap();
    assert_eq!(ends(outer.span()), (0, SRC.rfind(']').unwrap()));
    let propagated_spanned_structural::Item::Tagged(inner) = &*outer.body else {
        panic!("the body of the outer `@` is the inner one");
    };
    assert_eq!(ends(inner.span()), (2, SRC.find(']').unwrap()));
}

// The token source with the default engine is in `recurse_propagate.rs` (`whole_group`).
#[cfg(feature = "proc_macro2")]
#[syan::parse::recurse(structural)]
mod tokens_propagated_structural {
    use syan::nested::group::GroupBracket;
    use syan::parse::{Parse, Unparse};
    use syan_literal::Integer;

    #[derive(Parse, Unparse)]
    pub struct List<S> {
        #[propagate(group)]
        pub items: GroupBracket<Vec<Item<S>>, S>,
    }

    #[derive(Parse, Unparse)]
    pub enum Item<S> {
        Num(Integer),
        List(List<S>),
    }
}

#[cfg(feature = "proc_macro2")]
#[test]
fn tokens_propagated_group_structural() {
    use syan::source::proc_macro2::Span;
    let src = template_quote::quote! { [1 [2] 3] };
    assert_eq!(
        tokens::<tokens_propagated_structural::List<Span>>(&src),
        src.to_string()
    );
    let src = nested_tokens(60);
    assert_eq!(
        tokens::<tokens_propagated_structural::List<Span>>(&src),
        src.to_string()
    );
}

// ── The group traits by hand ─────────────────────────────────────────────────────────────────────
//
// What the derive does for a holder, written once for any holder `H` and any atom: parse the
// holder's delimiters around the content with `GroupedParse::parse_holder`, which gives back the
// content and the holder; to write, write the holder's delimiters around the content with
// `GroupedUnparse::unparse_with`. Generic, as in the derived impls, so only the group traits say
// how the group is read and written.

/// Parse `T` inside the holder `H`'s delimiters, and give back the holder and the `T`.
fn parse_in<A, H, T>(
    src: impl syan::parse::IntoParseStream<Atom = A>,
) -> Result<(H, T), ParseError<syan::span::SpanOf<A>>>
where
    A: syan::span::Spanned,
    H: syan::_imp::group::GroupedParse<A>,
    T: Parse<A>,
{
    let mut stream = src.into_parse_stream();
    let (slot, holder) = H::parse_holder::<T, _>(&mut stream)?;
    Ok((holder, slot))
}

/// Write `slot` inside the holder `h`'s delimiters.
fn write_in<A, H, T, E>(h: &H, slot: &T, sink: &mut E) -> Result<(), E::Error>
where
    H: syan::_imp::group::GroupedUnparse<A>,
    T: Unparse<A>,
    E: Emitter<A>,
{
    h.unparse_with(slot, sink)
}

#[test]
fn grouped_replace_slot_round_trip() {
    use syan::nested::group::{Group, Grouped};
    type Holder = Group<(), LBr, RBr>;

    let holder: Holder = Group {
        open: LBr,
        slot: (),
        close: RBr,
    };
    assert_eq!(
        (holder.open(), holder.slot(), holder.close()),
        (&LBr, &(), &RBr)
    );
    // Filling the holder gives back what it held, and the same delimiters around the new content.
    let ((), filled) = holder.replace_slot(Word("x".into()));
    assert_eq!(filled.slot, Word("x".into()));
    // Emptying it again gives back the content, and the holder's own type.
    let (word, holder): (Word, Holder) = filled.replace_slot(());
    assert_eq!(word, Word("x".into()));
    assert_eq!((holder.open, holder.close), (LBr, RBr));
}

#[test]
fn text_through_the_group_traits() {
    use syan::nested::group::Group;
    type Holder = Group<(), LBr, RBr>;

    let (holder, word): (Holder, Word) = parse_in("[ab]").unwrap();
    assert_eq!(word, Word("ab".into()));
    assert_eq!((&holder.open, &holder.close), (&LBr, &RBr));
    let mut out: Vec<Atom> = Vec::new();
    write_in(&holder, &word, &mut (&mut out)).unwrap();
    assert_eq!(out.into_iter().map(|a| a.slot).collect::<String>(), "[ab]");
    // The wrong delimiter fails where it is.
    let err = parse_in::<Atom, Holder, Word>("(ab)").unwrap_err();
    assert_eq!(err.span().loc, 0);
}

#[cfg(feature = "proc_macro2")]
#[test]
fn tokens_through_the_group_traits() {
    use proc_macro2::TokenTree;
    use syan::nested::group::GroupBracket;
    use syan::source::proc_macro2::Span;
    use syan_literal::Integer;
    type Holder = GroupBracket<(), Span>;

    let src = template_quote::quote! { [7] };
    let (holder, int): (Holder, Integer) = parse_in(src.clone()).unwrap();
    assert_eq!(int.value, "7");
    // Written around the content again, it is the same one `TokenTree::Group`.
    let mut out = Vec::<TokenTree>::new();
    write_in(&holder, &int, &mut (&mut out)).unwrap();
    assert_eq!(
        out.into_iter()
            .collect::<proc_macro2::TokenStream>()
            .to_string(),
        src.to_string()
    );
    // Anything but a bracket group is put back.
    let src = template_quote::quote! { (7) };
    assert!(parse_in::<TokenTree, Holder, Integer>(src).is_err());
}

// ── `GroupedUnparse` on the token source ─────────────────────────────────────────────────────────
//
// On the token source a group in `()`, `{}` or `[]` is one `TokenTree::Group`, so its delimiters
// cannot be written alone. `Group` has its own `GroupedUnparse` impl there, one per delimiter pair;
// `<>` goes through the blanket impl, since `<` and `>` are tokens of their own. Checked with the
// span both concrete and generic, and with content that cannot be written: the impls ask nothing of
// it.

#[cfg(feature = "proc_macro2")]
fn token_writable<H: syan::_imp::group::GroupedUnparse<proc_macro2::TokenTree>>() {}

#[cfg(feature = "proc_macro2")]
#[allow(dead_code)]
fn token_writable_for_any_span<S: syan::span::Span>() {
    use syan::nested::group::{GroupAngle, GroupBrace, GroupBracket, GroupParen};
    token_writable::<GroupParen<(), S>>();
    token_writable::<GroupBrace<(), S>>();
    token_writable::<GroupBracket<(), S>>();
    token_writable::<GroupAngle<(), S>>();
}

#[cfg(feature = "proc_macro2")]
#[test]
fn group_unparse_covers_token_groups() {
    use syan::nested::group::{GroupAngle, GroupBrace, GroupBracket, GroupParen};
    use syan::source::proc_macro2::Span;
    token_writable::<GroupParen<(), Span>>();
    token_writable::<GroupBrace<(), Span>>();
    token_writable::<GroupBracket<(), Span>>();
    token_writable::<GroupAngle<(), Span>>();
    token_writable_for_any_span::<Span>();
    // Content that is not `Unparse` at all.
    #[allow(dead_code)]
    struct NotWritable;
    token_writable::<GroupParen<NotWritable, Span>>();
    token_writable::<GroupBrace<NotWritable, Span>>();
    token_writable::<GroupBracket<NotWritable, Span>>();
}

// ── A failed write inside a group's content ──────────────────────────────────────────────────────
//
// The sink's error has to come back out unchanged, from inside the content as well as from the
// delimiters.

/// A sink that takes `left` atoms and then fails with the number it took.
struct FailAfter<A> {
    left: usize,
    taken: Vec<A>,
    /// Whether a separator fails as well.
    sep_fails: bool,
}

#[derive(Debug, PartialEq)]
struct Full(usize);

impl<A> FailAfter<A> {
    fn new(left: usize) -> Self {
        FailAfter {
            left,
            taken: Vec::new(),
            sep_fails: false,
        }
    }
}

impl<A> Emitter<A> for FailAfter<A> {
    type Error = Full;

    fn write_one(&mut self, atom: A) -> Result<(), Full> {
        if self.left == 0 {
            return Err(Full(self.taken.len()));
        }
        self.left -= 1;
        self.taken.push(atom);
        Ok(())
    }

    fn write_sep(&mut self) -> Result<(), Full> {
        if self.sep_fails {
            Err(Full(usize::MAX))
        } else {
            Ok(())
        }
    }
}

/// Two words with a separator between them.
struct Spaced(Word, Word);

impl Unparse<Atom> for Spaced {
    fn unparse<E: Emitter<Atom>>(&self, sink: &mut E) -> Result<(), E::Error> {
        self.0.unparse(sink)?;
        sink.write_sep()?;
        self.1.unparse(sink)
    }
}

#[test]
fn text_write_error_inside_the_content() {
    let list = text_plain::List::parse("[a b c]").unwrap();
    // `[`, `a`, then `b` fails: inside the content.
    let mut sink = FailAfter::new(2);
    assert_eq!(list.unparse(&mut sink), Err(Full(2)));
    // The closing `]` fails: after the content.
    let mut sink = FailAfter::new(4);
    assert_eq!(list.unparse(&mut sink), Err(Full(4)));
    // Enough room: nothing fails.
    let mut sink = FailAfter::new(5);
    assert_eq!(list.unparse(&mut sink), Ok(()));
    assert_eq!(
        sink.taken.into_iter().map(|a| a.slot).collect::<String>(),
        "[abc]"
    );
}

#[test]
fn text_separator_error_inside_the_content() {
    use syan::nested::group::Group;
    let holder: Group<(), LBr, RBr> = Group {
        open: LBr,
        slot: (),
        close: RBr,
    };
    let content = Spaced(Word("a".into()), Word("b".into()));
    let mut sink = FailAfter::new(10);
    sink.sep_fails = true;
    assert_eq!(
        write_in(&holder, &content, &mut sink),
        Err(Full(usize::MAX))
    );
    // `[` and `a` were written before the separator failed.
    assert_eq!(
        sink.taken.into_iter().map(|a| a.slot).collect::<String>(),
        "[a"
    );
}

// ── What `GroupedUnparse` writes is a plain `Group` ──────────────────────────────────────────────
//
// `unparse_with` writes the holder's borrowed delimiters around the content as a plain `Group` of
// them, on text and on tokens: no wrapper and nothing erased. So writing through it gives the same
// atoms as writing that `Group` with its own `Unparse` impl.

#[test]
fn text_unparse_with_writes_a_plain_group() {
    use syan::_imp::group::GroupedUnparse;
    use syan::nested::group::{Group, Grouped};
    type Holder = Group<(), LBr, RBr>;
    let holder: Holder = Group {
        open: LBr,
        slot: (),
        close: RBr,
    };
    let word = Word("a".into());
    let mut through = Vec::<Atom>::new();
    <Holder as GroupedUnparse<Atom>>::unparse_with(&holder, &word, &mut (&mut through)).unwrap();
    let plain: Group<&Word, &LBr, &RBr> = Group {
        open: holder.open(),
        slot: &word,
        close: holder.close(),
    };
    let mut direct = Vec::<Atom>::new();
    plain.unparse(&mut (&mut direct)).unwrap();
    assert_eq!(through, direct);
    assert_eq!(
        through.into_iter().map(|a| a.slot).collect::<String>(),
        "[a]"
    );
}

#[cfg(feature = "proc_macro2")]
#[test]
fn tokens_unparse_with_writes_a_plain_group() {
    use proc_macro2::TokenTree;
    use syan::_imp::group::GroupedUnparse;
    use syan::nested::group::{Group, GroupParen, Grouped};
    use syan::source::proc_macro2::Span;
    use syan::span::WithSpan;
    use syan::symbol::chars::{CloseParen, OpenParen};
    use syan_literal::Integer;
    type Holder = GroupParen<(), Span>;
    let holder: Holder = Parse::parse(template_quote::quote! { () }).unwrap();
    let n: Integer = Parse::parse(template_quote::quote! { 7 }).unwrap();
    let mut through = Vec::<TokenTree>::new();
    <Holder as GroupedUnparse<TokenTree>>::unparse_with(&holder, &n, &mut (&mut through)).unwrap();
    let plain: Group<&Integer, &WithSpan<OpenParen, Span>, &WithSpan<CloseParen, Span>> = Group {
        open: holder.open(),
        slot: &n,
        close: holder.close(),
    };
    let mut direct = Vec::<TokenTree>::new();
    plain.unparse(&mut (&mut direct)).unwrap();
    assert_eq!(through.len(), 1);
    assert_eq!(through[0].to_string(), "(7)");
    assert_eq!(direct.len(), 1);
    assert_eq!(direct[0].to_string(), through[0].to_string());
}

#[cfg(feature = "proc_macro2")]
mod tokens_angle {
    use syan::nested::group::GroupAngle;
    use syan::parse::{Parse, Unparse};
    use syan_literal::Integer;

    #[derive(Parse, Unparse)]
    pub struct List<S> {
        pub a: GroupAngle<(), S>,
        #[group(self.a)]
        pub items: Vec<Integer>,
    }
}

#[cfg(feature = "proc_macro2")]
#[test]
fn tokens_write_error_inside_the_content() {
    use syan::source::proc_macro2::Span;
    // `<` and `>` are tokens of their own, so the content writes to the same sink: `<`, `1`, then
    // `2` fails, inside the content.
    let list = tokens_angle::List::<Span>::parse(template_quote::quote! { <1 2> }).unwrap();
    let mut sink = FailAfter::new(2);
    assert_eq!(list.unparse(&mut sink), Err(Full(2)));
    let mut sink = FailAfter::new(4);
    assert_eq!(list.unparse(&mut sink), Ok(()));
    // A bracket group is one token: its content is written into a buffer of its own, and the
    // group token is what reaches the sink, so that is where a full sink fails.
    let call = tokens_plain::Call::<Span>::parse(template_quote::quote! { 7 (8) }).unwrap();
    let mut sink = FailAfter::new(1);
    assert_eq!(call.unparse(&mut sink), Err(Full(1)));
    let mut sink = FailAfter::new(2);
    assert_eq!(call.unparse(&mut sink), Ok(()));
}
