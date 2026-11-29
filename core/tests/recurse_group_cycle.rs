//! A cycle that passes **through a `#[group]` substruct**.
//!
//! The owner's own bounds never name the substruct — its holder bound is `GroupBracket<(), S>:
//! GroupShape<A>`, which mentions no content type — so under decycle the substruct had to be added
//! to the graph by hand (`analysis::with_nodes`). The backend now reads the module itself, substruct
//! impls included, and finds the cycle without syan announcing it. This pins that, because every
//! other group-and-recurse test fails earlier on an unrelated blocker.
//!
//! Deliberately leaf-free: no literal and no `Token!`, so it isolates the substruct question.
#![allow(dead_code)] // the group holder is parsed, never read

#[syan::parse::recurse]
mod tree {
    use syan::nested::group::GroupBracket;
    use syan::parse::Parse;

    #[derive(Parse)]
    pub struct List<S> {
        pub bracket: GroupBracket<(), S>,
        #[group(self.bracket)]
        pub items: Vec<Item<S>>,
    }

    #[derive(Parse)]
    pub enum Item<S> {
        Nested(List<S>),
    }
}

#[test]
fn a_cycle_through_a_group_substruct_is_contracted() {
    use syan::parse::Parse;
    // The call is the point: without an obligation at a concrete type nothing is proved and the
    // cycle never surfaces. Removing `#[recurse]` above turns this into `E0275`.
    let t: tree::List<syan::source::string::Span> = Parse::parse("[[]]").unwrap();
    assert_eq!(t.items.len(), 1);
}
