//! `#[propagate(..)]`: which types a field's per-field trait bound is written on.
//!
//! The structural derives bound every field by its own type, `FieldTy: Tr<Atom>`. Inside a
//! `#[recurse]` module that bound goes to decycle, whose peel rewrites `Wrapper<Member, X>: Tr` to
//! `Member: Tr` and drops `X: Tr` — so a wrapper with a second, non-recursive parameter loses that
//! parameter's bound and its own impl no longer applies. `#[propagate]` lets the author split the
//! bound before decycle sees it: the derive writes one bound per listed type instead of the field's
//! own, so nothing is left for the peel to drop.
//!
//! A `group` item is for a field whose type is a delimited group (`Group<T, O, C>`, an alias whose
//! first argument is the content like `GroupParen<T, S>`, or a type of your own). Splitting such a
//! field into its content and its two delimiters is wrong wherever the delimiters are not atoms: a
//! token source holds a whole group as one `TokenTree::Group`, which only the group type's own
//! impls know how to read and write. `group` bounds the group on the group trait of each derive
//! instead — `GroupedParse`, `GroupedUnparse` or `GroupedSpanned` — and the content on the derive's
//! own trait. None of the group traits is a trait the cycle goes through, and none asks anything of
//! the content, so decycle leaves them as written; the content's bound is the cycle edge, written
//! out here rather than left inside the group's own bound, where decycle would peel it. The
//! delimiters an alias hides never have to be spelled. To parse, the derive parses the empty group
//! of the same delimiters, `<FieldTy as Grouped>::With<()>`, around the content with
//! `GroupedParse::parse_holder`, and puts the content in with `Grouped::replace_slot`, which gives
//! back the field type. To write, `GroupedUnparse::unparse_with` writes the field's own delimiters
//! around its content, `Grouped::slot`, borrowing both. The span comes from the delimiters alone.
//!
//! The attribute is only meaningful inside `#[recurse]`, which expands the structural derives
//! itself and strips the attribute from the type it emits. The ordinary derive therefore only ever
//! sees it outside one, and reports it ([`reject_propagate_outside_recurse`]).

use super::*;
use quote::ToTokens;
use syn::parse::ParseStream;

/// One argument of `#[propagate(..)]`.
enum Arg {
    /// A position path into the field type: `1` selects its second type argument, `0.1` the second
    /// type argument of its first. `at` is what an error about it points at.
    Position { path: Vec<usize>, at: TokenStream },
    /// A type, bounded exactly as written.
    Type(Box<Type>),
    /// `group`: bound the field type on each derive's group trait, with its slot pinned to its
    /// first type argument, the content.
    Group { at: TokenStream },
}

/// What `#[propagate]` asks a field's bounds to be written on.
pub(crate) struct Propagation {
    /// The positions and types listed, bounded on the derive's own trait, `Ty: Tr<Atom>`.
    pub listed: Vec<Type>,
    /// With `group`: the group's content, the field type's first type argument.
    pub content: Option<Type>,
}

impl Propagation {
    /// What `Parse` and `Unparse` bound on their own trait: the listed types, or, with `group`
    /// alone, the content, as `#[propagate]` alone means position 0. `Spanned` bounds `listed`
    /// only: a group's span is its delimiters', so its content need not be `Spanned`.
    pub fn tys(&self) -> Vec<Type> {
        match &self.content {
            Some(content) if self.listed.is_empty() => vec![content.clone()],
            _ => self.listed.clone(),
        }
    }
}

impl syn::parse::Parse for Arg {
    fn parse(input: ParseStream) -> Result<Self> {
        // `group` alone, followed by `,` or the end of the list, is the keyword; `group<..>` or
        // `group::X` stays a type.
        if input.peek(Ident) {
            let fork = input.fork();
            let ident: Ident = fork.parse()?;
            if ident == "group" && (fork.is_empty() || fork.peek(Token![,])) {
                input.parse::<Ident>()?;
                return Ok(Arg::Group {
                    at: ident.to_token_stream(),
                });
            }
        }
        // An integer literal is never a type, so the two forms cannot be confused.
        if !(input.peek(LitInt) || input.peek(LitFloat)) {
            return input.parse().map(Arg::Type);
        }
        let mut path = Vec::new();
        let mut at = TokenStream::new();
        loop {
            // `0.1` lexes as one float literal, `0.1.2` as that float, a `.` and an integer, so a
            // dotted path is a run of both kinds of literal, split on their own dots.
            let (digits, suffix, span) = if input.peek(LitInt) {
                let lit: LitInt = input.parse()?;
                lit.to_tokens(&mut at);
                (
                    lit.base10_digits().to_owned(),
                    lit.suffix().to_owned(),
                    lit.span(),
                )
            } else if input.peek(LitFloat) {
                let lit: LitFloat = input.parse()?;
                lit.to_tokens(&mut at);
                (
                    lit.base10_digits().to_owned(),
                    lit.suffix().to_owned(),
                    lit.span(),
                )
            } else {
                return Err(input.error("expected a position after `.`"));
            };
            let bad = || {
                Error::new(
                    span,
                    "a `#[propagate]` position is a plain integer, or integers joined by `.`",
                )
            };
            if !suffix.is_empty() {
                return Err(bad());
            }
            for segment in digits.split('.') {
                path.push(segment.parse::<usize>().map_err(|_| bad())?);
            }
            if !input.peek(Token![.]) {
                break;
            }
            input.parse::<Token![.]>()?.to_tokens(&mut at);
        }
        Ok(Arg::Position { path, at })
    }
}

/// What `#[propagate]` asks the field's per-field bound to be written on, or `None` when the field
/// has no `#[propagate]` (and so keeps the bound on its own type).
///
/// `ty` is the field type the derive is bounding. In an `Unparse` `#[group]` substruct that is
/// `&'syan_substruct_ref FieldTy` — the derive's own reference, not the author's — so positions and
/// the `group` content are resolved below it.
pub(crate) fn propagated(field: &Field, ty: &Type) -> Option<Propagation> {
    let mut attrs = field
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("propagate"));
    let attr = attrs.next()?;
    if let Some(extra) = attrs.next() {
        abort!(
            extra,
            "a field takes one `#[propagate(..)]`; list every position and type in it"
        );
    }
    let args: Vec<Arg> = match &attr.meta {
        Meta::Path(_) => vec![Arg::Position {
            path: vec![0],
            at: attr.to_token_stream(),
        }],
        Meta::List(list) => {
            let args = list
                .parse_args_with(Punctuated::<Arg, Token![,]>::parse_terminated)
                .unwrap_or_else(|e| abort!(e.span(), "{}", e));
            if args.is_empty() {
                abort!(
                    attr,
                    "`#[propagate(..)]` needs at least one position, type or `group`; \
                     `#[propagate]` alone means position 0"
                );
            }
            args.into_iter().collect()
        }
        Meta::NameValue(_) => abort!(attr, "expected `#[propagate]` or `#[propagate(..)]`"),
    };
    let field_ty = strip_substruct_ref(ty);
    let mut content = None;
    let mut listed = Vec::new();
    for arg in &args {
        match arg {
            Arg::Type(ty) => listed.push((**ty).clone()),
            Arg::Position { path, at } => listed.push(resolve(field_ty, path, at)),
            Arg::Group { at } => {
                if content.is_some() {
                    abort!(at, "`group` appears twice in this `#[propagate(..)]`");
                }
                content = Some(group_content(field_ty, at));
            }
        }
    }
    Some(Propagation { listed, content })
}

/// `T` for a field type `X<T, rest..>`: the content of the group, which the derives pin the
/// group's `Grouped::Slot` to.
fn group_content(field_ty: &Type, at: &TokenStream) -> Type {
    let fail = || -> ! {
        abort!(
            at,
            "`#[propagate(group)]` needs a field type whose first type argument is the group's \
             content, like `Group<T, O, C>` or `GroupParen<T, S>`; `{}` has none",
            show(field_ty)
        )
    };
    let Type::Path(TypePath { qself: None, path }) = ungroup(field_ty) else {
        fail()
    };
    let Some(PathArguments::AngleBracketed(args)) = path.segments.last().map(|seg| &seg.arguments)
    else {
        fail()
    };
    let Some(content) = args.args.iter().find_map(|arg| match arg {
        GenericArgument::Type(ty) => Some(ty),
        _ => None,
    }) else {
        fail()
    };
    content.clone()
}

/// Follow a position path into `field_ty`.
fn resolve(field_ty: &Type, path: &[usize], at: &TokenStream) -> Type {
    let mut cur = field_ty;
    for (depth, &i) in path.iter().enumerate() {
        let shown = path[..=depth]
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(".");
        let Some(args) = type_args(cur) else {
            abort!(
                at,
                "`#[propagate]` cannot select position {}: `{}` is not a path type or a tuple. \
                 List the types to bound instead, e.g. `#[propagate(Item<S>)]`",
                shown,
                show(cur)
            );
        };
        if args.is_empty() {
            abort!(
                at,
                "`#[propagate]` cannot select position {}: `{}` has no type arguments. \
                 List the types to bound instead, e.g. `#[propagate(Item<S>)]`",
                shown,
                show(cur)
            );
        }
        let Some(next) = args.get(i) else {
            abort!(
                at,
                "`#[propagate]` position {} is out of range: `{}` has {} type argument{} \
                 (positions count from 0)",
                shown,
                show(cur),
                args.len(),
                if args.len() == 1 { "" } else { "s" }
            );
        };
        cur = next;
    }
    cur.clone()
}

/// The positions of `ty`: the type arguments of a path type's last segment, as written (lifetimes,
/// consts and associated-type bindings are skipped), or the elements of a tuple. `None` for any
/// other kind of type.
fn type_args(ty: &Type) -> Option<Vec<&Type>> {
    match ungroup(ty) {
        Type::Path(TypePath { qself: None, path }) => {
            Some(match &path.segments.last()?.arguments {
                PathArguments::AngleBracketed(args) => args
                    .args
                    .iter()
                    .filter_map(|arg| match arg {
                        GenericArgument::Type(ty) => Some(ty),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            })
        }
        Type::Tuple(tuple) => Some(tuple.elems.iter().collect()),
        _ => None,
    }
}

/// `ty` without the parentheses or invisible groups (from a `macro_rules!` expansion) around it.
fn ungroup(ty: &Type) -> &Type {
    match ty {
        Type::Paren(p) => ungroup(&p.elem),
        Type::Group(g) => ungroup(&g.elem),
        _ => ty,
    }
}

/// Peel the reference an `Unparse` `#[group]` substruct wraps every field in (`substruct.rs`), and
/// only that one: a reference the author wrote is part of the field type.
fn strip_substruct_ref(ty: &Type) -> &Type {
    match ty {
        Type::Reference(r)
            if r.lifetime
                .as_ref()
                .is_some_and(|lt| lt.ident == "syan_substruct_ref") =>
        {
            &r.elem
        }
        _ => ty,
    }
}

/// A type as an author would write it, for an error message (`quote!` spaces every token).
fn show(ty: &Type) -> String {
    quote!(#ty)
        .to_string()
        .replace(" <", "<")
        .replace("< ", "<")
        .replace(" >", ">")
        .replace(" ,", ",")
        .replace(" :: ", "::")
        .replace(":: ", "::")
        .replace("& ", "&")
}

/// Report every `#[propagate]` on a type the **ordinary** derive is expanding, and drop it so the
/// derive goes on exactly as if it were absent. The returned `compile_error!`s go next to the
/// derive's normal output — one clear error per attribute, and an impl that type-checks, so nothing
/// follows it. (`emit_error!` would swap the output for the derive's placeholder impl instead.)
///
/// Inside a `#[recurse]` module the ordinary derive never runs: `#[recurse]` expands the structural
/// derives itself and strips their helper attributes from the type it emits. So a `#[propagate]`
/// reaching the derive is outside one, where there is no decycle peel for it to work around.
pub(crate) fn reject_propagate_outside_recurse(input: &mut DeriveInput) -> TokenStream {
    let fields: Vec<&mut Field> = match &mut input.data {
        Data::Struct(s) => s.fields.iter_mut().collect(),
        Data::Enum(e) => e
            .variants
            .iter_mut()
            .flat_map(|v| v.fields.iter_mut())
            .collect(),
        Data::Union(_) => return TokenStream::new(),
    };
    let mut errors = TokenStream::new();
    for field in fields {
        field.attrs.retain(|attr| {
            if !attr.path().is_ident("propagate") {
                return true;
            }
            errors.extend(
                Error::new_spanned(
                    attr,
                    "`#[propagate]` only applies inside a `#[recurse]` module: it splits the bound \
                     `#[recurse]` hands to decycle, and an ordinary derive has none to split. \
                     Move this type into the `#[recurse]` module, or remove the attribute",
                )
                .to_compile_error(),
            );
            false
        });
    }
    errors
}
