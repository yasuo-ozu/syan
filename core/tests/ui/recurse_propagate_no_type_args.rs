// `#[propagate]` alone means position 0, and a field type with no type arguments has no position 0.
// The error names the type and points at listing the types to bound instead.

#[syan::parse::recurse]
mod tree {
    use syan::literal::Integer;
    use syan::span::WithSpan;

    #[derive(syan::parse::Parse)]
    pub struct List<S> {
        #[propagate]
        pub head: Integer,
        pub items: Vec<Item<S>>,
    }

    #[derive(syan::parse::Parse)]
    pub enum Item<S> {
        Num(WithSpan<Integer, S>),
        List(Box<List<S>>),
    }
}

fn main() {}
