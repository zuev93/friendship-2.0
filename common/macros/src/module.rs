use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::{parse_macro_input, Fields, Ident, ItemStruct, Meta, Path};

struct ModuleAttr {
    task_id: Path,
    error: Path,
}

struct Dependency {
    field_name: Ident,
    watch_path: Path,
}

fn parse_module_attr_from_tokens(attr: TokenStream) -> syn::Result<ModuleAttr> {
    let mut task_id = None;
    let mut error = None;

    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("task_id") {
            meta.input.parse::<syn::Token![=]>()?;
            task_id = Some(meta.input.parse::<Path>()?);
            Ok(())
        } else if meta.path.is_ident("error") {
            meta.input.parse::<syn::Token![=]>()?;
            error = Some(meta.input.parse::<Path>()?);
            Ok(())
        } else {
            Err(meta.error("expected task_id or error"))
        }
    });

    syn::parse::Parser::parse(parser, attr)?;

    Ok(ModuleAttr {
        task_id: task_id
            .ok_or_else(|| syn::Error::new(proc_macro2::Span::call_site(), "missing task_id"))?,
        error: error
            .ok_or_else(|| syn::Error::new(proc_macro2::Span::call_site(), "missing error"))?,
    })
}

fn parse_dependencies(fields: &Fields) -> syn::Result<Vec<Dependency>> {
    let mut deps = Vec::new();

    if let Fields::Named(ref named) = fields {
        for field in &named.named {
            for attr in &field.attrs {
                if attr.path().is_ident("dep") {
                    let watch_path: Path = match &attr.meta {
                        Meta::List(list) => list.parse_args()?,
                        _ => return Err(syn::Error::new_spanned(attr, "expected #[dep(PATH)]")),
                    };

                    deps.push(Dependency {
                        field_name: field.ident.clone().unwrap(),
                        watch_path,
                    });
                }
            }
        }
    }

    Ok(deps)
}

fn strip_dep_attrs(mut input: ItemStruct) -> ItemStruct {
    if let Fields::Named(ref mut named) = input.fields {
        for field in &mut named.named {
            field.attrs.retain(|attr| !attr.path().is_ident("dep"));
        }
    }
    input
}

fn to_snake_case(s: &str) -> String {
    let mut result = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                result.push('_');
            }
            result.push(c.to_lowercase().next().unwrap());
        } else {
            result.push(c);
        }
    }
    result
}

pub fn module_impl(attr: TokenStream, item: TokenStream) -> TokenStream {
    let attr = match parse_module_attr_from_tokens(attr) {
        Ok(a) => a,
        Err(e) => return e.to_compile_error().into(),
    };
    let mut input = parse_macro_input!(item as ItemStruct);

    let struct_name = input.ident.clone();
    let deps = match parse_dependencies(&input.fields) {
        Ok(d) => d,
        Err(e) => return e.to_compile_error().into(),
    };

    let task_id = &attr.task_id;
    let error = &attr.error;
    let task_name = format_ident!("{}_task", to_snake_case(&struct_name.to_string()));

    let receiver_names: Vec<Ident> = deps
        .iter()
        .map(|d| format_ident!("{}_rcv", d.field_name))
        .collect();

    let watch_paths: Vec<Path> = deps.iter().map(|d| d.watch_path.clone()).collect();
    let field_names: Vec<Ident> = deps.iter().map(|d| d.field_name.clone()).collect();

    let select_fn = format_ident!("select{}", deps.len());
    let either_variants: Vec<Ident> = match deps.len() {
        1 => vec![format_ident!("First")],
        2 => vec![format_ident!("First"), format_ident!("Second")],
        3 => vec![
            format_ident!("First"),
            format_ident!("Second"),
            format_ident!("Third"),
        ],
        4 => vec![
            format_ident!("First"),
            format_ident!("Second"),
            format_ident!("Third"),
            format_ident!("Fourth"),
        ],
        5 => vec![
            format_ident!("First"),
            format_ident!("Second"),
            format_ident!("Third"),
            format_ident!("Fourth"),
            format_ident!("Fifth"),
        ],
        6 => vec![
            format_ident!("First"),
            format_ident!("Second"),
            format_ident!("Third"),
            format_ident!("Fourth"),
            format_ident!("Fifth"),
            format_ident!("Sixth"),
        ],
        _ => {
            return syn::Error::new(
                proc_macro2::Span::call_site(),
                "module supports 1-6 dependencies",
            )
            .to_compile_error()
            .into()
        }
    };

    let either_type = if deps.len() == 1 {
        quote! { embassy_futures::select::Either }
    } else {
        let name = format_ident!("Either{}", deps.len());
        quote! { embassy_futures::select::#name }
    };

    let match_arms: Vec<_> = either_variants
        .iter()
        .zip(field_names.iter())
        .map(|(variant, field)| {
            quote! {
                #either_type::#variant(val) => {
                    module.#field = val;
                }
            }
        })
        .collect();

    let input_stripped = strip_dep_attrs(input);

    let expanded = quote! {
        #input_stripped

        impl common::module::Module for #struct_name {
            type Error = #error;

            fn update(&mut self) -> impl core::future::Future<Output = Result<(), Self::Error>> + Send {
                Self::update(self)
            }
        }

        impl common::module::Spawnable for #struct_name {
            fn spawn_tasks(self, spawner: embassy_executor::SendSpawner) {
                static MODULE: static_cell::StaticCell<
                    embassy_sync::mutex::Mutex<common::PlatformMutex, #struct_name>
                > = static_cell::StaticCell::new();
                let mutex = MODULE.init(embassy_sync::mutex::Mutex::new(self));
                spawner.spawn(#task_name(mutex).unwrap());
            }
        }

        #[druzhba_macros::instrumented(#task_id)]
        #[embassy_executor::task]
        async fn #task_name(
            mutex: &'static embassy_sync::mutex::Mutex<common::PlatformMutex, #struct_name>
        ) {
            #(
                let mut #receiver_names = #watch_paths.receiver().unwrap();
            )*

            loop {
                {
                    let mut module = mutex.lock().await;
                    match embassy_futures::select::#select_fn(
                        #(
                            #receiver_names.changed()
                        ),*
                    ).await {
                        #(#match_arms)*
                    }
                    if let Err(e) = common::module::Module::update(&mut *module).await {
                        defmt::error!("Module update error: {}", e);
                    }
                }
            }
        }
    };

    TokenStream::from(expanded)
}
