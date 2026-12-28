//! The Colour pane: the picker docked at the page's side
//! (docs/apps/studio/design/colour.md, "Docked"). It is there while a
//! colour or a gradient is picked in it, under the pane its field is in.

use crate::app::App;
use crate::app::shell::Page;
use crate::ui::kit::colour::docked;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::pane::inset;
use crate::ui::shell::{Cx, Pane, Place, SharedPane};

#[derive(Default)]
pub(super) struct Colour;

impl SharedPane for Colour {
    fn pane(&self) -> Pane {
        Pane::new("colour-picker", "Colour picker", Icon::Colour, Place::Below).size(430.0).floats()
    }

    fn beside(&self, _: &App, _: Page) -> bool {
        docked::name().is_some()
    }

    fn title(&self) -> Option<String> {
        docked::name()
    }

    fn follow(&mut self, ui: &dear_imgui_rs::Ui) -> bool {
        docked::room(ui);
        docked::comes()
    }

    fn leaves(&mut self, closes: bool) -> bool {
        if closes {
            docked::close();
        } else {
            docked::float();
        }
        true
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        inset(cx.ui, cx.room[0], |wide| docked::show(cx.ui, wide));
    }
}
