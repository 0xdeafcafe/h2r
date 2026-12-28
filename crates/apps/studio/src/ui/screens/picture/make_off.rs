//! Make in the browser: the view says why it has nothing to press. What
//! makes a picture is a program on the visitor's computer, or a service that
//! one signs in to, and a page starts neither (`make.rs` is h2studio's).

use bitmap_edit::LayerId;

use super::Front;
use crate::app::texture_editor::Clip;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::tokens::{size, space};
use crate::ui::shell::Cx;

/// Why nothing is made here.
pub(super) const OFF: &str = "Not in the browser: a page cannot start the program that makes pictures. Have one made in h2studio or elsewhere, and bring it in";
pub(super) const HINT: &str = "h2studio makes pictures from words.";

#[derive(Default)]
pub(super) struct Make;

impl Make {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], _of: (Front, LayerId), _off: Option<&str>) -> Option<(String, Clip)> {
        cx.app.pixels.make_from = None;
        cx.app.pixels.dropped.clear();
        Area::here(cx.ui, room).pad(Pad::all(space::EDGE))
            .stick(Stick::Top, [size::FORM_W, room[1]])
            .scroll(cx.ui, "##picture-make-unavailable", |column| {
                column.put(|w| feedback::explain(cx.ui, Level::Info, OFF, w));
            });
        None
    }
}
