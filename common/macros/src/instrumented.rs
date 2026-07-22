use proc_macro::TokenStream;
use quote::quote;
use syn::{parse_macro_input, Expr, ItemFn, Path, Stmt};

pub fn instrumented_impl(attr: TokenStream, item: TokenStream) -> TokenStream {
    let task_id: Path = parse_macro_input!(attr as Path);
    let mut func = parse_macro_input!(item as ItemFn);

    let bind_start: Stmt = syn::parse_quote! {
        #[cfg(target_os = "none")]
        crate::runtime_stats::bind_running_task(#task_id);
    };
    let heartbeat_start: Stmt = syn::parse_quote! {
        crate::runtime_stats::heartbeat(#task_id);
    };

    let _ = wrap_loop_body(&mut func.block.stmts, &task_id);

    let mut new_stmts = vec![bind_start, heartbeat_start];
    new_stmts.extend(func.block.stmts.drain(..));
    func.block.stmts = new_stmts;

    TokenStream::from(quote! { #func })
}

fn wrap_loop_body(stmts: &mut [Stmt], task_id: &Path) -> bool {
    for stmt in stmts.iter_mut() {
        match stmt {
            Stmt::Expr(expr, _) => {
                if wrap_expr(expr, task_id) {
                    return true;
                }
            }
            Stmt::Local(local) => {
                if let Some(init) = &mut local.init {
                    if wrap_expr(&mut init.expr, task_id) {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    false
}

fn wrap_expr(expr: &mut Expr, task_id: &Path) -> bool {
    match expr {
        Expr::Loop(loop_expr) => {
            let orig_stmts = &loop_expr.body.stmts;

            let prepend_heartbeat: Stmt = syn::parse_quote! {
                crate::runtime_stats::heartbeat(#task_id);
            };

            let prepend_bind: Stmt = syn::parse_quote! {
                #[cfg(target_os = "none")]
                crate::runtime_stats::bind_running_task(#task_id);
            };

            let new_stmts = core::iter::once(prepend_heartbeat)
                .chain(core::iter::once(prepend_bind))
                .chain(orig_stmts.iter().cloned())
                .collect();

            loop_expr.body.stmts = new_stmts;
            true
        }
        Expr::Block(block) => wrap_loop_body(&mut block.block.stmts, task_id),
        _ => false,
    }
}
