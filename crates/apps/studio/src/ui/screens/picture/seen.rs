//! Everywhere the thing that wears the picture is seen, under the page
//! (docs/apps/studio/design/picture.md, "Everywhere it is seen"): in your
//! hands, held by someone else, on the ground and from far, each a picture of
//! it with what is painted. One that is pressed is what the page paints on.

use std::sync::Arc;

use dear_imgui_rs::{Key, TextureId};
use shader_edit::instance::{Glow, Swing};

use crate::app::in_hands::seen::{OTHERS, Way, Wears};
use crate::app::{Action, App, NavAction};
use crate::app::bitmap_preview::{FarPaint, Sight, Skin, Subject, User, Ways, things};
use crate::app::object_picture::ObjectPicture;
use crate::app::pixels::{Sides, View};
use crate::theme;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Button;
use crate::ui::kit::card::cover;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, label, line, still, text, touch};
use crate::ui::screens::model::free;
use crate::ui::screens::parts::{texels, words_in};
use crate::ui::shell::Cx;

use super::worn::Worn;
use super::{glows, who};

const KEY: &str = "picture-seen";
/// The least a card is wide, before they go under one another.
const CARD_W: f32 = size::LEVEL_CHOOSER;
/// The least of its picture.
const PICTURE_H: f32 = size::VALUE_ROW_NUMBER;
/// What is under it: its name, and what is said of it.
const WORDS: f32 = size::ROW * 2.0;
const PLAYER_W: f32 = size::FORM_INLINE_MIN;
const HELD_BY: &str = "Held by";
/// Of one swing of a glow, side by side on a card: the most there are, the
/// fewest, and how wide each is before one is left out.
const MOMENTS: usize = 5;
const FEWEST: usize = 3;
const MOMENT_W: f32 = size::VALUE_ROW_INLINE;

/// For a weapon with no first-person pose, show its two posed views first.
fn order(ways: &Ways) -> [Way; 4] {
    if ways.bare { [Way::Held, Way::Ground, Way::Hands, Way::Far] } else { Way::ALL }
}

/// The way whose number was pressed.
pub(super) fn key(cx: &mut Cx<'_, '_>) -> Option<Way> {
    const KEYS: [Key; 4] = [Key::Key1, Key::Key2, Key::Key3, Key::Key4];
    let ui = cx.ui;
    let io = ui.io();
    if !free(ui) || ui.is_any_item_active() || io.key_shift() || io.key_alt() || io.key_super() || io.key_ctrl() {
        return None;
    }
    let n = KEYS.iter().position(|k| ui.is_key_pressed_with_repeat(*k, false))?;
    let ways = cx.app.bitmap_ways()?.ok()?;
    let way = order(&ways)[n];
    ways.each.iter().any(|(w, _)| *w == way).then_some(way)
}

/// Has the page paint on it as it is seen `way`.
pub(super) fn show(app: &mut App, way: Way) {
    if let Err(why) = app.bitmap_see(way) {
        return app.info(why);
    }
    bring(app);
}

/// Has the page paint on `thing`, which wears the picture too.
fn put_on(app: &mut App, thing: Subject) {
    let Some(tag) = app.pixels.tag.clone() else { return };
    app.bitmap_preview.pick(&tag, thing);
    bring(app);
}

/// Has what wears the picture in sight.
fn bring(app: &mut App) {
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
    format!("{} face{}", crate::ui::kit::words::thousands(n), if n == 1 { "" } else { "s" })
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

const SET_UP: [&str; 3] =
    ["No arms or pose", "Set it up", "Goes to its first_person list, in its fields: a model for whoever holds it, and the arms' animations. Until it has them the one on the ground stands in"];

/// What was pressed on a card.
enum Press {
    See,
    /// The button for what it lacks.
    Mend,
}

struct Card<'a> {
    way: Way,
    number: &'static str,
    name: &'a str,
    sight: Result<&'a Sight, &'a str>,
    picture: Option<TextureId>,
    on: bool,
    /// What it lacks that a button can give it: its picture of its own the
    /// paint, or a hand to hold it.
    lacks: Option<[&'static str; 3]>,
}

impl Card<'_> {
    /// Draws it `room` large. What of it was pressed.
    fn show(&self, cx: &Cx<'_, '_>, area: Area) -> Option<Press> {
        let ui = cx.ui;
        let name = self.name;
        let (says, warns) = match self.sight {
            Ok(sight) => (said(sight), self.lacks.map(|[why, ..]| why).or(sight.lacks.as_deref())),
            Err(why) => (why.to_owned(), None),
        };
        let (_, end) = area.corners();
        let does = warns.map_or_else(|| format!("{says}. A press has the page paint on it as it is seen here"), |why| format!("{says}. {why}"));
        let mut tip = Tip::new(name, &does);
        tip.key = Bound::Own(self.number);
        let _off = crate::ui::kit::touch::disabled::off(ui, self.sight.err());
        let mut card = Dock::new(ui, area);
        let note = card.cut(Edge::Bottom, Len::Is(size::ROW));
        let title = card.cut(Edge::Bottom, Len::Is(size::ROW));
        let image = card.rest();
        // The footer button is outside the card’s selection target.
        let pressed = if self.lacks.is_some() { [area.width(), image.height() + title.height()] } else { area.size() };
        let on = touch(ui, &label(name, &format!("picture-seen-{}", self.way.id())), pressed, &tip);
        let dl = theme::paint();
        fill(&dl, on.min, end, if self.on { t::SELECTED_CARD } else { on.ease(theme::FLAT_BUTTON, t::BUTTON_HOVER, t::BUTTON_PRESS) });
        image.paint(t::WELL);
        match self.picture {
            Some(picture) => {
                let (a, b) = image.corners();
                cover(ui, (picture, image.size().map(|side| side.round() as u32)), a, b, [0.5; 2]);
            }
            None => {
                let message = if self.sight.is_ok() { "Being drawn" } else { "Not seen this way" };
                let message = crate::ui::kit::words::fit(ui, message, image.width());
                let label = image.stick(Stick::Centre, [ui.calc_text_size(&message)[0].ceil(), size::ROW]);
                write(ui, label, t::DIM, &message);
            }
        }
        write(ui, title.pad(Pad::sides(space::ICON, 0.0)), t::TEXT, name);
        let mut footer = Dock::new(ui, note.pad(Pad { left: space::ICON, ..Pad::default() }));
        footer.gap(space::ICON);
        if warns.is_some() {
            let icon = footer.cut(Edge::Left, Len::Is(size::ICON)).stick(Stick::Centre, [size::ICON; 2]);
            icon::draw_at(ui, Icon::Warning, icon.corners().0, size::ICON, 1.0);
        }
        let mut to = None;
        if let Some([_, word, does]) = self.lacks {
            let id = if self.way == Way::Hands { "picture-seen-set-up" } else { "picture-seen-paint-far" };
            let button = Button::new(id, word, does).beside_field();
            footer.right(Len::Is(button.natural(ui)), |field| {
                to = button.width(field.width()).show(ui).then_some(Press::Mend);
            });
        }
        let ink = if warns.is_some() { t::WARN } else { t::DIM };
        write(ui, footer.rest().pad(Pad { right: space::ICON, ..Pad::default() }), ink, warns.unwrap_or(&says));
        if self.on {
            line(&dl, on.min, end, t::LINK);
        }
        on.ring(ui, &dl, self.on);
        to.or(on.clicked.then_some(Press::See))
    }
}

fn write(ui: &dear_imgui_rs::Ui, area: Area, ink: [f32; 4], words: &str) {
    if !area.is_empty() {
        let ([x, y], _) = area.corners();
        let words = crate::ui::kit::words::fit(ui, words, area.width());
        text(ui, &theme::paint(), x, y, area.height(), area.width(), ink, &words);
    }
}

/// Where the card of a swing goes among cells of which `columns` lie side by
/// side and `n` are taken: its first cell, how many it has, and how many rows
/// there are. It has two, and one when that keeps them all in a row.
fn after(n: usize, columns: usize) -> (usize, usize, usize) {
    let wide = if n + 1 == columns { 1 } else { columns.min(2) };
    let left = columns - n % columns;
    let at = if wide <= left { n } else { n + left };
    (at, wide, at / columns + 1)
}

/// What one swing of `glow` does, in words, and how long it is.
fn swing_words(glow: &Glow, long: f32) -> [String; 2] {
    let long = format!("{:.1}", long);
    let long = long.strip_suffix(".0").unwrap_or(&long);
    let title = format!("One swing of the glow, {long} second{}", if long == "1" { "" } else { "s" });
    let goes = match (glow.swing, glow.dark_first()) {
        (Swing::Gently | Swing::Evenly, true) => "Dark, then bright, then back again. ",
        (Swing::Gently | Swing::Evenly, false) => "Bright, then dark, then back again. ",
        _ => "",
    };
    [title, format!("{goes}Drag across to stop it anywhere")]
}

/// One swing of `glow`, `room` large: `moments` of it side by side, each in
/// the glow's own colour until it is drawn. A drag across it stands the clock.
fn swing(cx: &mut Cx<'_, '_>, glow: &Glow, long: f32, moments: &[Option<TextureId>], room: [f32; 2]) {
    let ui = cx.ui;
    let area = Area::here(ui, room);
    let (_, end) = area.corners();
    let mut dock = Dock::new(ui, area);
    let caption = dock.cut(Edge::Bottom, Len::Is(WORDS)).pad(Pad::sides(space::ICON, 0.0));
    let image = dock.rest();
    let (_, foot) = image.corners();
    let [title, does] = swing_words(glow, long);
    let tip = Tip::new(&title, "From its start to its end. Drag across to stop it anywhere, on everything that is drawn as in the game");
    let on = touch(ui, &label(&title, "picture-seen-swing"), room, &tip);
    let dl = theme::paint();
    fill(&dl, on.min, end, on.ease(theme::FLAT_BUTTON, t::BUTTON_HOVER, t::BUTTON_PRESS));
    let of = moments.len().max(1) as f32;
    let cells = image.columns(&vec![Len::REST; moments.len()], size::DIALOG_BORDER);
    for (n, (picture, cell)) in moments.iter().zip(cells).enumerate() {
        let (a, b) = cell.corners();
        match picture {
            // It was drawn as wide as it is high.
            Some(picture) => cover(ui, (*picture, [1, 1]), a, b, [0.5; 2]),
            None => {
                let shade = glow.shades.get(((n as f32 + 0.5) / of * glow.shades.len() as f32) as usize);
                let [r, g, b_] = shade.map_or([0.0; 3], |c| glows::unpacked(*c));
                crate::ui::kit::touch::fill_value(&dl, a, b, [r, g, b_, 1.0]);
            }
        }
    }
    glows::across(ui, &mut cx.app.object_clock, &on, foot, f64::from(long));
    let labels = caption.rows(&[Len::REST; 2], 0.0);
    write(ui, labels[0], t::TEXT, &title);
    write(ui, labels[1], t::DIM, &does);
    on.ring(ui, &dl, false);
}

/// The pictures of the cards by the game's renderer.
#[derive(Default)]
pub(super) struct Cards {
    each: Vec<(Way, ObjectPicture)>,
    /// The moments of a swing, from its start.
    moments: [ObjectPicture; MOMENTS],
    /// The one whose turn it is while the brush is down, those of a swing
    /// after the others.
    turn: usize,
    /// How many are before a swing's.
    others: usize,
    worn: Worn,
}

impl Cards {
    /// Those of `ways` the game draws, `size` large, once they are read.
    /// While something is painted one of them follows each frame, or one of
    /// the `moments` of a swing.
    fn in_game(&mut self, cx: &mut Cx<'_, '_>, ways: &Ways, size: [u32; 2], moments: usize) -> Vec<(Way, TextureId)> {
        if cx.gpu.ctx.is_none() {
            return Vec::new();
        }
        let seconds = cx.app.object_clock.held();
        let each = ways.each.iter().filter_map(|(way, sight)| Some((*way, cx.app.bitmap_way_in_game(sight.as_ref().ok()?, *way, size, Some(seconds))?)));
        let all: Vec<_> = each.collect();
        let paints = cx.app.picture_painting();
        self.others = all.len();
        self.turn = (self.turn + 1) % (all.len() + moments).max(1);
        let turn = self.turn;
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

    /// `n` moments of a swing `long` seconds, evenly through it, of the thing
    /// as the page has it.
    fn swing(&mut self, cx: &mut Cx<'_, '_>, sight: Option<(Way, &Sight)>, (long, n): (f32, usize), high: f32) -> Vec<Option<TextureId>> {
        let Some((way, sight)) = sight.filter(|_| cx.gpu.ctx.is_some()) else { return vec![None; n] };
        let size = texels(cx.ui, [high; 2]);
        let paints = cx.app.picture_painting();
        let turn = self.turn.checked_sub(self.others);
        let mut out = Vec::new();
        for (k, picture) in self.moments.iter_mut().enumerate().take(n) {
            let seconds = f64::from((k as f32 + 0.5) / n as f32 * long);
            let last = picture.last().filter(|_| paints && turn != Some(k));
            out.push(last.or_else(|| {
                let (stood, shot) = cx.app.bitmap_way_in_game(sight, way, size, Some(seconds))?;
                picture.stands(cx.app, cx.gpu, shot, &stood)
            }));
        }
        out
    }

    /// How what the pointer is on lies on the picture ([`Worn::lit`]).
    pub(super) fn lit(&mut self) -> Option<Arc<Skin>> {
        self.worn.lit()
    }

    /// The pane, with one swing of `glow` when that is painted and swings:
    /// the cards of the thing that is on, and beside them all that wears the
    /// picture.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, glow: Option<&Glow>) {
        let ui = cx.ui;
        let Some(users) = cx.app.bitmap_users_there().map(<[User]>::to_vec) else {
            crate::perf::keep_drawing(KEY);
            return words_in(ui, FINDING);
        };
        let has_ways = cx.app.bitmap_has_ways();
        let ways = if has_ways { cx.app.bitmap_ways() } else { Some(Err(String::new())) };
        let count = things(&users).len();
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.top(size::PANE_TOOLS, |_| head(cx, ways.as_ref().and_then(|w| w.as_ref().ok()), &users));
        let beside = Worn::width(count, pane.rest().width(), has_ways);
        if beside > 0.0 {
            pane.right(Len::Is(beside), |worn| {
                let levels = cx.app.pixels.tag.clone().and_then(|tag| cx.app.picture_changes(&tag));
                let levels = levels.filter(|is| is.everywhere).and_then(|is| is.levels);
                if has_ways {
                    worn.pad(Pad::sides(0.0, space::ICON)).stick(Stick::Left, [size::DIALOG_BORDER, worn.height()]).paint(t::TOOL_LINE);
                }
                if let Some(to) = self.worn.draw(cx, worn.size(), &users, levels) {
                    put_on(cx.app, to);
                }
            });
        }
        if has_ways {
            pane.fill(|body| still(ui, "##picture-seen-of", body.size(), || match ways {
                None => {
                    crate::perf::keep_drawing(KEY);
                    words_in(ui, FINDING);
                }
                Some(Err(why)) => words_in(ui, &why),
                Some(Ok(ways)) => draw(cx, self, &ways, &users, glow.and_then(|g| Some((g, g.seconds?))), body.size()),
            }));
        }
    }
}

const FINDING: &str = "Finding everywhere it is seen\u{2026}";

/// The cards of `ways`, `room` large.
fn draw(cx: &mut Cx<'_, '_>, cards: &mut Cards, ways: &Arc<Ways>, users: &[User], glow: Option<(&Glow, f32)>, room: [f32; 2]) {
    let ui = cx.ui;
    if cx.focused
        && let Some(way) = key(cx)
    {
        show(cx.app, way);
    }
    let gap = space::ICON;
    let cards_in_order: Vec<_> = order(ways).into_iter().enumerate().filter_map(|(i, way)| {
        let sight = ways.each.iter().find(|(w, _)| *w == way)?;
        Some((["1", "2", "3", "4"][i], sight))
    }).collect();
    let all = cards_in_order.len();
    let cells = all + if glow.is_some() { 2 } else { 0 };
    let columns = (((room[0] - gap) / (CARD_W + gap)).floor() as usize).clamp(1, cells.max(1));
    let wide = ((room[0] - gap) / columns as f32 - gap).floor().max(1.0);
    let last = glow.map(|_| after(all, columns));
    let rows = last.map_or(all.div_ceil(columns), |(.., rows)| rows);
    let least = PICTURE_H + WORDS;
    let high = if rows == 1 { (room[1] - gap).max(least) } else { (wide * 0.62).round().max(PICTURE_H) + WORDS };
    let inside = [wide, high - WORDS];
    // Small while it changes, and sharp once it rests.
    let paints = cx.app.picture_painting();
    let large = if paints { inside.map(|v| (v.round() as u32).max(8)) } else { texels(ui, inside) };
    let last = last.map(|(at, cells, _)| (at, cells as f32 * (wide + gap) - gap));
    let moments = last.map_or(0, |(_, w)| ((w / MOMENT_W) as usize).clamp(FEWEST, MOMENTS));
    let game = cards.in_game(cx, ways, texels(ui, inside), moments);
    let drawn: Vec<Way> = game.iter().map(|(way, _)| *way).collect();
    let pictures = match cx.app.bitmap_cards(ways, large, 1, &drawn) {
        Ok((pictures, whole)) => {
            if !whole {
                crate::perf::keep_drawing(KEY);
            }
            pictures
        }
        Err(why) => return words_in(ui, &why),
    };
    let on = cx.app.bitmap_way(users);
    let shown = on.filter(|w| *w != Way::Far).into_iter().chain([Way::Ground]).find_map(|w| Some((w, ways.way(w).ok()?)));
    let moments = match glow {
        Some((_, long)) => cards.swing(cx, shown, (long, moments), inside[1]),
        None => Vec::new(),
    };
    let far = ways.way(Way::Far).ok().and_then(|sight| match &sight.wears {
        Wears::Other { picture, .. } => cx.app.bitmap_far(picture),
        _ => None,
    });
    let mut to = None;
    Area::here(ui, room).scroll(ui, "##picture-seen-cards", |column| {
        column.gap(gap);
        column.inset(Pad::sides(gap, 0.0), |grid| {
            grid.gap(gap);
            for row in 0..rows {
                grid.band(high, |area| {
                    let widths = vec![Len::Is(wide); columns];
                    let cells = area.columns(&widths, gap);
                    for (n, cell) in cells.into_iter().enumerate() {
                        let n = row * columns + n;
                        let Some((number, (way, sight))) = cards_in_order.get(n).copied() else { break };
                        cell.draw(ui, |cell| {
                            let picture = pictures.iter().find(|(w, _)| w == way);
                            let picture = match game.iter().find(|(w, _)| w == way) {
                                Some((_, id)) => Some(*id),
                                None => picture.and_then(|(w, p)| cx.studio.map_list.picture(cx.gpu, &format!("{KEY}-{}", w.id()), p)),
                            };
                            let sight = sight.as_ref().map_err(String::as_str);
                            let lacks = match way {
                                Way::Far => far_lacks(far),
                                _ => ways.set_up(*way).filter(|_| sight.is_ok()).map(|_| SET_UP),
                            };
                            let card = Card { number, way: *way, name: &ways.title(*way), sight, picture, on: on == Some(*way), lacks };
                            to = card.show(cx, cell).map(|press| (*way, press)).or(to.take());
                        });
                    }
                    if let Some(((glow, long), (at, w))) = glow.zip(last).filter(|(_, (at, _))| at / columns == row) {
                        let parts = [Len::Is((at % columns) as f32 * (wide + gap)), Len::Is(w)];
                        area.columns(&parts, 0.0)[1].draw(ui, |cell| swing(cx, glow, long, &moments, cell.size()));
                    }
                });
            }
        });
    });
    match to {
        Some((way, Press::See)) => show(cx.app, way),
        Some((way, Press::Mend)) => mend(cx, ways, way),
        None => {}
    }
}

/// Gives the thing what it lacks to be seen `way`, or goes to where that is
/// set up.
fn mend(cx: &mut Cx<'_, '_>, ways: &Ways, way: Way) {
    if let Some(field) = ways.set_up(way) {
        // In a page a field is always shown among the others.
        #[cfg(feature = "native")]
        cx.actions.push(Action::OpenFields { asset: format!("tag:weap:{}", ways.path), map: None });
        cx.actions.push(Action::Navigate(NavAction::Go { tag: ways.object, path: Some(field.to_owned()), element: None }));
        return;
    }
    match cx.app.bitmap_paint_far() {
        Ok(tag) => cx.app.info(format!("Painted on {} too", leaf(&tag))),
        Err(why) => cx.app.info(why),
    }
}

/// The last name of a tag's path.
fn leaf(tag: &str) -> &str {
    tag.rsplit(['\\', ':']).next().unwrap_or(tag)
}

/// How many models and pictures it has, and who holds it; without `ways`
/// where of the level the picture is.
fn head(cx: &mut Cx<'_, '_>, ways: Option<&Arc<Ways>>, users: &[User]) {
    let ui = cx.ui;
    let surfaces = users.iter().filter(|u| u.surface.is_some()).count();
    let words = match ways {
        Some(ways) => {
            let [models, pictures] = ways.counts;
            format!("1 {}, {}, {}", if ways.weapon { "weapon" } else { "object" }, many(models, "model"), many(pictures, "picture"))
        }
        None if surfaces > 0 => format!("{} of the level", many(surfaces, "surface")),
        None => String::new(),
    };
    let (players, player) = ways.map_or((&[][..], None), |ways| (&ways.players[..], ways.player));
    let who = players.len() > 1 || player.is_some_and(|p| p >= OTHERS);
    let hands = if who { bar::GAP + ui.calc_text_size(HELD_BY)[0].ceil() + 2.0 * space::ICON + PLAYER_W } else { 0.0 };
    let mut to = None;
    bar::pane_tools(ui, cx.room[0], who::only_wide(ui) + hands, |end| match end {
        End::Left => bar::said(ui, &words),
        End::Right => {
            who::only(ui, cx.app);
            if !who {
                return;
            }
            bar::gap(ui);
            let names: Vec<&str> = players.iter().map(|(_, name)| name.as_str()).collect();
            let on = players.iter().position(|(p, _)| Some(*p) == player).unwrap_or(names.len());
            bar::word(ui, HELD_BY);
            let tip = Tip::new(HELD_BY, "Who holds it, in your hands and in someone else's: a player, or whoever this level gives it to");
            let combo = Combo::new("picture-seen-player", tip, names.get(on).copied().unwrap_or(""), PLAYER_W).bar();
            to = combo.choose(ui, &names, on).map(|n| players[n].0);
        }
    });
    if let Some(player) = to {
        cx.app.bitmap_held_by(player);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swing_is_after_the_other_cards_and_twice_as_wide_where_it_fits() {
        assert_eq!(after(4, 6), (4, 2, 1));
        assert_eq!(after(2, 4), (2, 2, 1));
        assert_eq!(after(4, 5), (4, 1, 1), "no row of its own for want of one column");
        assert_eq!(after(4, 4), (4, 2, 2));
        assert_eq!(after(4, 3), (4, 2, 2));
        assert_eq!(after(5, 3), (6, 2, 3), "not cut by the end of a row");
        assert_eq!(after(4, 1), (4, 1, 5));
    }

    #[test]
    fn a_swing_is_told_from_its_start() {
        let mut glow = Glow { slot: 0, curve: Some(0), colours: vec![0x5a1400, 0xffa63c], swing: Swing::Gently, seconds: Some(8.0), by: None, shades: vec![0x5a1400] };
        let [title, does] = swing_words(&glow, 8.0);
        assert_eq!(title, "One swing of the glow, 8 seconds");
        assert!(does.starts_with("Dark, then bright"), "{does}");
        glow.colours.reverse();
        assert!(swing_words(&glow, 8.0)[1].starts_with("Bright, then dark"));
        glow.swing = Swing::Jumps;
        assert_eq!(swing_words(&glow, 1.0), ["One swing of the glow, 1 second".to_owned(), "Drag across to stop it anywhere".to_owned()]);
        assert_eq!(swing_words(&glow, 2.5)[0], "One swing of the glow, 2.5 seconds");
    }
}
