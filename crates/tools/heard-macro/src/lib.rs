//! `#[heard]` on an `impl` block: each method that changes `self` and can be
//! called from outside its module first says its name and its arguments to
//! `::heard::enter` (docs/apps/studio/ui-hits.md). ick puts it on the
//! blocks its interface calls, in the test build alone
//! (`#[cfg_attr(test, heard_macro::heard)]`), so a test can write down what a
//! press sent without a line of the shipped program knowing of it.
//!
//! Left alone: a method that only reads (`&self`), a private one, a `const` or
//! `async` one, and one that gives back a borrow, which is a look at what is
//! there.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{FnArg, ImplItem, ImplItemFn, ItemImpl, Pat, ReturnType, Type, Visibility, parse_quote};

#[proc_macro_attribute]
pub fn heard(_: proc_macro::TokenStream, block: proc_macro::TokenStream) -> proc_macro::TokenStream {
    match syn::parse::<ItemImpl>(block) {
        Ok(block) => tell(block).into(),
        Err(why) => why.into_compile_error().into(),
    }
}

fn tell(mut block: ItemImpl) -> TokenStream {
    for item in &mut block.items {
        if let ImplItem::Fn(method) = item
            && changes(method)
        {
            say_first(method);
        }
    }
    quote!(#block)
}

/// Whether a call of it from another module can change what it is called on.
fn changes(method: &ImplItemFn) -> bool {
    let sig = &method.sig;
    let takes_it = sig.receiver().is_some_and(|me| me.reference.is_some() && me.mutability.is_some());
    let looks = matches!(&sig.output, ReturnType::Type(_, gives) if borrows(gives));
    takes_it && !looks && sig.constness.is_none() && sig.asyncness.is_none() && !matches!(method.vis, Visibility::Inherited)
}

/// `&T`, and `Option<&T>`, `Result<&mut T, E>`, `(&T, U)`: what it gives back
/// is still part of `self`. So is `Ref<'_, T>`, and `impl Iterator`.
fn borrows(gives: &Type) -> bool {
    match gives {
        Type::Reference(held) => !matches!(&held.lifetime, Some(l) if l.ident == "static"),
        Type::Tuple(all) => all.elems.iter().any(borrows),
        Type::Path(path) => path.path.segments.last().is_some_and(|last| match &last.arguments {
            syn::PathArguments::AngleBracketed(of) => of.args.iter().any(|a| match a {
                syn::GenericArgument::Type(t) => borrows(t),
                syn::GenericArgument::Lifetime(l) => l.ident != "static",
                _ => false,
            }),
            _ => false,
        }),
        Type::ImplTrait(_) => true,
        _ => false,
    }
}

fn say_first(method: &mut ImplItemFn) {
    let name = method.sig.ident.to_string();
    let given: Vec<_> = method
        .sig
        .inputs
        .iter()
        .filter_map(|input| match input {
            FnArg::Typed(typed) => match &*typed.pat {
                Pat::Ident(named) => Some(named.ident.clone()),
                _ => None,
            },
            FnArg::Receiver(_) => None,
        })
        .collect();
    let words = given.iter().map(|ident| ident.to_string().trim_start_matches('_').to_owned());
    let within = format_ident!("__heard");
    let first = parse_quote! {
        let #within = ::heard::enter(#name, || {
            #[allow(unused_imports)]
            use ::heard::{Shown as _, Unshown as _};
            #[allow(unused_mut)]
            let mut __all = ::heard::Values::default();
            #(__all.put(#words, (&::heard::Of(&#given)).words());)*
            __all.finish()
        });
    };
    method.block.stmts.insert(0, first);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(block: &str) -> String {
        tell(syn::parse_str(block).unwrap()).to_string()
    }

    /// Would fail if a look at the state were written down as a change of it,
    /// or a change missed.
    #[test]
    fn only_a_method_that_changes_it_from_outside_is_told() {
        for changing in [
            "pub fn a(&mut self) {}",
            "pub(crate) fn a(&mut self, to: f32) -> Result<(), String> { Ok(()) }",
            "pub(in crate::app) fn a(&mut self) -> Option<u32> { None }",
            "pub fn a(&mut self) -> &'static str { \"\" }",
        ] {
            assert!(told(&format!("impl App {{ {changing} }}")).contains(":: heard :: enter (\"a\""), "{changing}");
        }
        for looking in [
            "pub fn a(&self) {}",
            "fn a(&mut self) {}",
            "pub fn a(&mut self) -> &str { \"\" }",
            "pub fn a(&mut self) -> Option<&mut u8> { None }",
            "pub fn a(mut self) -> Self { self }",
            "pub fn a(&mut self) -> std::cell::Ref<'_, u8> { todo!() }",
            "pub fn a(&mut self) -> impl Iterator<Item = u8> { [].into_iter() }",
            "pub fn a() {}",
            "pub const fn a(&mut self) {}",
        ] {
            assert!(!told(&format!("impl App {{ {looking} }}")).contains("heard"), "{looking}");
        }
    }
}
