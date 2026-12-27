//! The Clouds tab of a `clds` tag in Tags: the way to the Sky tool's clouds
//! pane, which edits the open map's own
//! (docs/apps/studio/clouds-editor.md).

use dear_imgui_rs::Ui;
use map::TagId;

use crate::app::{Action, App, clouds};
use crate::fields::rich::ViewCx;
use crate::ui::kit::button::{Button, Tone};

/// The tab's id (`tag.view`'s `tab`).
pub const TAB: &str = "clouds";

/// The tab's row in the views table: ui/tags.rs draws [`tab`].
pub fn placeholder(_: &Ui, _: &App, _: TagId, _: &mut ViewCx<'_, '_>, _: &mut Vec<Action>) {}

/// The tab of `tag`.
pub fn tab(ui: &Ui, app: &mut App, tag: TagId) {
    if clouds::find(app).ok().and_then(|t| t.doc) != Some(tag) {
        crate::ui::kit::words::readout(ui, "These are not the open level's clouds. Their numbers are under Tag data.", None);
        return;
    }
    crate::ui::kit::words::readout(ui, "The World shows these clouds over the level, with the sky and the sun they are under.", None);
    let does = "The Sky tool with the clouds picked: their pictures, ready-made skies and every number";
    if Button::new("clds-open", "Open the clouds", does).tone(Tone::Primary).show(ui)
        && let Err(why) = clouds::open_editor(app)
    {
        app.info(why);
    }
}
