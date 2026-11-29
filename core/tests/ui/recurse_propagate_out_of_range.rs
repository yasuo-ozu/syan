// A `#[propagate]` position counts the field type's type arguments as written, from 0. One past the
// end is a clean error at the position, naming how many there are.

#[syan::parse::recurse]
mod tree {
    use syan::literal::Integer;
    use syan::nested::punctuated::Punctuated;
    use syan::span::WithSpan;
    use syan::symbol::chars;

    #[derive(syan::parse::Parse)]
    pub struct List<S> {
        #[propagate(0, 2)]
        pub items: Punctuated<Item<S>, WithSpan<chars::Comma, S>>,
    }

    #[derive(syan::parse::Parse)]
    pub enum Item<S> {
        Num(Integer),
        List(Box<List<S>>),
    }
}

fn main() {}
