//! UI primitives (docs/rewrites/ui-prim/ui-primitives.md): a widget or a whole screen
//! a package defines in YAML from a fixed set of base ops and data points,
//! laid out by one pure function and lowered to the overlay items the
//! native renderer already draws. The engine has one interpreter for every
//! primitive; a feature gives values and behaviour, never layout.
//!
//! | Module | Is |
//! |---|---|
//! | [`expr`] | lengths and values: numbers, `%`, `$points`, `+ - * /`, `min`, `max`, `clamp` |
//! | [`doc`] | the YAML doc, parsed and checked by YAML path |
//! | [`layout`] | doc and values to [`layout::Shape`]s |
//! | [`lower`] | shapes to overlay items through a [`lower::Host`] |
//! | [`sample`] | a state's `samples:` as [`Values`], what `ui.render` draws with |
//! | [`points`] | the data-point registry: value, list, point, setter and action |
//! | [`stack`] | the native screen stack they draw through |

pub mod doc;
pub mod expr;
pub mod layout;
pub mod lower;
pub mod points;
pub mod sample;
pub mod stack;

pub use doc::{Finding, Primitive};
pub use layout::{Bounds, LayoutError, Missing, NoValues, PointRead, Shape, Values, layout};
pub use sample::SampleValues;
pub use lower::{Host, lower};
pub use stack::{Screen, Stack, Transition};
/// An effect's `params`, as the package wrote them.
pub use serde_yaml_ng::Value;

use frame_scene::{Overlay, OverlayError};

/// `doc` laid out in `view` and lowered onto `list`. A layout error is a
/// gap: logged through the host, nothing of the doc drawn.
pub fn draw_into(doc: &Primitive, view: Bounds, values: &dyn Values, host: &mut dyn Host, list: &mut Overlay) -> Result<(), OverlayError> {
    match layout(doc, view, values) {
        Ok(shapes) => lower(&shapes, host, list),
        Err(e) => {
            host.gap(&format!("ui primitive `{}`: {e}", doc.id));
            Ok(())
        }
    }
}

/// `doc` alone on a target `size`, in `view`: what `ui.render
/// {primitive}` and the game draw for it.
pub fn render(doc: &Primitive, size: [u32; 2], view: Bounds, values: &dyn Values, host: &mut dyn Host) -> Result<Overlay, OverlayError> {
    let mut list = Overlay::new(size);
    draw_into(doc, view, values, host, &mut list)?;
    Ok(list)
}

#[cfg(test)]
mod tests;
