//! The Colour pane: the picker docked at the page's side
//! (docs/apps/studio/design/colour.md, "Docked"). It is there while a
//! colour or a gradient is picked in it, under the pane its field is in.

use crate::app::App;
use crate::app::shell::Page;
use crate::ui::kit::colour::docked;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::{Cx, Pane, Place, SharedPane};

#[derive(Default)]
pub(super) struct Colour;

impl SharedPane for Colour {
    fn pane(&self) -> Pane {
        Pane::new("colour-picker", "Colour picker", Icon::Colour, Place::Below).size(size::FORM_W).floats()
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
        Area::here(cx.ui, cx.room).scroll(cx.ui, "##docked-colour", |body| {
            body.inset(Pad::all(space::EDGE), |picker| picker.put(|wide| docked::show(cx.ui, wide)));
        });
    }
}
