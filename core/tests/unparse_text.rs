//! `#[derive(Unparse)]` prints a text grammar back to text that parses again.
//!
//! The atom is the text source's `WithSpan<char, Span>`. Printing goes through `TextSink` (via the
//! `Text` adapter), which writes one space where the derive asks for a separator — before every
//! field that is not `#[joint]` — and settles several requests at one position into at most one
//! space. Every case parses the input, checks the exact printed text, and parses that text back.
//!
//! The nodes use `Token!`, so the built-in derives go through `type-macro-derive-tricks`'
//! `#[macro_derive(..)]`, as the `Token!` docs describe.

use std::convert::Infallible;
use std::fmt;

use syan::literal::Integer;
use syan::nested::group::{GroupBracket, GroupParen};
use syan::nested::{Joint, Punctuated};
use syan::parse::unparse::Emitter;
use syan::parse::{recurse, Parse, Unparse};
use syan::source::string::{Span, Text, TextSink};
use syan::span::WithSpan;
use syan::symbol::Token;
use type_macro_derive_tricks::macro_derive;

type Atom = WithSpan<char, Span>;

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
    pub r: Token![S => r],
    #[joint]
    pub index: Integer,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub enum Inst<S> {
    Add {
        op: Token![S => ADD],
        dst: Reg<S>,
        src: Reg<S>,
    },
    Pop {
        op: Token![S => POP],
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
    Nop(Token![S => NOP]),
    Halt(Token![S => HALT]),
    Mul(Token![S => MUL]),
    Sub(Token![S => SUB]),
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

/// A node whose first field is `#[joint]`: it sticks to whatever precedes the node, even though the
/// enclosing field asked for a separator.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Colon<S> {
    #[joint]
    pub colon: Token![S => :],
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Label<S> {
    pub name: Token![S => L],
    pub index: Integer,
    pub colon: Colon<S>,
}

#[test]
fn a_joint_first_field_overrides_the_enclosing_separator() {
    round_trip::<Label<Span>>("L 1:", "L 1:");
    round_trip::<Label<Span>>("L 1 :", "L 1:");
}

/// `#[alone]` beats a `#[joint]` first field: the parser requires the separator there.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Spaced<S> {
    pub name: Token![S => L],
    #[alone]
    pub colon: Colon<S>,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Neg<S> {
    pub minus: Token![S => -],
    #[alone]
    pub value: Integer,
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
    pub value: Integer,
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
    pub m: Token![S => m],
    #[joint]
    pub index: Integer,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Dest<S> {
    pub arrow: Token![S => ->],
    pub mem: Mem<S>,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Mov<S> {
    pub op: Token![S => MOV],
    pub src: Reg<S>,
    pub dest: Option<Dest<S>>,
}

#[test]
fn an_option_present_and_absent() {
    let m = round_trip::<Mov<Span>>("MOV r0->m1", "MOV r0 -> m1");
    assert!(m.dest.is_some());
    let m = round_trip::<Mov<Span>>("MOV r0", "MOV r0");
    assert!(m.dest.is_none());
}

/// A program: instructions, each ended by a `#[joint]` semicolon.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Line<S> {
    pub inst: Inst<S>,
    #[joint]
    pub semi: Token![S => ;],
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Program<S> {
    pub lines: Vec<Line<S>>,
}

#[test]
fn a_vec_of_items() {
    let p = round_trip::<Program<Span>>("POP r0;\nADD r0 r1;", "POP r0; ADD r0 r1;");
    assert_eq!(p.lines.len(), 2);
    round_trip::<Program<Span>>("", "");
}

#[test]
fn a_vec_of_leaves_is_separated() {
    // Without the separator between items, `1 2 3` would print as the single integer `123`.
    let v = round_trip::<Vec<Integer>>("1 2  3", "1 2 3");
    assert_eq!(v.len(), 3);
}

/// Punctuation that is not `#[joint]` gets a space on both sides; `#[joint]` keeps it tight.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Pair<S> {
    pub a: Integer,
    pub comma: Token![S => ,],
    pub b: Integer,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct TightPair<S> {
    pub a: Integer,
    #[joint]
    pub comma: Token![S => ,],
    pub b: Integer,
}

#[test]
fn a_comma_is_spaced_unless_joint() {
    round_trip::<Pair<Span>>("1,2", "1 , 2");
    round_trip::<TightPair<Span>>("1,2", "1, 2");
}

/// A bracket group whose holder is the node's first field, so the separator before it is the
/// enclosing field's.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct RegList<S> {
    pub bracket: GroupBracket<(), S>,
    #[group(self.bracket)]
    pub regs: Vec<Reg<S>>,
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Push<S> {
    pub op: Token![S => push],
    pub list: RegList<S>,
}

#[test]
fn a_bracket_group() {
    let p = round_trip::<Push<Span>>("push [ r0  r1 ]", "push [r0 r1]");
    assert_eq!(p.list.regs.len(), 2);
    round_trip::<Push<Span>>("push[r2]", "push [r2]");
    round_trip::<Push<Span>>("push [ ]", "push []");
}

/// A holder that is not the first field: `Parse` skips no separator before it, so `Unparse` asks
/// for none and the bracket follows the opcode directly.
#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct Call<S> {
    pub name: Token![S => f],
    pub paren: GroupParen<(), S>,
    #[group(self.paren)]
    pub args: Punctuated<Integer, Token![S => ,]>,
}

#[test]
fn a_holder_after_another_field() {
    let c = round_trip::<Call<Span>>("f( 1, 2,3 )", "f(1 , 2 , 3)");
    assert_eq!(c.args.len(), 3);
    round_trip::<Call<Span>>("f()", "f()");
}

#[macro_derive(Parse, Unparse, Debug, Clone, PartialEq)]
pub struct JointReg<S> {
    pub reg: Joint<(Token![S => r], Integer)>,
}

#[test]
fn a_joint_combinator() {
    round_trip::<JointReg<Span>>("r5", "r5");
    assert!(JointReg::<Span>::parse("r 5").is_err());
}

#[recurse]
mod tree {
    use syan::literal::Integer;
    use syan::nested::group::GroupBracket;
    use syan::parse::{Parse, Unparse};

    #[derive(Parse, Unparse)]
    pub struct List<S> {
        pub bracket: GroupBracket<(), S>,
        #[group(self.bracket)]
        pub items: Vec<Item<S>>,
    }

    #[derive(Parse, Unparse)]
    pub enum Item<S> {
        Nested(List<S>),
        Num(Integer),
    }
}

#[test]
fn a_recursive_grammar_prints() {
    let list: tree::List<Span> = Parse::parse("[1[ 2 ]  3 [[]]]").unwrap();
    let printed = print(&list);
    assert_eq!(printed, "[1 [2] 3 [[]]]");
    let back: tree::List<Span> = Parse::parse(printed.as_str()).unwrap();
    assert_eq!(print(&back), printed);
}

/// A token sink: `Token!` writes the whole symbol as one `String` atom, and so does `Integer`.
#[derive(Default)]
struct Tokens(Vec<String>);

impl Emitter<String> for Tokens {
    type Error = Infallible;

    fn write_one(&mut self, atom: String) -> Result<(), Self::Error> {
        self.0.push(atom);
        Ok(())
    }

    fn write_sep(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

#[macro_derive(Parse, Unparse)]
pub struct Shift<S> {
    pub op: Token![S => SHIFT_L],
    pub arrow: Token![S => ->],
    pub amount: Integer,
}

#[test]
fn token_into_a_string_sink() {
    let s: Shift<Span> = Parse::parse("SHIFT_L -> 4").unwrap();
    let mut tokens = Tokens::default();
    s.unparse(&mut tokens).unwrap();
    assert_eq!(tokens.0, ["SHIFT_L", "->", "4"]);

    let add: Inst<Span> = Parse::parse("ADD r0 r1").unwrap();
    let mut tokens = Tokens::default();
    add.unparse(&mut tokens).unwrap();
    assert_eq!(tokens.0, ["ADD", "r", "0", "r", "1"]);
}

/// Byte atoms: the same nodes parse from `&[u8]` and print one byte per atom. The sink is written
/// here to show that `Emitter` is all a separator-aware sink needs.
#[derive(Default)]
struct Bytes {
    out: Vec<u8>,
    sep: bool,
}

impl Emitter<WithSpan<u8, Span>> for Bytes {
    type Error = Infallible;

    fn write_one(&mut self, atom: WithSpan<u8, Span>) -> Result<(), Self::Error> {
        if std::mem::take(&mut self.sep) && !self.out.is_empty() {
            self.out.push(b' ');
        }
        self.out.push(atom.slot);
        Ok(())
    }

    fn write_sep(&mut self) -> Result<(), Self::Error> {
        self.sep = true;
        Ok(())
    }

    fn write_joint(&mut self) -> Result<(), Self::Error> {
        self.sep = false;
        Ok(())
    }
}

#[test]
fn byte_atoms() {
    let src: &[u8] = b"ADD  r0 r1";
    let add: Inst<Span> = Parse::parse(src).unwrap();
    let mut sink = Bytes::default();
    add.unparse(&mut sink).unwrap();
    assert_eq!(sink.out, b"ADD r0 r1");
    let back: Inst<Span> = Parse::parse(&sink.out[..]).unwrap();
    assert_eq!(back, add);

    // Into a plain `Vec`, which keeps the atoms and drops the separators.
    let mut atoms: Vec<WithSpan<u8, Span>> = Vec::new();
    add.unparse(&mut (&mut atoms)).unwrap();
    assert_eq!(atoms.iter().map(|a| a.slot).collect::<Vec<_>>(), b"ADDr0r1");
}
