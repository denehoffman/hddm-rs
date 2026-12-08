use std::collections::HashSet;

use anyhow::bail;
use hddm::header::{ElementDef, HddmModel, format_canonical_model, is_hddm_type};
use heck::{ToSnakeCase, ToUpperCamelCase};
use indexmap::IndexMap;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

fn raw_string_literal(s: &str) -> proc_macro2::TokenStream {
    let mut hashes = 1;
    while s.contains(&"#".repeat(hashes)) {
        hashes += 1;
    }
    let delim = "#".repeat(hashes);
    let lit = format!(r#"r{delim}"{s}"{delim}"#);
    lit.parse().unwrap()
}

pub fn generate_rust(model: &HddmModel, model_text: &str) -> anyhow::Result<String> {
    if model.root.name != "HDDM" {
        bail!("expected an HDDM root element");
    }
    let mut structs = IndexMap::new();
    collect_unique_structs(&model.root, &mut structs)?;

    let mut used: HashSet<_> = ["Hddm", "Root", "Vec", "Some", "None", "Ok", "Err"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let names: IndexMap<_, _> = structs
        .keys()
        .map(|&name| {
            let ident = if name == "HDDM" {
                format_ident!("Hddm")
            } else {
                allocate_ident(name.to_upper_camel_case(), "Element", &mut used)
            };
            (name, ident)
        })
        .collect();
    let generated = structs.values().map(|elem| generate_struct(elem, &names));

    let hddm_class = model.class_name.as_deref().unwrap_or("");
    let model_lit = raw_string_literal(&format_canonical_model(model_text)?);
    let class_lit = proc_macro2::Literal::string(hddm_class);
    let root_ident = &names[model.root.name.as_str()];

    let tokens = quote! {
        #[allow(dead_code)]
        pub const MODEL: &str = #model_lit;
        #[allow(dead_code)]
        pub const HDDM_CLASS: &str = #class_lit;
        #[allow(dead_code)]
        pub type Root = #root_ident;

        #(#generated)*

        #[allow(dead_code)]
        pub fn open<P: AsRef<std::path::Path>>(path: P) -> ::hddm::HddmResult<::hddm::HddmFileReader> {
            ::hddm::HddmFileReader::open(path)
        }
        #[allow(dead_code)]
        pub fn create<P: AsRef<std::path::Path>>(path: P) -> ::hddm::HddmResult<::hddm::HddmFileWriter> {
            ::hddm::HddmFile::create(path, MODEL)
        }
        #[allow(dead_code)]
        pub fn from_reader<R: ::std::io::Read>(source: R) -> ::hddm::HddmResult<::hddm::HddmStreamReader<::std::io::BufReader<R>>> {
            ::hddm::HddmStreamReader::from_reader(source)
        }
        #[allow(dead_code)]
        pub fn from_bufread<R: ::std::io::BufRead>(source: R) -> ::hddm::HddmResult<::hddm::HddmStreamReader<R>> {
            ::hddm::HddmStreamReader::from_bufread(source)
        }
        #[allow(dead_code)]
        pub fn from_writer<W: ::std::io::Write>(sink: W) -> ::hddm::HddmResult<::hddm::HddmStreamWriter<W>> {
            ::hddm::HddmStreamWriter::from_writer(sink, MODEL)
        }
        #[allow(dead_code)]
        pub fn append<P: AsRef<std::path::Path>>(path: P) -> ::hddm::HddmResult<::hddm::HddmFileWriter> {
            ::hddm::HddmFile::append_for::<Root>(path)
        }

        impl ::hddm::HddmSchema for #root_ident {
            fn model_text() -> &'static str {
                MODEL
            }
            fn hddm_class() -> &'static str {
                HDDM_CLASS
            }
            fn model() -> &'static ::hddm::HddmModel {
                static MODEL_PARSED: std::sync::OnceLock<::hddm::HddmModel> = std::sync::OnceLock::new();
                MODEL_PARSED.get_or_init(|| {
                    ::hddm::header::read_hddm_header_from_bytes(MODEL.as_bytes())
                        .expect("generated HDDM model should parse")
                        .0
                })
            }
        }
    };

    let file = syn::parse_file(&tokens.to_string())?;
    Ok(prettyplease::unparse(&file))
}

fn collect_unique_structs<'a>(
    elem: &'a ElementDef,
    out: &mut IndexMap<&'a str, &'a ElementDef>,
) -> anyhow::Result<()> {
    validate_element(elem)?;
    for child in &elem.children {
        collect_unique_structs(child, out)?;
    }

    let name = elem.name.as_str();
    if let Some(existing) = out.get(&name) {
        if !same_struct_shape(existing, elem) {
            bail!("HDDM element `{name}` is declared with incompatible record shapes");
        }
    } else {
        out.insert(name, elem);
    }

    Ok(())
}

fn validate_element(elem: &ElementDef) -> anyhow::Result<()> {
    let parse = |name: &str, value: &str| -> anyhow::Result<u32> {
        let Ok(count) = value.trim().parse::<u32>() else {
            bail!("invalid {name} `{value}` on HDDM element `{}`", elem.name);
        };
        Ok(count)
    };
    let min = elem
        .min_occurs
        .as_deref()
        .map_or(Ok(1), |min| parse("minOccurs", min))?;
    let max = match elem.max_occurs.as_deref().map(str::trim) {
        None => 1,
        Some("unbounded") => i32::MAX as u32,
        Some(max) => parse("maxOccurs", max)?,
    };
    if max == 0 || min > max || max > i32::MAX as u32 {
        bail!(
            "invalid occurrence range {min}..={max} on HDDM element `{}`",
            elem.name
        );
    }
    if elem.name == "HDDM" && (min != 1 || max != 1) {
        bail!("the HDDM root must occur once per record");
    }
    for attr in &elem.attributes {
        if !is_hddm_type(&attr.ty) {
            bail!(
                "unsupported HDDM type `{}` for `{}.{}`",
                attr.ty,
                elem.name,
                attr.name
            );
        }
    }
    let mut children = HashSet::new();
    for child in &elem.children {
        if !children.insert(child.name.as_str()) {
            bail!(
                "duplicate child `{}` in HDDM element `{}`",
                child.name,
                elem.name
            );
        }
    }
    Ok(())
}

fn same_struct_shape(a: &ElementDef, b: &ElementDef) -> bool {
    a.name == b.name
        && a.attributes.len() == b.attributes.len()
        && a.attributes.iter().all(|attr| b.attributes.contains(attr))
        && a.children.len() == b.children.len()
        && a.children
            .iter()
            .zip(&b.children)
            .all(|(ac, bc)| ac.name == bc.name && ac.is_repeated() == bc.is_repeated())
}
fn generate_struct(elem: &ElementDef, names: &IndexMap<&str, Ident>) -> TokenStream {
    let name = &names[elem.name.as_str()];
    let mut used = HashSet::new();
    let mut attributes: Vec<_> = elem.attributes.iter().collect();
    attributes.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    let attr_fields: Vec<_> = attributes
        .into_iter()
        .map(|attr| {
            let field = allocate_ident(attr.name.to_snake_case(), "field", &mut used);
            let ty = rust_type(&attr.ty);
            quote! {
                pub #field: #ty,
            }
        })
        .collect();

    let child_fields = elem.children.iter().map(|child| {
        let field = allocate_ident(child.name.to_snake_case(), "field", &mut used);
        let child_ty = &names[child.name.as_str()];
        let ty = if child.is_repeated() {
            quote! { ::std::option::Option<::std::vec::Vec<#child_ty>> }
        } else {
            quote! { ::std::option::Option<#child_ty> }
        };

        quote! {
            pub #field: #ty,
        }
    });

    quote! {
        #[allow(dead_code)]
        #[allow(non_snake_case)]
        #[allow(non_camel_case_types)]
        #[derive(Debug, Clone, PartialEq, ::hddm::HddmRead, ::hddm::HddmWrite)]
        pub struct #name {
            #(#attr_fields)*
            #(#child_fields)*
        }
    }
}

fn allocate_ident(preferred: String, fallback: &str, used: &mut HashSet<String>) -> Ident {
    let base = [
        preferred.clone(),
        format!("{preferred}_"),
        format!("_{preferred}"),
    ]
    .into_iter()
    .find(|candidate| candidate != "gen" && syn::parse_str::<Ident>(candidate).is_ok())
    .unwrap_or_else(|| fallback.to_owned());
    let ident = format_ident!("{base}");
    if used.insert(ident.to_string()) {
        return ident;
    }
    let mut suffix = 2;
    loop {
        let ident = format_ident!("{base}_{suffix}");
        if used.insert(ident.to_string()) {
            return ident;
        }
        suffix += 1;
    }
}

fn rust_type(ty: &str) -> TokenStream {
    match ty {
        "int" => quote! { i32 },
        "long" => quote! { i64 },
        "float" => quote! { f32 },
        "double" => quote! { f64 },
        "boolean" => quote! { bool },
        "string" | "anyURI" => quote! { ::hddm::HddmString },
        "Particle_t" => quote! { ::hddm::Particle },
        _ => unreachable!("attribute types are checked before generation"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generate(template: &str) -> anyhow::Result<String> {
        let (model, _) = hddm::header::read_hddm_header_from_bytes(template.as_bytes())?;
        generate_rust(&model, template)
    }

    #[test]
    fn generates_links_and_bounded_lists_that_can_be_absent() -> anyhow::Result<()> {
        let output = generate(
            "<HDDM class='b'><event><measurement maxOccurs='2' value='double'/></event></HDDM>",
        )?;
        assert!(output.contains("pub event: ::std::option::Option<Event>"));
        assert!(output.contains("Option<::std::vec::Vec<Measurement>>"));
        Ok(())
    }

    #[test]
    fn generates_bindings_from_native_headers_with_unescaped_fixed_metadata() -> anyhow::Result<()>
    {
        let output = generate("<HDDM class=\"x\"><value comment=\"a & b\" x=\"int\" /></HDDM>")?;
        assert!(output.contains("comment=\"a &amp; b\""));
        assert!(output.contains("pub x: i32"));
        Ok(())
    }

    #[test]
    fn disambiguates_rust_names_without_mixing_up_xml_elements() -> anyhow::Result<()> {
        let output = generate(
            "<HDDM class='names'><event fooBar='int' foo_bar='double' gen='int' type='string'>\
             <fooBar x='int'/><foo_bar y='double'/><root/><vec/><_1/></event></HDDM>",
        )?;
        assert!(output.contains("pub struct FooBar {"));
        assert!(output.contains("pub struct FooBar_2 {"));
        assert!(output.contains("pub foo_bar: i32"));
        assert!(output.contains("pub foo_bar_2: f64"));
        assert!(output.contains("pub foo_bar_3: ::std::option::Option<FooBar>"));
        assert!(output.contains("pub foo_bar_4: ::std::option::Option<FooBar_2>"));
        assert!(output.contains("pub gen_: i32"));
        assert!(output.contains("pub type_: ::hddm::HddmString"));
        assert!(output.contains("pub struct Root_2"));
        assert!(output.contains("pub struct Vec_2"));
        assert!(output.contains("pub struct _1"));
        Ok(())
    }

    #[test]
    fn reports_invalid_bounds_and_conflicting_shapes_during_generation() {
        for (template, message) in [
            (
                "<HDDM class='b'><event maxOccurs='many'/></HDDM>",
                "invalid maxOccurs",
            ),
            (
                "<HDDM class='b'><event minOccurs='3' maxOccurs='2'/></HDDM>",
                "invalid occurrence range",
            ),
            (
                "<HDDM class='b'><event/><event/></HDDM>",
                "duplicate child `event`",
            ),
            (
                "<HDDM class='b'><left><event x='int'/></left><right><event y='int'/></right></HDDM>",
                "HDDM element `event` is declared with incompatible record shapes",
            ),
        ] {
            assert!(
                generate(template)
                    .unwrap_err()
                    .to_string()
                    .contains(message)
            );
        }
    }
}
