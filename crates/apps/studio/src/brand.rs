//! The product's name, in one place (docs/apps/studio/editor.md): `ick`,
//! lower case everywhere, even at the start of a sentence. The binary is
//! `h2studio`, launched with `h2 studio`.
//!
//! [`PRODUCT`] is the window title, the macOS app menu, the About window (`ui::about`),
//! the process, the browser tab, the Start Page's heading
//! (`ui::screens::start`) and `h2 studio --help`. The macro gives the same
//! word as a literal, for `concat!` in const tables (the command
//! catalogue's labels).

#[macro_export]
#[doc(hidden)]
macro_rules! product {
    () => {
        "ick"
    };
}

/// The product's name.
pub const PRODUCT: &str = product!();

/// A window title: the open file as its tab shows it, an em dash, then the
/// product (`05b_deltatowers.scenario — ick`); the product alone with
/// nothing open.
pub fn title(open: Option<&str>) -> String {
    match open {
        Some(open) => format!("{open} \u{2014} {PRODUCT}"),
        None => PRODUCT.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_puts_the_open_thing_first() {
        assert_eq!(title(Some("05b_deltatowers.scenario")), "05b_deltatowers.scenario \u{2014} ick");
        assert_eq!(title(None), PRODUCT);
    }
}
