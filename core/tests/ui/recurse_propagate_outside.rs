// `#[propagate]` splits the bound `#[recurse]` hands to decycle, so it only means something inside a
// `#[recurse]` module. On an ordinary derive it is a clean error at the attribute — reported once per
// derive, with the derive otherwise expanded as if the attribute were absent, so nothing follows it.

use syan::literal::Integer;
use syan::parse::Parse;

#[derive(Parse)]
pub struct List {
    #[propagate]
    pub items: Vec<Integer>,
}

fn main() {}
