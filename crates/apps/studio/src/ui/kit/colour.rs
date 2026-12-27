//! Colours (docs/apps/studio/design/colour.md): what a stored colour is
//! ([`value`]), one along a distance, a height or a day ([`gradient`]), and
//! the pieces they are changed with. A part here takes the numbers as the
//! game or the file keeps them and hands them back the same way: [`Kept`]
//! says which way that is, and one nobody changed keeps its bits.

pub(crate) mod field;
pub(crate) mod gradient;
pub(crate) mod value;

pub(crate) use field::ColourField;
pub(crate) use gradient::{Along, Gradient};
pub(crate) use value::{Colour, Kept};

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
