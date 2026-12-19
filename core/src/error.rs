use crate::span::Span;
use core::cmp::Ordering;
use core::convert::Infallible;
use core::fmt;

/// The aggregation half of an error type: how a set of failed alternatives becomes one error.
///
/// Conversion of a leaf error into the enclosing one is plain `Into`, not part of this trait.
pub trait Error: Sized {
    /// Fold the failures of every alternative into a single error.
    fn from_cause(cause: Vec<Self>) -> Self;

    /// Fold the failures of an **ordered choice** — alternatives all attempted from the same
    /// position, as a derived `enum` attempts its variants. That common start is what makes the
    /// failures comparable, so this is the only fold that may rank them;
    /// [`from_cause`](Self::from_cause) takes causes from anywhere and cannot.
    fn from_alternatives(cause: Vec<Self>) -> Self {
        Self::from_cause(cause)
    }
}

impl<S: Span> Error for ParseError<S> {
    fn from_cause(cause: Vec<Self>) -> Self {
        // Unranked causes: the aggregate takes the FIRST one's span, since spans from unrelated
        // attempts (a `#[group]`'s content parses on a stream of its own) are not comparable.
        let span = cause.first().map(|c| c.span().clone()).unwrap_or_default();
        ParseError::Alternatives {
            span,
            alts: cause.into_boxed_slice(),
        }
    }

    fn from_alternatives(cause: Vec<Self>) -> Self {
        // One flat list: an alternative that is itself an enum contributes its own alternatives
        // rather than a nested aggregate. Nothing is rendered or compared by text here, since
        // alternatives fail (and this runs) even when the parse as a whole goes on to succeed.
        let mut alts = if cause
            .iter()
            .any(|c| matches!(c, ParseError::Alternatives { .. }))
        {
            let mut flat = Vec::with_capacity(cause.len());
            for c in cause {
                match c {
                    ParseError::Alternatives { alts, .. } => flat.extend(alts.into_vec()),
                    c => flat.push(c),
                }
            }
            flat
        } else {
            cause
        };

        // Farthest failure wins: the alternatives all started at the same place, so the ones that
        // got furthest are where the input actually goes wrong. Only when the source can order every
        // position; otherwise keep them all.
        if let Some(furthest) = furthest_span(&alts) {
            alts.retain(|a| a.span().cmp_pos(&furthest) != Some(Ordering::Less));
        }
        if alts.len() == 1 {
            return alts.pop().unwrap();
        }

        // `migrate` is the source's own "which position reaches further" rule and keeps `self` on a
        // tie, so an all-tied aggregate reports the first alternative. Reducing rather than folding
        // from `S::default()` keeps that tie off a synthetic span.
        let span = alts
            .iter()
            .map(|c| c.span().clone())
            .reduce(|acc, span| acc.migrate(span))
            .unwrap_or_default();
        ParseError::Alternatives {
            span,
            alts: alts.into_boxed_slice(),
        }
    }
}

/// The span of the alternative that failed furthest in, or `None` if any two positions cannot be
/// compared — in which case nothing may be dropped.
fn furthest_span<S: Span>(alts: &[ParseError<S>]) -> Option<S> {
    let mut furthest = alts.first()?.span();
    for a in &alts[1..] {
        if a.span().cmp_pos(furthest)? == Ordering::Greater {
            furthest = a.span();
        }
    }
    Some(furthest.clone())
}

impl Error for Infallible {
    fn from_cause(_cause: Vec<Self>) -> Self {
        unreachable!()
    }
}

/// Which kind of literal a [`ParseError::Literal`] is about.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LitKind {
    Bool,
    Char,
    ByteChar,
    Str,
    ByteStr,
    CStr,
    Int,
    Float,
}

impl LitKind {
    /// The name of this kind as it appears in an error message, such as `"a string literal"`.
    pub fn as_str(self) -> &'static str {
        match self {
            LitKind::Bool => "a boolean literal",
            LitKind::Char => "a character literal",
            LitKind::ByteChar => "a byte-character literal",
            LitKind::Str => "a string literal",
            LitKind::ByteStr => "a byte-string literal",
            LitKind::CStr => "a C-string literal",
            LitKind::Int => "an integer literal",
            LitKind::Float => "a float literal",
        }
    }
}

/// What went wrong, as data: the kind is a variant, the detail is `&'static str` or a small `Copy`
/// enum, and the span is held by value and rendered only by [`Display`](core::fmt::Display).
///
/// The enum is `#[non_exhaustive]`, so a downstream `match` needs a `_` arm and variants are built
/// through the constructors ([`expected`](Self::expected), [`other`](Self::other), …). `S` defaults
/// to `()`, so an atom that carries no spans needs no annotation.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum ParseError<S = ()> {
    /// A specific thing was expected here and something else was found.
    Expected { span: S, what: &'static str },
    /// Input ended where something was still expected.
    Eof { span: S },
    /// A delimited group was expected.
    Group { span: S },
    /// Spacing was wrong: `want_joint` records which of `#[joint]` / `#[alone]` was asked for.
    Spacing { span: S, want_joint: bool },
    /// A literal of this kind was expected, or was malformed.
    Literal { span: S, kind: LitKind },
    /// A [`Symbol!`](macro@crate::symbol::Symbol) or [`Token!`](macro@crate::symbol::Token) did
    /// not match. It fails as a whole, so `span` is where the symbol would have started, however
    /// many of its characters did match.
    Symbol { span: S, name: SymbolName },
    /// Every alternative of an enum failed. `span` is the aggregate's position; `alts` are the
    /// individual failures, which is where the useful detail lives.
    ///
    /// Built by [`Error::from_alternatives`], `alts` is one flat list — an alternative that is
    /// itself an enum contributes its own alternatives — holding only the failures that got furthest
    /// into the input, or all of them if the span type cannot order positions
    /// ([`Span::cmp_pos`]). When one failure is left it is returned on its own, not wrapped here.
    Alternatives { span: S, alts: Box<[Self]> },
    /// Escape hatch for a hand-written parser. The only allocating variant.
    Other(Box<str>, S),
}

impl<S: Span> ParseError<S> {
    /// `what` was expected at `span` and something else was found.
    pub fn expected(span: S, what: &'static str) -> Self {
        ParseError::Expected { span, what }
    }
    /// Input ended at `span` where something was still expected.
    pub fn eof(span: S) -> Self {
        ParseError::Eof { span }
    }
    /// A delimited group was expected at `span`.
    pub fn group(span: S) -> Self {
        ParseError::Group { span }
    }
    /// Spacing was wrong at `span`; `want_joint` says whether a separator was forbidden or required.
    pub fn spacing(span: S, want_joint: bool) -> Self {
        ParseError::Spacing { span, want_joint }
    }
    /// A literal of `kind` was expected at `span`, or was malformed.
    pub fn literal(span: S, kind: LitKind) -> Self {
        ParseError::Literal { span, kind }
    }
    /// The symbol that `name` writes was expected at `span`. `name` is a plain function, such as
    /// a non-capturing closure `|f| f.write_str("let")`, so building the error allocates nothing.
    pub fn symbol(span: S, name: fn(&mut fmt::Formatter<'_>) -> fmt::Result) -> Self {
        ParseError::Symbol {
            span,
            name: SymbolName(name),
        }
    }
    /// The allocating escape hatch. Prefer a structured variant where one fits.
    pub fn other(span: S, message: impl Into<Box<str>>) -> Self {
        ParseError::Other(message.into(), span)
    }

    /// Where the failure was reported. Total: every variant carries one.
    pub fn span(&self) -> &S {
        match self {
            ParseError::Expected { span, .. }
            | ParseError::Eof { span }
            | ParseError::Group { span }
            | ParseError::Spacing { span, .. }
            | ParseError::Literal { span, .. }
            | ParseError::Symbol { span, .. }
            | ParseError::Alternatives { span, .. }
            | ParseError::Other(_, span) => span,
        }
    }

    /// The alternatives of an [`Alternatives`](Self::Alternatives) aggregate, else empty.
    pub fn alternatives(&self) -> &[Self] {
        match self {
            ParseError::Alternatives { alts, .. } => alts,
            _ => &[],
        }
    }
}

impl<S: Span> std::error::Error for ParseError<S> {}

impl<S: Span> ParseError<S> {
    /// What this error says was expected, for the variants that name one; `None` for those that
    /// carry a message of their own.
    fn what(&self) -> Option<What> {
        Some(match self {
            ParseError::Expected { what, .. } => What::Text(what),
            ParseError::Symbol { name, .. } => What::Symbol(*name),
            ParseError::Group { .. } => What::Text("a delimited group"),
            ParseError::Spacing { want_joint, .. } => What::Text(if *want_joint {
                "no space here"
            } else {
                "a space here"
            }),
            ParseError::Literal { kind, .. } => What::Text(kind.as_str()),
            ParseError::Eof { .. } | ParseError::Other(..) | ParseError::Alternatives { .. } => {
                return None
            }
        })
    }

    /// The message without its position.
    fn fmt_message(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(what) = self.what() {
            return write!(f, "expected {what}");
        }
        match self {
            ParseError::Eof { .. } => f.write_str("unexpected end of input"),
            ParseError::Other(msg, _) => f.write_str(msg),
            ParseError::Alternatives { alts, .. } => fmt_alternatives(alts, f),
            _ => Ok(()),
        }
    }
}

/// The thing an error expected, as its message names it.
enum What {
    Text(&'static str),
    Symbol(SymbolName),
}

impl fmt::Display for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            What::Text(text) => f.write_str(text),
            What::Symbol(name) => write!(f, "`{name}`"),
        }
    }
}

/// `expected A | B | C`, then any alternative that is not an expectation (end of input, a custom
/// message) after a `;`. Nested aggregates are flattened and repeats dropped by their text, keeping
/// the order the alternatives were tried in. Rendering is deferred to here, so a parse that fails
/// and recovers never pays for it.
fn fmt_alternatives<S: Span>(alts: &[ParseError<S>], f: &mut fmt::Formatter<'_>) -> fmt::Result {
    fn collect<S: Span>(
        alts: &[ParseError<S>],
        expected: &mut Vec<String>,
        other: &mut Vec<String>,
    ) {
        for alt in alts {
            let (list, text) = match (alt, alt.what()) {
                (ParseError::Alternatives { alts, .. }, _) => {
                    collect(alts, expected, other);
                    continue;
                }
                (_, Some(what)) => (&mut *expected, what.to_string()),
                (alt, None) => (&mut *other, Message(alt).to_string()),
            };
            if !list.contains(&text) {
                list.push(text);
            }
        }
    }
    let (mut expected, mut other) = (Vec::new(), Vec::new());
    collect(alts, &mut expected, &mut other);

    if expected.is_empty() && other.is_empty() {
        return f.write_str("expected something else");
    }
    if !expected.is_empty() {
        write!(f, "expected {}", expected.join(" | "))?;
    }
    for (i, text) in other.iter().enumerate() {
        if i > 0 || !expected.is_empty() {
            f.write_str("; ")?;
        }
        f.write_str(text)?;
    }
    Ok(())
}

/// An error's message without its position.
struct Message<'a, S>(&'a ParseError<S>);

impl<S: Span> fmt::Display for Message<'_, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt_message(f)
    }
}

/// Passes writes through and remembers whether any were made, so a span that has no position to
/// show leaves no `: ` behind.
struct Tracked<'a, 'b> {
    f: &'a mut fmt::Formatter<'b>,
    wrote: bool,
}

impl fmt::Write for Tracked<'_, '_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.wrote |= !s.is_empty();
        self.f.write_str(s)
    }
}

/// `line:col: expected …` — the position as the span's [`fmt_pos`](Span::fmt_pos) writes it, then
/// the message. An aggregate prints one position (the furthest any alternative reached) and one
/// list, as in ``1:1: expected `ADD` | `SUB` | an integer literal``.
impl<S: Span> fmt::Display for ParseError<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut pos = Tracked { f, wrote: false };
        self.span().fmt_pos(&mut pos)?;
        if pos.wrote {
            f.write_str(": ")?;
        }
        self.fmt_message(f)
    }
}

/// The text of the symbol a [`ParseError::Symbol`] expected, written on demand.
///
/// It is a function rather than a `String`, so building the error allocates nothing; the text is
/// produced only when the error is printed. Two names are equal when they write the same text.
#[derive(Clone, Copy)]
pub struct SymbolName(pub fn(&mut fmt::Formatter<'_>) -> fmt::Result);

impl fmt::Display for SymbolName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (self.0)(f)
    }
}

impl fmt::Debug for SymbolName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SymbolName")
            .field(&self.to_string())
            .finish()
    }
}

impl PartialEq for SymbolName {
    fn eq(&self, other: &Self) -> bool {
        self.to_string() == other.to_string()
    }
}

impl Eq for SymbolName {}

/// Written as its text.
#[cfg(feature = "serde")]
impl serde::Serialize for SymbolName {
    fn serialize<Ser: serde::Serializer>(&self, serializer: Ser) -> Result<Ser::Ok, Ser::Error> {
        serializer.collect_str(self)
    }
}

impl<S: Span> From<Infallible> for ParseError<S> {
    fn from(infallible: Infallible) -> Self {
        match infallible {}
    }
}

/// Merges two error types into the one that can carry both.
///
/// Reach for it where a parse has two independent failure sources — the item and the separator of a
/// [`Punctuated`](crate::nested::punctuated::Punctuated), say — and either may be [`Infallible`].
///
/// The left-hand side is the one that has to be known: [`ParseError`] or [`Infallible`]. The
/// right-hand side may be any error, so long as it fits the left — anything convertible into
/// [`ParseError`] next to a `ParseError`, any [`Error`] next to `Infallible`. Every
/// [`Parse::Error`](crate::parse::Parse::Error) qualifies, which is what lets a `Punctuated` take a
/// separator whose error type is only known through a where-clause — the separator of a
/// `#[propagate]` field inside `#[recurse]`, say. An unknown left-hand side matches no impl; inside
/// a `#[recurse]` cycle the members' where-clauses state the unions their wrappers need instead,
/// which is how a `Punctuated` whose item is the non-cycle part resolves there.
///
/// A `#[recurse]` cycle's own `Parse::Error` is the fold of these unions over the errors of the types
/// it parses from outside the cycle. So an error type of your own that comes first in that fold, or
/// that a `#[propagate]` places next to a cycle member, needs `UnionWith` impls of its own: with
/// `ParseError` (`UnionWith<ParseError<S>>`), and with itself when every leaf fails with it.
pub trait UnionWith<Rhs>: Sized {
    /// The error type both sides are lifted into.
    type Output: Error;
    /// Lift an error produced by the left-hand side.
    fn use_left(self) -> Self::Output;
    /// Lift an error produced by the right-hand side.
    fn use_right(rhs: Rhs) -> Self::Output;
}

/// A side that cannot fail adds nothing: the union is the other side.
impl<R: Error> UnionWith<R> for Infallible {
    type Output = R;
    fn use_left(self) -> Self::Output {
        match self {}
    }
    fn use_right(rhs: R) -> Self::Output {
        rhs
    }
}

/// Next to a [`ParseError`], the other side is lifted into it.
impl<S: Span, R: Into<ParseError<S>>> UnionWith<R> for ParseError<S> {
    type Output = ParseError<S>;
    fn use_left(self) -> Self::Output {
        self
    }
    fn use_right(rhs: R) -> Self::Output {
        rhs.into()
    }
}
