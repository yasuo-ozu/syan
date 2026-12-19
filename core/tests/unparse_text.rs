//! `#[derive(Unparse)]` prints a text grammar back to text that parses again.
//!
//! The atom is the text source's `WithSpan<char, Span>`. Printing goes through `TextSink` (via the
//! `Text` adapter), which writes one space only between two word characters, none where a
//! `#[joint]` field asks for none, and one where an `#[alone]` field asks for one. Every case parses
//! the input, checks the exact printed text, and parses that text back.
//!
//! `Token!`, the `chars` types and `Integer` have no `Unparse` over text atoms, so every leaf here
//! is this file's own [`Leaf`], which writes its characters by hand. What is under test is
//! everything above the leaves: the derive, the collections, `Option`, `Punctuated`, `Joint`, the
//! three forms of a group, and the spacing they ask the sink for.
//!
//! The nodes use `Token!`, so the built-in derives go through `type-macro-derive-tricks`'
//! `#[macro_derive(..)]`, as the `Token!` docs describe.

use std::fmt;

use syan::nested::group::Group;
use syan::nested::{Joint, Punctuated};
use syan::parse::unparse::Emitter;
use syan::parse::{recurse, Parse, ParseStream, Unparse};
use syan::source::string::{Span, Text, TextSink};
use syan::span::{Spanned, WithSpan};
use syan::symbol::{chars, Token};
use syan_literal::Integer;
use type_macro_derive_tricks::macro_derive;

type Atom = WithSpan<char, Span>;

/// A leaf that prints itself: it parses as the `T` it holds, and writes `T`'s `Display` back one
/// `char` atom at a time, with `write_joint` between them, since the parser reads them as one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Leaf<T>(pub T);

impl<A: Spanned, T: Parse<A>> Parse<A> for Leaf<T> {
    type Error = T::Error;

    fn parse_stream<P: ParseStream<Atom = A>>(stream: &mut P) -> Result<Self, Self::Error> {
        T::parse_stream(stream).map(Leaf)
    }
}

impl<T: fmt::Display, Sp: syan::span::Span> Unparse<WithSpan<char, Sp>> for Leaf<T> {
    fn unparse<E: Emitter<WithSpan<char, Sp>>>(&self, sink: &mut E) -> Result<(), E::Error> {
        for (n, slot) in self.0.to_string().chars().enumerate() {
            if n > 0 {
                sink.write_joint()?;
            }
            sink.write_one(WithSpan {
                slot,
                span: Sp::default(),
            })?;
        }
        Ok(())
    }
}

/// Group delimiters that print. `GroupBracket`'s and `GroupParen`'s are `chars` types, which do
/// not.
pub type Brackets<T, S> =
    Group<T, Leaf<WithSpan<chars::OpenBracket, S>>, Leaf<WithSpan<chars::CloseBracket, S>>>;
pub type Parens<T, S> =
    Group<T, Leaf<WithSpan<chars::OpenParen, S>>, Leaf<WithSpan<chars::CloseParen, S>>>;

fn print<T: Unparse<Atom>>(value: &T) -> String {
    Text(value).to_string()
}

/// Parse `src`, check that it prints as `printed`, and that `printed` parses back to an equal tree
/// that prints the same way again.
#[track_caller]
fn round_trip<T>(src: &str, printed: &str) -> T
where
    T: Parse<Atom> + Unparse<Atom> + PartialEq + fmt::Debug,
    T::Error: fmt::Debug,
{
    let tree: T = Parse::parse(src).unwrap();
    assert_eq!(print(&tree), printed, "printing {src:?}");
    let back: T = Parse::parse(printed).unwrap();
    assert_eq!(back, tree, "{printed:?} parses back to the same tree");
    assert_eq!(print(&back), printed);
    tree
}

/// `r0`: the index is `#[joint]`, so it stays against the `r`.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Reg<S> {
    pub r: Leaf<Token![S => r]>,
    #[joint]
    pub index: Leaf<Integer>,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub enum Inst<S> {
    Add {
        op: Leaf<Token![S => ADD]>,
        dst: Reg<S>,
        src: Reg<S>,
    },
    Pop {
        op: Leaf<Token![S => POP]>,
        dst: Reg<S>,
    },
}

impl<S> fmt::Display for Inst<S>
where
    Self: Unparse<Atom>,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Text(self).fmt(f)
    }
}

#[test]
fn an_instruction_round_trips() {
    round_trip::<Inst<Span>>("POP r0", "POP r0");
    round_trip::<Inst<Span>>("ADD r0 r1", "ADD r0 r1");
}

#[test]
fn spacing_is_canonical_not_original() {
    round_trip::<Inst<Span>>("ADD   r0\tr1", "ADD r0 r1");
    round_trip::<Inst<Span>>("  POP\nr12", "POP r12");
}

#[test]
fn a_joint_field_still_rejects_a_separator() {
    // What makes the printed `r0` necessary rather than a style choice.
    assert!(Inst::<Span>::parse("POP r 0").is_err());
}

#[test]
fn display_through_text() {
    let add: Inst<Span> = Parse::parse("ADD r3 r4").unwrap();
    assert_eq!(add.to_string(), "ADD r3 r4");
    assert_eq!(format!("<{add}>"), "<ADD r3 r4>");
    assert_eq!(format!("{}", Text(&add)), "ADD r3 r4");
}

#[test]
fn text_sink_into_a_string() {
    let pop: Inst<Span> = Parse::parse("POP r7").unwrap();
    let mut sink = TextSink::new(String::new());
    pop.unparse(&mut sink).unwrap();
    assert_eq!(sink.finish().unwrap(), "POP r7");
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub enum Opcode<S> {
    Nop(Leaf<Token![S => NOP]>),
    Halt(Leaf<Token![S => HALT]>),
    Mul(Leaf<Token![S => MUL]>),
    Sub(Leaf<Token![S => SUB]>),
}

#[test]
fn an_enum_of_opcodes() {
    assert_eq!(
        round_trip::<Opcode<Span>>("MUL", "MUL"),
        Opcode::Mul(Default::default())
    );
    round_trip::<Opcode<Span>>("SUB", "SUB");
    round_trip::<Opcode<Span>>(" HALT", "HALT");
}

/// A node whose first field is `#[joint]`: it sticks to whatever precedes the node.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Colon<S> {
    #[joint]
    pub colon: Leaf<Token![S => :]>,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Label<S> {
    pub name: Leaf<Token![S => L]>,
    pub index: Leaf<Integer>,
    pub colon: Colon<S>,
}

#[test]
fn a_joint_first_field_sticks_to_what_precedes() {
    round_trip::<Label<Span>>("L 1:", "L 1:");
    round_trip::<Label<Span>>("L 1 :", "L 1:");
}

/// `#[alone]` beats a `#[joint]` first field: the parser requires the separator there.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Spaced<S> {
    pub name: Leaf<Token![S => L]>,
    #[alone]
    pub colon: Colon<S>,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Neg<S> {
    pub minus: Leaf<Token![S => -]>,
    #[alone]
    pub value: Leaf<Integer>,
}

#[test]
fn an_alone_field_keeps_its_separator() {
    round_trip::<Neg<Span>>("- 1", "- 1");
    assert!(Neg::<Span>::parse("-1").is_err());

    round_trip::<Spaced<Span>>("L :", "L :");
    assert!(Spaced::<Span>::parse("L:").is_err());
}

/// An `#[alone]` field that prints nothing still owes its separator, even at the very end.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Trailing<S> {
    pub value: Leaf<Integer>,
    #[alone]
    pub target: Option<Reg<S>>,
}

#[test]
fn an_alone_separator_at_the_end_is_written() {
    assert!(Trailing::<Span>::parse("1").is_err());
    round_trip::<Trailing<Span>>("1 ", "1 ");
    round_trip::<Trailing<Span>>("1 r2", "1 r2");
}

/// `m0`, and an optional `-> m0` after a move.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Mem<S> {
    pub m: Leaf<Token![S => m]>,
    #[joint]
    pub index: Leaf<Integer>,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Dest<S> {
    pub arrow: Leaf<Token![S => ->]>,
    pub mem: Mem<S>,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Mov<S> {
    pub op: Leaf<Token![S => MOV]>,
    pub src: Reg<S>,
    pub dest: Option<Dest<S>>,
}

#[test]
fn an_option_present_and_absent() {
    let m = round_trip::<Mov<Span>>("MOV r0->m1", "MOV r0->m1");
    assert!(m.dest.is_some());
    let m = round_trip::<Mov<Span>>("MOV r0", "MOV r0");
    assert!(m.dest.is_none());
}

/// A program: instructions, each ended by a `#[joint]` semicolon.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Line<S> {
    pub inst: Inst<S>,
    #[joint]
    pub semi: Leaf<Token![S => ;]>,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Program<S> {
    pub lines: Vec<Line<S>>,
}

#[test]
fn a_vec_of_items() {
    let p = round_trip::<Program<Span>>("POP r0;\nADD r0 r1;", "POP r0;ADD r0 r1;");
    assert_eq!(p.lines.len(), 2);
    round_trip::<Program<Span>>("", "");
}

#[test]
fn a_vec_of_leaves_is_separated() {
    // Digits are word characters, so the items stay apart: `123` would be a single integer.
    let v = round_trip::<Vec<Leaf<Integer>>>("1 2  3", "1 2 3");
    assert_eq!(v.len(), 3);
}

/// Punctuation gets no space around it, whether or not it is `#[joint]`.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Pair<S> {
    pub a: Leaf<Integer>,
    pub comma: Leaf<Token![S => ,]>,
    pub b: Leaf<Integer>,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct TightPair<S> {
    pub a: Leaf<Integer>,
    #[joint]
    pub comma: Leaf<Token![S => ,]>,
    pub b: Leaf<Integer>,
}

#[test]
fn a_comma_is_tight() {
    round_trip::<Pair<Span>>("1,2", "1,2");
    round_trip::<TightPair<Span>>("1,2", "1,2");
}

/// A bracket group whose holder is the node's first field.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct RegList<S> {
    pub bracket: Brackets<(), S>,
    #[group(self.bracket)]
    pub regs: Vec<Reg<S>>,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Push<S> {
    pub op: Leaf<Token![S => push]>,
    pub list: RegList<S>,
}

/// A plain group field: the group writes its content itself.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct PushAll<S> {
    pub op: Leaf<Token![S => push]>,
    pub regs: Brackets<Vec<Reg<S>>, S>,
}

#[test]
fn a_bracket_group() {
    let p = round_trip::<Push<Span>>("push [ r0  r1 ]", "push[r0 r1]");
    assert_eq!(p.list.regs.len(), 2);
    round_trip::<Push<Span>>("push[r2]", "push[r2]");
    round_trip::<Push<Span>>("push [ ]", "push[]");
    round_trip::<PushAll<Span>>("push [ r0  r1 ]", "push[r0 r1]");
}

/// A holder that is not the first field: `Parse` skips no separator before it, and the sink writes
/// none before a `(`.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Call<S> {
    pub name: Leaf<Token![S => f]>,
    pub paren: Parens<(), S>,
    #[group(self.paren)]
    pub args: Punctuated<Leaf<Integer>, Leaf<Token![S => ,]>>,
}

#[test]
fn a_holder_after_another_field() {
    let c = round_trip::<Call<Span>>("f( 1, 2,3 )", "f(1,2,3)");
    assert_eq!(c.args.len(), 3);
    round_trip::<Call<Span>>("f()", "f()");
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct JointReg<S> {
    pub reg: Joint<(Leaf<Token![S => r]>, Leaf<Integer>)>,
}

#[test]
fn a_joint_combinator() {
    round_trip::<JointReg<Span>>("r5", "r5");
    assert!(JointReg::<Span>::parse("r 5").is_err());
}

#[recurse]
mod tree {
    use super::{Brackets, Leaf, Parens};
    use syan::parse::{Parse, Unparse};
    use syan_literal::Integer;

    #[derive(Parse, Unparse, Debug, PartialEq)]
    pub struct List<S> {
        pub bracket: Brackets<(), S>,
        #[group(self.bracket)]
        pub items: Vec<Item<S>>,
    }

    #[derive(Parse, Unparse, Debug, PartialEq)]
    pub struct Tuple<S> {
        #[propagate(group)]
        pub items: Parens<Vec<Item<S>>, S>,
    }

    #[derive(Parse, Unparse, Debug, PartialEq)]
    pub enum Item<S> {
        Nested(List<S>),
        Tuple(Tuple<S>),
        Num(Leaf<Integer>),
    }
}

#[test]
fn a_recursive_grammar_prints() {
    for (src, printed) in [
        ("[1[ 2 ]  3 [[]]]", "[1[2]3[[]]]"),
        ("[( 4 [5])]", "[(4[5])]"),
    ] {
        let list: tree::List<Span> = Parse::parse(src).unwrap();
        assert_eq!(print(&list), printed);
        let back: tree::List<Span> = Parse::parse(printed).unwrap();
        assert_eq!(back, list, "{printed:?} parses back to the same tree");
        assert_eq!(print(&back), printed);
    }
}
