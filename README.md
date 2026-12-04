<p align="center">
  <img src="https://raw.githubusercontent.com/yasuo-ozu/syan/main/syan.png" width="140" alt="syan logo: a token stream feeding a syntax tree, with arrows circling back to the tokens">
</p>

# syan crate [![Latest Version]][crates.io] [![Documentation]][docs.rs] [![CI]][ci-workflow] [![MSRV]][msrv-workflow]

[Latest Version]: https://img.shields.io/crates/v/syan.svg
[crates.io]: https://crates.io/crates/syan
[Documentation]: https://img.shields.io/docsrs/syan
[docs.rs]: https://docs.rs/syan/latest/syan/
[CI]: https://github.com/yasuo-ozu/syan/actions/workflows/ci.yml/badge.svg
[ci-workflow]: https://github.com/yasuo-ozu/syan/actions/workflows/ci.yml
[MSRV]: https://img.shields.io/crates/msrv/syan.svg
[msrv-workflow]: https://github.com/yasuo-ozu/syan/actions/workflows/msrv.yml

**Declare the syntax tree; the parser is derived from it.** `syan` is a general-purpose parser. It
is generic over the *atom* it reads, so the input can be a `&str`, a `&[u8]`, or a proc-macro
`TokenStream`. Trees carry spans, unparse back to atoms, and may be mutually recursive.

Nothing in the core needs `proc_macro2`. It is one optional feature and one source module. Writing a
proc macro? See [Proc macros](#proc-macros). Otherwise read on.

## Parsing text

A combinator library builds a parser as a *value*. Here is `combine` reading `x = 1`:

```rust,ignore
use combine::parser::char::{char, digit, spaces};
use combine::{many1, Parser};

let int = many1::<String, _, _>(digit()).map(|s| s.parse::<u32>().unwrap());
let mut assign = char('x')
    .skip(spaces())
    .with(char('=').skip(spaces()))
    .with(int);

assert_eq!(assign.parse("x = 1").unwrap().0, 1);
```

The grammar is only implicit, in the order of the `with` and `skip` calls. The result is whatever
the last combinator returned; a named tree means writing one out and mapping onto it. `syan` starts
from the tree instead. **The field order is the grammar:**

```rust
# use syan::parse::Parse;
# use syan::literal::Integer;
# use syan::symbol::Token;
#[derive(Parse)]
struct Assign<S, V> {
    name: Token![S => x],
    eq: Token![S => =],
    value: V,
}

let a: Assign<_, Integer> = Parse::parse("x = 1").unwrap();
assert_eq!(a.value.value, "1");

// Each `Token!` carries the span of what it matched, in the source's own coordinates.
assert_eq!((a.name.span.line, a.name.span.col, a.name.span.loc), (1, 1, 0));
assert_eq!((a.eq.span.line, a.eq.span.col, a.eq.span.loc), (1, 3, 2));
```

You get a named struct, not a tuple, and spans come with it. The span is a type parameter, so one
node serves both text and a `TokenStream`.

Separators between fields are skipped, so `"x=1"` and `"x  =  1"` both parse. When spacing matters,
`#[joint]` demands none and `#[alone]` demands one.

`Token!` is a type macro, and rustc refuses the built-in derives (`Debug`, `Clone`, `PartialEq`, …)
on an item that names one. `Parse`, `Unparse` and other proc-macro derives are unaffected. To have
both, list them all in the `#[macro_derive(..)]` of
[`type-macro-derive-tricks`](https://docs.rs/type-macro-derive-tricks), which expands the type macro
first. It is a separate crate, so add it to your own dependencies:

```rust
# use syan::parse::Parse;
# use syan::literal::Integer;
# use syan::symbol::Token;
# use type_macro_derive_tricks::macro_derive;
#[macro_derive(Parse, Debug, Clone, PartialEq)]
struct Assign<S> {
    name: Token![S => x],
    eq: Token![S => =],
    value: Integer,
}

let a: Assign<_> = Parse::parse("x = 1").unwrap();
assert_eq!(a, a.clone());
```

## Combinators

Sequencing is the field order. Everything else is a type you put in a field.

| type | parses |
|---|---|
| `Option<T>` | `T`, or nothing |
| `Vec<T>` | `T` repeated |
| `Punctuated<T, P>` | `T` separated by `P` |
| `GroupParen<T, S>` | `(` `T` `)` — also `GroupBrace`, `GroupBracket` |
| `Unordered<T, U>` | `T` then `U`, or `U` then `T` |
| `Joint<T>` | a sequence with no space between the parts |
| `Attempt<T>` | `T`, rewinding the stream if it fails |

`Token![Span => +]` names a punctuation or keyword token, carrying a span of your source's type.

### Groups

A group takes two fields: one for the delimiters, and one marked `#[group(..)]` that is parsed from
what is *inside* them.

```rust
# use syan::nested::group::GroupParen;
# use syan::nested::Punctuated;
# use syan::parse::Parse;
# use syan::literal::Integer;
# use syan::symbol::Token;
#[derive(Parse)]
struct Call<S> {
    name: Token![S => f],
    paren: GroupParen<(), S>,
    #[group(self.paren)]
    args: Punctuated<Integer, Token![S => ,]>,
}

let call: Call<_> = Parse::parse("f( 1, 2, 3 )").unwrap();
assert_eq!(call.args.len(), 3);
```

The `()` is the holder's own content type. It is empty because the content lives in `args` instead.
Keeping the two apart leaves the content type free.

## Printing

`#[derive(Unparse)]` goes the other way. A tree over text prints through a `TextSink`, and wrapping a
node in `Text` gives it `Display`:

```rust
# use syan::parse::{Parse, Unparse};
# use syan::literal::Integer;
# use syan::source::string::Text;
# use syan::symbol::Token;
#[derive(Parse, Unparse)]
struct Reg<S> {
    r: Token![S => r],
    #[joint]
    index: Integer,
}

#[derive(Parse, Unparse)]
struct Add<S> {
    op: Token![S => ADD],
    dst: Reg<S>,
    src: Reg<S>,
}

let add: Add<_> = Parse::parse("ADD  r0\tr1").unwrap();
assert_eq!(Text(&add).to_string(), "ADD r0 r1");
```

The spacing is canonical, not the original. There is one space wherever the parser would skip a
separator, none before a `#[joint]` field, and none just inside a group's delimiters. So a comma
that is not `#[joint]` gets a space on both sides: `Call` from [Groups](#groups), given `Unparse` as
well, prints `f( 1, 2, 3 )` as `f(1 , 2 , 3)`. The parser accepts what is printed.

## Recursive grammars

Types that refer to each other need `#[recurse]` on the enclosing module. Without it the derived
bounds are mutually dependent, so none can be proved and nothing compiles.

```rust
# use syan::parse::{recurse, Parse};
#[recurse]
mod ast {
    use syan::parse::Parse;
    use syan::literal::Integer;
    use syan::symbol::Token;

    #[derive(Parse)]
    pub enum Expr<S> {
        Neg {
            minus: Token![S => -],
            inner: Box<Expr<S>>,
        },
        Lit(Integer),
    }
}

let e: ast::Expr<_> = Parse::parse("- - 1").unwrap();
```

Alternatives are tried in order, and `Neg` recurses through the `Box`. Depth is bounded only by the
call stack. `#[recurse]` routes the cyclic obligations through the
[`decycle`](https://docs.rs/decycle) crate.

## Visitors

Walking a tree is a separate derive. `#[derive(Visiting)]` marks a node, `#[visiting(..)]` names the other
nodes it can reach, and `define_visit!` generates the traversal.

```rust
mod ast {
    use syan::visit::Visiting;

    #[derive(Visiting)]
    #[visiting(crate::ast::Expr)]
    pub enum Expr {
        Lit(u32),
        Neg(Box<Expr>),
    }

    pub mod visit {
        syan::visit::define_visit!(super::Expr);
    }
}

fn main() {
    use ast::Expr;
    let mut e = Expr::Neg(Box::new(Expr::Lit(2)));

    let mut nodes = 0;
    e.visit(|_: &Expr| nodes += 1);
    assert_eq!(nodes, 2);

    e.visit_mut(|x: &mut Expr| {
        if let Expr::Lit(n) = x {
            *n *= 10;
        }
    });
    assert!(matches!(&e, Expr::Neg(b) if matches!(**b, Expr::Lit(20))));
}
```

A closure visits one node type. A tuple of closures visits several in one traversal. A struct
implementing the generated `Visit` or `VisitMut` trait gets a method per node type; call
`visit::visit_expr(self, i)` from it to keep descending. `visit_mut` edits in place.

## Proc macros

A `TokenStream` is just another source, behind the default `proc_macro2` feature. Its atom is a
`TokenTree` and its span is a `proc_macro2::Span`. The literal types (`Integer`, `Str`, `Float`, …)
come with it.

This is `syn`'s niche, and the contrast is the same as with combinators. `syn` has you write the
tree *and* the code that walks the input, kept in step by hand.

```rust,ignore
// syn: the tree, and then a parser for it, written separately.
syn::custom_keyword!(x);

struct Assign { name: x, eq: Token![=], value: LitInt }

impl Parse for Assign {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        Ok(Assign {
            name: input.parse()?,
            eq: input.parse()?,
            value: input.parse()?,
        })
    }
}
```

The `Assign` from the top of this file reads a `TokenStream` unchanged. Only the span and the
literal type follow the source. `#[derive(Unparse)]` adds the other direction, which is how a macro
emits its result: a `TokenStream` is an `Emitter`, so a tree writes straight into one.

```rust
# #[cfg(feature = "proc_macro2")] {
# use syan::parse::{Parse, Unparse};
# use syan::literal::Integer;
# use syan::symbol::Token;
#[derive(Parse, Unparse)]
struct Assign<S, V> {
    name: Token![S => x],
    eq: Token![S => =],
    value: V,
}

let ts: proc_macro2::TokenStream = "x = 1".parse().unwrap();
let a: Assign<_, Integer> = Parse::parse(ts).unwrap();
assert_eq!(a.value.value, "1");

let mut out = proc_macro2::TokenStream::new();
a.unparse(&mut out).unwrap();
assert_eq!(out.to_string(), "x = 1");
# }
```

A token source delivers a delimited group as one `TokenTree`, so `#[group(..)]` is handed its
contents directly. `Call` from [Groups](#groups) reads `f(1, 2, 3)` unchanged.

## Errors

A failed parse returns `ParseError<S>`. It is an enum over the *kind* of failure — `Expected`,
`Symbol`, `Eof`, `Group`, `Literal`, and so on — carrying a span of your source's type. Nothing is
formatted until you print it, and then it reads as one position and what was expected there:

```rust
# use syan::parse::Parse;
# use syan::symbol::Token;
#[derive(Parse)]
enum Op<S> {
    Add(Token![S => ADD]),
    Sub(Token![S => SUB]),
    Mul(Token![S => MUL]),
}

let e = Op::<_>::parse("MOV").err().unwrap();
assert_eq!(e.to_string(), "1:1: expected `ADD` | `SUB` | `MUL`");
```

A `Token!` fails as a whole, at its start, so `MUL` is reported at the `M` it would have begun with.
When every alternative of an enum fails, only those that got furthest into the input are kept,
since that is where the input goes wrong. A span type that cannot order its positions
(`Span::cmp_pos`) keeps them all.

## Features

- `proc_macro2` (default) — the `TokenStream` source and its literal types. Turn it off and the
  dependency goes away, leaving the text (`&str`, `String`) and byte (`&[u8]`) sources.
- `serde` — `Serialize`/`Deserialize` for the tree types, so a parsed AST can be stored or sent.
  Text and byte spans are real positions and survive; a `proc_macro2::Span` is an opaque compiler
  handle and is written as unit. `ParseError` is `Serialize` only — its detail is a `&'static str`.

  The encoding is a faithful image of the tree: every punctuation ZST becomes `{"slot":null,
  "span":{…}}`, every span `{line,col,loc}`, every enum externally tagged. That round-trips, which is
  what storage and transport need. It is *not* a shape anything renders — a viewer wants one uniform
  node with the punctuation dropped, which is a lossy projection only your grammar can define, so it
  cannot carry `Deserialize`. A type gets one `Serialize` impl: derive it for persistence, and write
  a display encoding as a wrapper (`Dump<'a, T>(&'a T)`) if you need one.

  A node spelled with `Token!`/`Symbol!` needs `#[serde(bound(..))]`, because serde cannot infer
  bounds through a type macro — see the [`Token!`](https://docs.rs/syan/latest/syan/symbol/macro.Token.html)
  docs. An explicit bound *replaces* serde's inference rather than adding to it, so name **every**
  type parameter the node has, not just the span.

## License

MIT
