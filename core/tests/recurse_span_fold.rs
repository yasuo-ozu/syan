//! Does a `#[recurse]` cycle's `Spanned` fold include the recursive child, or drop it?
//! `migrate` on the string source widens, so a span that covers the nested child ends further on (a
//! larger `end_loc`) than one that stops at the parent's own token. Both start at the parent's first
//! atom, so the end is what tells them apart.
use syan::parse::Parse;
use syan::source::string::Stream;
use syan::span::Spanned;

#[syan::parse::recurse]
mod ast {
    use syan::parse::{Parse, Unparse};
    use syan::source::string::Span;
    use syan::span::{Spanned, WithSpan};
    use syan::symbol::{chars, Symbol};

    // `---+` : each `Nest` consumes one `-`; the terminal consumes `+`.
    #[derive(Parse, Unparse, Spanned)]
    pub enum Expr {
        Nest(WithSpan<Symbol<chars::Minus>, Span>, Box<Expr>),
        End(WithSpan<Symbol<chars::Plus>, Span>),
    }
}

#[test]
fn recursive_child_is_included_in_span_fold() {
    let deep: ast::Expr = Parse::parse(Stream::new("---+".to_string())).unwrap();
    let shallow: ast::Expr = Parse::parse(Stream::new("+".to_string())).unwrap();

    let (deep_end, shallow_end) = (deep.span().end_loc, shallow.span().end_loc);

    // If the recursive child were dropped from the fold, `deep` would report only its own leading
    // `-` and end at loc 0, indistinguishable from the one-token parse.
    assert!(
        deep_end > shallow_end,
        "deep.span().end_loc = {deep_end} must exceed shallow.span().end_loc = {shallow_end} — \
         otherwise the recursive child is dropped from the span fold"
    );
    assert_eq!(deep_end, 3, "the span should reach the final `+` at loc 3");
    assert_eq!(deep.span().loc, 0, "and still start at the leading `-`");
}
