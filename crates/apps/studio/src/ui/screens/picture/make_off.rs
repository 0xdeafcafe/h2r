//! Make in the browser: the view says why it has nothing to press. What
//! makes a picture is a program on the visitor's computer, or a service that
//! one signs in to, and a page starts neither (`make.rs` is h2studio's).

use bitmap_edit::LayerId;

use super::Front;
use crate::app::texture_editor::Clip;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::tokens::space;
use crate::ui::shell::Cx;

/// How wide the words are at most.
const WIDE: f32 = 420.0;
/// Why nothing is made here.
pub(super) const OFF: &str = "Not in the browser: a page cannot start the program that makes pictures. Have one made in h2studio or elsewhere, and bring it in";
pub(super) const HINT: &str = "h2studio makes pictures from words.";

#[derive(Default)]
pub(super) struct Make;

impl Make {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], _of: (Front, LayerId), _off: Option<&str>) -> Option<(String, Clip)> {
        cx.app.pixels.make_from = None;
        cx.app.pixels.dropped.clear();
        let [x, y] = cx.ui.cursor_screen_pos();
        let w = (room[0] - 2.0 * space::EDGE).clamp(1.0, WIDE);
        cx.ui.set_cursor_screen_pos([x + ((room[0] - w) * 0.5).max(0.0).floor(), y + 2.0 * space::EDGE]);
        feedback::explain(cx.ui, Level::Info, OFF, w);
        None
    }
}
