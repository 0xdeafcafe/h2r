//! The product's name, in one place (docs/apps/studio/editor.md). The
//! binary is `h2studio`; what a person reads names the product.
//!
//! - [`PRODUCT`]: the name as plain text, `(soon)` and all: the window
//!   title, the macOS app menu, the About panel, the process, the browser
//!   tab and `h2 studio --help`.
//! - [`NAME`] and [`TAG`]: its two parts, for where Studio draws the name
//!   itself and sets the tag smaller (`theme::wordmark`).
//!
//! The macros give the same words as literals, for `concat!` in const
//! tables (the command catalogue's labels).

#[macro_export]
#[doc(hidden)]
macro_rules! product_name {
    () => {
        "Halo 2 Studio 2"
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! product_tag {
    () => {
        "(soon)"
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! product {
    () => {
        concat!($crate::product_name!(), " ", $crate::product_tag!())
    };
}

/// The name without its tag.
pub const NAME: &str = product_name!();
/// The tag drawn smaller after [`NAME`].
pub const TAG: &str = product_tag!();
/// The whole name as plain text.
pub const PRODUCT: &str = product!();

/// A window title: the open thing, then the product
/// (`Regret :: Halo 2 Studio 2 (soon)`); the product alone with nothing
/// open.
pub fn title(open: Option<&str>) -> String {
    match open {
        Some(open) => format!("{open} :: {PRODUCT}"),
        None => PRODUCT.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_puts_the_open_thing_first() {
        assert_eq!(PRODUCT, format!("{NAME} {TAG}"));
        assert_eq!(title(Some("Regret")), format!("Regret :: {PRODUCT}"));
        assert_eq!(title(None), PRODUCT);
    }
}
