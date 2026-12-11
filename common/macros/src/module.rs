use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::{parse_macro_input, Fields, Ident, ItemStruct, Meta, Path};

struct ModuleAttr {
    error: Path,
}

struct Dependency {
    field_name: Ident,
    field_type: syn::Type,
    watch_path: Path,
}

fn parse_module_attr_from_tokens(attr: TokenStream) -> syn::Result<ModuleAttr> {
    let mut error = None;

    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("error") {
            meta.input.parse::<syn::Token![=]>()?;
            error = Some(meta.input.parse::<Path>()?);
            Ok(())
        } else if meta.path.is_ident("task_id")
            || meta.path.is_ident("init")
            || meta.path.is_ident("shutdown")
            || meta.path.is_ident("lifecycle")
        {
            Err(meta.error(
                "task_id/init/shutdown/lifecycle removed — task_id=struct name, lifecycle=Module trait defaults or inherent init/shutdown",
            ))
        } else {
            Err(meta.error("expected error = ErrorType"))
        }
    });

    syn::parse::Parser::parse(parser, attr)?;

    Ok(ModuleAttr {
        error: error
            .ok_or_else(|| syn::Error::new(proc_macro2::Span::call_site(), "missing error"))?,
    })
}

fn module_has_custom_init(struct_name: &str) -> bool {
    matches!(
        struct_name,
        "PowerControl"
            | "Fan"
            | "Bpf"
            | "Lpf"
            | "HfAmp"
            | "AudioPanel"
            | "CrystalFilter"
            | "IfAmplifier"
            | "Mixer"
            | "FrontPanelAudio"
    )
}

fn module_has_custom_shutdown(struct_name: &str) -> bool {
    matches!(struct_name, "ToneModule")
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
    enabled: bool,
}

fn parse_submodule_enabled(attr: &syn::Attribute) -> syn::Result<bool> {
    let mut enabled = true;
    match &attr.meta {
        Meta::Path(_) => {}
        Meta::List(list) => {
            let parser = syn::meta::parser(|meta| {
                if meta.path.is_ident("enabled") || meta.path.is_ident("enable") {
                    meta.input.parse::<syn::Token![=]>()?;
                    let lit = meta.input.parse::<syn::LitBool>()?;
                    enabled = lit.value;
                    Ok(())
                } else {
                    Err(meta.error("expected enabled = bool"))
                }
            });
            list.parse_args_with(parser)?;
        }
        Meta::NameValue(_) => {
            return Err(syn::Error::new_spanned(
                attr,
                "expected #[submodule] or #[submodule(enabled = false)]",
            ));
        }
    }
    Ok(enabled)
}

fn parse_submodules(fields: &Fields) -> syn::Result<Vec<Submodule>> {
    let mut submodules = Vec::new();

    if let Fields::Named(ref named) = fields {
        for field in &named.named {
            for attr in &field.attrs {
                if attr.path().is_ident("submodule") {
                    let type_path = match &field.ty {
                        syn::Type::Path(tp) => tp.path.clone(),
                        _ => {
                            return Err(syn::Error::new_spanned(
                                field,
                                "submodule field must have a path type",
                            ))
                        }
                    };
                    let enabled = parse_submodule_enabled(attr)?;
                    submodules.push(Submodule {
                        field_name: field.ident.clone().unwrap(),
                        type_path,
                        enabled,
                    });
                }
            }
        }
    }

    Ok(submodules)
}

fn strip_dep_and_submodule_attrs(mut input: ItemStruct, option_submodules: bool) -> ItemStruct {
    if let Fields::Named(ref mut named) = input.fields {
        for field in &mut named.named {
            let is_submodule = field.attrs.iter().any(|a| a.path().is_ident("submodule"));
            field
                .attrs
                .retain(|attr| !attr.path().is_ident("dep") && !attr.path().is_ident("submodule"));
            if option_submodules && is_submodule {
                let ty = field.ty.clone();
                field.ty = syn::parse_quote!(Option<#ty>);
            }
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

fn nest_join_waits(waits: &[TokenStream2]) -> TokenStream2 {
    match waits.len() {
        0 => quote! { async {} },
        1 => waits[0].clone(),
        2 => {
            let w0 = &waits[0];
            let w1 = &waits[1];
            quote! { embassy_futures::join::join(#w0, #w1) }
        }
        3 => {
            let w0 = &waits[0];
            let w1 = &waits[1];
            let w2 = &waits[2];
            quote! { embassy_futures::join::join3(#w0, #w1, #w2) }
        }
        4 => {
            let w0 = &waits[0];
            let w1 = &waits[1];
            let w2 = &waits[2];
            let w3 = &waits[3];
            quote! { embassy_futures::join::join4(#w0, #w1, #w2, #w3) }
        }
        5 => {
            let w0 = &waits[0];
            let w1 = &waits[1];
            let w2 = &waits[2];
            let w3 = &waits[3];
            let w4 = &waits[4];
            quote! { embassy_futures::join::join5(#w0, #w1, #w2, #w3, #w4) }
        }
        _ => {
            let head = nest_join_waits(&waits[..5]);
            let tail = nest_join_waits(&waits[5..]);
            quote! { embassy_futures::join::join(#head, #tail) }
        }
    }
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

fn dep_wait_future(enum_name: &Ident, field: &Ident, rcv: &Ident) -> TokenStream2 {
    quote! {
        async {
            let to = #rcv.changed().await;
            #enum_name::#field { from: to, to }
        }
    }
}

fn nest_select_futures(futures: &[TokenStream2]) -> TokenStream2 {
    let n = futures.len();
    match n {
        0 => panic!("nest_select_futures: empty"),
        1 => {
            let f = &futures[0];
            quote! { #f }
        }
        2 => {
            let f0 = &futures[0];
            let f1 = &futures[1];
            quote! {
                async {
                    match embassy_futures::select::select(#f0, #f1).await {
                        embassy_futures::select::Either::First(v) => v,
                        embassy_futures::select::Either::Second(v) => v,
                    }
                }
            }
        }
        3..=6 => {
            let select_fn = if n == 2 {
                format_ident!("select")
            } else {
                format_ident!("select{}", n)
            };
            let et = either_type(n);
            let variants = either_variants(n);
            quote! {
                async {
                    match embassy_futures::select::#select_fn(#(#futures),*).await {
                        #(#et::#variants(v) => v,)*
                    }
                }
            }
        }
        _ => {
            let left = nest_select_futures(&futures[..6]);
            let right = nest_select_futures(&futures[6..]);
            quote! {
                async {
                    match embassy_futures::select::select(#left, #right).await {
                        embassy_futures::select::Either::First(v) => v,
                        embassy_futures::select::Either::Second(v) => v,
                    }
                }
            }
        }
    }
}

fn generate_select_parts(struct_name: &Ident, deps: &[Dependency], receiver_names: &[Ident]) -> SelectParts {
    let enum_name = format_ident!("{}DepChange", struct_name);

    let field_names: Vec<&Ident> = deps.iter().map(|d| &d.field_name).collect();
    let field_types: Vec<&syn::Type> = deps.iter().map(|d| &d.field_type).collect();

    let enum_def = quote! {
        #[allow(non_camel_case_types, dead_code)]
        pub enum #enum_name {
            #(#field_names { from: #field_types, to: #field_types }),*
        }
    };

    let wait_futures: Vec<_> = field_names
        .iter()
        .zip(receiver_names.iter())
        .map(|(field, rcv)| dep_wait_future(&enum_name, field, rcv))
        .collect();

    let nested = nest_select_futures(&wait_futures);
    let wait_expr = quote! { #nested.await };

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
    let struct_name_str = struct_name.to_string();
    let custom_init = module_has_custom_init(&struct_name_str);
    let custom_shutdown = module_has_custom_shutdown(&struct_name_str);
    let has_deps = !deps.is_empty();
    let has_submodules = !submodules.is_empty();
    let has_mode_dep = deps.iter().any(|d| {
        d.watch_path
            .segments
            .last()
            .map(|s| s.ident == "MODE")
            .unwrap_or(false)
    });
    let mode_field = deps.iter().find(|d| {
        d.watch_path
            .segments
            .last()
            .map(|s| s.ident == "MODE")
            .unwrap_or(false)
    });

    let option_submodules = has_deps && has_submodules;
    let input_stripped = strip_dep_and_submodule_attrs(input, option_submodules);
    let (impl_generics, type_generics, where_clause) = input_stripped.generics.split_for_impl();
    let has_generics = !input_stripped.generics.params.is_empty();

    let task_name = format_ident!("{}_primary_task", to_snake_case(&struct_name.to_string()));
    let enum_name = format_ident!("{}DepChange", struct_name);
    let auto_task_id = format_ident!("{}", &struct_name_str);

    let init_hook = if let Some(mode_dep) = mode_field {
        let mode_field_name = &mode_dep.field_name;
        let leaf_shutdown = !has_submodules;
        let shutdown_leaf_hook = if leaf_shutdown {
            quote! {
                if matches!(
                    *to,
                    crate::app::types::Mode::CoolDown
                ) && matches!(
                    *from,
                    crate::app::types::Mode::WarmUp(crate::app::types::WarmUpPhase::Init)
                        | crate::app::types::Mode::Rx
                        | crate::app::types::Mode::Tx
                        | crate::app::types::Mode::Degraded
                ) {
                    match common::module::Module::shutdown(&mut *module).await {
                        Ok(()) => #struct_name::signal_shutdown_done(),
                        Err(e) => {
                            common::log_error!(
                                mod: stringify!(#struct_name),
                                "shutdown error: {:?} — signal done degraded",
                                e
                            );
                            #struct_name::signal_shutdown_done();
                        }
                    }
                }
            }
        } else {
            quote! {}
        };
        quote! {
            if let #enum_name::#mode_field_name { from, to } = &change {
                if matches!(
                    (*from, *to),
                    (
                        _,
                        crate::app::types::Mode::WarmUp(crate::app::types::WarmUpPhase::Init)
                    ) | (
                        crate::app::types::Mode::Booting | crate::app::types::Mode::StandBy,
                        crate::app::types::Mode::Rx | crate::app::types::Mode::Tx
                    )
                ) {
                    match common::module::Module::init(&mut *module).await {
                        Ok(()) => {
                            init_failed = false;
                            #struct_name::signal_ready();
                        }
                        Err(e) => {
                            init_failed = true;
                            common::module::mark_degraded();
                            common::log_error!(
                                mod: stringify!(#struct_name),
                                "init error: {:?} — module off",
                                e
                            );
                            #struct_name::signal_ready();
                        }
                    }
                }
                #shutdown_leaf_hook
            }
        }
    } else {
        quote! {}
    };

    let task_and_spawn_primary = if has_deps && !has_generics {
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
                    static SPAWNED: core::sync::atomic::AtomicBool =
                        core::sync::atomic::AtomicBool::new(false);
                    if SPAWNED.swap(true, core::sync::atomic::Ordering::AcqRel) {
                        common::log_error!(
                            mod: stringify!(#struct_name),
                            "primary task already spawned — skip"
                        );
                        return;
                    }
                    match #task_name(mutex) {
                        Ok(token) => spawner.spawn(token),
                        Err(_) => {
                            SPAWNED.store(false, core::sync::atomic::Ordering::Release);
                            panic!(
                                concat!(
                                    stringify!(#struct_name),
                                    " primary task pool busy"
                                )
                            );
                        }
                    }
                }
            }

            #[druzhba_macros::instrumented(crate::runtime_stats::TaskId::#auto_task_id)]
            #[embassy_executor::task]
            async fn #task_name #impl_generics (
                mutex: &'static embassy_sync::mutex::Mutex<common::PlatformMutex, #struct_name #type_generics>
            ) #where_clause {
                #(
                    let mut #receiver_names = #watch_paths.receiver().unwrap_or_else(|| {
                        panic!(
                            concat!(
                                stringify!(#struct_name),
                                ": Watch receiver exhausted for ",
                                stringify!(#watch_paths),
                                " — bump N in Watch<_,_, N>"
                            )
                        )
                    });
                )*

                let mut init_failed = false;
                loop {
                    let pending = #wait_expr;

                    let mut module = mutex.lock().await;
                    let change = #apply_block;
                    #init_hook
                    if init_failed {
                        continue;
                    }
                    if let Err(e) = common::module::Module::update(&mut *module, change).await {
                        common::log_error!(mod: stringify!(#struct_name), "update error: {:?}", e);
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
        quote! { #enum_name }
    } else {
        quote! { () }
    };

    let init_fn = if custom_init {
        quote! {
            fn init(
                &mut self,
            ) -> impl core::future::Future<Output = Result<(), Self::Error>> {
                Self::init(self)
            }
        }
    } else {
        quote! {}
    };

    let shutdown_fn = if custom_shutdown {
        quote! {
            fn shutdown(
                &mut self,
            ) -> impl core::future::Future<Output = Result<(), Self::Error>> {
                Self::shutdown(self)
            }
        }
    } else {
        quote! {}
    };

    let default_lifecycle_impl = quote! {};

    let module_impl = if has_generics {
        quote! {}
    } else if has_deps {
        quote! {
            impl common::module::Module for #struct_name {
                type Error = #error;
                type Change = #change_ty;

                #init_fn

                #shutdown_fn

                fn update(
                    &mut self,
                    change: Self::Change,
                ) -> impl core::future::Future<Output = Result<(), Self::Error>> {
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
                ) -> impl core::future::Future<Output = Result<(), Self::Error>> {
                    async { Ok(()) }
                }
            }
        }
    };

    let ready_name = format_ident!("{}_READY", to_screaming_snake_case(&struct_name.to_string()));
    let ready_task_name = format_ident!("{}_ready_task", to_snake_case(&struct_name.to_string()));
    let shutdown_name = format_ident!(
        "{}_SHUTDOWN_DONE",
        to_screaming_snake_case(&struct_name.to_string())
    );
    let shutdown_task_name =
        format_ident!("{}_shutdown_task", to_snake_case(&struct_name.to_string()));

    let submodule_resets: Vec<_> = submodules
        .iter()
        .filter(|sub| sub.enabled)
        .map(|sub| {
            let ty = &sub.type_path;
            quote! { <#ty>::reset_ready(); }
        })
        .collect();

    let submodule_shutdown_resets: Vec<_> = submodules
        .iter()
        .filter(|sub| sub.enabled)
        .map(|sub| {
            let ty = &sub.type_path;
            quote! { <#ty>::reset_shutdown(); }
        })
        .collect();

    let has_enabled_submodules = submodules.iter().any(|s| s.enabled);

    let reset_ready_body = if has_enabled_submodules {
        quote! {
            #ready_name.reset();
            #(#submodule_resets)*
        }
    } else if has_mode_dep {
        quote! {
            #ready_name.reset();
        }
    } else {
        quote! {
            #ready_name.reset();
            #(#submodule_resets)*
            #ready_name.signal(());
        }
    };

    let reset_shutdown_body = if has_enabled_submodules {
        quote! {
            #shutdown_name.reset();
            #(#submodule_shutdown_resets)*
        }
    } else if has_mode_dep {
        quote! {
            #shutdown_name.reset();
        }
    } else {
        quote! {
            #shutdown_name.reset();
            #(#submodule_shutdown_resets)*
            #shutdown_name.signal(());
        }
    };

    let ready_signal_and_methods = quote! {
        static #ready_name: embassy_sync::signal::Signal<common::PlatformMutex, ()> = embassy_sync::signal::Signal::new();
        static #shutdown_name: embassy_sync::signal::Signal<common::PlatformMutex, ()> = embassy_sync::signal::Signal::new();

        impl #impl_generics #struct_name #type_generics #where_clause {
            pub(crate) fn signal_ready() {
                #ready_name.signal(());
            }

            pub fn reset_ready() {
                #reset_ready_body
            }

            pub async fn wait_ready() {
                #ready_name.wait().await;
            }

            pub(crate) fn signal_shutdown_done() {
                #shutdown_name.signal(());
            }

            pub fn reset_shutdown() {
                #reset_shutdown_body
            }

            pub async fn wait_shutdown() {
                #shutdown_name.wait().await;
            }
        }
    };

    let ready_task_and_spawn = if has_submodules {
        let sub_waits: Vec<_> = submodules
            .iter()
            .filter(|sub| sub.enabled)
            .map(|sub| {
                let ty = &sub.type_path;
                quote! { <#ty>::wait_ready() }
            })
            .collect();

        let sub_shutdown_waits: Vec<_> = submodules
            .iter()
            .filter(|sub| sub.enabled)
            .map(|sub| {
                let ty = &sub.type_path;
                quote! { <#ty>::wait_shutdown() }
            })
            .collect();

        let ready_part = if sub_waits.is_empty() {
            quote! {
                #[cfg(target_os = "none")]
                #[embassy_executor::task]
                async fn #ready_task_name() {
                    <#struct_name #type_generics>::signal_ready();
                    core::future::pending::<()>().await;
                }
            }
        } else {
            let join_call = nest_join_waits(&sub_waits);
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
        };

        let shutdown_part = if sub_shutdown_waits.is_empty() {
            quote! {
                #[cfg(target_os = "none")]
                #[embassy_executor::task]
                async fn #shutdown_task_name() {
                    <#struct_name #type_generics>::signal_shutdown_done();
                    core::future::pending::<()>().await;
                }
            }
        } else if has_mode_dep && has_deps {
            let join_call = nest_join_waits(&sub_shutdown_waits);
            quote! {
                #[cfg(target_os = "none")]
                #[embassy_executor::task]
                async fn #shutdown_task_name(
                    mutex: &'static embassy_sync::mutex::Mutex<
                        common::PlatformMutex,
                        #struct_name #type_generics,
                    >,
                ) {
                    loop {
                        #join_call.await;
                        {
                            let mut module = mutex.lock().await;
                            match common::module::Module::shutdown(&mut *module).await {
                                Ok(()) => {}
                                Err(e) => {
                                    common::log_error!(
                                        mod: stringify!(#struct_name),
                                        "shutdown error: {:?} — continue",
                                        e
                                    );
                                }
                            }
                        }
                        <#struct_name #type_generics>::signal_shutdown_done();
                    }
                }
            }
        } else {
            let join_call = nest_join_waits(&sub_shutdown_waits);
            quote! {
                #[cfg(target_os = "none")]
                #[embassy_executor::task]
                async fn #shutdown_task_name() {
                    loop {
                        #join_call.await;
                        <#struct_name #type_generics>::signal_shutdown_done();
                    }
                }
            }
        };

        quote! {
            #ready_part
            #shutdown_part
        }
    } else {
        quote! {}
    };

    let spawn_ready_at_start = if has_mode_dep {
        quote! {}
    } else {
        quote! {
            Self::signal_ready();
            Self::signal_shutdown_done();
        }
    };

    let spawnable_impl = if !has_deps && !has_submodules {
        quote! {
            #[cfg(target_os = "none")]
            impl #impl_generics common::module::Spawnable for #struct_name #type_generics #where_clause {
                fn spawn_tasks(self, spawner: embassy_executor::SendSpawner) {
                    #spawn_ready_at_start
                    Self::spawn_workers(self, spawner);
                }
            }
        }
    } else if has_deps {
        let submodule_spawns: Vec<_> = if has_submodules {
            submodules
                .iter()
                .map(|sub| {
                    let field = &sub.field_name;
                    let ty = &sub.type_path;
                    if sub.enabled {
                        quote! {
                            {
                                let #field = self
                                    .#field
                                    .take()
                                    .unwrap_or_else(|| panic!(concat!(stringify!(#struct_name), ".", stringify!(#field), " already taken")));
                                common::module::Spawnable::spawn_tasks(#field, spawner);
                            }
                        }
                    } else {
                        quote! {
                            let _ = self.#field.take();
                            <#ty>::signal_ready();
                            <#ty>::signal_shutdown_done();
                        }
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        let ready_task_spawn = if has_submodules {
            quote! { spawner.spawn(#ready_task_name().unwrap()); }
        } else {
            quote! {}
        };

        let shutdown_task_spawn = if has_submodules {
            if has_mode_dep {
                quote! { spawner.spawn(#shutdown_task_name(mutex).unwrap()); }
            } else {
                quote! { spawner.spawn(#shutdown_task_name().unwrap()); }
            }
        } else {
            quote! {}
        };

        quote! {
            #[cfg(target_os = "none")]
            impl #impl_generics common::module::Spawnable for #struct_name #type_generics #where_clause {
                fn spawn_tasks(mut self, spawner: embassy_executor::SendSpawner) {
                    #spawn_ready_at_start
                    #(#submodule_spawns)*
                    static MODULE: static_cell::StaticCell<
                        embassy_sync::mutex::Mutex<common::PlatformMutex, #struct_name #type_generics>
                    > = static_cell::StaticCell::new();
                    let mutex = MODULE.init(embassy_sync::mutex::Mutex::new(self));
                    Self::spawn_primary_task(mutex, spawner);
                    Self::spawn_workers(mutex, spawner);
                    #ready_task_spawn
                    #shutdown_task_spawn
                }
            }
        }
    } else if has_submodules {
        let submodule_spawns: Vec<_> = submodules
            .iter()
            .map(|sub| {
                let field = &sub.field_name;
                let ty = &sub.type_path;
                if sub.enabled {
                    quote! {
                        {
                            let #field = self.#field;
                            #field.spawn_tasks(spawner);
                        }
                    }
                } else {
                    quote! {
                        let _ = self.#field;
                        <#ty>::signal_ready();
                        <#ty>::signal_shutdown_done();
                    }
                }
            })
            .collect();

        quote! {
            #[cfg(target_os = "none")]
            impl #impl_generics common::module::Spawnable for #struct_name #type_generics #where_clause {
                fn spawn_tasks(mut self, spawner: embassy_executor::SendSpawner) {
                    #(#submodule_spawns)*
                    Self::spawn_workers(spawner);
                    spawner.spawn(#ready_task_name().unwrap());
                    spawner.spawn(#shutdown_task_name().unwrap());
                }
            }
        }
    } else {
        quote! {
            compile_error!("Module must have #[dep], #[submodule], or spawn_workers");
        }
    };

    let expanded = quote! {
        #input_stripped

        #ready_signal_and_methods

        #default_lifecycle_impl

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
