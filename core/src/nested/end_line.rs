use crate::error::ParseError;
use crate::parse::unparse::Emitter;
use crate::parse::{Parse, ParseStream, Unparse};
use crate::span::{Span, SpanOf, Spanned, WithSpan};

/// Matches the end of a line: a `\n`, or the end of the input.
///
/// It skips spaces, tabs and `\r` first, so `\r\n` works too, and it consumes the `\n`.
///
/// Write the field `#[joint]`, so the derive does not skip the line break before it. Without
/// `#[joint]`, it fails at every line end.
///
/// ```
/// use syan::nested::EndLine;
/// use syan::parse::Parse;
/// use syan::symbol::Token;
/// use syan_literal::Integer;
///
/// #[derive(Parse)]
/// struct Pop<S> {
///     op: Token![S => POP],
///     n: Integer,
///     #[joint]
///     end: EndLine,
/// }
///
/// let lines = <Vec<Pop<_>>>::parse_all("POP 1\nPOP 2\n").unwrap();
/// assert_eq!(lines.len(), 2);
/// assert!(<Vec<Pop<_>>>::parse_all("POP 1 POP 2").is_err());
/// ```
///
/// It reads the character code, so it works over `char` and `u8` atoms, bare or in a
/// [`WithSpan`]. A `TokenStream` has no line breaks, so it has no impl there. [`Unparse`] writes
/// one `\n`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EndLine;

/// The body of every `EndLine` impl. `code` reads the character of an atom.
fn end_line<S: ParseStream>(
    stream: &mut S,
    code: impl Fn(&S::Atom) -> char,
) -> Result<EndLine, ParseError<SpanOf<S::Atom>>>
where
    S::Atom: Spanned,
{
    stream.dup(|stream| loop {
        let Some(atom) = stream.peek() else {
            return Ok(EndLine);
        };
        match code(atom) {
            ' ' | '\t' | '\r' => {}
            '\n' => {
                stream.next();
                return Ok(EndLine);
            }
            _ => return Err(ParseError::expected(atom.span(), "end of line")),
        }
        stream.next();
    })
}

macro_rules! impl_end_line {
    ($([$($g:tt)*] $atom:ty => $code:expr, $lf:expr;)*) => {$(
        impl<$($g)*> Parse<$atom> for EndLine {
            type Error = ParseError<SpanOf<$atom>>;

            fn parse_stream<__S: ParseStream<Atom = $atom>>(
                stream: &mut __S,
            ) -> Result<Self, Self::Error> {
                end_line(stream, $code)
            }
        }

        impl<$($g)*> Unparse<$atom> for EndLine {
            fn unparse<E: Emitter<$atom>>(&self, sink: &mut E) -> Result<(), E::Error> {
                sink.write_one($lf)
            }
        }
    )*};
}

impl_end_line! {
    [] char => |c| *c, '\n';
    [] u8 => |b| char::from(*b), b'\n';
    [Sp: Span] WithSpan<char, Sp> => |a| a.slot, WithSpan { slot: '\n', span: Sp::default() };
    [Sp: Span] WithSpan<u8, Sp> => |a| char::from(a.slot),
        WithSpan { slot: b'\n', span: Sp::default() };
}
