/// [`Attempt`] — parse a `T`, rewinding the stream if it fails.
pub mod attempt;
/// [`Begin`] — skips the separators at the start of the input.
pub mod begin;
/// [`End`] — matches only where the input has run out.
pub mod end;
/// [`EndLine`] — matches a line break or the end of the input.
pub mod end_line;
/// [`Group`](group::Group) and its `GroupParen`/`GroupBrace`/`GroupBracket` aliases — a delimited group.
pub mod group;
/// [`Joint`] — a tuple of parts with no separator allowed between them.
pub mod joint;
/// [`Punctuated`] — a list of items separated by a punctuation token.
pub mod punctuated;
/// [`Unordered`] — two things that may appear in either order.
pub mod unordered;

pub use attempt::Attempt;
pub use begin::Begin;
pub use end::End;
pub use end_line::EndLine;
pub use joint::Joint;
pub use punctuated::Punctuated;
pub use unordered::Unordered;
