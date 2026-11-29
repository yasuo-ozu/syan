// KNOWN LIMITATION, pinned so a fix shows up as a changed fixture. `#[propagate]` splits
// `Punctuated<Item<S>, Comma>: Parse<A>` into `Item<S>: Parse<A>` and `Comma: Parse<A>`, which is
// exactly what `Unparse` and `Spanned` need (see `tests/recurse_propagate.rs`). `Parse` still fails:
// `Punctuated`'s impl also needs `Item::Error: UnionWith<Comma::Error>`, and with `Comma: Parse<A>`
// a where-clause premise, `<Comma as Parse<A>>::Error` is a rigid projection — rustc knows only the
// trait's own `Error: Into<ParseError<..>>` about it, and `UnionWith` has impls for concrete
// right-hand sides only. The follow-up is on the error side (a `UnionWith` blanket over
// `Into<ParseError>`, or a plain `Punctuated::Error`), not in `#[propagate]`.

#[syan::parse::recurse]
mod tree {
    use syan::literal::Integer;
    use syan::nested::punctuated::Punctuated;
    use syan::span::WithSpan;
    use syan::symbol::chars;

    #[derive(syan::parse::Parse)]
    pub struct List<S> {
        pub open: WithSpan<chars::OpenBracket, S>,
        #[propagate(0, 1)]
        pub items: Punctuated<Item<S>, WithSpan<chars::Comma, S>>,
        pub close: WithSpan<chars::CloseBracket, S>,
    }

    #[derive(syan::parse::Parse)]
    pub enum Item<S> {
        Num(Integer),
        List(List<S>),
    }
}

fn main() {}
