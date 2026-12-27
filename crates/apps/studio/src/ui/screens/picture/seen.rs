//! Everywhere the thing that wears the picture is seen, under the page
//! (docs/apps/studio/design/picture.md, "Everywhere it is seen"): in your
//! hands, held by someone else, on the ground and from far, each a picture of
//! it with what is painted. One that is pressed is what the page paints on.

use std::sync::Arc;

use dear_imgui_rs::{Key, TextureId};

use crate::app::in_hands::seen::{Way, Wears};
use crate::app::App;
use crate::app::bitmap_preview::{FarPaint, Sight, Ways};
use crate::app::object_picture::ObjectPicture;
use crate::app::pixels::{Sides, View};
use crate::theme;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Button;
use crate::ui::kit::card::cover;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, label, line, mid, scroll, text, touch};
use crate::ui::screens::model::free;
use crate::ui::screens::parts::{texels, words_in};
use crate::ui::shell::Cx;

use super::who;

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

/// What is missing on the small picture it has from far away, the word on
/// the button for it and what that does.
fn far_lacks(far: Option<FarPaint>) -> Option<[&'static str; 3]> {
    match far? {
        FarPaint::There => None,
        FarPaint::Not => Some(["Not painted yet", "Paint it too", "What you painted goes on its small picture as well, in a layer of its own"]),
        FarPaint::Behind => Some(["Painted before your last changes", "Paint it again", "Its layer on the small picture is made again from what is painted now"]),
    }
}

/// What was pressed on a card.
enum Press {
    See,
    PaintToo,
}

struct Card<'a> {
    way: Way,
    weapon: bool,
    sight: Result<&'a Sight, &'a str>,
    picture: Option<TextureId>,
    on: bool,
    /// Its picture of its own lacks the paint.
    lacks: Option<[&'static str; 3]>,
}

impl Card<'_> {
    /// Draws it `room` large. What of it was pressed.
    fn show(&self, cx: &Cx<'_, '_>, room: [f32; 2]) -> Option<Press> {
        let ui = cx.ui;
        let name = self.way.label(self.weapon);
        let (says, warns) = match self.sight {
            Ok(sight) => (said(sight), self.lacks.map(|[why, ..]| why).or(sight.lacks.as_deref())),
            Err(why) => (why.to_owned(), None),
        };
        let start = ui.cursor_screen_pos();
        let end = [start[0] + room[0], start[1] + room[1]];
        let number = Way::ALL.iter().position(|w| *w == self.way).map_or("", |n| ["1", "2", "3", "4"][n]);
        let does = warns.map_or_else(|| format!("{says}. A press has the page paint on it as it is seen here"), |why| format!("{says}. {why}"));
        let mut tip = Tip::new(name, &does);
        tip.key = Bound::Own(number);
        let _off = theme::off(ui, self.sight.err());
        // The row with a button in it is not a part of what is pressed.
        let pressed = [room[0], room[1] - if self.lacks.is_some() { size::ROW } else { 0.0 }];
        let on = touch(ui, &label(name, &format!("picture-seen-{}", self.way.id())), pressed, &tip);
        let dl = theme::paint();
        fill(&dl, on.min, end, if self.on { t::SELECTED_CARD } else { on.ease(theme::FLAT_BUTTON, t::BUTTON_HOVER, t::BUTTON_PRESS) });
        let foot = [end[0], end[1] - WORDS];
        fill(&dl, on.min, foot, t::WELL);
        let wide = room[0] - 2.0 * space::ICON;
        match self.picture {
            Some(picture) => {
                // It was drawn for this room.
                let size = [0, 1].map(|i| (foot[i] - on.min[i]).round() as u32);
                cover(ui, (picture, size), on.min, foot, [0.5; 2]);
            }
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
        let mut to = None;
        let mut left = end[0] - space::ICON - at;
        if let Some([_, word, does]) = self.lacks {
            let button = Button::new("picture-seen-paint-far", word, does).beside_field();
            let from = (end[0] - button.natural(ui)).max(at);
            ui.set_cursor_screen_pos([from, foot[1] + size::ROW]);
            to = button.show(ui).then_some(Press::PaintToo);
            left = from - space::ICON - at;
        }
        text(ui, &dl, at, foot[1] + size::ROW, size::ROW, left, ink, warns.unwrap_or(&says));
        if self.on {
            line(&dl, on.min, end, t::LINK);
        }
        on.ring(ui, &dl, self.on);
        to.or(on.clicked.then_some(Press::See))
    }
}

/// The pictures of the cards by the game's renderer.
#[derive(Default)]
pub(super) struct Cards {
    each: Vec<(Way, ObjectPicture)>,
    /// The one whose turn it is while the brush is down.
    turn: usize,
}

impl Cards {
    /// Those of `ways` the game draws, `size` large, once they are read.
    /// While something is painted one of them follows each frame.
    fn in_game(&mut self, cx: &mut Cx<'_, '_>, ways: &Ways, size: [u32; 2]) -> Vec<(Way, TextureId)> {
        if cx.gpu.ctx.is_none() {
            return Vec::new();
        }
        let seconds = cx.app.object_clock.held();
        let each = ways.each.iter().filter_map(|(way, sight)| Some((*way, cx.app.bitmap_way_in_game(sight.as_ref().ok()?, *way, size, Some(seconds))?)));
        let all: Vec<_> = each.collect();
        let paints = cx.app.picture_painting();
        self.turn = self.turn.wrapping_add(1);
        let turn = self.turn % all.len().max(1);
        let mut out = Vec::new();
        for (n, (way, (stood, shot))) in all.into_iter().enumerate() {
            let at = self.each.iter().position(|(w, _)| *w == way).unwrap_or_else(|| {
                self.each.push((way, ObjectPicture::default()));
                self.each.len() - 1
            });
            let picture = &mut self.each[at].1;
            let shown = match picture.last().filter(|_| paints && n != turn) {
                Some(last) => Some(last),
                None => picture.stands(cx.app, cx.gpu, shot, &stood),
            };
            out.extend(shown.map(|id| (way, id)));
        }
        out
    }

    /// The pane.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        draw(cx, self);
    }
}

fn draw(cx: &mut Cx<'_, '_>, cards: &mut Cards) {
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
    let game = cards.in_game(cx, &ways, texels(ui, inside));
    let drawn: Vec<Way> = game.iter().map(|(way, _)| *way).collect();
    let pictures = match cx.app.bitmap_cards(&ways, large, 1, &drawn) {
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
    let far = ways.way(Way::Far).ok().and_then(|sight| match &sight.wears {
        Wears::Other { picture, .. } => cx.app.bitmap_far(picture),
        _ => None,
    });
    let mut to = None;
    scroll(ui, "##picture-seen-cards", room, || {
        let [x, y] = ui.cursor_screen_pos();
        for (n, (way, sight)) in ways.each.iter().enumerate() {
            let (column, row) = ((n % columns) as f32, (n / columns) as f32);

            ui.set_cursor_screen_pos([x + gap + column * (wide + gap), y + row * (high + gap)]);
            let picture = pictures.iter().find(|(w, _)| w == way);
            let picture = match game.iter().find(|(w, _)| w == way) {
                Some((_, id)) => Some(*id),
                None => picture.and_then(|(w, p)| cx.studio.map_list.picture(cx.gpu, &format!("{KEY}-{}", w.id()), p)),
            };
            let sight = sight.as_ref().map_err(String::as_str);
            let lacks = far_lacks(far).filter(|_| *way == Way::Far);
            let card = Card { way: *way, weapon: ways.weapon, sight, picture, on: on == Some(*way), lacks };
            to = card.show(cx, [wide, high]).map(|press| (*way, press)).or(to.take());
        }
        end_at(ui, [x, y + rows as f32 * (high + gap)]);
    });
    match to {
        Some((way, Press::See)) => show(cx.app, way),
        Some((_, Press::PaintToo)) => match cx.app.bitmap_paint_far() {
            Ok(tag) => cx.app.info(format!("Painted on {} too", leaf(&tag))),
            Err(why) => cx.app.info(why),
        },
        None => {}
    }
}

/// The last name of a tag's path.
fn leaf(tag: &str) -> &str {
    tag.rsplit(['\\', ':']).next().unwrap_or(tag)
}

/// How many models and pictures it has, and who holds it.
fn head(cx: &mut Cx<'_, '_>, ways: &Arc<Ways>) {
    let ui = cx.ui;
    let [models, pictures] = ways.counts;
    let words = format!("1 {}, {}, {}", if ways.weapon { "weapon" } else { "object" }, many(models, "model"), many(pictures, "picture"));
    let who = ways.players.len() > 1;
    let hands = if who { bar::GAP + ui.calc_text_size("Hands")[0].ceil() + 2.0 * space::ICON + PLAYER_W } else { 0.0 };
    let mut to = None;
    bar::pane_tools(ui, cx.room[0], who::only_wide(ui) + hands, |end| match end {
        End::Left => bar::said(ui, &words),
        End::Right => {
            who::only(ui, cx.app);
            if !who {
                return;
            }
            bar::gap(ui);
            let names: Vec<&str> = ways.players.iter().map(|(_, name)| name.as_str()).collect();
            let on = ways.players.iter().position(|(p, _)| Some(*p) == ways.player).unwrap_or(names.len());
            bar::word(ui, "Hands");
            let tip = Tip::new("Hands", "Who holds it, in your hands and in someone else's");
            let combo = Combo::new("picture-seen-hands", tip, names.get(on).copied().unwrap_or(""), PLAYER_W).bar();
            to = combo.choose(ui, &names, on).map(|n| ways.players[n].0);
        }
    });
    if let Some(player) = to {
        cx.app.bitmap_held_by(player);
    }
}
