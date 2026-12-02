// Positions index a path type's type arguments or a tuple's elements. Any other field type — here an
// array — has no positions, and the error says so at the attribute.

#[syan::parse::recurse]
mod tree {
    use syan::literal::Integer;
    use syan::span::WithSpan;

    #[derive(syan::parse::Parse)]
    pub struct List<S> {
        #[propagate(0)]
        pub pair: [Integer; 2],
        pub items: Vec<Item<S>>,
    }

    #[derive(syan::parse::Parse)]
    pub enum Item<S> {
        Num(WithSpan<Integer, S>),
        List(Box<List<S>>),
    }
}

fn main() {}
