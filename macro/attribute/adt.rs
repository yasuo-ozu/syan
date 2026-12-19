use super::*;

/// ABLATION HOOK (measurement only, not a feature).
///
/// With `SYAN_ABLATE_NO_AGGREGATE=1` and `SYAN_ABLATE_CRATE=<crate>`, an enum's failed alternatives
/// are **dropped as they arrive** instead of being collected into a `Vec` for
/// `Error::from_alternatives`.
/// The leaves still construct their `ParseError`; what disappears is the aggregation — the `Vec` and
/// the `Alternatives` `Box<[Self]>`. That is exactly what the planned `Silent` error-logger policy
/// can remove, so this measures its ceiling against unchanged parse bodies.
///
/// Scoped by `CARGO_CRATE_NAME` so it cannot silently rewrite syan's own impls or a consumer's.
fn ablate_no_aggregate() -> bool {
    std::env::var("SYAN_ABLATE_NO_AGGREGATE").as_deref() == Ok("1")
        && matches!(
            (std::env::var("SYAN_ABLATE_CRATE"), std::env::var("CARGO_CRATE_NAME")),
            (Ok(a), Ok(b)) if a == b
        )
}

/// The `__SyanMacro_Atom`-generic impl header shared by `extract_parse`/`extract_unparse`: the atom
/// type param, the fully-applied trait path, the impl's generic params (with the atom appended), and
/// the type generics to instantiate `ident` with.
fn atom_impl_header<'g>(
    generics: &'g Generics,
    trait_path: &Path,
) -> (
    Ident,
    Path,
    Punctuated<GenericParam, Token![,]>,
    syn::TypeGenerics<'g>,
) {
    let tp_atom: Ident = parse_quote!(__SyanMacro_Atom);
    let trait_fullpath: Path = parse_quote!(#trait_path<#tp_atom>);
    let mut generic_params = generics.params.clone();
    strip_param_defaults(&mut generic_params);
    generic_params.push(parse_quote!(#tp_atom));
    let ty_generics = generics.split_for_impl().1;
    (tp_atom, trait_fullpath, generic_params, ty_generics)
}

/// Peel `&'a` / `&'a mut` off a type before naming it in a where-predicate.
///
/// `generate_substruct` wraps every field of an **`Unparse`** substruct in a reference
/// (`substruct.rs:30`), so a substruct's own derive sees `&'syan_substruct_ref T`. `&T: Unparse<A>`
/// follows from `T: Unparse<A>` by the blanket at `parse/unparse.rs:6`, so the two are equivalent as
/// bounds — but only the unwrapped form is recognisable to `decycle` as naming a cycle member. Leave
/// the reference on and an SCC member reached *through* a group substruct is classified as an outside
/// leaf: its bound is never contracted and its own premises are never hoisted, so the substruct's
/// obligation reduces to `SomeLeafTok: Unparse<__SyanMacro_Atom>` at a universally quantified atom —
/// which a leaf implementing `Unparse` at one concrete atom can never satisfy.
fn peel_refs(ty: &Type) -> &Type {
    let mut ty = ty;
    while let Type::Reference(r) = ty {
        ty = &r.elem;
    }
    ty
}

/// A field's `#[joint]` or `#[alone]` marker, if any. `Parse` reads the same two inline.
fn field_spacing(field: &Field) -> Option<Spacing> {
    match (field.find_attribute("joint"), field.find_attribute("alone")) {
        (None, None) => None,
        (Some(_), None) => Some(Spacing::Joint),
        (None, Some(_)) => Some(Spacing::Alone),
        (Some(o1), Some(o2)) => abort!(
            quote! {#o1, #o2},
            "Cannot implement both #[joint] and #[alone] to field `{}`",
            quote! {#{&field.ident}}
        ),
    }
}

/// Emits a `#[group]` substruct's own item definition (stripped of derive-helper attrs) plus its
/// derived impl, for every substruct collected while walking a struct/enum's fields.
fn substruct_items(
    substructs: &[ItemStruct],
    mut derive: impl FnMut(&DataStruct, &Generics, &Ident) -> TokenStream,
) -> TokenStream {
    let substructs_for_emit: Vec<ItemStruct> =
        substructs.iter().map(strip_derive_helper_attrs).collect();
    let substruct_impls: Vec<TokenStream> = substructs
        .iter()
        .map(|substruct| {
            let data_struct = DataStruct {
                struct_token: Default::default(),
                fields: substruct.fields.clone(),
                semi_token: substruct.semi_token,
            };
            derive(&data_struct, &substruct.generics, &substruct.ident)
        })
        .collect();
    quote! {
        #(for substruct in &substructs_for_emit) { #substruct }
        #(for substruct_impl in &substruct_impls) { #substruct_impl }
    }
}

/// One leaf of a `#[recurse]` cycle: a type the cycle's members parse that is not, and does not
/// mention, a cycle member.
pub(crate) struct ErrorLeaf {
    pub ty: Type,
    /// Listed by a `#[propagate(..)]`, so a wrapper may hold it next to a cycle member, and its
    /// error has to union with the cycle's in either order.
    pub in_wrapper: bool,
}

/// What `#[recurse]` hands each `Parse` derive of one cycle so that they all agree on its error
/// type. See [`LeafErrorFold`].
pub(crate) struct CycleErrors {
    pub leaves: Vec<ErrorLeaf>,
    /// Some member can fail with a `ParseError` that is no leaf's: the derive's own (`#[joint]`,
    /// `#[alone]`, a `#[group]` holder), or one a wrapper around a member fixes (a tuple, a group).
    pub parse_error: bool,
    /// Some member holds another inside a wrapper that cannot fail (`Option`, `Result`,
    /// `PhantomData`), whose `Infallible` the body has to lift.
    pub infallible: bool,
    /// The cycle's members, when a bound on one of them must state its error type
    /// (`Member: Parse<A, Error = U>`): decycle's structural engine keeps such a *bare* member bound
    /// in the where-clause the body is checked under, where it would otherwise hide the member's
    /// impl and leave `<Member as Parse<A>>::Error` rigid.
    pub bind_members: Option<std::collections::HashSet<String>>,
}

/// The error type of a `#[recurse]` cycle member's `Parse` impl: the [`UnionWith`] fold `U` of its
/// cycle's **leaf** errors (see [`ErrorLeaf`]), with `ParseError` first when the cycle can raise one
/// of its own ([`CycleErrors::parse_error`]).
///
/// Every member of one cycle gets the same fold. Inside a member's body a leaf's error is rigid (its
/// `Parse` bound is a premise), and so is `U`. The body runs over `U`: a field whose type is a leaf
/// is lifted along the fold ([`Self::lift`]), any other field through `Into<U>`. The premises pushed
/// here make that hold, and name leaf types only, never a member, so they add no cycle:
///
/// - every leaf's `Parse` bound and the fold's own steps;
/// - `U: Into<ParseError<..>>`, which `Parse::Error` requires, and, with `ParseError` in the fold,
///   `ParseError<..>: Into<U>`; with a member behind a wrapper that cannot fail, `Infallible: Into<U>`;
/// - the unions a wrapper such as `Punctuated` asks for, with their `Output` convertible into both
///   `ParseError` (the wrapper's own requirement) and `U` (the body's): `Punctuated<Member, Member>`
///   needs `U: UnionWith<U>`, and, for a leaf a wrapper may hold next to a member only,
///   `Punctuated<Leaf, Member>` needs `E_leaf: UnionWith<U>` and `Punctuated<Member, Leaf>` needs
///   `U: UnionWith<E_leaf>`. A plain leaf gets none of the per-leaf unions, so a leaf with an error
///   type of its own is asked for no `UnionWith` impl it does not need.
///
/// [`UnionWith`]: https://docs.rs/syan/latest/syan/error/trait.UnionWith.html
pub(crate) struct LeafErrorFold<'l> {
    leaves: &'l [ErrorLeaf],
    /// `<Leaf as Parse<Atom>>::Error`, one per leaf, in order.
    errors: Vec<Type>,
    /// What is folded, in order: `ParseError` first when the cycle raises one of its own, then
    /// `errors`.
    chain: Vec<Type>,
    /// `chain[..=i]` folded, for every `i`; the last is `U`.
    prefixes: Vec<Type>,
    with_parse_error: bool,
    with_infallible: bool,
    trait_fullpath: Path,
    union_with: Path,
    parse_error: Type,
}

impl<'l> LeafErrorFold<'l> {
    /// `None` without leaves: the impl keeps the universal `ParseError`.
    pub fn new(
        syan: &Path,
        trait_fullpath: &Path,
        parse_error: &Type,
        cycle: Option<&'l CycleErrors>,
    ) -> Option<Self> {
        let cycle = cycle.filter(|c| !c.leaves.is_empty())?;
        let union_with: Path = parse_quote!(#syan::error::UnionWith);
        let errors: Vec<Type> = cycle
            .leaves
            .iter()
            .map(|leaf| {
                let ty = &leaf.ty;
                parse_quote!(<#ty as #trait_fullpath>::Error)
            })
            .collect();
        let chain: Vec<Type> = cycle
            .parse_error
            .then(|| parse_error.clone())
            .into_iter()
            .chain(errors.iter().cloned())
            .collect();
        let mut prefixes = vec![chain[0].clone()];
        for next in &chain[1..] {
            let acc = prefixes.last().unwrap();
            prefixes.push(parse_quote!(<#acc as #union_with<#next>>::Output));
        }
        Some(Self {
            leaves: &cycle.leaves,
            errors,
            chain,
            prefixes,
            with_parse_error: cycle.parse_error,
            with_infallible: cycle.infallible,
            trait_fullpath: trait_fullpath.clone(),
            union_with,
            parse_error: parse_error.clone(),
        })
    }

    /// `U`, the whole fold.
    pub fn union(&self) -> &Type {
        self.prefixes.last().unwrap()
    }

    /// A function lifting the error of a field of type `ty` into `U` along the fold, when `ty` is a
    /// leaf: `use_right` at the leaf's own step (none for the first), `use_left` at every later one.
    pub fn lift(&self, ty: &Type) -> Option<TokenStream> {
        let spelling = quote!(#ty).to_string();
        let leaf = self.leaves.iter().position(|leaf| {
            let ty = &leaf.ty;
            quote!(#ty).to_string() == spelling
        })?;
        let at = leaf + usize::from(self.with_parse_error);
        let union_with = &self.union_with;
        let mut lifted = quote!(__syan_error);
        if at > 0 {
            let (acc, next) = (&self.prefixes[at - 1], &self.chain[at]);
            lifted = quote!(<#acc as #union_with<#next>>::use_right(#lifted));
        }
        for step in at + 1..self.chain.len() {
            let (acc, next) = (&self.prefixes[step - 1], &self.chain[step]);
            lifted = quote!(<#acc as #union_with<#next>>::use_left(#lifted));
        }
        Some(quote!(|__syan_error| #lifted))
    }

    /// Every premise the fold needs, deduplicated by spelling.
    pub fn push_premises(&self, where_predicates: &mut Punctuated<WherePredicate, Token![,]>) {
        use quote::ToTokens;
        let union = self.union();
        let Self {
            leaves,
            errors,
            chain,
            prefixes,
            with_parse_error,
            with_infallible,
            trait_fullpath,
            union_with,
            parse_error,
        } = self;
        let into = |ty: &Type| -> Path { parse_quote!(::core::convert::Into<#ty>) };
        let (into_parse_error, into_union) = (into(parse_error), into(union));
        let mut premises: Vec<WherePredicate> = Vec::new();
        // The leaves themselves: `U` projects through each, and a member that does not itself
        // reach a leaf still names it in `U`.
        for leaf in leaves.iter() {
            let ty = &leaf.ty;
            premises.push(parse_quote!(#ty: #trait_fullpath));
        }
        // The fold's own steps.
        for (acc, next) in prefixes.iter().zip(&chain[1..]) {
            premises.push(parse_quote!(#acc: #union_with<#next>));
        }
        // `Parse::Error` must convert into the universal error; what the body raises itself, or a
        // wrapper fixes, must convert into `U`.
        premises.push(parse_quote!(#union: #into_parse_error));
        if *with_parse_error {
            premises.push(parse_quote!(#parse_error: #into_union));
        }
        if *with_infallible {
            premises.push(parse_quote!(::core::convert::Infallible: #into_union));
        }
        // A wrapper combining a leaf with a member (either side), or two members.
        let mut pair = |lhs: &Type, rhs: &Type| {
            premises.push(parse_quote!(#lhs: #union_with<#rhs>));
            let output: Type = parse_quote!(<#lhs as #union_with<#rhs>>::Output);
            premises.push(parse_quote!(#output: #into_parse_error));
            premises.push(parse_quote!(#output: #into_union));
        };
        for (leaf, error) in leaves.iter().zip(errors) {
            if leaf.in_wrapper {
                pair(error, union);
                pair(union, error);
            }
        }
        pair(union, union);
        let mut seen: std::collections::HashSet<String> = where_predicates
            .iter()
            .map(|p| p.to_token_stream().to_string())
            .collect();
        for premise in premises {
            if seen.insert(premise.to_token_stream().to_string()) {
                where_predicates.push(premise);
            }
        }
    }
}

pub(crate) trait Adt {
    fn all_fields(&self) -> Vec<&Field>;

    fn extract_parse_inner(
        &self,
        syan: &Path,
        ident: &Ident,
        tp_error_final: &Type,
        f: impl FnMut(&[(Member, Ident, &Field)], Option<&Ident>) -> TokenStream,
    ) -> TokenStream;

    fn extract_inner(
        &self,
        ident: &Ident,
        v_self: &TokenStream,
        f: impl FnMut(&[(Member, Ident, &Field)], Option<&Ident>) -> TokenStream,
    ) -> TokenStream;

    /// `cycle` is `None` except for a member of a `#[recurse]` cycle, whose `Error` is then the
    /// `UnionWith` fold of the cycle's leaves (see [`LeafErrorFold`]).
    fn extract_parse(
        &self,
        syan: &Path,
        generics: &Generics,
        ident: &Ident,
        nonce: u64,
        trait_path: &Path,
        cycle: Option<&CycleErrors>,
    ) -> TokenStream {
        let (tp_atom, trait_fullpath, generic_params, ty_generics) =
            atom_impl_header(generics, trait_path);
        proc_macro_error::append_dummy(quote! {
            impl< #generic_params > #trait_fullpath for #ident #ty_generics {
                type Error = ::core::convert::Infallible;
                fn parse_stream<__SyanMacro_S: #syan::parse::parse_stream::ParseStream<Atom = #tp_atom>>(
                    _stream: &mut __SyanMacro_S
                ) -> ::core::result::Result<Self, Self::Error> {
                    ::core::unimplemented!()
                }
            }
        });
        let mut where_predicates: Punctuated<WherePredicate, token::Comma> = Punctuated::new();
        let v_stream: Ident = parse_quote!(__syan_stream);

        where_predicates.push(parse_quote!(#tp_atom: #syan::span::Spanned));
        where_predicates.push(parse_quote!(#tp_atom: ::core::clone::Clone));
        // `ParseError` is generic over the span now, and the span of an error raised while parsing
        // `Atom` is `<Atom as Spanned>::Span`. `Atom: Spanned` is already a bound of this impl
        // (pushed a few lines above), so the projection is in scope for free.
        let parse_error: Type =
            parse_quote!(#syan::error::ParseError<#syan::span::SpanOf<#tp_atom>>);
        // A cycle member's body runs over the cycle's error type, every other over `ParseError`.
        let fold = LeafErrorFold::new(syan, &trait_fullpath, &parse_error, cycle);
        let tp_error_final: Type = match &fold {
            Some(fold) => fold.union().clone(),
            None => parse_error.clone(),
        };
        // What a field's failure becomes: lifted along the fold when its type is a leaf, converted
        // otherwise (a member, or a wrapper around one, resolves to the cycle's error type itself).
        let lift_field = |ty: &Type| -> TokenStream {
            match fold.as_ref().and_then(|fold| fold.lift(ty)) {
                Some(lift) => lift,
                // Spelled in full: `Into::into` alone leaves the source as an un-normalised
                // projection and both `From<Infallible>` and the reflexive `From<T> for T` look
                // applicable (E0283). The bound that makes this hold is on `Parse::Error` itself
                // (or, in a cycle, a premise), so use `Into`, not `From` — the compiler will not
                // run the blanket backwards.
                None => quote!(
                    <<#ty as #trait_fullpath>::Error as ::core::convert::Into<#tp_error_final>>::into
                ),
            }
        };
        // A failure the derive raises itself, always a `ParseError`.
        let lift_own = quote!(<#parse_error as ::core::convert::Into<#tp_error_final>>::into);
        // A field's `Parse` bound; on a bare cycle member, with the cycle's error type stated where
        // the engine asks for it (see `CycleErrors::bind_members`).
        let parse_bound = |ty: &Type| -> WherePredicate {
            let bare_member = |members: &std::collections::HashSet<String>| match ty {
                Type::Path(TypePath { qself: None, path }) => path
                    .segments
                    .last()
                    .is_some_and(|seg| members.contains(&seg.ident.to_string())),
                _ => false,
            };
            match (&fold, cycle.and_then(|c| c.bind_members.as_ref())) {
                (Some(_), Some(members)) if bare_member(members) => parse_quote!(
                    #ty: #trait_path<#tp_atom, Error = #tp_error_final>
                ),
                _ => parse_quote!(#ty: #trait_fullpath),
            }
        };
        let mut substructs: Vec<ItemStruct> = Vec::new();

        let field_phantom: Ident = parse_quote!(_syan_phantom);
        let inner = self.extract_parse_inner(syan, ident, &tp_error_final, |fields, variant| {
            let mut ret = quote!();

            let mut fields: VecDeque<_> = fields.iter().cloned().collect();
            while let Some((member, field_ident, field)) = fields.pop_front() {
                if field.has_default() {
                    ret.extend(quote!(
                        let #field_ident = ::core::default::Default::default();
                    ));
                    continue;
                }

                if let Some(group_member) = field.find_group() {
                    abort!(
                        &group_member,
                        "Cannot find member {} in struct {ident}",
                        quote!(#group_member)
                    );
                }

                let spacing = match (field.find_attribute("joint"), field.find_attribute("alone")) {
                    (None, None) => None,
                    (Some(_),None) => Some(Spacing::Joint),
                    (None, Some(_)) => Some(Spacing::Alone),
                    (Some(o1), Some(o2)) => abort!(quote!{#o1, #o2}, "Cannot implement both #[joint] and #[alone] to field `{}`", quote!{#{&field.ident}}),
                };

                let substruct = generate_substruct(&member, generics, ident, variant, &field_ident, &field_phantom, &mut fields, nonce, false);
                    let field_ty = &field.ty;

                if let Some((substruct, subfields)) = substruct {
                    if spacing.is_some() {
                        abort!(&field, "Cannot specify #[joint] or #[alonw] to field {}", quote!(#{&field.ident}));
                    }
                    // `GroupedParse::parse_holder` parses the holder's delimiters around the
                    // substruct, and gives back the substruct and the holder. The content type is
                    // a generic of the method, so the bounds are `FieldTy: GroupedParse<Atom>`,
                    // which says nothing about the content and so is never a recursion edge, and
                    // `Substruct: Parse<Atom>`, the edge, with a bare head.
                    let substruct_ident = &substruct.ident;
                    let slot_ty: Type = parse_quote!(#substruct_ident #ty_generics);
                    let grouped_parse: Path =
                        parse_quote!(#syan::_imp::group::GroupedParse<#tp_atom>);
                    ret.extend(quote!(
                        let (__syan_slot, #field_ident) = ::core::result::Result::map_err(
                            <#field_ty as #grouped_parse>::parse_holder::<#slot_ty, _>(
                                &mut *#v_stream,
                            ),
                            #lift_own,
                        )?;
                        let #{ &substruct.ident } {
                            #(for subfield in subfields) { #{&subfield.ident.as_ref().unwrap()}, }
                            #field_phantom: _
                        } = __syan_slot;
                    ));

                    substructs.push(substruct);
                    where_predicates.push(parse_quote!(#field_ty: #grouped_parse));
                    where_predicates.push(parse_bound(&slot_ty));
                } else {
                    // Mirror of the `Unparse` side: only a field that really is parsed gets the
                    // bound. A `#[group(..)]` holder is parsed through `GroupedParse`, covered by
                    // the predicates pushed above. `Group` does have a generic `Parse` impl, so the
                    // spurious bound was satisfiable for syan's own holders — but not for a
                    // consumer-defined one, which need only implement `Grouped`.
                    // `#[propagate]` moves the bound onto the types it lists (see `propagate.rs`).
                    //
                    // `#[propagate(group)]`: the field is parsed through `GroupedParse`, like a
                    // `#[group]` holder, by its empty group, `<FieldTy as Grouped>::With<()>`. The
                    // content is put back in with `Grouped::replace_slot`, which gives the field
                    // type itself. The bound names the field type only inside the projection, and
                    // asks nothing of the content. `Group<T, O, C>: Parse` itself would need `O`
                    // and `C` bounded on their own, which an alias does not spell.
                    let mut through_group = None;
                    match propagated(field, field_ty) {
                        None => where_predicates.push(parse_bound(field_ty)),
                        Some(propagation) => {
                            for bound_ty in propagation.tys() {
                                where_predicates.push(parse_bound(&bound_ty));
                            }
                            if let Some(content) = &propagation.content {
                                let grouped: Path = parse_quote!(#syan::nested::group::Grouped);
                                let grouped_parse: Path =
                                    parse_quote!(#syan::_imp::group::GroupedParse<#tp_atom>);
                                let empty: Type =
                                    parse_quote!(<#field_ty as #grouped>::With<()>);
                                where_predicates.push(parse_quote!(#empty: #grouped_parse));
                                through_group = Some(quote!(
                                    let (__syan_slot, __syan_empty) = ::core::result::Result::map_err(
                                        <#empty as #grouped_parse>::parse_holder::<#content, _>(
                                            &mut *#v_stream,
                                        ),
                                        #lift_own,
                                    )?;
                                    let ((), #field_ident) =
                                        #grouped::replace_slot(__syan_empty, __syan_slot);
                                ));
                            }
                        }
                    }
                    let to_parse_ty = field.ty.clone();
                    let parse_field = through_group.unwrap_or_else(|| {
                        let lift = lift_field(&to_parse_ty);
                        quote!(
                            let #field_ident = ::core::result::Result::map_err(
                                <#to_parse_ty as #trait_fullpath>::parse_stream(&mut *#v_stream),
                                #lift,
                            )?;
                        )
                    });
                    ret.extend(quote!(
                        #(if let Some(spacing) = spacing) {
                            let #field_ident = ::core::result::Result::map_err(
                                #syan::parse::parse_stream::ParseStream::validate_spacing(
                                    &mut *#v_stream,
                                    #{spacing == Spacing::Joint}
                                ),
                                #lift_own,
                            )?;
                        }
                        #(if spacing.is_none()) {
                            let _ = #syan::parse::parse_stream::ParseStream::skip_sep(&mut *#v_stream);
                        }
                        #parse_field
                    ));
                }
            }
            ret
        });
        let substruct_defs = substruct_items(&substructs, |data_struct, generics, ident| {
            data_struct.extract_parse(syan, generics, ident, nonce, trait_path, cycle)
        });
        append_user_where_predicates(&mut where_predicates, generics);
        if let Some(fold) = &fold {
            fold.push_premises(&mut where_predicates);
        }
        quote! {
            #substruct_defs
            #[automatically_derived]
            impl< #generic_params > #trait_fullpath for #ident #ty_generics
            #(if !where_predicates.is_empty()) { where #where_predicates}
            {
                type Error = #tp_error_final;
                fn parse_stream<__SyanMacro_S: #syan::parse::parse_stream::ParseStream<Atom = #tp_atom>>(
                    #v_stream: &mut __SyanMacro_S
                ) -> ::core::result::Result<Self, Self::Error> {
                    #inner
                }
            }
        }
    }

    fn extract_unparse(
        &self,
        syan: &Path,
        generics: &Generics,
        ident: &Ident,
        nonce: u64,
        trait_path: &Path,
    ) -> TokenStream {
        let (tp_atom, trait_fullpath, generic_params, ty_generics) =
            atom_impl_header(generics, trait_path);
        proc_macro_error::append_dummy(quote! {
            impl< #generic_params > #trait_fullpath for #ident #ty_generics {
                fn unparse<__Syan_Emitter: #syan::parse::unparse::Emitter<#tp_atom>>(&self, _: &mut __Syan_Emitter) -> ::core::result::Result<(), <__Syan_Emitter as #syan::parse::unparse::Emitter<#tp_atom>>::Error> {
                    ::core::unimplemented!()
                }
            }
        });
        let mut where_predicates: Punctuated<WherePredicate, Token![,]> = Punctuated::new();

        let v_sink: Ident = parse_quote!(__syan_sink);
        let v_self: TokenStream = quote!(self);
        let mut substructs = Vec::new();
        let field_phantom: Ident = parse_quote!(_syan_phantom);
        let inner = self.extract_inner(ident, &v_self, |fields, variant| {
            let mut ret = quote!();
            let mut fields: VecDeque<_> = fields.iter().cloned().collect();

            while let Some((member, field_ident, field)) = fields.pop_front() {
                if field.has_default() {
                    continue;
                }

                let field_ty = &field.ty;
                if let Some((substruct, subfields)) = generate_substruct(
                    &member,
                    generics,
                    ident,
                    variant,
                    &field_ident,
                    &field_phantom,
                    &mut fields,
                    nonce,
                    true,
                ) {
                    // Mirror of the `Parse` side: `GroupedUnparse::unparse_with` writes the
                    // holder's delimiters around the content substruct. In syan's impls that is
                    // `Group<&Substruct, &O, &C>`, written by the group's own impls. The content
                    // type is a generic of the method, so `FieldTy: GroupedUnparse<Atom>` mentions
                    // none (never a recursion edge) and the substruct bound has a bare head.
                    // Nothing is cloned: the holder's delimiters are borrowed and the substruct
                    // borrows the fields.
                    let mut sub_ty_generics = generics.clone();
                    sub_ty_generics
                        .params
                        .insert(0, parse_quote!('syan_substruct_ref));
                    let slot_ty = quote! {
                        #{&substruct.ident}
                        #{sub_ty_generics.split_for_impl().1}
                    };
                    let grouped_unparse: Path =
                        parse_quote!(#syan::_imp::group::GroupedUnparse<#tp_atom>);
                    // Only a `#[group]` substruct's own reference can wrap a holder.
                    let holder_ty = peel_refs(field_ty);
                    ret.extend(quote! {
                        let __syan_slot = #{&substruct.ident} {
                            #(for subfield in &subfields) { #{&subfield.ident}, }
                            #field_phantom: ::core::marker::PhantomData
                        };
                        <#holder_ty as #grouped_unparse>::unparse_with(
                            #field_ident,
                            &__syan_slot,
                            #v_sink,
                        )?;
                    });

                    where_predicates.push(parse_quote!(#holder_ty: #grouped_unparse));
                    where_predicates
                        .push(parse_quote!(for<'syan_substruct_ref> #slot_ty: #trait_fullpath));
                    substructs.push(substruct);
                } else {
                    // Only a field that really is unparsed gets the bound. A `#[group(..)]` holder
                    // leaves through `GroupedUnparse`, covered by the two predicates pushed above;
                    // the extra `FieldTy: Unparse<Atom>` is not merely redundant but unsatisfiable
                    // at any atom for a holder like `Group<(), LParenTok, RParenTok>`, which has no
                    // generic `Unparse` impl.
                    let mut written_through = None;
                    match propagated(field, field_ty) {
                        None => {
                            let bound_ty = peel_refs(field_ty);
                            where_predicates.push(parse_quote!(#bound_ty: #trait_fullpath));
                        }
                        Some(propagation) => {
                            for bound_ty in propagation.tys() {
                                where_predicates.push(parse_quote!(#bound_ty: #trait_fullpath));
                            }
                            // `group`: the field's content, `Grouped::slot`, is written between
                            // the field's own delimiters through `GroupedUnparse`, not through
                            // `Group<T, O, C>: Unparse`, whose impls need the content and both
                            // delimiters bounded on their own. `GroupedUnparse` is not a trait the
                            // cycle goes through and asks nothing of the content, so the bound
                            // stays as written, and the content is covered by the bounds above.
                            if propagation.content.is_some() {
                                let grouped: Path = parse_quote!(#syan::nested::group::Grouped);
                                let grouped_unparse: Path =
                                    parse_quote!(#syan::_imp::group::GroupedUnparse<#tp_atom>);
                                // Only a `#[group]` substruct's own reference can wrap a group.
                                let group_ty = peel_refs(field_ty);
                                where_predicates.push(parse_quote!(#group_ty: #grouped_unparse));
                                written_through = Some(quote!(
                                    <#group_ty as #grouped_unparse>::unparse_with(
                                        #field_ident,
                                        <#group_ty as #grouped>::slot(#field_ident),
                                        #v_sink,
                                    )?;
                                ));
                            }
                        }
                    }
                    // Mirror `Parse`'s spacing check before the same field. An ordinary field gets
                    // no call: the parser accepts a separator or none there, so the sink chooses.
                    if let Some(spacing) = field_spacing(field) {
                        let method = match spacing {
                            Spacing::Joint => quote!(write_joint),
                            Spacing::Alone => quote!(write_alone),
                        };
                        ret.extend(quote!(
                            #syan::parse::unparse::Emitter::<#tp_atom>::#method(#v_sink)?;
                        ));
                    }
                    ret.extend(written_through.unwrap_or_else(
                        || quote!(<_ as #trait_fullpath>::unparse(#field_ident, #v_sink)?;),
                    ));
                }
            }
            quote! {
                #ret
                ::core::result::Result::Ok(())
            }
        });

        let substruct_defs = substruct_items(&substructs, |data_struct, generics, ident| {
            data_struct.extract_unparse(syan, generics, ident, nonce, trait_path)
        });
        append_user_where_predicates(&mut where_predicates, generics);
        quote! {
            #substruct_defs
            #[automatically_derived]
            impl< #generic_params > #trait_fullpath for #ident #ty_generics
            #(if !where_predicates.is_empty()) { where #where_predicates}
            {
                // Spelled in FULL (not the `__Syan_Emitter::Error` shorthand) so the impl survives
                // decycle's ranked-twin rewrite under `#[recurse]` — see `decycle_traits::Unparse`.
                fn unparse<__Syan_Emitter: #syan::parse::unparse::Emitter<#tp_atom>>(&self, #v_sink: &mut __Syan_Emitter) -> ::core::result::Result<(), <__Syan_Emitter as #syan::parse::unparse::Emitter<#tp_atom>>::Error> {
                    #inner
                }
            }
        }
    }

    fn extract_spanned(
        &self,
        syan: &Path,
        generics: &Generics,
        ident: &Ident,
        trait_path: &Path,
    ) -> TokenStream {
        let trait_fullpath: Path = trait_path.clone();
        let ty_generics = generics.split_for_impl().1;
        let mut generic_params = generics.params.clone();
        strip_param_defaults(&mut generic_params);
        let mut where_predicates: Punctuated<WherePredicate, token::Comma> = Punctuated::new();

        let tp_span: Ident = parse_quote!(__Syan_Span);

        add_spanned_param_predicates(&mut where_predicates, generics, syan, &tp_span);
        generic_params.push(parse_quote!(#tp_span: #syan::span::Span));
        proc_macro_error::append_dummy(quote! {
            impl< #generic_params > #trait_fullpath for #ident #ty_generics {
                type Span = #tp_span;

                fn span(&self) -> Self::Span {
                    ::core::unimplemented!()
                }
            }
        });

        let fields = self.all_fields();

        if fields.is_empty() {
            abort!(Span::call_site(), "no field exists");
        }
        let v_self: TokenStream = quote!(self);

        let span_impl = self.extract_inner(ident, &v_self, |fields, _variant| {
            // The span of each folded field, in order.
            let mut spans: Vec<TokenStream> = Vec::new();
            for (_, field_ident, field) in fields {
                if field.has_default() {
                    continue;
                }
                // Every folded field must report the impl's span type `__Syan_Span`. Constraining it
                // here pins the invented span param (fixes E0207 "unconstrained") and makes the
                // `Span::migrate(acc, Spanned::span(field))` fold type-check (fixes E0308) for
                // composite / bounded field types like `WithSpan<_, S>`. (For a bare unbounded type
                // param, add_spanned_param_predicates already adds the matching bound — harmless dup.)
                let field_ty = &field.ty;
                let spanned: Path = parse_quote!(#syan::span::Spanned<Span = #tp_span>);
                let mut span = quote!(#syan::span::Spanned::span(#field_ident));
                match propagated(field, field_ty) {
                    None => where_predicates.push(parse_quote!(#field_ty: #spanned)),
                    Some(propagation) => {
                        // Only what is listed: a group's content is not part of its span.
                        for bound_ty in &propagation.listed {
                            where_predicates.push(parse_quote!(#bound_ty: #spanned));
                        }
                        // `group`: a group's span is its delimiters', so the field itself is
                        // bounded `GroupedSpanned`, which asks nothing of the content and lets an
                        // alias keep its delimiters unspelled.
                        if propagation.content.is_some() {
                            let grouped_spanned: Path =
                                parse_quote!(#syan::_imp::group::GroupedSpanned);
                            where_predicates.push(parse_quote!(
                                #field_ty: #grouped_spanned<Span = #tp_span>
                            ));
                            span =
                                quote!(<#field_ty as #grouped_spanned>::group_span(#field_ident));
                        }
                    }
                }
                spans.push(span);
            }
            let ret = quote! {
                let __syan_span = <#tp_span as ::core::default::Default>::default();
                #(for span in &spans) {
                    let __syan_span = #syan::span::Span::migrate(__syan_span, #span);
                }
                __syan_span
            };
            ret
        });

        append_user_where_predicates(&mut where_predicates, generics);
        quote! {
            #[automatically_derived]
            impl <#generic_params> #trait_fullpath for #ident #ty_generics
            #(if !where_predicates.is_empty()){where #where_predicates}
            {
                type Span = #tp_span;

                fn span(&self) -> Self::Span {
                    #span_impl
                }
            }
        }
    }
}

fn map_fields_to_idents<'a>(
    fields: impl IntoIterator<Item = &'a Field>,
) -> Vec<(Member, Ident, &'a Field)> {
    fields
        .into_iter()
        .enumerate()
        .map(|(n, field)| {
            let ident = field
                .ident
                .clone()
                .unwrap_or_else(|| Ident::new(&format!("__syan_a{n}"), field.span()));
            let member = field.ident.clone().map(Member::Named).unwrap_or_else(|| {
                Member::Unnamed(Index {
                    index: n as u32,
                    span: field.span(),
                })
            });
            (member, ident, field)
        })
        .collect::<Vec<_>>()
}

/// One mapped field: its `Member` (for construction), the binding `Ident`, and the source `Field`.
type MappedField<'a> = (Member, Ident, &'a Field);
/// A variant paired with its mapped fields.
type VariantFields<'a> = (&'a Variant, Vec<MappedField<'a>>);

/// `(a, b,)` for tuple fields, `{a, b,}` for named fields, or nothing for a unit shape.
fn fields_pattern(shape: &Fields, fields: &[MappedField]) -> TokenStream {
    quote! {
        #(if let Fields::Unnamed(_) = shape) {
            (#(for (_, id, _) in fields) {#id,})
        }
        #(if let Fields::Named(_) = shape) {
            {#(for (_, id, _) in fields) {#id,}}
        }
    }
}

/// The number of leading fields that EVERY variant shares with identical parse behaviour — same member
/// (so the binding ident aligns for construction), type, and attributes. Drives the enum `Parse`
/// prefix-dedup. Zero when there are no variants, any variant is fieldless, or the first fields already
/// differ — in which case the derive keeps the per-variant backtracking scheme unchanged.
fn common_field_prefix_len(variants: &[VariantFields]) -> usize {
    let sig = |(m, _, f): &(Member, Ident, &Field)| -> String {
        let ty = &f.ty;
        let attrs: String = f
            .attrs
            .iter()
            .map(|a| quote!(#a).to_string())
            .collect::<Vec<_>>()
            .join(",");
        format!("{}|{}|{}", quote!(#m), quote!(#ty), attrs)
    };
    let Some(min_len) = variants.iter().map(|(_, fs)| fs.len()).min() else {
        return 0;
    };
    let mut lcp = 0;
    for i in 0..min_len {
        let s0 = sig(&variants[0].1[i]);
        if variants[1..].iter().any(|(_, fs)| sig(&fs[i]) != s0) {
            break;
        }
        lcp += 1;
    }
    lcp
}

impl Adt for DataStruct {
    fn all_fields(&self) -> Vec<&Field> {
        self.fields.iter().collect()
    }

    fn extract_parse_inner(
        &self,
        _syan: &Path,
        ident: &Ident,
        _tp_error_final: &Type,
        mut f: impl FnMut(&[(Member, Ident, &Field)], Option<&Ident>) -> TokenStream,
    ) -> TokenStream {
        let fields = map_fields_to_idents(&self.fields);
        let inner = f(&fields[..], None);
        quote! {
            #inner

            ::core::result::Result::Ok(
                #ident #{fields_pattern(&self.fields, &fields)}
            )
        }
    }

    fn extract_inner(
        &self,
        ident: &Ident,
        v_self: &TokenStream,
        mut f: impl FnMut(&[(Member, Ident, &Field)], Option<&Ident>) -> TokenStream,
    ) -> TokenStream {
        let fields = map_fields_to_idents(&self.fields);
        let inner = f(&fields[..], None);
        quote! {
            let #ident #{fields_pattern(&self.fields, &fields)} = #v_self;
            #inner
        }
    }
}

impl Adt for DataEnum {
    fn all_fields(&self) -> Vec<&Field> {
        self.variants.iter().flat_map(|v| &v.fields).collect()
    }

    fn extract_parse_inner(
        &self,
        syan: &Path,
        ident: &Ident,
        tp_error_final: &Type,
        mut f: impl FnMut(&[MappedField], Option<&Ident>) -> TokenStream,
    ) -> TokenStream {
        let variants: Vec<VariantFields> = self
            .variants
            .iter()
            .map(|v| (v, map_fields_to_idents(&v.fields)))
            .collect();

        let construct_of = |variant: &Variant, fields: &[MappedField]| -> TokenStream {
            quote! {
                #ident :: #{ &variant.ident } #{fields_pattern(&variant.fields, fields)}
            }
        };

        // **Prefix-dedup**: the length of the leading run of fields that EVERY variant shares (same
        // member + type + attrs, hence same parse + binding). When non-zero, those fields are parsed ONCE
        // up front instead of being re-parsed inside each variant's backtracking attempt (`E | E!`). When
        // zero (or <2 variants) — the common case, e.g. variants distinguished by their first token, incl.
        // every recurse-engine enum — codegen is the per-variant-`dup` scheme, unchanged.
        let lcp = common_field_prefix_len(&variants);
        // A `#[group]` holder and the fields it absorbs must not be split across the prefix/suffix
        // boundary. `generate_substruct` swallows the contiguous run of `#[group(..)]`-carrying
        // fields FOLLOWING the holder, and it can only see the fields in the slice it is handed —
        // so a prefix ending mid-run would parse the holder as an ordinary field up front and then
        // abort on its content with "Cannot find member ... in struct ...". Walk the split point
        // back out of any such run; at worst this reaches 0 and the per-variant scheme is used.
        let mut lcp = lcp;
        while lcp > 0
            && variants.iter().any(|(_, fs)| {
                fs.get(lcp)
                    .is_some_and(|(_, _, f)| f.find_group().is_some())
            })
        {
            lcp -= 1;
        }
        let lcp = lcp;

        if lcp == 0 || variants.len() < 2 {
            let blocks: Vec<TokenStream> = variants
                .iter()
                .map(|(variant, fields)| {
                    let inner = f(&fields[..], Some(&variant.ident));
                    let construct = construct_of(variant, fields);
                    let on_err = if ablate_no_aggregate() {
                        quote!( ::core::result::Result::Err(_err) => {} )
                    } else {
                        quote!( ::core::result::Result::Err(err) => { __syan_errors.push(err); } )
                    };
                    quote! {
                        match #syan::parse::ParseStream::dup(&mut *__syan_stream, |__syan_stream| {
                            #inner
                            ::core::result::Result::Ok(#construct)
                        }) {
                            #on_err
                            ok => { return ok; }
                        }
                    }
                })
                .collect();
            let errors_decl = (!ablate_no_aggregate())
                .then(|| quote!( let mut __syan_errors = ::std::vec::Vec::new(); ));
            let causes = if ablate_no_aggregate() {
                quote!(::std::vec::Vec::new())
            } else {
                quote!(__syan_errors)
            };
            return quote! {
                #errors_decl
                #(#blocks)*
                ::core::result::Result::Err(
                    <#tp_error_final as #syan::error::Error>::from_alternatives(#causes)
                )
            };
        }

        // ── factored: parse the shared prefix once, branch on the per-variant suffix ──
        // The whole thing runs in one outer `dup` so a total failure still rewinds the stream (preserving
        // the "enum parse rewinds on failure" property of the per-variant scheme); the prefix is parsed
        // once inside it, and each non-empty suffix gets its own inner `dup` so a failed variant rewinds
        // only the suffix and the next variant is tried from the post-prefix position.
        // The prefix is parsed ONCE for all variants, so its substructs belong to no single
        // variant and must not be named after one.
        let prefix_parse = f(&variants[0].1[..lcp], None);

        // A variant whose fields are exactly the prefix is an unconditional fallback (empty suffix); the
        // FIRST such variant ends the chain (later variants are unreachable). It becomes the closure's tail
        // `Ok(..)`; the variants before it each get a suffix `dup` and `return` on success. With a fallback
        // a failed suffix is discarded; without one the suffix errors are collected for aggregation.
        let fallback = variants.iter().position(|(_, fs)| fs.len() == lcp);
        let tried = &variants[..fallback.unwrap_or(variants.len())];
        let has_fallback = fallback.is_some();

        let branches: Vec<TokenStream> = tried
            .iter()
            .map(|(variant, fields)| {
                let construct = construct_of(variant, fields);
                let suffix = &fields[lcp..]; // non-empty (the first empty one is the fallback, excluded)
                let suffix_parse = f(suffix, Some(&variant.ident));
                let suffix_ids: Vec<&Ident> = suffix.iter().map(|(_, id, _)| id).collect();
                let on_err = if has_fallback || ablate_no_aggregate() {
                    quote!( ::core::result::Result::Err(_) => {} )
                } else {
                    quote!( ::core::result::Result::Err(err) => { __syan_errors.push(err); } )
                };
                quote! {
                    // Turbofish pins the suffix `dup`'s error type (a discarded `Err(_)` arm wouldn't).
                    match #syan::parse::ParseStream::dup::<_, #tp_error_final, _>(
                        &mut *__syan_stream,
                        |__syan_stream| {
                            #suffix_parse
                            ::core::result::Result::Ok((#(#suffix_ids,)*))
                        },
                    ) {
                        ::core::result::Result::Ok((#(#suffix_ids,)*)) => {
                            return ::core::result::Result::Ok(#construct);
                        }
                        #on_err
                    }
                }
            })
            .collect();

        let tail = match fallback {
            Some(i) => {
                let (variant, fields) = &variants[i];
                let construct = construct_of(variant, fields);
                quote!( ::core::result::Result::Ok(#construct) )
            }
            None if ablate_no_aggregate() => quote! {
                ::core::result::Result::Err(
                    <#tp_error_final as #syan::error::Error>::from_alternatives(::std::vec::Vec::new())
                )
            },
            None => quote! {
                ::core::result::Result::Err(
                    <#tp_error_final as #syan::error::Error>::from_alternatives(__syan_errors)
                )
            },
        };
        let errors_decl = (!has_fallback && !ablate_no_aggregate())
            .then(|| quote!( let mut __syan_errors = ::std::vec::Vec::new(); ));
        quote! {
            #syan::parse::ParseStream::dup(&mut *__syan_stream, |__syan_stream| {
                #prefix_parse
                #errors_decl
                #(#branches)*
                #tail
            })
        }
    }

    fn extract_inner(
        &self,
        ident: &Ident,
        v_self: &TokenStream,
        mut f: impl FnMut(&[(Member, Ident, &Field)], Option<&Ident>) -> TokenStream,
    ) -> TokenStream {
        let variants = self.variants.iter().map(|v| {
            let fields = map_fields_to_idents(&v.fields);
            let inner = f(&fields[..], Some(&v.ident));
            (v, fields, inner)
        });
        quote! {
            match #v_self {
                #(for (variant, fields, inner) in variants) {
                    #ident :: #{ &variant.ident } #{fields_pattern(&variant.fields, &fields)} => {
                        #inner
                    }
                }
            }
        }
    }
}
