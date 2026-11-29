//! The **`#[traitdef]` definitions** of the three traits a `#[recurse]` cycle needs its obligations
//! broken for: [`Parse`](trait@Parse), [`Unparse`](trait@Unparse) and [`Spanned`](trait@Spanned).
//!
//! # Why they live here and not next to their derives
//!
//! `#[recurse]` hands its module to `decycle`'s `process_module`, which reaches a trait defined in
//! another crate through a `#[decycle] use <path>;` item. That item works by invoking the trait's
//! [announce](https://docs.rs/announce) *trampoline* — a `macro_rules!` carrying the trait's own
//! definition — under the name the `use` binds. If that macro were named `Parse` (announce's
//! default) it would land in the same module as `pub use syan_macro::Parse` — the **derive** — and
//! the two would collide in the macro namespace (`E0252: the name Parse is defined multiple times`).
//!
//! So each trait is defined *here* and announced with `macro_name` giving its trampoline a distinct
//! name (`__syan_decycle_Parse`, …, reachable as `::syan::decycle_traits::__syan_decycle_Parse`),
//! and the rest of the crate re-exports **only the trait** (type namespace) from here.
//! `parse::parse`, `parse::unparse` and `span` then re-export the trait from here *and* the derive
//! from `syan_macro` with no collision, so `syan::parse::Parse` stays both a trait and a derive
//! exactly as before. The generated `#[recurse]` module binds the two namespaces separately:
//!
//! ```ignore
//! use ::syan::decycle_traits::Parse;                                     // the trait  (type namespace)
//! #[decycle] use ::syan::decycle_traits::__syan_decycle_Parse as Parse;  // trampoline (macro namespace)
//! ```
//!
//! The attribute is what `#[decycle]` on a trait expands to (`announce = ::syan::__decycle::announce`,
//! `allow_std_prelude = true`), plus the `macro_name`, which `#[decycle]` has no option for. Every
//! path inside these definitions must be **absolute** (`::syan::…`, `::core::…`): the definition
//! tokens are replayed inside the *consumer* crate, where `crate::`/`super::` would point somewhere
//! else entirely, and announce rejects a relative path at the definition.

/// See the module docs for why this definition lives here. Re-exported as `syan::parse::Parse`.
#[::coinduction::traitdef(
    // A cycle edge is usually WRAPPED: the derive writes one bound per field, so a recursive field
    // gives `Box<Expr<S>>: Parse<..>`, not `Expr<S>: Parse<..>`. coinduction only contracts a
    // predicate whose subject is a cycle participant, so each wrapper syan can put on a field has to
    // say which argument carries the edge.
    //
    // The bound is spelled with the derive's own atom parameter, because a rule's constraints are
    // pasted into the scope of the impl that matched — `Parse<Atom>` (the trait's own parameter name)
    // does not resolve there, and `Parse<_>` is not accepted.
    (Box<$T:ty>) => { $T: Parse<__SyanMacro_Atom> },
    (Vec<$T:ty>) => { $T: Parse<__SyanMacro_Atom> },
    (Option<$T:ty>) => { $T: Parse<__SyanMacro_Atom> },
)]
pub trait Parse<Atom: ::syan::span::Spanned>: ::core::marker::Sized {
    /// Every error must be convertible to the universal one, so a field's failure can become the
    /// enclosing type's failure with no per-field where-predicate. Stating it HERE rather than at
    /// each derived impl is what keeps it out of the obligation graph: a per-field
    /// `<FieldTy as Parse<Atom>>::Error: Into<…>` predicate re-creates a projection cycle on a
    /// recursive field (E0275), which decycle's bound-peeling does not break.
    type Error: ::syan::error::Error
        + ::core::convert::Into<::syan::error::ParseError<::syan::span::SpanOf<Atom>>>;

    /// Parse from a **reborrowable** stream.
    ///
    /// This is the required method and the one recursion goes through. `S` is a genuine fixed
    /// point: a recursive call reborrows (`Inner::parse_stream(&mut *stream)`), so the callee is
    /// instantiated at the *same* `S` and the instantiation set stays finite no matter how deep the
    /// grammar recurses.
    ///
    /// It replaces an earlier design in which `parse` took `impl IntoParseStream` **by value**.
    /// That moved rather than reborrowed, so each descent level asked for
    /// `parse::<&mut &mut …>` — an infinite monomorphisation chain — and `#[recurse]` had to
    /// paper over it by rewriting every recursive call's argument to `erase(…)`, pinning the callee
    /// to `&mut dyn ParseStream`. That worked, but it made every stream operation a virtual call and
    /// the erasure was not idempotent: the trait-object tower grew one layer per recursion level.
    fn parse_stream<S: ::syan::parse::parse_stream::ParseStream<Atom = Atom>>(
        stream: &mut S,
    ) -> ::core::result::Result<Self, Self::Error>;

    /// Parse from anything that can become a stream — `String`, `TokenStream`, an existing stream.
    ///
    /// Provided, so implementors only write [`parse_stream`](Self::parse_stream).
    ///
    /// **Whatever is left over is ignored.** `Self` may match a prefix and the rest of the input is
    /// silently dropped — a top-level `Vec<T>` or `Option<T>` then never fails at all, because it
    /// simply stops at the first atom it cannot read. Use [`parse_all`](Self::parse_all) to require
    /// the whole input to be consumed.
    fn parse(
        stream: impl ::syan::parse::into_parse_stream::IntoParseStream<Atom = Atom>,
    ) -> ::core::result::Result<Self, Self::Error> {
        Self::parse_stream(
            &mut ::syan::parse::into_parse_stream::IntoParseStream::into_parse_stream(stream),
        )
    }

    /// Parse, and require the input to be exhausted — "parse this whole file".
    ///
    /// Same as [`parse`](Self::parse) followed by [`Eof`](::syan::nested::eof::Eof), so trailing
    /// separators are fine but trailing content is an error. The error type is the universal
    /// [`ParseError`](::syan::error::ParseError), since the leftover-input failure is not one
    /// `Self::Error` can necessarily express.
    fn parse_all(
        stream: impl ::syan::parse::into_parse_stream::IntoParseStream<Atom = Atom>,
    ) -> ::core::result::Result<Self, ::syan::error::ParseError<::syan::span::SpanOf<Atom>>> {
        let mut stream =
            ::syan::parse::into_parse_stream::IntoParseStream::into_parse_stream(stream);
        let value = Self::parse_stream(&mut stream).map_err(::core::convert::Into::into)?;
        <::syan::nested::eof::Eof as ::syan::parse::parse::Parse<Atom>>::parse_stream(&mut stream)?;
        ::core::result::Result::Ok(value)
    }

    /// Wrap this value in [`Attempt`](::syan::nested::Attempt), the **atomic-parse** marker: parsing
    /// an `Attempt<Self>` parses `Self` but rewinds the stream on failure (it requires
    /// `Atom: Clone`). This is the value constructor; `value.attempt()` is sugar for
    /// `Attempt(value)`.
    fn attempt(self) -> ::syan::nested::attempt::Attempt<Self> {
        ::syan::nested::attempt::Attempt(self)
    }
}

/// See the module docs for why this definition lives here. Re-exported as `syan::parse::Unparse`.
#[::coinduction::traitdef(
    (Box<$T:ty>) => { $T: Unparse<__SyanMacro_Atom> },
    (Vec<$T:ty>) => { $T: Unparse<__SyanMacro_Atom> },
    (Option<$T:ty>) => { $T: Unparse<__SyanMacro_Atom> },
)]
pub trait Unparse<Atom> {
    // NOTE: the associated type is spelled in FULL (`<S as Emitter<Atom>>::Error`, not the `S::Error`
    // shorthand). decycle's ranked engine reflects this signature onto a generated twin trait whose
    // method generics are renamed; a bare shorthand projection does not survive that rewrite (E0220).
    fn unparse<S: ::syan::parse::unparse::Emitter<Atom>>(
        &self,
        sink: &mut S,
    ) -> ::core::result::Result<(), <S as ::syan::parse::unparse::Emitter<Atom>>::Error>;
}

/// See the module docs for why this definition lives here. Re-exported as `syan::span::Spanned`.
#[::coinduction::traitdef(
    (Box<$T:ty>) => { $T: Spanned },
    (Vec<$T:ty>) => { $T: Spanned },
    (Option<$T:ty>) => { $T: Spanned },
)]
pub trait Spanned {
    type Span: ::syan::span::Span;

    fn span(&self) -> Self::Span;
}
