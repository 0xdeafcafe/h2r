//! The browser's `names.rs`: a page opens one map of the disc at a time, so
//! the functions this level does not call have only the names of
//! `hs::identified` and of a listing.

use std::sync::Arc;

use hs::Learnt;

/// Why there are none from other maps.
const NOT_HERE: &str = "Not in the browser: the names other maps give, which h2studio reads off the whole disc";

#[derive(Default)]
pub struct Names {
    pub(super) learnt: Arc<Learnt>,
    /// As the native one's, which it goes up with.
    pub(crate) turn: u64,
}

impl Names {
    pub(crate) fn reading(&self) -> Option<String> {
        None
    }

    pub(crate) fn failed(&self) -> Option<&str> {
        Some(NOT_HERE)
    }
}

impl crate::app::App {
    pub(super) fn learn_script_names_again(&mut self) {
        self.info(NOT_HERE);
    }
}
