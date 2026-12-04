//! The screens leaf features own, as the kit finds them: each feature's
//! install registers its screens by name ([`register`]), and the kit's
//! previews, checks and data validation ask the registry, so the kit names no
//! feature (`crate::ui_kit::screen_ids` holds the names the checks need).
//!
//! Boot adds them in `crate::registration::register_screens`, next to the
//! features' own registrations. A name not registered has no page here and falls
//! through to the kit's own pages ([`crate::ui_kit::screens::live`]).

use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::ui_kit::page::Live;

/// What a feature gives the kit for one of its screens.
#[derive(Clone, Copy)]
pub struct Hooks {
    /// The screen's page for `h2 ui preview` and the checks, when it has one
    /// beyond the kit's own list pages.
    pub live: Option<fn(&str) -> Option<Box<dyn Live>>>,
    /// Whether a Forge sheet's `open:` row may name it
    /// ([`crate::ui_kit::data`]'s props check).
    pub sheet: bool,
}

/// The registered screens, in registration order.
static SCREENS: Mutex<Vec<(&'static str, Hooks)>> = Mutex::new(Vec::new());

/// Writes what a map variant's line in the picker says.
pub type VariantDetail = fn(&forge_doc::ForgeDoc) -> String;
static VARIANT_DETAIL: OnceLock<VariantDetail> = OnceLock::new();

fn screens() -> MutexGuard<'static, Vec<(&'static str, Hooks)>> {
    SCREENS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Registers screen `name`; a second registration of one name replaces the first.
pub fn register(name: &'static str, hooks: Hooks) {
    let mut all = screens();
    match all.iter_mut().find(|(n, _)| *n == name) {
        Some(slot) => slot.1 = hooks,
        None => all.push((name, hooks)),
    }
}

/// Registers the function that writes a map variant's detail line.
pub fn register_variant_detail(f: VariantDetail) {
    let _ = VARIANT_DETAIL.set(f);
}

/// A unit test has no install: it registers the features' screens as boot does.
#[cfg(any(test, feature = "testing"))]
fn installed() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(crate::register_leaf_screens);
}

/// What `name`'s feature registered for it.
pub fn hooks(name: &str) -> Option<Hooks> {
    #[cfg(any(test, feature = "testing"))]
    installed();
    screens().iter().find(|(n, _)| *n == name).map(|(_, h)| *h)
}

/// Whether a Forge sheet's `open:` row may name `name`.
pub fn is_sheet_screen(name: &str) -> bool {
    crate::ui_kit::screen_ids::FORGE_SHEETS.contains(&name) || hooks(name).is_some_and(|h| h.sheet)
}

/// What a map variant's line in the picker says: its author and what it
/// adds. Empty, with a named gap, before the Forge screens register it.
pub fn variant_detail(doc: &forge_doc::ForgeDoc) -> String {
    #[cfg(any(test, feature = "testing"))]
    installed();
    match VARIANT_DETAIL.get() {
        Some(f) => f(doc),
        None => logging::gap!(String::new(), "no variant detail registered (the Forge screens' install)"),
    }
}
