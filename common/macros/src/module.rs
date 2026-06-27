use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::{parse_macro_input, Fields, Ident, ItemStruct, Meta, Path};

struct ModuleAttr {
    task_id: Option<Path>,
    error: Path,
    skip_spawnable: bool,
}

struct Dependency {
    field_name: Ident,
    watch_path: Path,
}

fn parse_module_attr_from_tokens(attr: TokenStream) -> syn::Result<ModuleAttr> {
    let mut task_id = None;
    let mut error = None;
    let mut skip_spawnable = false;

    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("task_id") {
            meta.input.parse::<syn::Token![=]>()?;
            task_id = Some(meta.input.parse::<Path>()?);
            Ok(())
        } else if meta.path.is_ident("error") {
            meta.input.parse::<syn::Token![=]>()?;
            error = Some(meta.input.parse::<Path>()?);
            Ok(())
        } else if meta.path.is_ident("skip_spawnable") {
            skip_spawnable = true;
            Ok(())
        } else {
            Err(meta.error("expected task_id, error, or skip_spawnable"))
        }
    });

    syn::parse::Parser::parse(parser, attr)?;

    Ok(ModuleAttr {
        task_id,
        error: error
            .ok_or_else(|| syn::Error::new(proc_macro2::Span::call_site(), "missing error"))?,
        skip_spawnable,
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

fn parse_submodules(fields: &Fields) -> syn::Result<Vec<Ident>> {
    let mut submodules = Vec::new();

    if let Fields::Named(ref named) = fields {
        for field in &named.named {
            for attr in &field.attrs {
                if attr.path().is_ident("submodule") {
                    submodules.push(field.ident.clone().unwrap());
                }
            }
        }
    }

    Ok(submodules)
}

fn strip_dep_and_submodule_attrs(mut input: ItemStruct) -> ItemStruct {
    if let Fields::Named(ref mut named) = input.fields {
        for field in &mut named.named {
            field
                .attrs
                .retain(|attr| !attr.path().is_ident("dep") && !attr.path().is_ident("submodule"));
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

fn either_variants(n: usize) -> Vec<Ident> {
    let names = match n {
        1 => vec!["First"],
        2 => vec!["First", "Second"],
        3 => vec!["First", "Second", "Third"],
        4 => vec!["First", "Second", "Third", "Fourth"],
        5 => vec!["First", "Second", "Third", "Fourth", "Fifth"],
        6 => vec!["First", "Second", "Third", "Fourth", "Fifth", "Sixth"],
        _ => panic!("either_variants supports 1-6, got {}", n),
    };
    names
        .into_iter()
        .map(|name| format_ident!("{}", name))
        .collect()
}

fn either_type(n: usize) -> TokenStream2 {
    if n <= 2 {
        quote! { embassy_futures::select::Either }
    } else {
        let name = format_ident!("Either{}", n);
        quote! { embassy_futures::select::#name }
    }
}

fn generate_select_block(deps: &[Dependency], receiver_names: &[Ident]) -> TokenStream2 {
    let n = deps.len();

    if n <= 6 {
        let select_fn = if n <= 2 {
            quote! { embassy_futures::select::select }
        } else {
            let name = format_ident!("select{}", n);
            quote! { embassy_futures::select::#name }
        };

        let et = either_type(n);
        let variants = either_variants(n);
        let field_names: Vec<&Ident> = deps.iter().map(|d| &d.field_name).collect();

        let match_arms: Vec<_> = variants
            .iter()
            .zip(field_names.iter())
            .map(|(variant, field)| {
                quote! {
                    #et::#variant(val) => {
                        module.#field = val;
                    }
                }
            })
            .collect();

        quote! {
            match #select_fn(
                #(
                    #receiver_names.changed()
                ),*
            ).await {
                #(#match_arms)*
            }
        }
    } else {
        let first6_deps = &deps[0..6];
        let first6_rcv = &receiver_names[0..6];
        let rest_deps = &deps[6..];
        let rest_rcv = &receiver_names[6..];
        let rest_n = rest_deps.len();

        let inner_a = quote! {
            embassy_futures::select::select6(
                #(#first6_rcv.changed()),*
            )
        };

        let inner_b = if rest_n == 1 {
            let r = &rest_rcv[0];
            quote! { #r.changed() }
        } else {
            let name = format_ident!("select{}", rest_n);
            quote! {
                embassy_futures::select::#name(
                    #(#rest_rcv.changed()),*
                )
            }
        };

        let et6 = quote! { embassy_futures::select::Either6 };
        let variants6 = either_variants(6);
        let first6_fields: Vec<&Ident> = first6_deps.iter().map(|d| &d.field_name).collect();

        let inner_a_arms: Vec<_> = variants6
            .iter()
            .zip(first6_fields.iter())
            .map(|(variant, field)| {
                quote! {
                    #et6::#variant(val) => {
                        module.#field = val;
                    }
                }
            })
            .collect();

        let inner_b_arms = if rest_n == 1 {
            let field = &rest_deps[0].field_name;
            quote! {
                val => {
                    module.#field = val;
                }
            }
        } else {
            let et_rest = either_type(rest_n);
            let variants_rest = either_variants(rest_n);
            let rest_fields: Vec<&Ident> = rest_deps.iter().map(|d| &d.field_name).collect();

            let arms: Vec<_> = variants_rest
                .iter()
                .zip(rest_fields.iter())
                .map(|(variant, field)| {
                    quote! {
                        #et_rest::#variant(val) => {
                            module.#field = val;
                        }
                    }
                })
                .collect();

            quote! {
                match inner_b {
                    #(#arms)*
                }
            }
        };

        quote! {
            match embassy_futures::select::select(
                #inner_a,
                #inner_b,
            ).await {
                embassy_futures::select::Either::First(inner_a) => match inner_a {
                    #(#inner_a_arms)*
                },
                embassy_futures::select::Either::Second(inner_b) => {
                    #inner_b_arms
                }
            }
        }
    }
}

pub fn module_impl(attr: TokenStream, item: TokenStream) -> TokenStream {
    let attr = match parse_module_attr_from_tokens(attr) {
        Ok(a) => a,
        Err(e) => return e.to_compile_error().into(),
    };
    let input = parse_macro_input!(item as ItemStruct);

    let struct_name = input.ident.clone();
    let deps = match parse_dependencies(&input.fields) {
        Ok(d) => d,
        Err(e) => return e.to_compile_error().into(),
    };
    let submodules = match parse_submodules(&input.fields) {
        Ok(s) => s,
        Err(e) => return e.to_compile_error().into(),
    };

    let error = &attr.error;
    let skip_spawnable = attr.skip_spawnable;
    let has_deps = !deps.is_empty();
    let has_submodules = !submodules.is_empty();

    let input_stripped = strip_dep_and_submodule_attrs(input);

    let task_id = &attr.task_id;
    let task_name = format_ident!("{}_task", to_snake_case(&struct_name.to_string()));

    let task_and_spawn_primary = if has_deps {
        let task_id = task_id
            .as_ref()
            .expect("task_id is required when module has #[dep] fields");

        let receiver_names: Vec<Ident> = deps
            .iter()
            .map(|d| format_ident!("{}_rcv", d.field_name))
            .collect();

        let watch_paths: Vec<Path> = deps.iter().map(|d| d.watch_path.clone()).collect();

        let select_block = generate_select_block(&deps, &receiver_names);

        quote! {
            impl #struct_name {
                pub fn spawn_primary_task(
                    mutex: &'static embassy_sync::mutex::Mutex<common::PlatformMutex, #struct_name>,
                    spawner: embassy_executor::SendSpawner,
                ) {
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
                        #select_block
                        if let Err(e) = common::module::Module::update(&mut *module).await {
                            defmt::error!("Module update error: {}", e);
                        }
                    }
                }
            }
        }
    } else {
        quote! {}
    };

    let module_impl = if has_deps {
        quote! {
            impl common::module::Module for #struct_name {
                type Error = #error;

                fn update(&mut self) -> impl core::future::Future<Output = Result<(), Self::Error>> + Send {
                    Self::update(self)
                }
            }
        }
    } else {
        quote! {
            impl common::module::Module for #struct_name {
                type Error = #error;

                fn update(&mut self) -> impl core::future::Future<Output = Result<(), Self::Error>> + Send {
                    async { Ok(()) }
                }
            }
        }
    };

    let spawnable_impl = if skip_spawnable {
        quote! {}
    } else if has_deps {
        let submodule_spawns: Vec<_> = submodules
            .iter()
            .map(|sub| {
                quote! {
                    use common::module::Spawnable;
                    module.#sub.spawn_tasks(spawner);
                }
            })
            .collect();

        quote! {
            impl common::module::Spawnable for #struct_name {
                fn spawn_tasks(self, spawner: embassy_executor::SendSpawner) {
                    static MODULE: static_cell::StaticCell<
                        embassy_sync::mutex::Mutex<common::PlatformMutex, #struct_name>
                    > = static_cell::StaticCell::new();
                    let mutex = MODULE.init(embassy_sync::mutex::Mutex::new(self));
                    let mut module = mutex.try_lock().unwrap();
                    Self::spawn_primary_task(mutex, spawner);
                    #(#submodule_spawns)*
                }
            }
        }
    } else if has_submodules {
        let submodule_spawns: Vec<_> = submodules
            .iter()
            .map(|sub| {
                quote! {
                    self.#sub.spawn_tasks(spawner);
                }
            })
            .collect();

        quote! {
            impl common::module::Spawnable for #struct_name {
                fn spawn_tasks(self, spawner: embassy_executor::SendSpawner) {
                    #(#submodule_spawns)*
                }
            }
        }
    } else {
        quote! {
            compile_error!("Module must have either #[dep] or #[submodule] fields");
        }
    };

    let expanded = quote! {
        #input_stripped

        #module_impl

        #task_and_spawn_primary

        #spawnable_impl
    };

    TokenStream::from(expanded)
}
