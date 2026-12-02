// `group` bounds the field type with its first type argument replaced by `()`. A field type with no
// type argument has no content to replace, so it is not a group; the error says what is expected.

#[syan::parse::recurse]
mod tree {
    use syan::literal::Integer;
    use syan::span::WithSpan;

    #[derive(syan::parse::Parse)]
    pub struct List<S> {
        #[propagate(group)]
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
