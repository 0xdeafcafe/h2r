//! Everywhere the thing that wears the picture is seen, under the page
//! (docs/apps/studio/design/picture.md, "Everywhere it is seen"): in your
//! hands, held by someone else, on the ground and from far, each a picture of
//! it with what is painted. One that is pressed is what the page paints on.

use std::sync::Arc;

use dear_imgui_rs::{Key, TextureId};

use crate::api::models::seen::{Way, Wears};
use crate::app::App;
use crate::app::bitmap_preview::{Sight, Ways};
use crate::app::pixels::{Sides, View};
use crate::theme;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, label, line, mid, scroll, text, touch};
use crate::ui::screens::model::free;
use crate::ui::screens::parts::{texels, words_in};
use crate::ui::shell::Cx;

const KEY: &str = "picture-seen";
/// The least a card is wide, before they go under one another.
const CARD_W: f32 = 150.0;
/// The least of its picture.
const PICTURE_H: f32 = 72.0;
/// What is under it: its name, and what is said of it.
const WORDS: f32 = 2.0 * size::ROW;
const PLAYER_W: f32 = 120.0;

/// The way whose number was pressed.
pub(super) fn key(cx: &Cx<'_, '_>) -> Option<Way> {
    const KEYS: [Key; 4] = [Key::Key1, Key::Key2, Key::Key3, Key::Key4];
    let ui = cx.ui;
    let io = ui.io();
    if !free(ui) || ui.is_any_item_active() || io.key_shift() || io.key_alt() || io.key_super() || io.key_ctrl() {
        return None;
    }
    let n = KEYS.iter().position(|k| ui.is_key_pressed_with_repeat(*k, false))?;
    Way::ALL.get(n).copied()
}

/// Has the page paint on it as it is seen `way`.
pub(super) fn show(app: &mut App, way: Way) {
    if let Err(why) = app.bitmap_see(way) {
        return app.info(why);
    }
    let page = &mut app.pixels.page;
    if page.view != View::Make && page.sides() == Sides::Flat {
        page.show(Sides::Both);
    }
}

fn many(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// What a card says of it.
fn said(sight: &Sight) -> String {
    let wears = match &sight.wears {
        Wears::Same(_) => "the same picture".to_owned(),
        Wears::Other { size: [w, h], .. } => format!("its own picture, {w} by {h}"),
        Wears::Nothing => "no picture".to_owned(),
    };
    format!("{}, {wears}", many_faces(sight.faces))
}

fn many_faces(n: usize) -> String {
    format!("{} face{}", theme::thousands(n), if n == 1 { "" } else { "s" })
}

struct Card<'a> {
    way: Way,
    weapon: bool,
    sight: Result<&'a Sight, &'a str>,
    picture: Option<TextureId>,
    on: bool,
}

impl Card<'_> {
    /// Draws it `room` large. Whether it was pressed.
    fn show(&self, cx: &Cx<'_, '_>, room: [f32; 2]) -> bool {
        let ui = cx.ui;
        let name = self.way.label(self.weapon);
        let (says, warns) = match self.sight {
            Ok(sight) => (said(sight), sight.lacks.as_deref()),
            Err(why) => (why.to_owned(), None),
        };
        let number = Way::ALL.iter().position(|w| *w == self.way).map_or("", |n| ["1", "2", "3", "4"][n]);
        let does = warns.map_or_else(|| format!("{says}. A press has the page paint on it as it is seen here"), |why| format!("{says}. {why}"));
        let mut tip = Tip::new(name, &does);
        tip.key = Bound::Own(number);
        let _off = theme::off(ui, self.sight.err());
        let on = touch(ui, &label(name, &format!("picture-seen-{}", self.way.id())), room, &tip);
        let dl = theme::paint();
        fill(&dl, on.min, on.max, if self.on { t::SELECTED_CARD } else { on.ease(theme::FLAT_BUTTON, t::BUTTON_HOVER, t::BUTTON_PRESS) });
        let foot = [on.max[0], on.max[1] - WORDS];
        fill(&dl, on.min, foot, t::WELL);
        let wide = room[0] - 2.0 * space::ICON;
        match self.picture {
            Some(picture) => ui.get_window_draw_list().add_image(picture, on.min, foot, [0.0; 2], [1.0; 2], theme::ink([1.0; 4])),
            None => {
                let words = theme::fit(ui, if self.sight.is_ok() { "Being drawn" } else { "Not seen this way" }, wide);
                let x = on.min[0] + ((room[0] - ui.calc_text_size(&words)[0]) * 0.5).floor();
                text(ui, &dl, x, on.min[1], foot[1] - on.min[1], wide, t::DIM, &words);
            }
        }
        let x = on.min[0] + space::ICON;
        text(ui, &dl, x, foot[1], size::ROW, wide, t::TEXT, &theme::fit(ui, name, wide));
        let (mut at, ink) = (x, if warns.is_some() { t::WARN } else { t::DIM });
        if warns.is_some() {
            icon::draw_at(ui, Icon::Warning, [x, mid(foot[1] + size::ROW, size::ROW, size::ICON)], size::ICON, 1.0);
            at += size::ICON + space::ICON;
        }
        let left = (on.max[0] - space::ICON - at).max(1.0);
        text(ui, &dl, at, foot[1] + size::ROW, size::ROW, left, ink, &theme::fit(ui, warns.unwrap_or(&says), left));
        if self.on {
            line(&dl, on.min, on.max, t::LINK);
        }
        on.ring(ui, &dl, self.on);
        on.clicked
    }
}

/// The pane.
pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let ways = match cx.app.bitmap_ways() {
        None => {
            crate::perf::keep_drawing(KEY);
            return words_in(ui, "Finding everywhere it is seen\u{2026}");
        }
        Some(Err(why)) => return words_in(ui, &why),
        Some(Ok(ways)) => ways,
    };
    if cx.focused
        && let Some(way) = key(cx)
    {
        show(cx.app, way);
    }
    head(cx, &ways);
    let room = [cx.room[0], (cx.room[1] - size::PANE_TOOLS).max(1.0)];
    let gap = space::ICON;
    let all = ways.each.len();
    let columns = (((room[0] - gap) / (CARD_W + gap)).floor() as usize).clamp(1, all.max(1));
    let wide = ((room[0] - gap) / columns as f32 - gap).floor().max(1.0);
    let rows = all.div_ceil(columns);
    let least = PICTURE_H + WORDS;
    let high = if rows == 1 { (room[1] - gap).max(least) } else { (wide * 0.62).round().max(PICTURE_H) + WORDS };
    let inside = [wide, high - WORDS];
    // Small while it changes, and sharp once it rests.
    let paints = cx.app.picture_painting();
    let large = if paints { inside.map(|v| (v.round() as u32).max(8)) } else { texels(ui, inside) };
    let pictures = match cx.app.bitmap_cards(&ways, large, 1) {
        Ok((pictures, whole)) => {
            if !whole {
                crate::perf::keep_drawing(KEY);
            }
            pictures
        }
        Err(why) => return words_in(ui, &why),
    };
    let users = cx.app.pixels.tag.clone().map(|tag| cx.app.bitmap_users(&tag).unwrap_or_default()).unwrap_or_default();
    let on = cx.app.bitmap_way(&users);
    let mut to = None;
    scroll(ui, "##picture-seen-cards", room, || {
        let [x, y] = ui.cursor_screen_pos();
        for (n, (way, sight)) in ways.each.iter().enumerate() {
            let (column, row) = ((n % columns) as f32, (n / columns) as f32);

            ui.set_cursor_screen_pos([x + gap + column * (wide + gap), y + row * (high + gap)]);
            let picture = pictures.iter().find(|(w, _)| w == way);
            let picture = picture.and_then(|(w, p)| cx.studio.map_list.picture(cx.gpu, &format!("{KEY}-{}", w.id()), p));
            let sight = sight.as_ref().map_err(String::as_str);
            if (Card { way: *way, weapon: ways.weapon, sight, picture, on: on == Some(*way) }).show(cx, [wide, high]) {
                to = Some(*way);
            }
        }
        end_at(ui, [x, y + rows as f32 * (high + gap)]);
    });
    if let Some(way) = to {
        show(cx.app, way);
    }
}

/// How many models and pictures it has, and who holds it.
fn head(cx: &mut Cx<'_, '_>, ways: &Arc<Ways>) {
    let ui = cx.ui;
    let [models, pictures] = ways.counts;
    let words = format!("1 {}, {}, {}", if ways.weapon { "weapon" } else { "object" }, many(models, "model"), many(pictures, "picture"));
    let who = ways.players.len() > 1;
    let right = if who { ui.calc_text_size("Hands")[0].ceil() + 2.0 * space::ICON + PLAYER_W } else { 0.0 };
    let mut to = None;
    bar::pane_tools(ui, cx.room[0], right, |end| match end {
        End::Left => bar::said(ui, &words),
        End::Right if who => {
            let names: Vec<&str> = ways.players.iter().map(|(_, name)| name.as_str()).collect();
            let on = ways.players.iter().position(|(p, _)| Some(*p) == ways.player).unwrap_or(names.len());
            bar::word(ui, "Hands");
            let tip = Tip::new("Hands", "Who holds it, in your hands and in someone else's");
            let combo = Combo::new("picture-seen-hands", tip, names.get(on).copied().unwrap_or(""), PLAYER_W).bar();
            to = combo.choose(ui, &names, on).map(|n| ways.players[n].0);
        }
        End::Right => {}
    });
    if let Some(player) = to {
        cx.app.bitmap_held_by(player);
    }
}
