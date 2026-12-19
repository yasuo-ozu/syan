//! Compile-fail tests: macro misuse that must be rejected, and known limitations pinned so a fix
//! has a regression target.
//!
//! Each case is a `#[subcrate(should_error = "…", …)]` module. Its body is compiled as a crate of
//! its own when the test runs, and the test passes only if `rustc` fails *and* every check holds:
//!
//! * `should_error = "…"`: some error contains this text (whitespace is collapsed first);
//! * `should_not_error = "…"`: no error contains it;
//! * `should_spanned = "…"`: some diagnostic underlines exactly this code (whitespace ignored);
//! * `error_count = N`: exactly `N` errors, not counting the "aborting due to …" line.
//!
//! The text is matched against the whole rendered error, notes and quoted source lines included,
//! so quote words that only the message has.
//!
//! A case links only the crates it names, as `::syan`, `::syan_literal` or `::visiting`, and each
//! has to be a (dev-)dependency of this package.
//!
//! The checks quote what syan's own macros say, which does not change with the toolchain. Where a
//! case is about an error `rustc` itself raises, they quote the error code and the stable core of
//! its wording, not the whole snapshot, so the suite runs on any recent toolchain.
//!
//! ── Also found, but not encoded as a case here (and why) ───────────────────────────────────────
//! * define_visit!(): listing the same type twice (`define_visit!(T, T)`) emits ~18 duplicate-definition
//!   errors (E0428/E0201/E0119/E0592) — the visited list is never deduped. Real; not pinned.
//! * #[group(self.x)]: a content field naming a non-existent / non-adjacent container is greedily
//!   pulled into the wrong substruct and the abort leaks the internal `__SyanSubstructOf_*_<nonce>`
//!   name (+ a secondary E0412). Real; the random nonce is in the message.
//! * #[derive(Visiting)] on a raw-ident type name (`struct r#Type`): panics building the metadata-macro
//!   name (`"__r#_type_ast_<nonce>" is not a valid identifier`). Real; nonce in the message.
//! * #[recurse]: cross-edge generic args are threaded positionally, so two cycle types that share
//!   the root's params but declare them in a different order (`Expr<S,T>` ↔ `Stmt<T,S>`) miscompile
//!   (E0308 in generated code). Real but exotic.
//! * #[recurse]: the "first type parameter is used as the span type" warning is stale after the
//!   heterogeneous-generics refactor (all params are threaded uniformly); nightly-only, so it can't
//!   be asserted on stable.
//! * #[joint]/#[alone] abort message has a typo ("alonw") and prints an empty field name for tuple
//!   fields — cosmetic.
//! * #[derive(Visiting)]: its remaining lint, "`#[visiting]` entry `X` matches no field", is invisible to
//!   every stable user. It goes through `proc_macro_error::emit_warning!`, and proc-macro-error's
//!   own docs say "Warnings are emitted only on nightly, they are ignored on stable". Verified with
//!   a deliberately bogus `#[visiting(crate::Nonexistent)]` control (silent). Not assertable on
//!   stable for the same reason it is invisible, so it is untested.
//! * #[derive(Visiting)]: the "follows nothing" lint and its `peel_head` helper have been REMOVED. The
//!   suspicion recorded here — that `peel_head` called `peel(ty, &HashSet::new())` with an EMPTY
//!   `user_types` while `peel` builds a head only under `user_types.contains(..)` — was confirmed:
//!   `Head::Path` has exactly one construction site, inside that check, and the fallthrough recurses
//!   with the same empty set, so `peel_head` returned `None` for every type. The lint was dead on
//!   nightly too, independently of the emit layer. It could not be repaired in this codebase's
//!   idiom either: it ran only when `#[visiting]` was absent, so it had no known-types set, and any
//!   head-finder for it needs the container denylist `peel` deliberately rejects.
//! * #[derive(Visiting)]: nothing checks that a DECLARED `#[visiting]` entry is actually reached by the
//!   generated traversal. That, not the removed lint, is what would have caught
//!   `macro_audit_runtime_test.rs`'s `visitor_map_value`: `Node` was declared, was found by the
//!   coarse `collect_type_idents` check, and was still dropped by `peel`.

use subcrate::subcrate;

// ── attribute derives (Parse / Unparse / Spanned) ──────────────────────────────────────────────

/// AUDIT (compile error): `#[derive(Unparse)]` on a zero-variant enum emits `match self {}`, which
/// rustc rejects with E0004 (non-exhaustive — `&NoVariants` is a reference, always inhabited). The
/// Parse path folds over zero variants and returns Err, and Spanned aborts cleanly ("no field
/// exists"); only Unparse mis-compiles. Fix: special-case zero variants (e.g. `match *self {}` on
/// the uninhabited place, or an `Ok(())`/`unreachable!()` body), or abort like Spanned does.
#[subcrate(
    ::syan,
    should_error = "E0004",
    should_error = "type `&NoVariants` is non-empty",
    should_spanned = "Unparse",
    error_count = 1
)]
mod audit_unparse_empty_enum {
    use syan::parse::Unparse;

    #[derive(Unparse)]
    pub enum NoVariants {}
}

/// AUDIT (hygiene): the Parse derive's internal parse-stream local `__syan_stream` is built with
/// `parse_quote!(__syan_stream)` (call-site span), not `Span::mixed_site()`, so it shares the
/// user's hygiene context. A field literally named `__syan_stream` shadows it: the generated
/// `let __syan_stream = <Ty>::parse(&mut __syan_stream)?` rebinds the stream to the parsed value,
/// so the next field works on that value instead (E0614 today). Unlike the visitor path (which
/// fresh-names its helpers), these derive locals make no hygiene effort.
#[subcrate(
    ::syan,
    ::syan_literal,
    should_error = "E0614",
    should_error = "cannot be dereferenced",
    should_spanned = "Parse",
    error_count = 1
)]
mod audit_attribute_hygiene_local {
    use syan::parse::{Parse, Unparse};
    use syan_literal::Integer;

    #[derive(Parse, Unparse)]
    pub struct Collide {
        __syan_stream: Integer,
        b: Integer,
    }
}

// ── symbol! ────────────────────────────────────────────────────────────────────────────────────

/// AUDIT #2 (now a CLEAN error): `symbol!` used to *panic* (a raw proc-macro panic) on any
/// character it has no mapping for — a non-ASCII XID identifier (`Symbol![café]`) or a char literal
/// with a control char (`Symbol!['\n']`). `char_to_type_path` now returns `Option` and `symbol()`
/// emits a clean spanned `abort!(token.span, "symbol! does not support the character …")`. It is
/// still (correctly) a compile error — an unsupported character should be rejected — just no longer
/// a panic.
///
/// There is no `error_count`: from rustc 1.101 the abort is followed by rustc's own "expected type"
/// error, since the macro then expands to nothing where a type should be.
#[subcrate(
    ::syan,
    should_error = "symbol! does not support the character 'é' (U+00E9)",
    should_spanned = "café",
    should_not_error = "proc macro panicked"
)]
mod audit_symbol_unsupported_char {
    use syan::symbol::Symbol;

    pub fn build() {
        let _ = <Symbol![café]>::default();
    }
}

// ── #[derive(Visiting)] / define_visit!() ──────────────────────────────────────────────────────

/// A `#[visiting(path<GenericArgs>)]` entry is rejected at the derive with a clear, actionable
/// message: a subast path names a type by path ONLY (it is used verbatim as a metadata-macro fetch
/// target, `path! { .. }`, and a drill scrutinee, where `<..>` is illegal). Previously the generic
/// args were accepted silently and surfaced far away as a cryptic "expected one of `!` or `::`,
/// found `<`".
#[subcrate(
    ::syan,
    ::visiting,
    should_error = "`visiting(..)` path `crate::Cast<()>` carries generic arguments",
    should_error = "Drop the arguments — write `crate::Cast`.",
    should_spanned = "crate::Cast<()>",
    error_count = 1
)]
mod audit_subast_generic_args {
    use core::marker::PhantomData;
    use syan::visit::Visiting;

    #[derive(Debug, Visiting)]
    pub enum Type<S> {
        Unit(PhantomData<S>),
    }

    #[derive(Debug, Visiting)]
    #[visiting(crate::Type)]
    pub struct Cast<S>(pub Type<S>);

    #[derive(Debug, Visiting)]
    #[visiting(crate::Cast<()>)] // generic args — rejected at the derive
    pub enum Expr<S> {
        Cast(Cast<S>),
        Lit(PhantomData<S>),
    }
}

/// A `#[visiting(..)]` path must be fully qualified — rooted at `crate`, an external crate, or a
/// leading `::` — whatever it names.
///
/// The path has two jobs. As a *match key* only its last segment is compared, so the root is
/// irrelevant there. As a *fetch target*, for a type `define_visit!(..)` does not list, it is
/// invoked as a macro to pull that type's definition — in the visitor's scope, where a bare or
/// `self::`/`super::`-relative path means something else.
///
/// The rule is unconditional rather than applied only to the entries that are fetched: which ones
/// those are depends on the `define_visit!(..)` list, so a conditional rule would accept an
/// attribute today and reject it when someone stops listing that type, and would report at the
/// `define_visit!` invocation instead of at the attribute.
#[subcrate(
    ::syan,
    ::visiting,
    should_error = "`visiting(..)` path `Stmt` is not fully qualified",
    should_error = "Use a `crate`-rooted path (`crate::path::to::Stmt`)",
    should_spanned = "Stmt",
    error_count = 1
)]
mod subast_non_full_path {
    use core::marker::PhantomData;
    use syan::visit::Visiting;

    #[derive(Visiting)]
    pub enum Stmt<S> {
        Nop(PhantomData<S>),
    }

    #[derive(Visiting)]
    #[visiting(Stmt)] // not fully qualified — should be `crate::Stmt`
    pub struct Expr<S> {
        pub stmt: Stmt<S>,
    }
}

/// A union is refused by `#[derive(Visiting)]` itself, at the union's name. It used to be accepted
/// and then silently dropped by `define_visit!()` (no `visit_*` method, no diagnostic), or, when it
/// was the only listed type, reported as a misleading "no AST definitions resolved for the
/// visitor". The second error is the follow-on: the failed derive leaves no metadata macro for
/// `define_visit!(crate::U)` to fetch.
#[subcrate(
    ::syan,
    ::visiting,
    should_error = "`#[derive(Visiting)]` works on a struct or an enum; a union has no walkable fields",
    should_error = "E0433",
    should_spanned = "U",
    error_count = 2
)]
mod audit_visitor_union {
    #[derive(Clone, Copy, syan::visit::Visiting)]
    pub union U {
        pub a: u32,
        pub b: f32,
    }

    pub mod visit {
        syan::visit::define_visit!(crate::U);
    }
}

/// AUDIT (diagnostic): `define_visit!()` over a MULTI-ROOT `#[recurse]` cycle that lists only ONE
/// root and omits a co-root must abort cleanly, rather than with a cryptic wall of unsatisfied
/// bounds from the generated code. The omitted co-root `B` cannot be drilled inline, since it lies
/// on a cycle of unlisted types; the guard says to list one of them.
#[subcrate(
    ::syan,
    ::visiting,
    should_error = "`#[visiting]` cycle through unlisted intermediate `B`: it cannot be drilled inline",
    should_error = "List one of the cycle's types in `define_visit!(..)` so a method call breaks the recursion",
    should_spanned = "B",
    should_spanned = "syan::visit::define_visit!(crate::ast::A)",
    error_count = 1
)]
mod visitor_recurse_unlisted_coroot {
    use syan::parse::recurse;

    #[recurse]
    pub mod ast {
        use core::marker::PhantomData;
        use syan::visit::Visiting;

        #[derive(Visiting)]
        #[visiting(crate::ast::B)]
        pub enum A<S> {
            SelfA(Box<A<S>>), // back-edge to root A
            ToB(Box<B<S>>),   // edge to root B
            Lit(PhantomData<S>),
        }

        #[derive(Visiting)]
        #[visiting(crate::ast::A)]
        pub enum B<S> {
            ToA(Box<A<S>>),   // edge to root A
            SelfB(Box<B<S>>), // back-edge to root B
            Lit(PhantomData<S>),
        }
    }

    pub mod v {
        syan::visit::define_visit!(crate::ast::A); // omits co-root B
    }
}

// ── #[recurse] ─────────────────────────────────────────────────────────────────────────────────
//
// `problem3` began as a SCOPING rule of `#[recurse]`'s cycle detection. (`problem1`/`problem5` were
// retired with the finite-size guard — once that abort was gone they asserted nothing but rustc's
// own output for an infinite-size type, whose diagnostic ordering is not deterministic; they failed
// intermittently on identical runs.)
//
// `problem7_multiseg_path` was retired too, and the shape it covered is now a KNOWN GAP rather than
// a supported rejection. It asserted that a cycle edge written through a re-export (`inner::Expr`,
// where `inner` is `pub use super::Expr`) was not seen as a reference to `Expr`, because syan keyed
// a reference on a path's FIRST segment — so no cycle was detected and rustc rejected the by-value
// type on its own. Reading the cycle from the derive's where-bounds keys on the head type instead
// (the LAST segment), so such an edge is now *detected* — but decycle cannot rank it: a ranked
// bound needs a bare module-local head, and `inner::Expr` is not one (`E0107` + an unsatisfied
// `shadowing_module::…` bound). The resulting error set is order-dependent (seen: two distinct
// outputs over three clean runs). Spell a cycle edge with a direct path.
//
// Four engine-era `recurse_*` cases were retired when the depth engine was replaced by `decycle`.
// They asserted diagnostics about the *recursion root* and the depth parameter `__Rec` — a natural
// recursive type has neither, so the macro no longer rejects those shapes. The multi-root /
// rootless-sub-cycle shapes are now simply supported (see `recurse_core.rs`'s
// `no_root::rootless_subcycle_is_supported`); a non-identity back-edge (`Box<Expr<Vec<S>>>`) is no
// longer a macro-time error and instead fails, if it is ever instantiated, as an ordinary rustc
// recursion-limit error.

/// A `pub(crate)` self-recursive type. Visibility no longer affects cycle detection: the cycle is
/// read out of the derive's own where-bounds (`analysis::analyze_items`), and the derive emits those
/// for any visibility. So this IS a cycle now — but a by-value one, so it is still rejected, by
/// rustc's own `E0072` (decycle's `check_by_value_type_cycle` was removed upstream: rustc's message
/// names every type in the cycle and suggests the indirection, which no pre-check improved on).
///
/// (Before, syan walked field types and only followed `pub` items, which made this shape invisible
/// to `#[recurse]` and left rustc to reject it alone.)
///
/// Only the `E0072` is checked. The errors around it are rustc's and vary by release: 1.90 adds an
/// `E0282` and an `E0391` cycle, 1.99 reports just "type parameter `S` is only used recursively".
#[subcrate(
    ::syan,
    ::syan_literal,
    should_error = "E0072",
    should_error = "recursive type `m::Expr` has infinite size",
    should_spanned = "pub(crate) enum Expr<S>"
)]
mod problem3_pub_crate {
    use syan::parse::recurse;

    #[recurse]
    mod m {
        use syan::parse::{Parse, Unparse};
        use syan_literal::Integer;

        #[derive(Parse, Unparse)]
        pub(crate) enum Expr<S> {
            Lit(Integer),
            Nested(Expr<S>),
        }
    }
}

/// The only argument `#[recurse]` accepts is `structural` (choosing decycle's unroll engine over
/// the default ranked one). The former `limit = N` was removed — depth is not a compile-time
/// parameter any more. Anything else is a clean compile error naming what IS allowed, not a
/// proc-macro panic.
#[subcrate(
    ::syan,
    ::visiting,
    should_error = "`#[recurse]` takes no arguments, or the single argument `structural` (the `limit = N` argument was removed)",
    should_spanned = "limit",
    error_count = 1
)]
mod recurse_takes_no_args {
    use syan::parse::recurse;

    #[recurse(limit = 0)]
    mod m {
        use core::marker::PhantomData;
        use syan::visit::Visiting;

        #[derive(Visiting)]
        #[visiting()]
        pub enum Expr<S> {
            Nested(Box<Expr<S>>),
            Lit(PhantomData<S>),
        }
    }
}

/// A cycle edge that WRAPS one of the referring type's own parameters (`Expr<S>` -> `Expr<Vec<S>>`)
/// is non-regular recursion: the argument grows at every level, so the instantiation family
/// `Expr<S>, Expr<Vec<S>>, Expr<Vec<Vec<S>>>, ...` is infinite and its impls cannot be generated.
///
/// syan does NOT pre-check this (the front-end guard was removed); the rejection comes from
/// decycle's `REACHABLE_OBLIGATIONS_CAP`. The message names decycle's own nesting alias, which is
/// DETERMINISTIC (`__DecycleNat_<T>_<mod>`) rather than the random per-expansion nonce syan used to
/// generate.
///
/// Only `Parse` is derived, deliberately: the abort names the trait whose obligation walk hit the
/// cap, and with two routed traits present WHICH one gets there first varies run to run (decycle
/// iterates a `HashMap` of traits).
///
/// Passing parameters through unchanged (`Box<Expr<S>>`) and substituting a parameter-FREE concrete
/// type (`Box<Stmt<S, u8>>`, see recurse_generics.rs) both remain supported.
#[subcrate(
    ::syan,
    should_error = "decycle: the cyclic where-bounds reachable from this impl never close",
    should_error = "currently proving `__DecycleNat_Expr_ast < Vec < Vec",
    should_error = "a non-regular bound",
    should_spanned = "Expr<S>",
    error_count = 1
)]
mod recurse_nonregular_arg {
    use syan::parse::recurse;

    #[recurse]
    mod ast {
        use core::marker::PhantomData;
        use syan::parse::Parse;

        #[derive(Parse)]
        pub enum Expr<S> {
            Nest(Box<Expr<S>>),      // identity — fine
            Wrap(Box<Expr<Vec<S>>>), // grows `S` every level — REJECTED
            Lit(PhantomData<S>),
        }
    }
}

// ── #[propagate] ───────────────────────────────────────────────────────────────────────────────
//
// `#[propagate]` only means something inside `#[recurse]`, and each malformed position is a clean
// error at the attribute rather than a bound rustc reports somewhere inside the generated impl.

/// `#[propagate]` splits the bound `#[recurse]` hands to decycle, so it only means something inside
/// a `#[recurse]` module. On an ordinary derive it is a clean error at the attribute — reported once
/// per derive, with the derive otherwise expanded as if the attribute were absent, so nothing
/// follows it.
#[subcrate(
    ::syan,
    ::syan_literal,
    should_error = "`#[propagate]` only applies inside a `#[recurse]` module: it splits the bound `#[recurse]` hands to decycle, and an ordinary derive has none to split",
    should_error = "Move this type into the `#[recurse]` module, or remove the attribute",
    should_spanned = "#[propagate]",
    error_count = 1
)]
mod recurse_propagate_outside {
    use syan::parse::Parse;
    use syan_literal::Integer;

    #[derive(Parse)]
    pub struct List {
        #[propagate]
        pub items: Vec<Integer>,
    }
}

/// A `#[propagate]` position counts the field type's type arguments as written, from 0. One past
/// the end is a clean error at the position, naming how many there are.
#[subcrate(
    ::syan,
    ::syan_literal,
    should_error = "`#[propagate]` position 2 is out of range",
    should_error = "`Punctuated<Item<S>, WithSpan<chars::Comma, S>>` has 2 type arguments (positions count from 0)",
    should_spanned = "2",
    error_count = 1
)]
mod recurse_propagate_out_of_range {
    #[syan::parse::recurse]
    mod tree {
        use syan::nested::punctuated::Punctuated;
        use syan::span::WithSpan;
        use syan::symbol::chars;
        use syan_literal::Integer;

        #[derive(syan::parse::Parse)]
        pub struct List<S> {
            #[propagate(0, 2)]
            pub items: Punctuated<Item<S>, WithSpan<chars::Comma, S>>,
        }

        #[derive(syan::parse::Parse)]
        pub enum Item<S> {
            Num(Integer),
            List(Box<List<S>>),
        }
    }
}

/// `#[propagate]` alone means position 0, and a field type with no type arguments has no position
/// 0. The error names the type and points at listing the types to bound instead.
#[subcrate(
    ::syan,
    ::syan_literal,
    should_error = "`#[propagate]` cannot select position 0: `Integer` has no type arguments",
    should_error = "List the types to bound instead, e.g. `#[propagate(Item<S>)]`",
    should_spanned = "#[propagate]",
    error_count = 1
)]
mod recurse_propagate_no_type_args {
    #[syan::parse::recurse]
    mod tree {
        use syan::span::WithSpan;
        use syan_literal::Integer;

        #[derive(syan::parse::Parse)]
        pub struct List<S> {
            #[propagate]
            pub head: Integer,
            pub items: Vec<Item<S>>,
        }

        #[derive(syan::parse::Parse)]
        pub enum Item<S> {
            Num(WithSpan<Integer, S>),
            List(Box<List<S>>),
        }
    }
}

/// Positions index a path type's type arguments or a tuple's elements. Any other field type — here
/// an array — has no positions, and the error says so at the attribute.
#[subcrate(
    ::syan,
    ::syan_literal,
    should_error = "`#[propagate]` cannot select position 0: `[Integer; 2]` is not a path type or a tuple",
    should_error = "List the types to bound instead, e.g. `#[propagate(Item<S>)]`",
    should_spanned = "0",
    error_count = 1
)]
mod recurse_propagate_non_path {
    #[syan::parse::recurse]
    mod tree {
        use syan::span::WithSpan;
        use syan_literal::Integer;

        #[derive(syan::parse::Parse)]
        pub struct List<S> {
            #[propagate(0)]
            pub pair: [Integer; 2],
            pub items: Vec<Item<S>>,
        }

        #[derive(syan::parse::Parse)]
        pub enum Item<S> {
            Num(WithSpan<Integer, S>),
            List(Box<List<S>>),
        }
    }
}

/// `group` says the field is a group, once; a second `group` in the same list is an error at that
/// item.
/// (The span check cannot tell the two `group`s apart; the error is at the second.)
#[subcrate(
    ::syan,
    ::syan_literal,
    should_error = "`group` appears twice in this `#[propagate(..)]`",
    should_spanned = "group",
    error_count = 1
)]
mod recurse_propagate_group_twice {
    #[syan::parse::recurse]
    mod tree {
        use syan::nested::group::GroupParen;
        use syan::span::WithSpan;
        use syan_literal::Integer;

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
}

/// `group` pins the group's slot to the field type's first type argument, its content. A field type
/// with no type argument has no content, so it is not a group; the error says what is expected.
#[subcrate(
    ::syan,
    ::syan_literal,
    should_error = "`#[propagate(group)]` needs a field type whose first type argument is the group's content",
    should_error = "like `Group<T, O, C>` or `GroupParen<T, S>`; `Integer` has none",
    should_spanned = "group",
    error_count = 1
)]
mod recurse_propagate_group_no_content {
    #[syan::parse::recurse]
    mod tree {
        use syan::span::WithSpan;
        use syan_literal::Integer;

        #[derive(syan::parse::Parse)]
        pub struct List<S> {
            #[propagate(group)]
            pub head: Integer,
            pub items: Vec<Item<S>>,
        }

        #[derive(syan::parse::Parse)]
        pub enum Item<S> {
            Num(WithSpan<Integer, S>),
            List(Box<List<S>>),
        }
    }
}

/// KNOWN LIMITATION (structural engine): a `#[propagate(group)]` field whose content names a cycle
/// member fails to expand under `#[recurse(structural)]` when the span parameter is bounded inline
/// only. The field's empty group, `<GroupAngle<Vec<Item<S>>, S> as Grouped>::With<()>`, is bounded
/// on `GroupedParse`, so its bounds name `Item<S>`. decycle's structural engine copies the
/// where-clause bounds onto a helper trait of its own, with that trait's parameters bare, and drops
/// the inline bounds. There `Item<S>` needs `S: Span`, and nothing says so.
///
/// Not affected: the ranked engine, a `#[group(..)]` holder (whose bounds name `GroupAngle<(), S>`
/// only), and a group whose content is a leaf. `GroupBracket` fails the same way. Writing the bound
/// in a where-clause instead works round it (`group_angle.rs`).
#[subcrate(
    ::syan,
    ::syan_literal,
    should_error = "E0277",
    should_error = "the trait bound `S: syan::span::Span` is not satisfied",
    should_error = "required by a bound in `m::Item`"
)]
mod recurse_structural_propagate_group_inline_bound {
    #[syan::parse::recurse(structural)]
    mod m {
        use syan::nested::group::GroupAngle;
        use syan::parse::Parse;
        use syan::span::WithSpan;
        use syan_literal::Integer;

        #[derive(Parse)]
        pub struct List<S: syan::span::Span> {
            #[propagate(group)]
            pub items: GroupAngle<Vec<Item<S>>, S>,
        }

        #[derive(Parse)]
        pub enum Item<S: syan::span::Span> {
            Num(WithSpan<Integer, S>),
            List(List<S>),
        }
    }
}
