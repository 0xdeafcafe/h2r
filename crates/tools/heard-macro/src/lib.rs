//! `#[heard]` on an `impl` block: each method that changes `self` and can be
//! called from outside its module first says its name and its arguments to
//! `::heard::enter` (docs/apps/studio/ui-hits.md). ick puts it on the
//! blocks its interface calls, in the test build alone
//! (`#[cfg_attr(test, heard_macro::heard)]`), so a test can write down what a
//! press sent without a line of the shipped program knowing of it.
//!
//! Left alone: a method that only reads (`&self`), a private one, a `const` or
//! `async` one, and one that gives back a borrow, which is a look at what is
//! there. One that only reads and takes `&mut self` for what it keeps cannot
//! be seen from its signature: `heard(looks(level_index, level_values))` names
//! those, and `::heard::look` keeps what they call untold as well.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{FnArg, Ident, ImplItem, ImplItemFn, ItemImpl, Pat, ReturnType, Token, Type, Visibility, parenthesized, parse_quote};

#[proc_macro_attribute]
pub fn heard(looks: proc_macro::TokenStream, block: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let told = syn::parse::<Looks>(looks).and_then(|looks| tell(&looks, syn::parse::<ItemImpl>(block)?));
    told.unwrap_or_else(syn::Error::into_compile_error).into()
}

/// `looks(a, b)`: the methods that only read. Or nothing.
#[derive(Default)]
struct Looks(Vec<Ident>);

impl Parse for Looks {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.is_empty() {
            return Ok(Self::default());
        }
        let word: Ident = input.parse()?;
        if word != "looks" {
            return Err(syn::Error::new(word.span(), "`looks(...)`, or nothing"));
        }
        let names;
        parenthesized!(names in input);
        Ok(Self(Punctuated::<Ident, Token![,]>::parse_terminated(&names)?.into_iter().collect()))
    }
}

fn tell(looks: &Looks, mut block: ItemImpl) -> syn::Result<TokenStream> {
    let mut left = looks.0.clone();
    for item in &mut block.items {
        if let ImplItem::Fn(method) = item
            && changes(method)
        {
            let before = left.len();
            left.retain(|name| *name != method.sig.ident);
            if left.len() < before {
                method.block.stmts.insert(0, parse_quote!(let __heard = ::heard::look();));
            } else {
                say_first(method);
            }
        }
    }
    // A name that is gone, or that would not be told anyway.
    if let Some(name) = left.first() {
        return Err(syn::Error::new(name.span(), format!("no method here called `{name}` would be told")));
    }
    Ok(quote!(#block))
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
        tell(&Looks::default(), syn::parse_str(block).unwrap()).unwrap().to_string()
    }

    /// Would fail if a method that is said to read were told all the same, or
    /// a name that is no longer there were let by.
    #[test]
    fn a_method_that_is_said_to_look_is_not_told() {
        let block = || syn::parse_str("impl App { pub fn a(&mut self) {} pub fn b(&mut self) {} }").unwrap();
        let words = tell(&syn::parse_str("looks(a)").unwrap(), block()).unwrap().to_string();
        assert!(words.contains(":: heard :: look ()"), "{words}");
        assert!(!words.contains("enter (\"a\""), "{words}");
        assert!(words.contains("enter (\"b\""), "{words}");
        assert!(tell(&syn::parse_str("looks(c)").unwrap(), block()).is_err());
        assert!(syn::parse_str::<Looks>("skips(a)").is_err());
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
