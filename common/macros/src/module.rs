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
    field_type: syn::Type,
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
                        field_type: field.ty.clone(),
                        watch_path,
                    });
                }
            }
        }
    }

    Ok(deps)
}

struct Submodule {
    field_name: Ident,
    type_path: Path,
}

fn parse_submodules(fields: &Fields) -> syn::Result<Vec<Submodule>> {
    let mut submodules = Vec::new();

    if let Fields::Named(ref named) = fields {
        for field in &named.named {
            for attr in &field.attrs {
                if attr.path().is_ident("submodule") {
                    let type_path = match &field.ty {
                        syn::Type::Path(tp) => tp.path.clone(),
                        _ => return Err(syn::Error::new_spanned(field, "submodule field must have a path type")),
                    };
                    submodules.push(Submodule {
                        field_name: field.ident.clone().unwrap(),
                        type_path,
                    });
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

fn to_screaming_snake_case(s: &str) -> String {
    to_snake_case(s).to_uppercase()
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

struct SelectParts {
    enum_def: TokenStream2,
    wait_expr: TokenStream2,
    apply_block: TokenStream2,
}

fn generate_select_parts(struct_name: &Ident, deps: &[Dependency], receiver_names: &[Ident]) -> SelectParts {
    let n = deps.len();
    let enum_name = format_ident!("{}DepChange", struct_name);
    
    let field_names: Vec<&Ident> = deps.iter().map(|d| &d.field_name).collect();
    let field_types: Vec<&syn::Type> = deps.iter().map(|d| &d.field_type).collect();
    
    let enum_def = quote! {
        #[allow(non_camel_case_types, dead_code)]
        pub enum #enum_name {
            #(#field_names { from: #field_types, to: #field_types }),*
        }
    };

    let (wait_expr, apply_block) = if n <= 6 {
        let select_fn = if n == 1 {
            quote! { core::future::ready }
        } else if n == 2 {
            quote! { embassy_futures::select::select }
        } else {
            let name = format_ident!("select{}", n);
            quote! { embassy_futures::select::#name }
        };

        let et = either_type(n);
        let variants = either_variants(n);

        let wait_arms: Vec<_> = variants
            .iter()
            .zip(field_names.iter())
            .zip(receiver_names.iter())
            .map(|((_, field), rcv)| {
                quote! {
                    async {
                        let to = #rcv.changed().await;
                        #enum_name::#field { from: to, to }
                    }
                }
            })
            .collect();

        let wait_expr = if n == 1 {
            quote! { #(#wait_arms)*.await }
        } else {
            quote! {
                match #select_fn(
                    #(#wait_arms),*
                ).await {
                    #(#et::#variants(val) => val,)*
                }
            }
        };

        let apply_arms: Vec<_> = field_names
            .iter()
            .map(|field| {
                quote! {
                    #enum_name::#field { to, .. } => {
                        let from = module.#field;
                        module.#field = to;
                        #enum_name::#field { from, to }
                    }
                }
            })
            .collect();

        let apply_block = quote! {
            match pending {
                #(#apply_arms)*
            }
        };

        (wait_expr, apply_block)
    } else {
        let first6_deps = &deps[0..6];
        let first6_rcv = &receiver_names[0..6];
        let rest_deps = &deps[6..];
        let rest_rcv = &receiver_names[6..];
        let rest_n = rest_deps.len();

        let first6_fields: Vec<&Ident> = first6_deps.iter().map(|d| &d.field_name).collect();
        let rest_fields: Vec<&Ident> = rest_deps.iter().map(|d| &d.field_name).collect();

        let inner_a_arms: Vec<_> = first6_fields
            .iter()
            .zip(first6_rcv.iter())
            .map(|(field, rcv)| {
                quote! {
                    async {
                        let to = #rcv.changed().await;
                        #enum_name::#field { from: to, to }
                    }
                }
            })
            .collect();

        let inner_b_arms: Vec<_> = rest_fields
            .iter()
            .zip(rest_rcv.iter())
            .map(|(field, rcv)| {
                quote! {
                    async {
                        let to = #rcv.changed().await;
                        #enum_name::#field { from: to, to }
                    }
                }
            })
            .collect();

        let inner_a = quote! {
            embassy_futures::select::select6(
                #(#inner_a_arms),*
            )
        };

        let inner_b = if rest_n == 1 {
            quote! { #(#inner_b_arms)* }
        } else {
            let name = format_ident!("select{}", rest_n);
            quote! {
                embassy_futures::select::#name(
                    #(#inner_b_arms),*
                )
            }
        };

        let et6 = quote! { embassy_futures::select::Either6 };
        let variants6 = either_variants(6);

        let flatten_a: Vec<_> = variants6
            .iter()
            .map(|variant| {
                quote! {
                    #et6::#variant(val) => val
                }
            })
            .collect();

        let et_rest = either_type(rest_n);
        let variants_rest = either_variants(rest_n);

        let flatten_b: Vec<_> = variants_rest
            .iter()
            .map(|variant| {
                quote! {
                    #et_rest::#variant(val) => val
                }
            })
            .collect();

        let wait_expr = quote! {
            match embassy_futures::select::select(
                #inner_a,
                #inner_b,
            ).await {
                embassy_futures::select::Either::First(inner_a) => match inner_a {
                    #(#flatten_a,)*
                },
                embassy_futures::select::Either::Second(inner_b) => match inner_b {
                    #(#flatten_b,)*
                }
            }
        };

        let apply_arms: Vec<_> = field_names
            .iter()
            .map(|field| {
                quote! {
                    #enum_name::#field { to, .. } => {
                        let from = module.#field;
                        module.#field = to;
                        #enum_name::#field { from, to }
                    }
                }
            })
            .collect();

        let apply_block = quote! {
            match pending {
                #(#apply_arms)*
            }
        };

        (wait_expr, apply_block)
    };

    SelectParts {
        enum_def,
        wait_expr,
        apply_block,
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
    let (impl_generics, type_generics, where_clause) = input_stripped.generics.split_for_impl();
    let has_generics = !input_stripped.generics.params.is_empty();

    let task_id = &attr.task_id;
    let task_name = format_ident!("{}_task", to_snake_case(&struct_name.to_string()));

    let task_and_spawn_primary = if has_deps && !has_generics {
        let task_id = task_id
            .as_ref()
            .expect("task_id is required when module has #[dep] fields");

        let receiver_names: Vec<Ident> = deps
            .iter()
            .map(|d| format_ident!("{}_rcv", d.field_name))
            .collect();

        let watch_paths: Vec<Path> = deps.iter().map(|d| d.watch_path.clone()).collect();

        let select_parts = generate_select_parts(&struct_name, &deps, &receiver_names);
        let enum_def = &select_parts.enum_def;
        let wait_expr = &select_parts.wait_expr;
        let apply_block = &select_parts.apply_block;

        quote! {
            #enum_def

            impl #impl_generics #struct_name #type_generics #where_clause {
                pub fn spawn_primary_task(
                    mutex: &'static embassy_sync::mutex::Mutex<common::PlatformMutex, #struct_name #type_generics>,
                    spawner: embassy_executor::SendSpawner,
                ) {
                    spawner.spawn(#task_name(mutex).unwrap());
                }
            }

            #[druzhba_macros::instrumented(#task_id)]
            #[embassy_executor::task]
            async fn #task_name #impl_generics (
                mutex: &'static embassy_sync::mutex::Mutex<common::PlatformMutex, #struct_name #type_generics>
            ) #where_clause {
                #(
                    let mut #receiver_names = #watch_paths.receiver().unwrap();
                )*

                loop {
                    let pending = #wait_expr;

                    let mut module = mutex.lock().await;
                    let change = #apply_block;
                    if let Err(e) = common::module::Module::update(&mut *module, change).await {
                        common::log_error!(mod: "Mod", "update error: {:?}", e);
                    }
                }
            }
        }
    } else if has_deps && has_generics {
        let receiver_names: Vec<Ident> = deps
            .iter()
            .map(|d| format_ident!("{}_rcv", d.field_name))
            .collect();

        let select_parts = generate_select_parts(&struct_name, &deps, &receiver_names);
        let enum_def = &select_parts.enum_def;

        quote! {
            #enum_def
        }
    } else {
        quote! {}
    };

    let change_ty = if has_deps {
        let enum_name = format_ident!("{}DepChange", struct_name);
        quote! { #enum_name }
    } else {
        quote! { () }
    };

    let module_impl = if has_generics {
        quote! {}
    } else if has_deps {
        quote! {
            impl common::module::Module for #struct_name {
                type Error = #error;
                type Change = #change_ty;

                fn update(
                    &mut self,
                    change: Self::Change,
                ) -> impl core::future::Future<Output = Result<(), Self::Error>> + Send {
                    Self::update(self, change)
                }
            }
        }
    } else {
        quote! {
            impl common::module::Module for #struct_name {
                type Error = #error;
                type Change = ();

                fn update(
                    &mut self,
                    _change: Self::Change,
                ) -> impl core::future::Future<Output = Result<(), Self::Error>> + Send {
                    async { Ok(()) }
                }
            }
        }
    };

    let ready_name = format_ident!("{}_READY", to_screaming_snake_case(&struct_name.to_string()));
    let ready_task_name = format_ident!("{}_ready_task", to_snake_case(&struct_name.to_string()));

    let ready_signal_and_methods = quote! {
        pub static #ready_name: embassy_sync::signal::Signal<common::PlatformMutex, ()> = embassy_sync::signal::Signal::new();

        impl #impl_generics #struct_name #type_generics #where_clause {
            pub fn signal_ready() {
                #ready_name.signal(());
            }

            pub fn reset_ready() {
                #ready_name.reset();
            }

            pub async fn wait_ready() {
                #ready_name.wait().await;
            }
        }
    };

    let ready_task_and_spawn = if has_submodules {
        let sub_waits: Vec<_> = submodules
            .iter()
            .map(|sub| {
                let ty = &sub.type_path;
                quote! { <#ty>::wait_ready() }
            })
            .collect();

        let n = sub_waits.len();
        let join_call = if n == 1 {
            let w = &sub_waits[0];
            quote! { #w }
        } else if n == 2 {
            let w0 = &sub_waits[0];
            let w1 = &sub_waits[1];
            quote! { embassy_futures::join::join(#w0, #w1) }
        } else {
            let name = format_ident!("join{}", n);
            quote! { embassy_futures::join::#name(#(#sub_waits),*) }
        };

        quote! {
            #[cfg(target_os = "none")]
            #[embassy_executor::task]
            async fn #ready_task_name() {
                loop {
                    #join_call.await;
                    <#struct_name #type_generics>::signal_ready();
                }
            }
        }
    } else {
        quote! {}
    };

    let spawnable_impl = if skip_spawnable {
        quote! {}
    } else if has_deps {
        let submodule_spawns: Vec<_> = submodules
            .iter()
            .map(|sub| {
                let field = &sub.field_name;
                quote! {
                    use common::module::Spawnable;
                    module.#field.spawn_tasks(spawner);
                }
            })
            .collect();

        let ready_task_spawn = if has_submodules {
            quote! { spawner.spawn(#ready_task_name().unwrap()); }
        } else {
            quote! {}
        };

        quote! {
            #[cfg(target_os = "none")]
            impl #impl_generics common::module::Spawnable for #struct_name #type_generics #where_clause {
                fn spawn_tasks(self, spawner: embassy_executor::SendSpawner) {
                    static MODULE: static_cell::StaticCell<
                        embassy_sync::mutex::Mutex<common::PlatformMutex, #struct_name #type_generics>
                    > = static_cell::StaticCell::new();
                    let mutex = MODULE.init(embassy_sync::mutex::Mutex::new(self));
                    let mut module = mutex.try_lock().unwrap();
                    Self::spawn_primary_task(mutex, spawner);
                    #(#submodule_spawns)*
                    #ready_task_spawn
                }
            }
        }
    } else if has_submodules {
        let submodule_spawns: Vec<_> = submodules
            .iter()
            .map(|sub| {
                let field = &sub.field_name;
                quote! {
                    self.#field.spawn_tasks(spawner);
                }
            })
            .collect();

        quote! {
            #[cfg(target_os = "none")]
            impl #impl_generics common::module::Spawnable for #struct_name #type_generics #where_clause {
                fn spawn_tasks(self, spawner: embassy_executor::SendSpawner) {
                    #(#submodule_spawns)*
                    spawner.spawn(#ready_task_name().unwrap());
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

        #ready_signal_and_methods

        #module_impl

        #task_and_spawn_primary

        #ready_task_and_spawn

        #spawnable_impl
    };

    TokenStream::from(expanded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    fn make_dep(field: &str, ty: syn::Type) -> Dependency {
        Dependency {
            field_name: format_ident!("{}", field),
            field_type: ty,
            watch_path: parse_quote!(TEST_PATH),
        }
    }

    #[test]
    fn test_single_dep_generates_correct_enum() {
        let deps = vec![make_dep("mode", parse_quote!(Mode))];
        let receivers = vec![format_ident!("mode_rcv")];
        let struct_name = format_ident!("TestModule");

        let parts = generate_select_parts(&struct_name, &deps, &receivers);
        let enum_str = parts.enum_def.to_string();

        assert!(enum_str.contains("TestModuleDepChange"), "enum name should be TestModuleDepChange");
        assert!(enum_str.contains("mode"), "enum should have mode variant");
        assert!(enum_str.contains("Mode"), "enum variant should wrap Mode type");
    }

    #[test]
    fn test_two_deps_generates_select() {
        let deps = vec![
            make_dep("mode", parse_quote!(Mode)),
            make_dep("frequency", parse_quote!(u32)),
        ];
        let receivers = vec![format_ident!("mode_rcv"), format_ident!("freq_rcv")];
        let struct_name = format_ident!("TestModule");

        let parts = generate_select_parts(&struct_name, &deps, &receivers);
        let wait_str = parts.wait_expr.to_string();

        assert!(wait_str.contains("select"), "should use select for 2 deps");
        assert!(wait_str.contains("mode_rcv"), "should reference mode_rcv");
        assert!(wait_str.contains("freq_rcv"), "should reference freq_rcv");
        assert!(wait_str.contains("changed"), "should call changed()");
    }

    #[test]
    fn test_six_deps_uses_select6() {
        let deps = vec![
            make_dep("a", parse_quote!(u8)),
            make_dep("b", parse_quote!(u8)),
            make_dep("c", parse_quote!(u8)),
            make_dep("d", parse_quote!(u8)),
            make_dep("e", parse_quote!(u8)),
            make_dep("f", parse_quote!(u8)),
        ];
        let receivers: Vec<Ident> = deps.iter().map(|d| format_ident!("{}_rcv", d.field_name)).collect();
        let struct_name = format_ident!("TestModule");

        let parts = generate_select_parts(&struct_name, &deps, &receivers);
        let wait_str = parts.wait_expr.to_string();

        assert!(wait_str.contains("select6"), "should use select6 for 6 deps");
    }

    #[test]
    fn test_seven_deps_uses_nested_select() {
        let deps = vec![
            make_dep("a", parse_quote!(u8)),
            make_dep("b", parse_quote!(u8)),
            make_dep("c", parse_quote!(u8)),
            make_dep("d", parse_quote!(u8)),
            make_dep("e", parse_quote!(u8)),
            make_dep("f", parse_quote!(u8)),
            make_dep("g", parse_quote!(u8)),
        ];
        let receivers: Vec<Ident> = deps.iter().map(|d| format_ident!("{}_rcv", d.field_name)).collect();
        let struct_name = format_ident!("TestModule");

        let parts = generate_select_parts(&struct_name, &deps, &receivers);
        let wait_str = parts.wait_expr.to_string();

        assert!(wait_str.contains("select6"), "should use select6 for first 6");
        assert!(wait_str.contains("Either"), "should use Either for nesting");
    }

    #[test]
    fn test_apply_block_assigns_to_module_fields() {
        let deps = vec![
            make_dep("mode", parse_quote!(Mode)),
            make_dep("frequency", parse_quote!(u32)),
        ];
        let receivers: Vec<Ident> = deps.iter().map(|d| format_ident!("{}_rcv", d.field_name)).collect();
        let struct_name = format_ident!("TestModule");

        let parts = generate_select_parts(&struct_name, &deps, &receivers);
        let apply_str = parts.apply_block.to_string();
        let enum_str = parts.enum_def.to_string();

        assert!(apply_str.contains("pending"), "should match on pending");
        assert!(apply_str.contains("module"), "should assign to module");
        assert!(apply_str.contains("mode"), "should handle mode variant");
        assert!(apply_str.contains("frequency"), "should handle frequency variant");
        assert!(apply_str.contains("from"), "should capture previous value");
        assert!(enum_str.contains("from"), "enum should carry from");
        assert!(enum_str.contains("to"), "enum should carry to");
    }

    #[test]
    fn test_mutex_not_in_wait_expression() {
        let deps = vec![make_dep("mode", parse_quote!(Mode))];
        let receivers = vec![format_ident!("mode_rcv")];
        let struct_name = format_ident!("TestModule");

        let parts = generate_select_parts(&struct_name, &deps, &receivers);
        let wait_str = parts.wait_expr.to_string();

        assert!(!wait_str.contains("mutex"), "wait expression should not reference mutex");
        assert!(!wait_str.contains("lock"), "wait expression should not lock mutex");
    }

    #[test]
    fn test_mutex_in_apply_block() {
        let deps = vec![make_dep("mode", parse_quote!(Mode))];
        let receivers = vec![format_ident!("mode_rcv")];
        let struct_name = format_ident!("TestModule");

        let parts = generate_select_parts(&struct_name, &deps, &receivers);
        let apply_str = parts.apply_block.to_string();

        assert!(apply_str.contains("module"), "apply block should reference module (from mutex)");
    }
}
