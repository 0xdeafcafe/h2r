//! Before and after of the thing in front: the game's own beside the
//! package's, and its values, each with its own way back.

use super::parts::Pack;
use crate::app::App;
use crate::app::past::{Drawing, Sides, Thing};
use crate::ui::kit::bar;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::{size, space};
use crate::ui::map_list::MapListUi;
use crate::ui::screens::history::icon;
use crate::ui::screens::history::seen::{Names, Seen, has_picture};
use crate::ui::shell::Cx;

const NAMES: Names<'static> = Names { sides: ["Halo 2", "The package"], missing: ["Halo 2 has none of its own", "The package takes it out"] };
/// From this width on the values stand beside the picture, and how much of
/// it they take there.
const WIDE: f32 = 760.0;
const VALUES: f32 = 0.38;

#[derive(Default)]
pub(super) struct Compare {
    /// The thing the rest is of.
    of: String,
    seen: Seen,
}

/// The thing in front.
fn front(app: &App) -> Option<Thing> {
    Some(app.past.holds.things().get(app.changes_front()?)?.thing.clone())
}

impl Compare {
    /// The line between before and after, moved by a key.
    pub(super) fn nudge(&mut self, by: f32) {
        self.seen.nudge(by);
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, pictures: &mut MapListUi, pack: &Pack) {
        let ui = cx.ui;
        let Some(thing) = front(cx.app) else {
            feedback::empty(ui, "changes-none-picked", Icon::Picture, "Pick a card", "It is shown here as Halo 2 has it, and as the package makes it", None, cx.room);
            return;
        };
        let of = format!("{}/{}", pack.id, thing.id);
        if self.of != of {
            *self = Self { of, ..Self::default() };
        }
        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = [(cx.room[0] - 2.0 * space::edge()).max(1.0), cx.room[1]];
        ui.set_cursor_screen_pos([x + space::edge(), y]);
        let (seen, page) = (&mut self.seen, &mut cx.app.past.page);
        bar::tools(ui, "changes-ways", w, 0.0, |end, _| {
            if end == bar::End::Left {
                seen.ways(ui, page, &thing);
            }
        });
        let at = [x + space::edge(), y + size::toolbar()];
        let room = [w, (h - size::toolbar() - space::edge()).max(1.0)];
        if !has_picture(&thing) {
            return self.values(cx, &thing, at, room);
        }
        let aside = w >= WIDE && !thing.values.is_empty();
        let under = if aside { 0.0 } else { self.seen.values_height(&thing, w, room[1]) };
        let picture = if aside { [(w * (1.0 - VALUES)).floor(), room[1]] } else { [w, (room[1] - under).max(60.0)] };
        ui.set_cursor_screen_pos(at);
        if thing.sides == Sides::None && thing.drawing == Drawing::Coming {
            feedback::empty(ui, "changes-drawing", icon(thing.kind), "Drawing it before and after\u{2026}", "The first one takes longest", None, picture);
        } else if let Some(play) = self.seen.compare(cx, pictures, &format!("changes-front/{}", thing.id), &thing, NAMES, picture)
            && let Err(why) = cx.app.holds_play(play)
        {
            cx.app.error(why);
        }
        if aside {
            let left = picture[0] + 2.0 * space::edge();
            self.values(cx, &thing, [at[0] + left, y], [w - left, h - space::edge()]);
        } else if under > 0.0 {
            self.values(cx, &thing, [at[0], at[1] + picture[1]], [w, under]);
        }
    }

    /// The values over `room` from `at`. One that is pressed is the game's
    /// own again.
    fn values(&mut self, cx: &mut Cx<'_, '_>, thing: &Thing, at: [f32; 2], room: [f32; 2]) {
        cx.ui.set_cursor_screen_pos(at);
        let back = self.seen.values(cx.ui, thing, room, Some(usize::MAX));
        if let Some(value) = back.and_then(|n| thing.values.get(n))
            && let Err(why) = cx.app.holds_undo(&value.id)
        {
            cx.app.error(why);
        }
    }
}
