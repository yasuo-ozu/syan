// `group` names the field's one shell; a second `group` in the same list is an error at that item.

#[syan::parse::recurse]
mod tree {
    use syan::literal::Integer;
    use syan::nested::group::GroupParen;
    use syan::span::WithSpan;

    #[derive(syan::parse::Parse)]
    pub struct List<S> {
        #[propagate(group, 0, group)]
        pub items: GroupParen<Vec<Item<S>>, S>,
    }

    #[derive(syan::parse::Parse)]
    pub enum Item<S> {
        Num(WithSpan<Integer, S>),
        List(Box<List<S>>),
    }
}

fn main() {}
