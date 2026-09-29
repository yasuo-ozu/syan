//! `#[recurse]` — mutually recursive AST types whose `Parse`/`Unparse`/`Spanned` obligations are
//! broken by the external [`decycle`](https://docs.rs/decycle) crate.
//!
//! The macro itself no longer contains a recursion algorithm, nor any reshaping of the obligations.
//! It is a **front end**: it states the module's type-reference graph, **expands syan's own
//! `#[derive(Parse/Unparse/Spanned)]` itself**, and hands both to
//! `decycle::ranked::process_module_with_graph`.
//!
//! **Nothing** is left here beyond routing: the stream reshape this module used to perform — wrapping
//! every recursive parse call's argument in `erase(…)` — is gone, because `Parse::parse_stream` now
//! takes `&mut S` and recursion reborrows, so `S` is a fixed point and no erasure is needed.
//! That one is irreducibly syan's — the growth it breaks is in the *stream type*
//! (`&mut &mut …`, one layer per descent level, because `Parse::parse` takes its stream by value), a
//! monomorphization cycle rather than a trait-obligation cycle, and the type it pins to
//! (`&mut dyn ParseStream`) is syan's own, not derivable from the trait being routed.
//!
//! Everything else moved to decycle, because in each case decycle either has the information or
//! caused the problem: deciding which types recurse (`analysis::cyclic_subgraph`), spelling the
//! impls so the engine reads back the cycle syan stated (`ranked::contract`), peeling a wrapped
//! cyclic bound to a rankable head (`ranked::peel`), sharing sibling premises across a cycle
//! (`ranked::sharing`), and aliasing names against decycle's own helper-module nesting
//! (`ranked::nesting`).
//!
//! The user's types stay exactly as written — genuine natural recursive enums/structs, one type at all
//! depths — so `#[derive(Visiting)]`, `define_visit!(…)`, `Debug`, user `impl`s and every other non-structural
//! derive are untouched, and a `define_visit!` over a `#[recurse]` cycle is an ordinary acyclic visitor.

use proc_macro::TokenStream as TokenStream1;
use proc_macro2::{Ident, Span, TokenStream};
use proc_macro_error::{abort, set_dummy};
use std::collections::{HashMap, HashSet};
use syn::punctuated::Punctuated;
use syn::{DeriveInput, Field, Fields, Item, ItemMod, Path, Token, Type};
use template_quote::quote;

/// How many ranks decycle unrolls before its floor. The rank ladder here only has to *discharge the
/// obligation* — the recursion itself always re-enters through the public, un-ranked delegating impl
/// (bodies call the qualified trait path), so the floor is not on the hot path and the depth is not a
/// ceiling. A small number keeps the generated code small.
const DECYCLE_RECURSE_LEVEL: usize = 2;

/// The three structural derives `#[recurse]` takes over from the ordinary derive machinery.
const STRUCTURAL_DERIVES: &[&str] = &["Parse", "Unparse", "Spanned"];

// ===========================================================================================
// The driver: one pass per phase, plus the preconditions checked before any of them run
// ===========================================================================================

pub fn recurse(attr: TokenStream1, input: TokenStream1, nonce: u64) -> TokenStream1 {
    let module: ItemMod = match syn::parse(input) {
        Ok(m) => m,
        Err(e) => return e.to_compile_error().into(),
    };
    let Some((_, items)) = module.content.clone() else {
        return quote!(#module).into();
    };

    // Error-recovery output. It must NOT carry the structural derives: `#[recurse]` expands those
    // itself, so leaving them on would follow every `abort!` below with the ordinary derive's own
    // diagnostics for the very shape just rejected.
    set_dummy(quote!(
        #(for attr in &module.attrs) { #attr }
        #{&module.vis} mod #{&module.ident} {
            #(for dummy in items.iter().map(make_natural_item)) { #dummy }
        }
    ));

    // No early-out for a cycle-free module: the pipeline already handles it. Nothing is selected
    // below, so `used_traits` stays empty and `emit` takes the verbatim path — the only difference is
    // that the structural derives are expanded here rather than left for the ordinary derive
    // machinery, which is what happens for every non-cycle type in a cycle-bearing module anyway.
    let syan = crate::attribute::FindAttribute::get_syan(&module.attrs[..]);
    let routed = routed_traits(&syan);
    check_propagate(&items);
    // Expand every structural derive first — the pass is cycle-independent by construction — and read
    // the cycles out of the RESULT. The derive emits one where-bound per field, so its own bounds are
    // the obligation graph, which is the thing decycle actually breaks; syan does not need (and used
    // to duplicate) a separate walk over field types to guess at it.
    let mut expansion = expand_items(&items, &routed, &syan, nonce);
    let trait_idents: HashSet<Ident> = routed.iter().map(|(name, _)| bare_ident(name)).collect();
    let cycles = cycle_members(&expansion.items, &trait_idents);
    expansion.select_cycle_members(&cycles);
    let components = cycle_components(&expansion.items, &trait_idents, &cycles);
    expansion.fold_cycle_errors(&items, &components, &routed, &syan, nonce);

    let prelude = build_prelude(&routed, &syan);
    emit(module, prelude, expansion, &syan)
}

/// Resolve every `#[propagate]` in the module before any derive runs, so a malformed one aborts here.
///
/// The derives resolve them again as they build each bound; this pass only moves the *error* earlier.
/// A derive that aborts has already appended its own placeholder impl, which names the type from
/// outside this module and adds a spurious "cannot find type" to the one error that matters.
fn check_propagate(items: &[Item]) {
    for item in items {
        let fields: Vec<&Field> = match item {
            Item::Struct(s) if derives_any(&s.attrs, STRUCTURAL_DERIVES) => {
                s.fields.iter().collect()
            }
            Item::Enum(e) if derives_any(&e.attrs, STRUCTURAL_DERIVES) => {
                e.variants.iter().flat_map(|v| &v.fields).collect()
            }
            _ => continue,
        };
        for field in fields {
            let _ = crate::attribute::propagated(field, &field.ty);
        }
    }
}

/// One structural derive, expanded. Purely a record of *what was generated* — whether any of it is
/// decycle's problem is decided separately, by [`Expansion::select_cycle_members`].
struct Derived {
    /// The type the derive was written on.
    owner: String,
    /// Index of that type's item in the module's own items.
    source: usize,
    /// Indices into [`Expansion::items`] of everything this derive produced.
    range: std::ops::Range<usize>,
    trait_name: &'static str,
    /// Indices into [`Expansion::items`] of the trait impls this derive produced.
    impls: Vec<usize>,
    /// The `#[group]` substructs it introduced.
    substructs: Vec<String>,
}

/// What the expansion pass produces, threaded through the reshaping passes that follow.
struct Expansion {
    /// The module's items: natural types, then the impls expanded from their structural derives.
    items: Vec<Item>,
    /// Every structural derive expanded above, in emission order.
    derived: Vec<Derived>,
    /// Routed traits a *cycle member* actually derives — decides which traits the backend is told
    /// about, and whether it needs to run at all. Empty until [`Self::select_cycle_members`].
    used_traits: HashSet<&'static str>,
    /// `(trait name, index into `items`)` for every impl on a cycle. Ditto.
    contracted: Vec<(&'static str, usize)>,
    /// The `#[group]` substructs belonging to cycle members: they carry the cycle through a group, so
    /// they are cycle members too even though no derive named them. Ditto.
    substructs: Vec<Ident>,
}

/// Expand **every** structural derive in the module — cycle member or not.
///
/// Expanding all of them is what lets the module drop its `Parse`/`Unparse` *derive* imports
/// entirely, which it must: the derive and the trampoline decycle's ping-pong needs both live in the
/// macro namespace under the same name, and only one binding per name can exist there.
///
/// This pass is **cycle-independent by construction**: a derive expands to the same impl whether or
/// not its type recurses. Only what happens to the result afterwards differs, which is why the cycle
/// set is not a parameter here — see [`Expansion::select_cycle_members`].
fn expand_items(
    items: &[Item],
    routed: &[(&'static str, Path)],
    syan: &Path,
    nonce: u64,
) -> Expansion {
    let mut ex = Expansion {
        substructs: Vec::new(),
        items: Vec::new(),
        derived: Vec::new(),
        used_traits: HashSet::new(),
        contracted: Vec::new(),
    };
    for (source, item) in items.iter().enumerate() {
        let Some((ident, attrs)) =
            adt_parts(item).filter(|(_, a)| derives_any(a, STRUCTURAL_DERIVES))
        else {
            ex.items.push(rewrite_trait_imports(item.clone(), routed));
            continue;
        };
        let owner = ident.to_string();
        ex.items.push(make_natural_item(item));
        for tr in routed {
            let (name, _) = tr;
            if !derives_any(attrs, &[*name]) {
                continue;
            }
            let generated = expand_routed(item, tr, syan, nonce, None);
            let base = ex.items.len();
            ex.derived.push(Derived {
                owner: owner.clone(),
                source,
                range: base..base + generated.len(),
                trait_name: name,
                impls: generated
                    .iter()
                    .enumerate()
                    .filter(|(_, it)| matches!(it, Item::Impl(im) if im.trait_.is_some()))
                    .map(|(i, _)| base + i)
                    .collect(),
                substructs: substruct_idents(&generated),
            });
            ex.items.extend(generated);
        }
    }
    ex
}

impl Expansion {
    /// Decide which of the expanded impls decycle has to contract.
    ///
    /// A `#[group]` **substruct** of a cycle member joins the cycle set here: the member reaches its
    /// recursive children through it, so the member's `Substruct: Parse<Atom>` bound is a genuine
    /// cyclic bound with a bare, module-local head — exactly what decycle can rank. (The group wrapper
    /// bound `FieldTy: GroupShape<Atom>` mentions no content type and never names a routed trait, so
    /// decycle ignores it entirely.)
    fn select_cycle_members(&mut self, cycles: &HashSet<Ident>) {
        let mut used_traits = HashSet::new();
        let mut contracted = Vec::new();
        let mut substructs: Vec<Ident> = Vec::new();
        for d in &self.derived {
            if !cycles.iter().any(|n| *n == d.owner) {
                continue;
            }
            used_traits.insert(d.trait_name);
            substructs.extend(
                d.substructs
                    .iter()
                    .map(|n| Ident::new(n, Span::call_site())),
            );
            contracted.extend(d.impls.iter().map(|&pos| (d.trait_name, pos)));
        }
        self.used_traits = used_traits;
        self.contracted = contracted;
        // A `#[group]` substruct exists only in the derive's output, so it can only be recorded now.
        // It carries the cycle through the group, and the backend sees its bound like any other.
        self.substructs = substructs;
    }

    /// Give every `Parse` impl of a cycle the cycle's own error type, the `UnionWith` fold of its
    /// **leaves** (see `attribute::LeafErrorFold`), by expanding those derives again with the leaves
    /// in hand. A cycle with no leaves keeps the universal `ParseError`, and is left as expanded.
    ///
    /// The leaves of a cycle are the types its members' `Parse` impls bound on `Parse` that are not,
    /// and do not mention, a cycle member: plain field types and the parts a `#[propagate(..)]`
    /// lists alike, read off the impls as first expanded, plus the type of a `#[propagate]`d field
    /// that names no member (it is parsed, but its bound went to its parts). A `#[group]` holder is
    /// bounded on `GroupShape`, not `Parse`, so it is none. They are deduplicated by spelling and
    /// pooled over the whole strongly connected component, so that every member shares one error
    /// type: a member's body sees the other members' errors, inside wrappers like
    /// `Punctuated<Leaf, Other>`, and a premise naming another member's error would be a cycle.
    /// Order: members as declared, each member's own fields in order, then its `#[group]` contents.
    ///
    /// The `#[propagate]` parts are marked: only they can sit in a wrapper next to a cycle member,
    /// so only they get the premises a wrapper's `UnionWith` needs. Besides the leaves, the cycle
    /// records whether it can fail with a `ParseError` no leaf accounts for, and whether it holds a
    /// member in a wrapper that cannot fail (see [`field_error`]).
    ///
    /// `component` maps each cycle member to its strongly connected component ([`cycle_components`]).
    fn fold_cycle_errors(
        &mut self,
        items: &[Item],
        component: &HashMap<String, usize>,
        routed: &[(&'static str, Path)],
        syan: &Path,
        nonce: u64,
    ) {
        let Some(parse) = routed.iter().find(|(name, _)| *name == "Parse") else {
            return;
        };
        let (_, parse_path) = parse;
        let parse_bound = quote!(#parse_path<__SyanMacro_Atom>).to_string();
        // The cycle members, and every `#[group]` substruct their derives emitted, on the cycle or
        // not: a substruct's impl gets the cycle's error type too, so it must never count as a leaf.
        let members: HashSet<String> = component
            .keys()
            .cloned()
            .chain(
                self.derived
                    .iter()
                    .filter(|d| component.contains_key(&d.owner))
                    .flat_map(|d| &self.items[d.range.clone()])
                    .filter_map(|it| match it {
                        Item::Struct(s) => Some(s.ident.to_string()),
                        _ => None,
                    }),
            )
            .collect();
        let parse_derives = || {
            self.derived.iter().filter_map(|d| {
                let c = *component.get(&d.owner)?;
                (d.trait_name == "Parse").then_some((c, d))
            })
        };

        let mut cycle_errors: HashMap<usize, attribute::CycleErrors> = HashMap::new();
        let mut seen: HashSet<(usize, String)> = HashSet::new();
        for (c, d) in parse_derives() {
            let errors = cycle_errors
                .entry(c)
                .or_insert_with(|| attribute::CycleErrors {
                    leaves: Vec::new(),
                    parse_error: false,
                    infallible: false,
                });
            let fields = item_fields(&items[d.source]);

            // The `#[propagate]` parts, which a wrapper may hold next to a member.
            let mut propagated: HashSet<String> = HashSet::new();
            let mut propagated_fields: Vec<&syn::Type> = Vec::new();
            for field in &fields {
                if let Some(propagation) = crate::attribute::propagated(field, &field.ty) {
                    for ty in propagation.tys {
                        propagated.insert(quote!(#ty).to_string());
                    }
                    let ty = &field.ty;
                    if !mentions_any(&quote!(#ty), &members) {
                        propagated_fields.push(ty);
                    }
                }
            }

            // Every non-member `Parse` bound of the member's impls: the type's own impl (last in
            // what its derive produced) first, then its `#[group]` substructs'.
            let mut impls: Vec<&syn::ItemImpl> = d
                .impls
                .iter()
                .filter_map(|&i| match &self.items[i] {
                    Item::Impl(im) => Some(im),
                    _ => None,
                })
                .collect();
            impls.rotate_right(1);
            let bounded = impls
                .into_iter()
                .filter_map(|im| im.generics.where_clause.as_ref())
                .flat_map(|w| &w.predicates)
                .filter_map(|predicate| match predicate {
                    syn::WherePredicate::Type(pt)
                        if pt.bounds.iter().any(|b| {
                            matches!(b, syn::TypeParamBound::Trait(t)
                                if quote!(#{&t.path}).to_string() == parse_bound)
                        }) =>
                    {
                        Some(&pt.bounded_ty)
                    }
                    _ => None,
                });
            for ty in bounded.chain(propagated_fields) {
                let spelling = quote!(#ty).to_string();
                if mentions_any(&quote!(#ty), &members) || !seen.insert((c, spelling.clone())) {
                    continue;
                }
                errors.leaves.push(attribute::ErrorLeaf {
                    ty: ty.clone(),
                    in_wrapper: propagated.contains(&spelling),
                });
            }

            // What the members' fields can fail with besides their leaves.
            for field in &fields {
                let has = |name: &str| field.attrs.iter().any(|a| a.path().is_ident(name));
                if has("default") {
                    continue;
                }
                // `validate_spacing`, and the `GroupShape` holder a `#[group]` field is parsed in.
                if has("joint") || has("alone") || has("group") {
                    errors.parse_error = true;
                }
                match field_error(&field.ty, &members) {
                    FieldError::ParseError => errors.parse_error = true,
                    FieldError::Infallible => errors.infallible = true,
                    FieldError::Leaf | FieldError::Member => {}
                }
            }
        }

        let regenerate: Vec<(usize, std::ops::Range<usize>, &attribute::CycleErrors)> =
            parse_derives()
                .filter_map(|(c, d)| Some((d.source, d.range.clone(), cycle_errors.get(&c)?)))
                .filter(|(_, _, errors)| !errors.leaves.is_empty())
                .collect();
        let mut replaced = Vec::new();
        for (source, range, errors) in regenerate {
            let generated = expand_routed(&items[source], parse, syan, nonce, Some(errors));
            // Same derive, same nonce: the same items in the same places, only the impls differ.
            assert_eq!(generated.len(), range.len());
            replaced.push((range, generated));
        }
        for (range, generated) in replaced {
            self.items.splice(range, generated);
        }
    }
}

/// What a cycle member's field can fail with, as far as the cycle's error type `U` is concerned.
enum FieldError {
    /// Names no member: a leaf, lifted into `U` along the fold.
    Leaf,
    /// A member, or a wrapper whose error is its content's (`Box`, `Vec`, ...) or a union the
    /// cycle's premises cover (`Punctuated`): `U` itself.
    Member,
    /// A wrapper around a member whose error is fixed to `ParseError`: a tuple of two or more, a
    /// group, `Joint`, `Unordered`, or a wrapper syan does not know.
    ParseError,
    /// A wrapper around a member that cannot fail: `Option`, `Result`, `PhantomData`.
    Infallible,
}

/// Classify a field type by the error its parse fails with (see [`FieldError`]), by the last
/// segment of each wrapper's path, outside in. An unknown wrapper counts as `ParseError`, the error
/// every `Parse::Error` converts into.
fn field_error(ty: &syn::Type, members: &HashSet<String>) -> FieldError {
    if !mentions_any(&quote!(#ty), members) {
        return FieldError::Leaf;
    }
    match ty {
        syn::Type::Paren(p) => field_error(&p.elem, members),
        syn::Type::Group(g) => field_error(&g.elem, members),
        syn::Type::Array(a) => field_error(&a.elem, members),
        syn::Type::Tuple(t) if t.elems.len() == 1 => field_error(&t.elems[0], members),
        syn::Type::Path(p) if p.qself.is_none() => {
            let Some(last) = p.path.segments.last() else {
                return FieldError::ParseError;
            };
            let name = last.ident.to_string();
            if members.contains(&name) {
                return FieldError::Member;
            }
            let content = match &last.arguments {
                syn::PathArguments::AngleBracketed(args) => {
                    args.args.iter().find_map(|arg| match arg {
                        syn::GenericArgument::Type(ty) => Some(ty),
                        _ => None,
                    })
                }
                _ => None,
            };
            match name.as_str() {
                // `Error = Content::Error`.
                "Box" | "Vec" | "VecDeque" | "HashSet" | "BTreeSet" | "Attempt" | "WithSpan" => {
                    match content {
                        Some(content) => field_error(content, members),
                        None => FieldError::ParseError,
                    }
                }
                "Option" | "Result" | "PhantomData" => FieldError::Infallible,
                "Punctuated" => FieldError::Member,
                _ => FieldError::ParseError,
            }
        }
        _ => FieldError::ParseError,
    }
}

/// Every field of an enum or struct item, in declaration order.
fn item_fields(item: &Item) -> Vec<&Field> {
    match item {
        Item::Struct(s) => s.fields.iter().collect(),
        Item::Enum(e) => e.variants.iter().flat_map(|v| &v.fields).collect(),
        _ => Vec::new(),
    }
}

/// Does `tokens` name any of `names`, at any depth?
fn mentions_any(tokens: &TokenStream, names: &HashSet<String>) -> bool {
    tokens.clone().into_iter().any(|tt| match tt {
        proc_macro2::TokenTree::Ident(ident) => names.contains(&ident.to_string()),
        proc_macro2::TokenTree::Group(group) => mentions_any(&group.stream(), names),
        _ => false,
    })
}

/// The items that must precede the module's own: one import per routed trait.
///
/// `#[traitdef]` binds a macro under the trait's own name beside the trait itself, so a single `use`
/// brings in both namespaces — the trait for the impls to name, and the macro `coinduction`'s
/// expansion invokes. (That shared name is also why the traits live in `syan::coinduction_traits`
/// rather than beside `pub use syan_macro::Parse`, the derive: two macros cannot share a name.)
fn build_prelude(routed: &[(&'static str, Path)], syan: &Path) -> Vec<Item> {
    let mut prelude = Vec::new();
    // Unconditional, not just for the traits a cycle member derives: every generated impl in the
    // module spells its trait by the bare name now, and `rewrite_trait_imports` has removed whatever
    // the module imported itself.
    for (name, _) in routed {
        let bare = bare_ident(name);
        prelude.push(syn::parse_quote! {
            #[allow(unused_imports)]
            use #syan::coinduction_traits::#bare;
        });
    }
    prelude
}

// ===========================================================================
// PORT STATUS — partly working. `rec_group` passes; `recurse_core` and friends do not.
//
// `decycle` is gone: `coinduction` (crates.io 0.2.0) is the only backend, syan computes its own cycle
// member set (`cycle_members` below), and the module is handed on by emitting `#[coinduction(..)]`
// rather than by calling a library — `coinduction-macro` is a proc-macro crate, so its expander is
// not callable.
//
// Settled:
//
// 1. The traits keep their own module (`syan::coinduction_traits`). `#[traitdef]` binds a macro under
//    the trait's OWN name, the same collision decycle's `alter_macro_name` avoided, so a plain
//    re-export next to `pub use syan_macro::Parse` (the derive) is E0252. The natural homes re-export
//    with a GLOB, which an explicit item shadows: the trait arrives, the macro does not.
// 2. Routed trait paths are BARE. coinduction matches an impl against the names given to
//    `#[coinduction(..)]` and invokes the muncher at the impl's own trait path, so both have to be the
//    single segment the prelude binds. The prelude is therefore unconditional.
// 3. `cycle_members` peels wrappers: the derive writes `Box<Expr<S>>: Parse<A>`, where the edge is the
//    ARGUMENT, not the head.
// 4. A wrapped cyclic bound is carried by a `#[traitdef]` RULE on the trait (see
//    `coinduction_traits.rs`), not by teaching the derive to pre-peel. Two things about the spelling
//    were load-bearing and are worth not rediscovering: the constraint names the trait argument as the
//    matched IMPL spells it (`Parse<__SyanMacro_Atom>`, the derive's own parameter) — the trait's own
//    parameter name does not resolve there, and `Parse<_>` is rejected; and no `#[typedef]` and no
//    macro import are needed for the wrapper itself once the rule is right.
//
// What remains — three blockers, in order of severity. All reproduced; none is a configuration
// mistake on syan's side.
//
// A. **A type macro cannot be a bound subject.** The derive writes `Token![S => ;]: Parse<A>` for
//    every punctuation field, and coinduction's muncher cannot match it: "no rules expected `!` ...
//    while trying to match `:`". Reproduced with a BARE `#[traitdef]` and no rules at all, so it is
//    coinduction's own matcher. `Token!`/`Symbol!` are pervasive in syan grammars, so this alone
//    stops the port.
//
// B. **Every bound subject needs a rule or a `#[typedef]` registration**, or coinduction goes looking
//    for a macro named after it ("cannot find macro `Integer` in this scope"). The derive emits one
//    bound per field, so that set is "every field type in every AST" — syan's own leaves, std types
//    (`PhantomData`, arrays, tuples), and, unboundedly, every leaf type a CONSUMER defines. syan
//    cannot declare rules for the last group. A catch-all `($T:ty) => { }` is not a way out: rules
//    take precedence over participant detection, so it shadows the cycle types and nothing is
//    contracted.
//
// C. **`#[typedef]` needs the impl beside the definition.** Verified both ways: with the impl in
//    another module no macro is generated and the leaf still fails; co-located, it works. syan splits
//    them on purpose — `syan-literal` defines `Integer` in `lib.rs` while its `parse_impl.rs` and
//    `parse_text_impl.rs` implement it per atom family — so this is a restructuring, not an
//    annotation.
//
// What DOES work is worth keeping: `rec_group` passes, so a group-bearing cycle with no `Token!` is
// carried end to end by the wrapper rules above.
// ===========================================================================

/// Emit the module — through decycle when a cycle member derives a routed trait, verbatim otherwise
/// (an `Visiting`-only cycle has no obligation to break).
fn emit(module: ItemMod, prelude: Vec<Item>, ex: Expansion, syan: &Path) -> TokenStream1 {
    if ex.used_traits.is_empty() {
        let (attrs, vis, ident) = (&module.attrs, &module.vis, &module.ident);
        let items = &ex.items;
        return quote!( #(#attrs)* #vis mod #ident { #(#prelude)* #(#items)* } ).into();
    }
    // Hand the module to `coinduction`, which reads the cycle out of the impls' own `where`-bounds:
    // the derive writes `Sibling: ::syan::parse::parse::Parse<A>`, and a trait is matched by its
    // path's LAST segment, so the fully qualified spelling is adopted as-is. Emitting the attribute
    // rather than calling a library is the only option and the simpler one — `coinduction-macro` is a
    // proc-macro crate, so its expander is not callable, and rustc expands what we emit.
    let Expansion {
        items, used_traits, ..
    } = ex;
    // Deterministic order, so the emitted attribute does not churn between builds.
    let mut traits: Vec<Ident> = used_traits.iter().map(|n| bare_ident(n)).collect();
    traits.sort_by_key(|i| i.to_string());
    let (attrs, vis, ident) = (&module.attrs, &module.vis, &module.ident);
    // `coinduction = ..` points the expansion at syan's re-export, so the user's crate does not
    // need `coinduction` as a dependency of its own (the default path is `::coinduction`).
    quote! {
        #(#attrs)*
        #[#syan::__coinduction::coinduction(coinduction = #syan::__coinduction, #(#traits),*)]
        #vis mod #ident {
            #(#prelude)*
            #(#items)*
        }
    }
    .into()
}

/// The ident and attributes of an item `#[recurse]` can expand a derive for — an enum or a struct.
/// Every other item kind is passed through untouched, so `None` is the whole answer for it.
fn adt_parts(item: &Item) -> Option<(&Ident, &[syn::Attribute])> {
    match item {
        Item::Enum(e) => Some((&e.ident, &e.attrs)),
        Item::Struct(s) => Some((&s.ident, &s.attrs)),
        _ => None,
    }
}

/// Drop `Parse`/`Unparse` from the module's own `use` items.
///
/// Inside a `#[recurse]` module those names must bind, in the macro namespace, the **trampoline**
/// decycle's ping-pong invokes — and a name can hold only one macro-namespace binding, so a
/// user-written `use syan::parse::Parse;` (which brings in the *derive* under that name) would be a
/// hard `E0252`. It is also no longer needed: `#[recurse]` expands every structural derive in the
/// module itself, and re-supplies the trait from the collision-free `syan::decycle_traits` re-export.
/// A renamed import (`use …::Parse as P;`) binds a different name and is left alone.
fn rewrite_trait_imports(item: Item, routed: &[(&'static str, Path)]) -> Item {
    let Item::Use(mut u) = item else {
        return item;
    };
    let names: Vec<String> = routed.iter().map(|(name, _)| name.to_string()).collect();
    match prune_use_tree(u.tree.clone(), &names) {
        Some(tree) => {
            u.tree = tree;
            Item::Use(u)
        }
        // Every leaf was one of the routed traits — drop the whole `use`.
        None => Item::Verbatim(TokenStream::new()),
    }
}

/// `prune_use_tree(tree, names)` with every leaf whose **local** name is in `names` removed; `None`
/// when nothing is left.
fn prune_use_tree(tree: syn::UseTree, names: &[String]) -> Option<syn::UseTree> {
    use syn::UseTree;
    match tree {
        UseTree::Path(mut p) => {
            p.tree = Box::new(prune_use_tree(*p.tree, names)?);
            Some(UseTree::Path(p))
        }
        UseTree::Name(n) => (!names.contains(&n.ident.to_string())).then_some(UseTree::Name(n)),
        UseTree::Rename(r) => {
            (!names.contains(&r.rename.to_string())).then_some(UseTree::Rename(r))
        }
        UseTree::Glob(g) => Some(UseTree::Glob(g)),
        UseTree::Group(mut g) => {
            let kept: Punctuated<UseTree, Token![,]> = g
                .items
                .into_iter()
                .filter_map(|t| prune_use_tree(t, names))
                .collect();
            if kept.is_empty() {
                None
            } else {
                g.items = kept;
                Some(UseTree::Group(g))
            }
        }
    }
}

/// A `#[derive(..)]` or `#[macro_derive(..)]` attribute, as its own name plus the traits it lists.
///
/// A malformed list parses as **empty**, which is what both callers want: nothing is "derived" by it,
/// and `strip_structural_derives` drops the attribute rather than re-emitting something unparseable.
fn derive_list(attr: &syn::Attribute) -> Option<(&'static str, Vec<Path>)> {
    let name = ["derive", "macro_derive"]
        .into_iter()
        .find(|n| attr.path().is_ident(n))?;
    let syn::Meta::List(list) = &attr.meta else {
        return None;
    };
    let paths: Punctuated<Path, Token![,]> = list
        .parse_args_with(Punctuated::parse_terminated)
        .unwrap_or_default();
    Some((name, paths.into_iter().collect()))
}

/// Does this derive path name one of `names`? Keyed on the last segment, so `foo::Parse` counts.
fn names_one_of(path: &Path, names: &[&str]) -> bool {
    path.segments
        .last()
        .is_some_and(|s| names.iter().any(|n| s.ident == n))
}

fn derives_any(attrs: &[syn::Attribute], names: &[&str]) -> bool {
    attrs
        .iter()
        .filter_map(derive_list)
        .any(|(_, paths)| paths.iter().any(|p| names_one_of(p, names)))
}

/// Drop the structural derives (and the helper attributes they consume) from an item's attributes.
fn strip_structural_derives(attrs: &[syn::Attribute]) -> Vec<syn::Attribute> {
    attrs
        .iter()
        .filter_map(|attr| match derive_list(attr) {
            Some((name, paths)) => {
                let kept: Vec<Path> = paths
                    .into_iter()
                    .filter(|p| !names_one_of(p, STRUCTURAL_DERIVES))
                    .collect();
                let name = Ident::new(name, Span::call_site());
                (!kept.is_empty()).then(|| syn::parse_quote!( #[#name(#(#kept),*)] ))
            }
            // A helper attribute is consumed by the derive just removed; leaving it behind would be
            // "cannot find attribute".
            None => (!is_structural_helper(attr)).then(|| attr.clone()),
        })
        .collect()
}

/// The helper attributes the structural derives register. Once those derives are gone from the natural
/// type, an unconsumed helper is a hard "cannot find attribute" error — so they are stripped. The
/// visitor markers `#[visiting]`/`#[seq]`/`#[opt]` are NOT in this list: `#[derive(Visiting)]` stays on the
/// natural type and consumes them.
fn is_structural_helper(attr: &syn::Attribute) -> bool {
    ["group", "joint", "alone", "default", "propagate"]
        .iter()
        .any(|n| attr.path().is_ident(n))
}

/// Strip the structural-derive field helper attributes from a field set.
fn strip_field_helper_attrs(fields: &mut Fields) {
    let go = |f: &mut Field| f.attrs.retain(|a| !is_structural_helper(a));
    match fields {
        Fields::Named(n) => n.named.iter_mut().for_each(go),
        Fields::Unnamed(u) => u.unnamed.iter_mut().for_each(go),
        Fields::Unit => {}
    }
}

/// The public **natural** form of a cycle type: the user's item verbatim, minus the structural derives
/// (which `#[recurse]` expands itself, and whose output decycle then contracts) and minus their now
/// unconsumed helper attributes. Everything else — `Visiting`, `Debug`, `Default`, `#[visiting]`, `#[seq]`,
/// docs, generics, `where`-clauses — is preserved exactly, which is what makes the public API a plain
/// recursive type.
fn make_natural_item(item: &Item) -> Item {
    let mut it = item.clone();
    match &mut it {
        Item::Enum(e) => {
            e.attrs = strip_structural_derives(&e.attrs);
            for v in &mut e.variants {
                strip_field_helper_attrs(&mut v.fields);
            }
        }
        Item::Struct(s) => {
            s.attrs = strip_structural_derives(&s.attrs);
            strip_field_helper_attrs(&mut s.fields);
        }
        _ => {}
    }
    it
}

// ===========================================================================================
// Running the structural derives and reshaping their output for decycle
// ===========================================================================================
// Reshaping is what makes the derive output acceptable to `decycle::process_module`.
//
// `#[recurse]` no longer generates a recursion engine. It **expands `#[derive(Parse)]` /
// `#[derive(Unparse)]` / `#[derive(Spanned)]` itself** (the same `attribute::{parse,unparse,spanned}`
// entry points the derives use), then hands the resulting `impl` blocks to `decycle`, which breaks the
// circular trait obligations they carry. Three reshapes are needed between those two steps — each one
// forced by a concrete rule of decycle's ranked engine:
//
// 1. **The impl's own trait path becomes the bare ident** (`Parse<A>`, not
//    `::syan::parse::parse::Parse<A>`). `process_module` only adopts an impl whose trait path is a
//    *single segment* naming a `#[decycle]`-listed trait; a qualified path is deliberately left as an
//    ordinary, non-contracted impl.
// 2. **A cyclic field bound is spelled bare** — `Vec<Box<Stmt<S>>>: <qualified>Parse<A>` becomes
//    `Vec<Box<Stmt<S>>>: Parse<A>`. The target is left wrapped: peeling it down to the rankable head
//    (`Stmt<S>: Parse<A>`) is decycle's job, in `ranked::peel`, since the ranked engine is what needs
//    a head with an impl in this module. All syan decides is *which* bounds are edges, by spelling
//    them bare. Every **non**-cyclic (leaf) bound is left exactly as the derive spelled it
//    — with the FULLY QUALIFIED trait path. That spelling is the signal: decycle treats a
//    crate-rooted or absolute reference as the caller's "this is an ordinary premise, not an edge"
//    opt-out and leaves it alone, while a bare single-segment reference is a cycle edge to contract.
//    So `Integer: ::syan::parse::parse::Parse<A>` and `__SyanMacro_Atom: ::syan::span::Spanned`
//    survive untouched, with no supertrait-alias laundering.
// (There used to be a third rewrite here: every field-parse call's stream argument was wrapped in
// `syan::parse::erase(…)`, because the growth was in the *stream type* — `&mut &mut …`, one layer per
// descent level — a monomorphization cycle rather than a trait cycle. `Parse`'s required method now
// takes `&mut S` and recursive calls reborrow, so the stream type no longer grows and the rewrite is
// gone.)
//
// Bodies are otherwise emitted **verbatim**, still calling the **fully-qualified** trait. That is NOT
// redundancy — the module does import the trait, so a bare `Parse` would resolve to the same item.
// The qualification is a *signal to decycle*: its `TraitReplacer` rewrites every single-segment trait
// path in an adopted impl — header, where-clause **and body call sites** — to the ranked twin. Spelling
// a body call bare therefore turns `<Integer as Parse<A>>::parse(..)` into
// `<Integer as ParseRanked<Rank, A>>::parse(..)`, and a leaf like `Integer`/`PhantomData<S>` has no rank
// ladder (only cycle members do), so it fails with `E0277: Integer: ParseRanked<..> is not satisfied`.
// decycle documents the convention in `process_module.rs`: a still-qualified trait path is deliberately
// left as an ordinary, non-decycled reference.
//
// Keeping bodies on the public trait is also what makes depth unbounded: a recursive call re-enters
// through the un-ranked *delegating* impl at full height every level, so the ranked ladder only
// discharges the *obligation* and its floor is never on the hot path (hence `recurse_level = 2`).
//
// `Spanned` goes through the same pipeline. Its one peculiarity is that every bound it generates
// carries the `Span = __Syan_Span` associated-type constraint. On a *cyclic* bound the constraint
// survives the peel verbatim (`Stmt<S>: Spanned<Span = __Syan_Span>`) — decycle admits an
// assoc-constrained cyclic bound whose target is a cycle self head, and its rank-lowering keeps the
// constraint. On a *leaf* bound the qualified spelling carries it through untouched, which is what
// keeps the derive's invented `__Syan_Span` parameter constrained (no E0207). Recursion depth is
// unbounded for the same reason as `Parse`/`Unparse`: `span()` re-enters through the delegating impl.

use crate::attribute;

/// An enum or struct item, as the `DeriveInput` a derive entry point takes.
///
/// A round-trip through tokens rather than a field-by-field rebuild: an `Item::Enum`/`Item::Struct`
/// prints exactly the grammar `DeriveInput` parses, so the parse is the conversion — and any other
/// item kind simply fails to parse, which is the `None` this returns anyway.
fn item_to_derive_input(item: &Item) -> Option<DeriveInput> {
    syn::parse2(quote!(#item)).ok()
}

/// The traits `#[recurse]` hands to decycle, in emission order: the **derive name** — which doubles as
/// the bare trait ident decycle re-spells to — paired with the **fully-qualified path** the derive is
/// run with, and which it writes into bodies and leaf bounds.
fn routed_traits(_syan: &Path) -> Vec<(&'static str, Path)> {
    // BARE, single-segment paths, not `#syan::parse::parse::Parse`. `coinduction` adopts an impl by
    // comparing the impl's trait path against the names given to `#[coinduction(..)]`, and the macro
    // its expansion invokes has to be reachable at that same path. The module prelude binds both
    // namespaces of each trait under its plain name (`use ::syan::coinduction_traits::Parse;`), so the
    // bare spelling is the one that resolves for both.
    vec![
        ("Parse", syn::parse_quote!(Parse)),
        ("Unparse", syn::parse_quote!(Unparse)),
        ("Spanned", syn::parse_quote!(Spanned)),
    ]
}

/// The bare trait ident, i.e. the derive name as an `Ident`.
fn bare_ident(name: &str) -> Ident {
    Ident::new(name, Span::call_site())
}

/// Run one structural derive over `item`, **unreshaped**.
///
/// The output is a `#[group]` substruct's definition (if any), that substruct's own impl, and the
/// type's impl. Reshaping is a separate pass ([`contract_generated`]) because a substruct is itself a
/// cycle participant — `Expr` reaches its recursive children *through* `Group<Substruct>` — so the set
/// of types a bound has to be peeled to is only known once every member has been expanded.
fn expand_routed(
    item: &Item,
    tr: &(&'static str, Path),
    syan: &Path,
    nonce: u64,
    cycle: Option<&attribute::CycleErrors>,
) -> Vec<Item> {
    let Some(input) = item_to_derive_input(item) else {
        return Vec::new();
    };
    let (name, qualified) = tr;
    let generated = match *name {
        "Parse" => attribute::parse(
            &input.ident,
            &input.generics,
            &input.data,
            nonce,
            syan,
            qualified,
            cycle,
        ),
        "Unparse" => attribute::unparse(
            &input.ident,
            &input.generics,
            &input.data,
            nonce,
            syan,
            qualified,
        ),
        // `Spanned` generates no substruct, so the salted nonce is unused; the entry point takes the
        // whole `DeriveInput` because it reads `#[syan]` off the item itself.
        "Spanned" => attribute::spanned(&input, qualified.clone()),
        other => abort!(&input.ident, "#[recurse]: unroutable trait `{}`", other),
    };
    let file: syn::File = match syn::parse2(generated.clone()) {
        Ok(f) => f,
        Err(e) => abort!(
            &input.ident,
            "#[recurse]: could not re-parse the generated `{}` impl: {}",
            name,
            e
        ),
    };
    file.items
}

/// The idents of the `#[group]` substruct definitions a derive emitted.
fn substruct_idents(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .filter_map(|it| match it {
            Item::Struct(s) => Some(s.ident.to_string()),
            _ => None,
        })
        .collect()
}

// ===========================================================================
// Cycle analysis.
//
// This is the whole of it. The backend reads the cycle out of the impls' `where`-bounds itself, so
// nothing here is handed on — syan needs the member *set* only, to decide which derives to route and
// which substructs to carry along.
//
// The graph is over generated impls, not over field types: a node is a type with an impl of a routed
// trait, and an edge `A -> B` is a `where B: Trait` predicate on `A`'s impl naming a routed trait. A
// type is a member iff it can reach itself, which covers a self-recursive type (`Expr` holding
// `Box<Expr>`, a self-loop) as well as a mutual cycle.
// ===========================================================================

/// The head identifier of a type: `Expr` for `Expr<S>`, `crate::a::Expr`, `&mut Expr<S>`. `None` for
/// anything with no single head (a tuple, a slice, `impl Trait`).
fn head_ident(ty: &Type) -> Option<&Ident> {
    match ty {
        Type::Path(syn::TypePath { path, .. }) => Some(&path.segments.last()?.ident),
        Type::Reference(r) => head_ident(&r.elem),
        Type::Paren(p) => head_ident(&p.elem),
        Type::Group(g) => head_ident(&g.elem),
        _ => None,
    }
}

/// Whether `im` implements one of the `routed` traits, matched by the trait path's LAST segment — so
/// the derive's fully qualified `::syan::parse::parse::Parse` counts as `Parse`.
fn impls_routed(im: &syn::ItemImpl, routed: &HashSet<Ident>) -> bool {
    im.trait_
        .as_ref()
        .and_then(|(_, path, _)| path.segments.last())
        .is_some_and(|seg| routed.contains(&seg.ident))
}

/// The types `im`'s `where`-clause requires a routed trait of, as head idents.
///
/// A bound on one of the impl's own type parameters is skipped: `impl<Stmt> Tr for Expr where Stmt:
/// Tr` constrains the parameter, not a same-named type it happens to shadow.
fn required_by(im: &syn::ItemImpl, routed: &HashSet<Ident>) -> Vec<Ident> {
    let own: HashSet<&Ident> = im
        .generics
        .params
        .iter()
        .filter_map(|p| match p {
            syn::GenericParam::Type(t) => Some(&t.ident),
            _ => None,
        })
        .collect();
    let Some(wc) = im.generics.where_clause.as_ref() else {
        return Vec::new();
    };
    wc.predicates
        .iter()
        .filter_map(|pred| {
            let syn::WherePredicate::Type(pt) = pred else {
                return None;
            };
            let names_routed = pt.bounds.iter().any(|b| match b {
                syn::TypeParamBound::Trait(tb) => tb
                    .path
                    .segments
                    .last()
                    .is_some_and(|s| routed.contains(&s.ident)),
                _ => false,
            });
            if !names_routed {
                return None;
            }
            Some(reachable_idents(&pt.bounded_ty, &own))
        })
        .flatten()
        .collect()
}

/// Every identifier a bound's subject mentions, wrappers peeled: `Box<Expr<S>>` yields `Box`, `Expr`
/// and `S`. The caller keeps only the ones that are participants, so naming too much here is
/// harmless — and naming too little is not: the derive writes `Box<Expr<S>>: Parse<A>`, where the
/// cycle edge is the *argument*, not the head.
fn reachable_idents(ty: &Type, own: &HashSet<&Ident>) -> Vec<Ident> {
    let mut out = Vec::new();
    collect_idents(ty, own, &mut out);
    out
}

fn collect_idents(ty: &Type, own: &HashSet<&Ident>, out: &mut Vec<Ident>) {
    match ty {
        Type::Path(tp) => {
            for seg in &tp.path.segments {
                if !own.contains(&seg.ident) {
                    out.push(seg.ident.clone());
                }
                if let syn::PathArguments::AngleBracketed(ab) = &seg.arguments {
                    for arg in &ab.args {
                        if let syn::GenericArgument::Type(t) = arg {
                            collect_idents(t, own, out);
                        }
                    }
                }
            }
        }
        Type::Reference(r) => collect_idents(&r.elem, own, out),
        Type::Paren(p) => collect_idents(&p.elem, own, out),
        Type::Group(g) => collect_idents(&g.elem, own, out),
        Type::Slice(sl) => collect_idents(&sl.elem, own, out),
        Type::Array(a) => collect_idents(&a.elem, own, out),
        Type::Tuple(t) => t.elems.iter().for_each(|e| collect_idents(e, own, out)),
        _ => {}
    }
}

/// The obligation graph over the types in `items`: an edge `A -> B` for every routed-trait bound on
/// `A`'s impl that names `B`, both being types with a routed impl here.
fn obligation_edges(items: &[Item], routed: &HashSet<Ident>) -> HashMap<Ident, HashSet<Ident>> {
    // Only a type with a routed impl here can be an endpoint; a bound naming anything else is an
    // ordinary premise, not a cycle edge.
    let participants: HashSet<Ident> = items
        .iter()
        .filter_map(|it| match it {
            Item::Impl(im) if impls_routed(im, routed) => head_ident(&im.self_ty).cloned(),
            _ => None,
        })
        .collect();

    let mut edges: HashMap<Ident, HashSet<Ident>> = participants
        .iter()
        .map(|p| (p.clone(), HashSet::new()))
        .collect();
    for it in items {
        let Item::Impl(im) = it else { continue };
        if !impls_routed(im, routed) {
            continue;
        }
        let Some(from) = head_ident(&im.self_ty) else {
            continue;
        };
        if !participants.contains(from) {
            continue;
        }
        for to in required_by(im, routed) {
            if participants.contains(&to) {
                edges.entry(from.clone()).or_default().insert(to);
            }
        }
    }
    edges
}

/// Whether `to` can be reached from `from` along at least one edge.
fn reaches(edges: &HashMap<Ident, HashSet<Ident>>, from: &Ident, to: &Ident) -> bool {
    let mut seen: HashSet<&Ident> = HashSet::new();
    let mut stack: Vec<&Ident> = edges.get(from).into_iter().flatten().collect();
    while let Some(n) = stack.pop() {
        if n == to {
            return true;
        }
        if seen.insert(n) {
            stack.extend(edges.get(n).into_iter().flatten());
        }
    }
    false
}

/// The types in `items` that sit on a cycle of routed-trait obligations.
fn cycle_members(items: &[Item], routed: &HashSet<Ident>) -> HashSet<Ident> {
    let edges = obligation_edges(items, routed);
    edges
        .keys()
        .filter(|start| reaches(&edges, start, start))
        .cloned()
        .collect()
}

/// Which strongly connected component each of the `members` is in, by name: two members share one
/// when each reaches the other. The numbering follows the members' names, so it is the same on
/// every run.
fn cycle_components(
    items: &[Item],
    routed: &HashSet<Ident>,
    members: &HashSet<Ident>,
) -> HashMap<String, usize> {
    let edges = obligation_edges(items, routed);
    let mut sorted: Vec<&Ident> = members.iter().collect();
    sorted.sort_by_key(|m| m.to_string());
    let mut out: HashMap<String, usize> = HashMap::new();
    let mut count = 0;
    for (i, member) in sorted.iter().enumerate() {
        if out.contains_key(&member.to_string()) {
            continue;
        }
        out.insert(member.to_string(), count);
        for other in &sorted[i + 1..] {
            if reaches(&edges, member, other) && reaches(&edges, other, member) {
                out.insert(other.to_string(), count);
            }
        }
        count += 1;
    }
    out
}
