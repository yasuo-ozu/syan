use proc_macro::TokenStream as TokenStream1;
use proc_macro_error::proc_macro_error;
use syn::*;

mod attribute;
mod recurse;
mod symbol;

use crate::attribute::FindAttribute;

fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish()
}

/// Derive `Parse` — build the type from a token stream, field by field.
///
/// # Field attributes
///
/// - `#[group(self.field)]`, `#[joint]`, `#[alone]`, `#[default]` — grouping/spacing/skip controls.
/// - `#[propagate(..)]` — inside a `#[recurse]` module only: write this field's bound on the listed
///   positions or types, or with `group` on the group traits, instead of on the field type. See
///   `#[recurse]`, "Splitting a wrapper's bound".
///
/// A **mutually recursive** AST needs `#[recurse]` on the enclosing module: the per-field bounds this
/// derive synthesizes would otherwise make each type's impl conditional on its sibling's, so neither
/// is usable. `#[recurse]` routes `Parse` through `decycle`, which contracts the cyclic bound. The
/// stream type needs no separate fix: `Parse::parse_stream` takes `&mut S` and recursive calls
/// reborrow, so `S` is a fixed point.
#[proc_macro_error]
#[proc_macro_derive(Parse, attributes(group, syan, joint, alone, propagate))]
pub fn parse_derive(input: TokenStream1) -> TokenStream1 {
    let mut input: DeriveInput = parse_macro_input!(input);
    let rejected = attribute::reject_propagate_outside_recurse(&mut input);
    let syan = input.attrs.get_syan();
    let trait_path: Path = parse_quote!(#syan::parse::parse::Parse);
    let mut out = attribute::parse(
        &input.ident,
        &input.generics,
        &input.data,
        random(),
        &syan,
        &trait_path,
        None,
    );
    out.extend(rejected);
    out.into()
}

/// Derive `Unparse` — emit the type back to a token sink, field by field.
///
/// # Field attributes
///
/// - `#[group(self.field)]`, `#[joint]`, `#[alone]`, `#[default]` — grouping/spacing/skip controls.
/// - `#[propagate(..)]` — inside a `#[recurse]` module only: write this field's bound on the listed
///   positions or types, or with `group` on the group traits, instead of on the field type. See
///   `#[recurse]`, "Splitting a wrapper's bound".
///
/// # Spacing
///
/// The derive calls `Emitter::write_joint` before a `#[joint]` field and `Emitter::write_alone`
/// before an `#[alone]` one, where `#[derive(Parse)]` checks the spacing. Before any other field it
/// calls nothing: the parser accepts a separator or none there, so the sink chooses. A `#[default]`
/// field is not written at all.
///
/// What a call does is up to the sink. `syan::source::string::TextSink` writes a space only between
/// two word characters, unless a field asks otherwise. For fields that print as shown:
///
/// | fields | prints |
/// |---|---|
/// | `x`, `=`, `1`, parsed from `x = 1` | `x=1` |
/// | `ADD`, `r0`, `r1` | `ADD r0 r1` |
/// | `r`, then a `#[joint]` `0` | `r0` |
/// | `-`, then an `#[alone]` `1` | `- 1` |
/// | a bracket `#[group]` holding a `Vec` of `1`, `2`, `3` | `[1 2 3]` |
///
/// The original spacing is not kept, but the parser accepts what is printed. The characters come
/// from the leaves: `Token!`, the `chars` types and `Integer` do not print over text, so a text
/// grammar writes `Unparse` for its own leaves, with `write_joint` between a leaf's characters.
///
/// As for `Parse`, a **mutually recursive** AST needs `#[recurse]` on the enclosing module — the
/// per-field bounds synthesized here would otherwise make each impl conditional on its sibling's.
#[proc_macro_error]
#[proc_macro_derive(Unparse, attributes(group, syan, joint, alone, propagate))]
pub fn unparse(input: TokenStream1) -> TokenStream1 {
    let mut input: DeriveInput = parse_macro_input!(input);
    let rejected = attribute::reject_propagate_outside_recurse(&mut input);
    let syan = input.attrs.get_syan();
    let trait_path: Path = parse_quote!(#syan::parse::unparse::Unparse);
    let mut out = attribute::unparse(
        &input.ident,
        &input.generics,
        &input.data,
        random(),
        &syan,
        &trait_path,
    );
    out.extend(rejected);
    out.into()
}

/// Derive `Spanned` — compute the type's span by folding (`Span::migrate`) its fields' spans.
///
/// # Field attributes
///
/// - `#[default]` — excludes a field from the span fold (and from the synthesized predicate).
/// - `#[propagate(..)]` — inside a `#[recurse]` module only: write this field's bound on the listed
///   positions or types, or with `group` on the group traits, instead of on the field type. See
///   `#[recurse]`, "Splitting a wrapper's bound".
///
/// Every folded field gets a `FieldTy: Spanned<Span = __Syan_Span>` predicate, which is what pins the
/// invented span param. As for `Parse`/`Unparse`, a mutually recursive AST needs `#[recurse]`.
#[proc_macro_error]
#[proc_macro_derive(Spanned, attributes(group, syan, joint, alone, propagate))]
pub fn spanned(input: TokenStream1) -> TokenStream1 {
    let mut input: DeriveInput = parse_macro_input!(input);
    let rejected = attribute::reject_propagate_outside_recurse(&mut input);
    let syan = input.attrs.get_syan();
    let trait_path: Path = parse_quote!(#syan::span::Spanned);
    let mut out = attribute::spanned(&input, trait_path);
    out.extend(rejected);
    out.into()
}

#[proc_macro_error]
#[proc_macro]
pub fn symbol(input: TokenStream1) -> TokenStream1 {
    let args = parse_macro_input!(input as symbol::SymbolArgs);
    symbol::symbol(args).into()
}

/// Turn a module of mutually-recursive AST types (a *cycle*) into **natural recursive public types**
/// whose circular trait obligations are broken by the external
/// [`decycle`](https://docs.rs/decycle) crate.
///
/// # Arguments
///
/// - **`#[recurse]`** — decycle's **ranked** engine (the default): twin `TrRanked<Rank>` traits and a
///   rank ladder, with unbounded depth via decycle's re-entry registry. The ladder discharges the
///   *obligation* only; a recursive call re-enters through the un-ranked delegating impl at full
///   height, so runtime depth is bounded only by the OS call stack.
/// - **`#[recurse(structural)]`** — decycle's **structural** engine: a compile-time unroll with a
///   `#[repr(transparent)]` terminator, so there is no runtime registry and no `type-leak`. Narrower
///   scope in exchange.
///
/// Both produce the same public types and the same parse results; they differ in how the cyclic
/// obligation is discharged, and therefore in compile time and in generated-code shape.
/// `bench/` measures both against `nom` and `chumsky`.
///
/// (`limit = N` was removed; the ranked ladder's height is not user-tunable.)
///
/// The user's types are emitted verbatim — genuine recursive enums/structs, one type at all depths, no
/// engine type and no depth parameter. `#[derive(Visiting)]`, `Debug`, `#[visiting]`, user `impl`s and every
/// non-structural derive land on them directly, and `syan::visit::define_visit!(<cycle types>)` over them is
/// an **ordinary acyclic visitor** (closures included).
///
/// # What it does
///
/// 1. Find the cycles (SCCs over the module's type-reference graph) and check the preconditions below.
/// 2. **Expand `#[derive(Parse/Unparse/Spanned)]` itself**, for every type in the module, through the
///    same entry points the ordinary derives use — so bodies, `#[group]` handling, prefix-dedup and
///    spacing are byte-identical to a non-`#[recurse]` derive.
/// 3. Reshape each cycle member's generated `impl` into the form `decycle` can contract, and hand the
///    module to `decycle`.
///
/// # Which traits are routed
///
/// **`Parse`, `Unparse` and `Spanned`** all go through `decycle`. Depth is **unbounded** modulo the
/// OS call stack: a recursive call re-enters through the un-ranked delegating impl at full height, so
/// decycle's rank ladder only discharges the *obligation*. (Deriving `Parse` naively cannot work —
/// the per-field bounds form an E0275 cycle. A *second*, independent cycle used to exist as well:
/// `Parse::parse` took `impl IntoParseStream` — a generic parameter, which *moves* rather than
/// reborrows, so each descent level asked for `parse::<&mut &mut …>`, an infinite *monomorphization*
/// chain no obligation engine can break. The required method is now `parse_stream(&mut S)` and
/// recursive calls reborrow (`&mut *stream`), so `S` is a genuine fixed point and no erasure is
/// involved.) As for any recursive-descent parser, a *left-recursive*
/// grammar recurses forever rather than being truncated. `Spanned`'s `Span = _` associated-type
/// constraint travels through unchanged — verbatim on the peeled cyclic bounds (admitted when the
/// target is a cycle self head), and bound through the `SpannedBound` supertrait alias on the leaf
/// bounds.
///
/// # Splitting a wrapper's bound: `#[propagate]`
///
/// The derives bound each field by its own type, `FieldTy: Tr<Atom>`, and decycle's peel reduces a
/// cyclic bound to the cycle member inside it: `Vec<Item<S>>: Parse<A>` becomes `Item<S>: Parse<A>`,
/// which is all `Vec`'s impl needs. A wrapper with a second, non-recursive parameter loses that
/// parameter's bound: `Punctuated<Item<S>, Comma>: Parse<A>` also becomes just `Item<S>: Parse<A>`,
/// and `Punctuated`'s impl, which needs `Comma: Parse<A>` as well, no longer applies (E0277).
///
/// `#[propagate(..)]` on such a field writes the bound on the types it lists instead, so there is
/// nothing left for the peel to drop. It does so for every routed trait the type derives, with the
/// trait's arguments and bindings unchanged (`Spanned<Span = _>` included):
///
/// ```text
/// #[propagate(0, 1)]
/// items: Punctuated<Item<S>, WithSpan<chars::Comma, S>>,
/// // bounds:  Item<S>: Tr<A>,  WithSpan<chars::Comma, S>: Tr<A>
/// ```
///
/// Each argument is one of:
///
/// - **A position**: an integer counting, from 0, the field type's type arguments as written (those
///   of its last path segment, with lifetimes and consts skipped), or a tuple's elements. A dotted
///   path reaches further in: `0.1` on `Vec<Pair<Item<S>, P>>` is `P`.
/// - **A type**, bounded exactly as written. It does not have to appear in the field type.
/// - **`group`**, for a field whose type is a delimited group — `Group<T, O, C>`, an alias whose
///   first type argument is the content, like `GroupParen<T, S>`, or, for `Unparse` and `Spanned`,
///   a type of your own that implements `Grouped`. It bounds the group on the group trait of each
///   derive — `GroupedParse<A>`, `GroupedUnparse<A>` or `GroupedSpanned`, hidden helpers in
///   `syan::_imp::group` that come from the group's delimiters and are not part of the stable API.
///   None of these asks anything of the content. To read the field, the derive parses the empty
///   group of the same delimiters, `<F as Grouped>::With<()>`, around the content with
///   `GroupedParse::parse_holder`, and puts the content in with `Grouped::replace_slot`, which
///   gives back the field type. Only a `Group` can be made that way, so a group type of your own
///   is not parsed. To write the field, `GroupedUnparse::unparse_with` writes its own delimiters
///   around its content, `Grouped::slot`, borrowing both. Its span is
///   `GroupedSpanned::group_span`, the delimiters' span, so the content need not be `Spanned`.
///   With nothing else listed, `Parse` and `Unparse` bound the content (position 0) too; otherwise
///   the other items say how the content is bounded.
///
/// They can be mixed. `#[propagate]` with no list means `#[propagate(0)]`. A field without the
/// attribute is bounded exactly as before.
///
/// ```text
/// #[propagate(group)]
/// items: GroupParen<Vec<Item<S>>, S>,
/// // bounds, with F = GroupParen<Vec<Item<S>>, S>:
/// //   <F as Grouped>::With<()>: GroupedParse<A>,  Vec<Item<S>>: Parse<A>    (Parse)
/// //   F: GroupedUnparse<A>,                       Vec<Item<S>>: Unparse<A>  (Unparse)
/// //   F: GroupedSpanned<Span = _>                                           (Spanned)
///
/// #[propagate(group, 0.0, 0.1)]
/// items: GroupBrace<Punctuated<Item<S>, WithSpan<chars::Comma, S>>, S>,
/// ```
///
/// **Groups.** Use `group` for a group, not its positions. Splitting `Group<T, O, C>` into `T`, `O`
/// and `C` works only where the delimiters are atoms of their own, as on the text source; a token
/// source holds a group as a single `TokenTree::Group`, which only the group's own impls read and
/// write, so the split bound holds at no token atom. The group traits are also what lets an alias
/// work: nothing hidden behind `GroupParen<T, S>` has to be named. A group nested inside another
/// wrapper (`Vec<GroupParen<Item<S>, S>>`) cannot take `group`; give the group its own node.
///
/// **Aliases.** Positions count the arguments *as written* and never see through an alias:
/// `GroupParen<T, S>` exposes `T` and `S`, not the `Group<T, O, C>` it stands for, so
/// `#[propagate(0, 1)]` on it would bound `S`. For anything but a group, name the hidden types.
///
/// The author is responsible for the list. It has to be what the field type's own impl needs: syan
/// does not check it, and a wrong list surfaces as an ordinary E0277 on the generated body.
///
/// **`#[group]`.** On a `#[group(..)]` content field the attribute moves with the field into the
/// generated substruct, so the substruct's bound is the split one. The substruct takes every generic
/// parameter of the type it was generated from, so a listed type may name any of them.
///
/// `#[propagate]` only applies inside a `#[recurse]` module; on an ordinary derive it is an error.
///
/// **Error types.** Once a part's bound is a where-clause premise, its `Parse::Error` is a rigid
/// projection: all that is known about it is the `Into<ParseError<..>>` every `Parse::Error` carries.
/// A tuple of two or more lifts each element's error into `ParseError`, so it asks no more than
/// that. `Punctuated` merges its item's and separator's errors with `UnionWith`, which no impl can
/// resolve with an unknown type on the left, so the cycle's own error type is built to cover it.
///
/// The **leaves** of a cycle are the types its members parse that are not, and do not mention, a
/// member of the cycle: a plain field's type (an enum variant's included) as much as a part a
/// `#[propagate(..)]` lists. A `#[group]` holder and a `#[propagate(group)]` field are parsed
/// through `GroupedParse`, not `Parse`, so they are none (the content of the second is, when it
/// names no member). Every member of one cycle (strongly connected component) gets the same
/// `Parse::Error`, the `UnionWith` fold of the leaves' errors,
///
/// ```text
/// U = <<E1 as UnionWith<E2>>::Output as UnionWith<E3>>::Output ..   // Ei = <Leaf_i as Parse<A>>::Error
/// ```
///
/// in a fixed order: members as declared, each one's own fields in order, then its `#[group]`
/// contents, each leaf once. **`ParseError<SpanOf<A>>` leads the fold** when the cycle can fail with
/// a `ParseError` no leaf accounts for: a `#[joint]` or `#[alone]` field, a `#[group]` holder, a
/// `#[propagate(group)]` field, or a member inside a wrapper whose error is fixed to `ParseError`
/// (a tuple of two or more, a group, `Joint`, `Unordered`, or any wrapper but `Box`, `Vec`,
/// `VecDeque`, `HashSet`, `BTreeSet`, `[T; N]`, `Attempt`, `WithSpan`, `Option`, `Result`,
/// `PhantomData` and `Punctuated`). A cycle with no leaves keeps the universal
/// `ParseError<SpanOf<A>>`.
///
/// The body runs over `U` throughout: a field whose type is a leaf has its error lifted along the
/// fold (`UnionWith::use_right` at its own step, `use_left` after), and every other field's error,
/// a member's or a wrapper's around one, converts into `U`. Each member carries the premises that
/// make that hold, naming leaves only, never a member, so they add no cycle: every leaf's
/// `Leaf: Parse<A>`, the fold's own steps, `U: Into<ParseError<..>>`, and `U: UnionWith<U>`; with
/// `ParseError` in the fold, `ParseError<..>: Into<U>`; with a member inside `Option`, `Result` or
/// `PhantomData`, `Infallible: Into<U>`. A `#[propagate]`d leaf, the only kind a wrapper can hold
/// next to a member, also gets `Ei: UnionWith<U>` and `U: UnionWith<Ei>`. Each union's `Output`
/// converts into both `ParseError<..>` and `U`. So `Punctuated<Leaf, Member>`,
/// `Punctuated<Member, Leaf>` and `Punctuated<Member, Member>` all work in any member. Under
/// `#[recurse(structural)]`, whose engine keeps a bound on a member as it is written, that bound is
/// written `Member: Parse<A, Error = U>`, so a member's error is `U` there too; the default engine
/// needs no such help.
///
/// What `U` is at a concrete atom follows from the leaves, and the **first entry of the fold decides
/// most**:
///
/// - **`ParseError` first**, whether it leads the fold or a leaf such as a `Token![..]` or an
///   `Integer` comes first: `U` is `ParseError`, since `ParseError` takes on its right anything
///   convertible into it. A later leaf with an error of its own is asked for nothing beyond the
///   `Into<ParseError<..>>` every `Parse::Error` has, unless it is `#[propagate]`d: then it must also
///   union with `ParseError` both ways (`MyError: UnionWith<ParseError<S>>`).
/// - **A custom error first**, with no `ParseError` leading the fold: the fold starts from it, so it
///   must union with the next leaf's error (`MyError: UnionWith<ParseError<S>>` when that one is
///   `ParseError`). Put such a field after a `ParseError` one, or give its error that impl.
/// - **Every leaf with the same custom error**, and nothing raising a `ParseError`: `U` is that
///   error, which then only has to union with itself.
/// - **`Infallible` leaves** drop out (`Infallible ∪ E` is `E`). A cycle whose leaves are all
///   `Infallible`, with no `ParseError` source, cannot fail: `U` is `Infallible`.
///
/// A wrapper of your own around a member counts as a `ParseError` source; it should ask nothing of
/// its parameters' errors beyond `Into`.
///
/// # Preconditions
///
/// **Finite size.** A natural recursive type must be finite-size, so a **pure by-value cycle** (no
/// `Box`/`Vec`/… on any cycle edge) is rejected with a clean error rather than E0072.
///
/// **Regular recursion.** A cycle edge must not *grow* its generic arguments:
///
/// ```text
/// Box<Expr<S>>          // OK    — parameters passed through unchanged
/// Box<Stmt<S, u8>>      // OK    — parameter-free concrete substitution (finite family)
/// Box<Expr<Vec<S>>>     // ERROR — `S` grows every level
/// ```
///
/// The last shape is unsupportable by anything: its instantiation family is infinite, so the *type* is
/// already unusable (`E0320` on any concrete binding) and the parse fn family exceeds the
/// monomorphization limit. Move the differing part into its own type outside the cycle.
///
/// **Wrappers with more than one parameter.** A cycle field whose type is a group, a `Punctuated`, a
/// tuple, or any wrapper with a second parameter needs `#[propagate]`, or the parameter the cycle
/// does not pass through loses its bound (E0277 naming `__SyanMacro_Atom`). For a group,
/// `#[propagate(group)]` is the spelling that works on every source, written out or through an
/// alias; a `#[group(self.holder)]` field is the other.
#[proc_macro_error]
#[proc_macro_attribute]
pub fn recurse(attr: TokenStream1, input: TokenStream1) -> TokenStream1 {
    recurse::recurse(attr, input, random())
}
