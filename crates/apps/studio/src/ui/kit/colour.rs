//! Colours (docs/apps/studio/design/colour.md): what a stored colour is
//! ([`value`]), one along a distance, a height or a day ([`stops`]), and the
//! pieces they are changed with: a field for either ([`field`],
//! [`gradient`]), the picker both open ([`picker`], [`face`], [`strip`]), at
//! the page's side too ([`docked`]), the eyedropper ([`dropper`]), sets of
//! colours ([`swatches`]) and many changed together ([`many`]). A part here
//! takes the numbers as the game or the file keeps them and hands them back
//! the same way: [`Kept`] says which way that is, and one nobody changed
//! keeps its bits.

use dear_imgui_rs::Ui;

pub(crate) mod docked;
pub(crate) mod dropper;
mod face;
pub(crate) mod field;
pub(crate) mod gradient;
pub(crate) mod many;
mod pane;
mod picker;
mod stops;
mod strip;
pub(crate) mod swatches;
pub(crate) mod upright;
pub(crate) mod value;
mod wheel;

pub(crate) use field::ColourField;
pub(crate) use gradient::{Along, Gradient};
#[allow(unused_imports)]
pub(crate) use picker::Capture as CapturePicker;
pub(crate) use upright::{Stop, Upright};
pub(crate) use stops::{Clip, ClipStop};
pub(crate) use value::{Colour, Kept};

/// Before the window's first part draws.
pub(super) fn begin(ui: &Ui) {
    dropper::begin(ui);
}

/// After its last: the panes, then the eyedropper over all of it.
pub(super) fn end(ui: &Ui) {
    picker::end(ui);
    many::end(ui);
    dropper::end(ui);
}

/// What the status bar says while the picker or the eyedropper is up: how to
/// use it, and what it is on.
pub(crate) fn says(ui: &Ui) -> Option<(&'static str, Option<String>)> {
    let open = picker::says(ui);
    if dropper::on() {
        let on = open.map(|(_, on)| on);
        return Some(("Click to take this colour. Drag takes the middle of a square. Escape lets go.", on));
    }
    open.map(|(hint, on)| (hint, Some(on)))
}

/// What was done to a colour or a gradient this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Hit {
    /// It has another value: store it.
    pub changed: bool,
    /// The drag, the typed number or the pick is over: what was stored since
    /// the last one is one step of Undo.
    pub done: bool,
}

impl Hit {
    /// A change that is over at once.
    pub(crate) const ONCE: Hit = Hit { changed: true, done: true };

    /// Both of them.
    pub(crate) fn and(self, other: Hit) -> Hit {
        Hit { changed: self.changed || other.changed, done: self.done || other.done }
    }
}
