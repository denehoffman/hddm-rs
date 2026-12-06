use proc_macro::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Fields, GenericArgument, PathArguments, Type, parse_macro_input};

#[proc_macro_derive(HddmWrite, attributes(hddm))]
pub fn derive_hddm_write(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_hddm_write(input).into()
}

fn outer_type_name(ty: &syn::Type) -> Option<String> {
    let syn::Type::Path(path) = ty else {
        return None;
    };

    path.path.segments.last().map(|seg| seg.ident.to_string())
}

fn is_primitive_type(ty: &syn::Type) -> bool {
    let Some(name) = outer_type_name(ty) else {
        return false;
    };
    matches!(
        name.as_str(),
        "i32"
            | "u32"
            | "i64"
            | "u64"
            | "f32"
            | "f64"
            | "bool"
            | "String"
            | "HddmString"
            | "Particle"
    )
}
fn field_kind(field: &syn::Field) -> FieldKind {
    match outer_type_name(&field.ty).as_deref() {
        Some("Option") if wraps_vec(&field.ty) => FieldKind::OptionalList,
        Some("Option") => FieldKind::OptionalLink,
        Some("Vec") => FieldKind::List,
        _ if is_primitive_type(&field.ty) => FieldKind::Attr,
        _ => FieldKind::RequiredLink,
    }
}

fn wraps_vec(ty: &Type) -> bool {
    let Type::Path(path) = ty else {
        return false;
    };
    let Some(segment) = path.path.segments.last() else {
        return false;
    };
    let PathArguments::AngleBracketed(args) = &segment.arguments else {
        return false;
    };
    let Some(GenericArgument::Type(Type::Path(inner))) = args.args.first() else {
        return false;
    };
    inner.path.segments.last().is_some_and(|segment| {
        segment.ident == "Vec" && matches!(segment.arguments, PathArguments::AngleBracketed(_))
    })
}

enum FieldKind {
    Attr,
    OptionalLink,
    RequiredLink,
    List,
    OptionalList,
}

fn expand_hddm_write(input: DeriveInput) -> proc_macro2::TokenStream {
    let name = input.ident;
    let Data::Struct(data) = input.data else {
        return quote! {
            compile_error!("HddmWrite can only be derived for structs");
        };
    };

    let Fields::Named(fields) = data.fields else {
        return quote! {
            compile_error!("HddmWrite can only be derived for structs with named fields");
        };
    };

    let writes = fields.named.iter().map(|field| {
        let ident = field.ident.as_ref().unwrap();
        match field_kind(field) {
            FieldKind::Attr => quote! {
                ::hddm::HddmPrimitiveWrite::write_primitive(&self.#ident, __hddm_writer)?;
            },
            FieldKind::OptionalLink => quote! {
                __hddm_writer.write_link(&self.#ident)?;
            },
            FieldKind::RequiredLink => quote! {
                __hddm_writer.write_required_link(&self.#ident)?;
            },
            FieldKind::List => quote! {
                __hddm_writer.write_list(&self.#ident)?;
            },
            FieldKind::OptionalList => quote! {
                __hddm_writer.write_optional_list(self.#ident.as_deref())?;
            },
        }
    });

    quote! {
        impl ::hddm::HddmWrite for #name {
            fn write_contents<W: std::io::Write>(&self, __hddm_writer: &mut ::hddm::HddmWriter<W>) -> ::hddm::HddmResult<()> {
                #(#writes)*
                Ok(())
            }
        }
    }
}

#[proc_macro_derive(HddmRead, attributes(hddm))]
pub fn derive_hddm_read(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_hddm_read(input).into()
}

fn expand_hddm_read(input: DeriveInput) -> proc_macro2::TokenStream {
    let name = input.ident;
    let Data::Struct(data) = input.data else {
        return quote! {
            compile_error!("HddmRead can only be derived for structs");
        };
    };

    let Fields::Named(fields) = data.fields else {
        return quote! {
            compile_error!("HddmWrite can only be derived for structs with named fields");
        };
    };

    let reads = fields.named.iter().map(|field| {
        let ident = field.ident.as_ref().unwrap();
        match field_kind(field) {
            FieldKind::Attr => quote! {
                #ident: ::hddm::HddmPrimitiveRead::read_primitive(__hddm_reader)?,
            },
            FieldKind::OptionalLink => quote! {
                #ident: __hddm_reader.read_link()?,
            },
            FieldKind::RequiredLink => quote! {
                #ident: __hddm_reader.read_required_link()?,
            },
            FieldKind::List => quote! {
                #ident: __hddm_reader.read_list()?,
            },
            FieldKind::OptionalList => quote! {
                #ident: __hddm_reader.read_optional_list()?,
            },
        }
    });

    let planned_initializers = fields.named.iter().map(|field| {
        let ident = field.ident.as_ref().unwrap();
        match field_kind(field) {
            FieldKind::Attr
            | FieldKind::OptionalLink
            | FieldKind::OptionalList
            | FieldKind::RequiredLink => {
                quote! { let mut #ident = None; }
            }
            FieldKind::List => quote! { let mut #ident = Vec::new(); },
        }
    });
    let planned_attributes: Vec<_> = fields
        .named
        .iter()
        .filter(|field| matches!(field_kind(field), FieldKind::Attr))
        .enumerate()
        .map(|(index, field)| {
            let ident = field.ident.as_ref().unwrap();
            quote! {
                #index => {
                    #ident = Some(::hddm::HddmPrimitiveRead::read_primitive(__hddm_reader)?);
                }
            }
        })
        .collect();
    let read_planned_attributes = (!planned_attributes.is_empty()).then(|| quote! {
        for &__hddm_attribute in &__hddm_plan.attribute_order {
            match __hddm_attribute {
                #(#planned_attributes)*
                _ => {
                    return Err(::hddm::HddmError::FormatError(format!("unexpected HDDM attribute index {}", __hddm_attribute)));
                }
            }
        }
    });
    let mut child_index = 0usize;
    let planned_matches = fields.named.iter().filter_map(|field| {
        let ident = field.ident.as_ref().unwrap();
        match field_kind(field) {
            FieldKind::Attr => None,
            FieldKind::OptionalLink => {
                let index = child_index;
                child_index += 1;
                Some(quote! {
                ::hddm::ChildPlan::Decode {
                    generated_index: #index,
                    plan: __hddm_child_plan,
                    ..
                } => {
                        #ident = __hddm_reader.read_link_planned(__hddm_child_plan)?;
                    }
                })
            }
            FieldKind::RequiredLink => {
                let index = child_index;
                child_index += 1;
                Some(quote! {
                ::hddm::ChildPlan::Decode {
                    generated_index: #index,
                    plan: __hddm_child_plan,
                    ..
                } => {
                        #ident = Some(__hddm_reader.read_required_link_planned(__hddm_child_plan)?);
                    }
                })
            }
            FieldKind::List => {
                let index = child_index;
                child_index += 1;
                Some(quote! {
                ::hddm::ChildPlan::Decode {
                    generated_index: #index,
                    plan: __hddm_child_plan,
                    ..
                } => {
                        #ident = __hddm_reader.read_list_planned(__hddm_child_plan)?;
                    }
                })
            }
            FieldKind::OptionalList => {
                let index = child_index;
                child_index += 1;
                Some(quote! {
                    ::hddm::ChildPlan::Decode {
                        generated_index: #index,
                        plan: __hddm_child_plan,
                        ..
                    } => {
                        #ident = __hddm_reader.read_optional_list_planned(__hddm_child_plan)?;
                    }
                })
            }
        }
    });
    let field_names = fields.named.iter().map(|field| {
        let ident = field.ident.as_ref().unwrap();
        match field_kind(field) {
            FieldKind::Attr => quote! {
                #ident: #ident.ok_or_else(|| {
                    ::hddm::HddmError::FormatError(
                        concat!("missing HDDM attribute `", stringify!(#ident), "`").to_string())
                })?
            },
            FieldKind::RequiredLink => quote! {
                #ident: #ident.ok_or_else(|| {
                    ::hddm::HddmError::FormatError(
                        concat!("missing required HDDM child `", stringify!(#ident), "`").to_string())
                })?
            },
            _ => quote! {
                #ident
            },
        }
    });

    quote! {
        impl ::hddm::HddmRead for #name {
            fn read_contents(__hddm_reader: &mut ::hddm::ElementReader) -> ::hddm::HddmResult<Self> {
                Ok(Self {
                    #(#reads)*
                })
            }
        }
        impl ::hddm::HddmReadPlanned for #name {
            fn read_contents_planned(
                __hddm_reader: &mut ::hddm::ElementReader,
                __hddm_plan: &::hddm::ElementPlan,
            ) -> ::hddm::HddmResult<Self> {
                #(#planned_initializers)*
                #read_planned_attributes

                for __hddm_child in &__hddm_plan.children {
                    match __hddm_child {
                        #(#planned_matches)*
                        ::hddm::ChildPlan::Skip { .. } => {
                            __hddm_reader.skip_element()?;
                        }
                        ::hddm::ChildPlan::Decode { generated_index, .. } => {
                            return Err(::hddm::HddmError::FormatError(format!("unexpected HDDM child index {generated_index}"
                            )));
                        }
                    }
                }

                Ok(Self {
                    #(#field_names,)*
                })

            }

        }
    }
}
