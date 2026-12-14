//! `#[propagate(..)]`: which types a field's per-field trait bound is written on.
//!
//! The structural derives bound every field by its own type, `FieldTy: Tr<Atom>`. Inside a
//! `#[recurse]` module that bound goes to decycle, whose peel rewrites `Wrapper<Member, X>: Tr` to
//! `Member: Tr` and drops `X: Tr` — so a wrapper with a second, non-recursive parameter loses that
//! parameter's bound and its own impl no longer applies. `#[propagate]` lets the author split the
//! bound before decycle sees it: the derive writes one bound per listed type instead of the field's
//! own, so nothing is left for the peel to drop.
//!
//! A `group` item is for a field whose type is a delimited group (`Group<T, O, C>` or an alias whose
//! first argument is the content, like `GroupParen<T, S>`). Splitting such a field into its content
//! and its two delimiters is wrong wherever the delimiters are not atoms: a token source holds a
//! whole group as one `TokenTree::Group`, which only the group type's own impls know how to read and
//! write. `group` bounds the field's *empty shell* instead — `X<(), ..>` — on the shell trait each
//! derive goes through (`GroupShape` to parse; the shell's `Delimiters` for a span). The shell
//! names no content type, so decycle leaves it alone, and the delimiters an alias hides never have
//! to be spelled. To write, the field fills its own delimiters with its content, bounded
//! `EmptyGroup`: not a trait the cycle goes through, and a group's impl asks nothing of the
//! content.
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
    /// `group`: bound the field type's empty shell — its first type argument replaced by `()` — on
    /// each derive's shell trait, or for `Unparse` the field type on `EmptyGroup`.
    Group { at: TokenStream },
}

/// What `#[propagate]` asks a field's bounds to be written on.
pub(crate) struct Propagation {
    /// Types bounded on the derive's own trait, `Ty: Tr<Atom>`.
    pub tys: Vec<Type>,
    /// With `group`: the field type's empty shell, bounded on the derive's shell trait instead
    /// (`Unparse` bounds the field type on `EmptyGroup` and only asks whether this is set).
    pub shell: Option<Type>,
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
/// the `group` shell are resolved below it.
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
    let mut shell = None;
    let mut tys = Vec::new();
    for arg in &args {
        match arg {
            Arg::Type(ty) => tys.push((**ty).clone()),
            Arg::Position { path, at } => tys.push(resolve(field_ty, path, at)),
            Arg::Group { at } => {
                if shell.is_some() {
                    abort!(at, "`group` appears twice in this `#[propagate(..)]`");
                }
                shell = Some(empty_shell(field_ty, at));
            }
        }
    }
    // `group` alone stands for the whole group: its shell, and its content at position 0, as
    // `#[propagate]` alone means position 0.
    if shell.is_some() && tys.is_empty() {
        tys.push(resolve(field_ty, &[0], &attr.to_token_stream()));
    }
    Some(Propagation { tys, shell })
}

/// `X<(), rest..>` for a field type `X<T, rest..>`: the group with its content replaced by `()`,
/// which is the holder type a `#[group]` field would use and what every shell trait is implemented
/// for.
fn empty_shell(field_ty: &Type, at: &TokenStream) -> Type {
    let fail = || -> ! {
        abort!(
            at,
            "`#[propagate(group)]` needs a field type whose first type argument is the group's \
             content, like `Group<T, O, C>` or `GroupParen<T, S>`; `{}` has none",
            show(field_ty)
        )
    };
    let mut shell = ungroup(field_ty).clone();
    let Type::Path(TypePath { qself: None, path }) = &mut shell else {
        fail()
    };
    let Some(PathArguments::AngleBracketed(args)) =
        path.segments.last_mut().map(|seg| &mut seg.arguments)
    else {
        fail()
    };
    let Some(content) = args.args.iter_mut().find_map(|arg| match arg {
        GenericArgument::Type(ty) => Some(ty),
        _ => None,
    }) else {
        fail()
    };
    *content = parse_quote!(());
    shell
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
