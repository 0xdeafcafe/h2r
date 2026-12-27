//! Every model and every surface of the level that wears the picture, a small
//! card each, in a row beside everywhere one of them is seen
//! (docs/apps/studio/design/picture.md, "Worn by"). The pointer on one shows
//! where it lies on the picture, and a press has the page paint on it.

use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, TextureId};
use map::FourCC;

use crate::app::art_reads::Got;
use crate::app::bitmap_preview::{self, Skin, Subject, User, thing_of, things};
use crate::app::object_picture::ObjectPicture;
use crate::theme;
use crate::ui::kit::card::{Card, SMALL_PICTURE};
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{still, text};
use crate::ui::screens::parts::{leaf, open_tag, texels, words_in};
use crate::ui::shell::Cx;
use crate::ui::tags::class;

const KEY: &str = "picture-worn";
const CARD_W: f32 = 104.0;
const STEP: f32 = CARD_W + space::ICON;
/// With more than this many there is a search.
const MANY: usize = 8;
const FIND_W: f32 = 180.0;
/// The most of the pane's width it takes beside the cards of one thing, and
/// the least.
const SHARE: f32 = 0.45;
const LEAST: f32 = 2.0 * STEP + space::ICON;
/// How many of those that Studio draws itself are drawn again in a frame.
const AGAIN: usize = 2;

type Read = Option<Got<Arc<bitmap_preview::Worn>>>;

#[derive(Default)]
pub(super) struct Worn {
    typed: String,
    /// How far the row is moved.
    from: f32,
    /// The one that is on, once it was brought in sight.
    seen: Option<String>,
    each: Vec<(String, ObjectPicture)>,
    /// The one whose turn it is while the brush is down.
    turn: usize,
    /// The one the pointer is on and whether it is known how it lies on the
    /// picture, and how it does.
    over: Option<(String, bool)>,
    lit: Option<Arc<Skin>>,
}

/// What it says of how many wear it, and where else the picture is.
fn said(count: usize, levels: Option<usize>) -> [String; 2] {
    let more = match levels.map(|n| n.saturating_sub(1)) {
        None | Some(0) => String::new(),
        Some(1) => "and in 1 other level".to_owned(),
        Some(n) => format!("and in {n} other levels"),
    };
    [format!("Worn by {count}"), more]
}

fn has(user: &User, typed: &str) -> bool {
    let key = user.key().to_lowercase();
    typed.split_whitespace().all(|w| key.contains(w))
}

impl Worn {
    /// How wide it is with `count` that wear the picture: nothing for one
    /// alone, and all of `room` unless it is `beside` the cards of one.
    pub(super) fn width(count: usize, room: f32, beside: bool) -> f32 {
        match (count, beside) {
            (0 | 1, _) => 0.0,
            (_, false) => room,
            (n, true) => (n as f32 * STEP + space::ICON).max(LEAST).min((room * SHARE).floor()),
        }
    }

    /// How the one the pointer is on lies on the picture. It is asked once a
    /// frame, and is gone with the pane.
    pub(super) fn lit(&mut self) -> Option<Arc<Skin>> {
        self.lit.take()
    }

    /// The row, `room` large, of what of `users` is a thing of its own;
    /// `levels` is how many levels what is painted goes to. The one that was
    /// picked.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], users: &[User], levels: Option<usize>) -> Option<Subject> {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let all = things(users);
        let on = thing_of(users, &cx.app.bitmap_preview_subject(users)).map(User::key);
        let head = self.head(cx, room[0], all.len(), levels);
        let typed = self.typed.to_lowercase();
        let found: Vec<(usize, &User)> = all.into_iter().enumerate().filter(|(_, u)| has(u, &typed)).collect();
        let at = found.iter().position(|(_, u)| Some(u.key()) == on);
        let sight = (room[0] - 2.0 * space::ICON).max(CARD_W);
        let most = (found.len() as f32 * STEP - space::ICON - sight).max(0.0);
        if self.seen != on {
            if let Some(n) = at {
                let x = n as f32 * STEP;
                self.from = self.from.clamp(x + CARD_W - sight, x);
            }
            self.seen = on;
        }
        ui.set_cursor_screen_pos([x, y + head]);
        let (mut to, mut opens) = (None, None);
        still(ui, "##picture-worn", [room[0], (room[1] - head).max(1.0)], || {
            if found.is_empty() {
                return words_in(ui, "Nothing by that name");
            }
            let mut over = None;
            if ui.is_window_hovered() {
                self.from -= (ui.io().mouse_wheel() + ui.io().mouse_wheel_h()) * STEP;
            }
            self.from = self.from.clamp(0.0, most);
            let [x, y] = ui.cursor_screen_pos();
            let first = (self.from / STEP).floor() as usize;
            let count = (sight / STEP).ceil() as usize + 1;
            let shown: Vec<&User> = found.iter().skip(first).take(count).map(|(_, u)| *u).collect();
            let read = cx.app.bitmap_worn_by(&shown);
            let pictures = self.pictures(cx, &shown, &read);
            for (k, ((number, user), picture)) in found.iter().skip(first).zip(pictures).enumerate() {
                let n = first + k;
                ui.set_cursor_screen_pos([x + space::ICON + n as f32 * STEP - self.from, y]);
                let (id, key) = (format!("{KEY}-{number}"), user.key());
                let level = user.surface.is_some();
                let note = match (&read[k], user.in_scenario) {
                    (Some(Err(why)), _) => why.as_str(),
                    _ if level => leaf(&user.name),
                    (_, true) => "Placed",
                    _ => "",
                };
                let does = if level {
                    "Paints on it here. Pressed twice its material opens in a tab. Pointed at, the picture shows where it lies"
                } else {
                    "Paints on it here. Pressed twice it opens in a tab. Pointed at, the picture shows where it lies"
                };
                let card = Card {
                    id: &id,
                    tip: Tip::new(user.label(), does).note(&key),
                    note,
                    picture,
                    icon: if level { Icon::Face } else { class::icon(user.group) },
                    selected: at == Some(n),
                    off: None,
                };
                let hit = card.small(ui, CARD_W, "");
                if hit.hovered || hit.focused {
                    over = Some(k);
                }
                if hit.clicked {
                    to = Some(n);
                }
                if hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
                    opens = Some(*user);
                }
                for (arrow, by) in [(Key::LeftArrow, -1), (Key::RightArrow, 1)] {
                    if hit.key(ui, arrow) {
                        to = n.checked_add_signed(by).filter(|n| *n < found.len()).or(to);
                    }
                }
            }
            let over = over.and_then(|k| Some((shown[k], read[k].as_ref()?.as_ref().ok()?)));
            self.light(cx, over);
        });
        if let Some(user) = opens {
            let shader = user.shaders.first().filter(|_| user.surface.is_some());
            let (class, path) = shader.map_or((user.group, &user.name), |s| (FourCC(*b"shad"), s));
            open_tag(cx.app, class, path, cx.actions);
        }
        to.map(|n| Subject::User(found[n].1.key()))
    }

    /// The line over the row, with the search when there are many. How high
    /// it is.
    fn head(&mut self, cx: &Cx<'_, '_>, width: f32, count: usize, levels: Option<usize>) -> f32 {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let [words, more] = said(count, levels);
        let finds = count > MANY;
        let high = if finds { size::SEARCH } else { size::ROW };
        let mut left = width - 2.0 * space::ICON;
        let wide = ui.calc_text_size(&words)[0].ceil();
        if finds {
            let find = FIND_W.min(left - wide - space::WORD).max(size::SEARCH * 2.0);
            ui.set_cursor_screen_pos([x + width - find, y]);
            let tip = Tip::new("Find", "Shows only what has these words");
            search(ui, "picture-worn-find", tip, "Find", &mut self.typed, find);
            left -= find;
        } else {
            self.typed.clear();
        }
        let dl = theme::paint();
        text(ui, &dl, x + space::ICON, y, high, left, t::TEXT, &words);
        let left = left - wide - space::ICON;
        if ui.calc_text_size(&more)[0] <= left {
            text(ui, &dl, x + 2.0 * space::ICON + wide, y, high, left, t::DIM, &more);
        }
        high
    }

    /// A picture of each of `shown`: by the game's renderer for what that
    /// draws, else Studio's own. While something is painted one of them
    /// follows each frame.
    fn pictures(&mut self, cx: &mut Cx<'_, '_>, shown: &[&User], read: &[Read]) -> Vec<Option<TextureId>> {
        let size = texels(cx.ui, [CARD_W, SMALL_PICTURE[1]]);
        let paints = cx.app.picture_painting();
        let seconds = cx.app.object_clock.held();
        self.each.retain(|(key, _)| shown.iter().any(|u| u.key() == *key));
        self.turn = (self.turn + 1) % shown.len().max(1);
        let mut again = AGAIN;
        let mut out = Vec::new();
        for (n, (user, read)) in shown.iter().zip(read).enumerate() {
            let worn = match read {
                Some(Ok(worn)) => worn,
                Some(Err(_)) => {
                    out.push(None);
                    continue;
                }
                None => {
                    crate::perf::keep_drawing(KEY);
                    out.push(None);
                    continue;
                }
            };
            let shot = cx.gpu.ctx.is_some().then(|| cx.app.bitmap_worn_in_game(worn, size, Some(seconds)));
            if let Some((stood, shot)) = shot.flatten() {
                let key = user.key();
                let at = self.each.iter().position(|(k, _)| *k == key).unwrap_or_else(|| {
                    self.each.push((key, ObjectPicture::default()));
                    self.each.len() - 1
                });
                let picture = &mut self.each[at].1;
                let last = picture.last().filter(|_| paints && n != self.turn);
                if let Some(id) = last.or_else(|| picture.stands(cx.app, cx.gpu, shot, &stood)) {
                    out.push(Some(id));
                    continue;
                }
            }
            let mut small = cx.app.bitmap_small(user, worn, size, false);
            if matches!(small, Ok((_, false))) {
                if again > 0 {
                    again -= 1;
                    small = cx.app.bitmap_small(user, worn, size, true);
                } else {
                    crate::perf::keep_drawing(KEY);
                }
            }
            out.push(small.ok().and_then(|(picture, _)| cx.studio.map_list.picture(cx.gpu, &format!("{KEY}-{n}"), &picture)));
        }
        out
    }

    /// Has the picture show how `over` lies on it, from the next frame on.
    fn light(&mut self, cx: &mut Cx<'_, '_>, over: Option<(&User, &Arc<bitmap_preview::Worn>)>) {
        let skin = over.and_then(|(user, worn)| cx.app.bitmap_lies(user, worn));
        let now = over.map(|(user, _)| (user.key(), skin.is_some()));
        // The page is drawn before this is, so it takes a frame more.
        if now != self.over || now.as_ref().is_some_and(|(_, known)| !known) {
            crate::perf::keep_drawing(KEY);
        }
        self.over = now;
        self.lit = skin.and_then(Result::ok);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_there_for_more_than_one_and_leaves_the_cards_their_room() {
        assert_eq!(Worn::width(1, 1000.0, true), 0.0);
        assert_eq!(Worn::width(1, 1000.0, false), 0.0);
        assert_eq!(Worn::width(3, 1000.0, false), 1000.0);
        assert_eq!(Worn::width(2, 1000.0, true), LEAST);
        assert_eq!(Worn::width(40, 1000.0, true), 450.0);
    }

    #[test]
    fn it_says_how_many_wear_it_and_where_else_it_is() {
        assert_eq!(said(6, None), ["Worn by 6", ""]);
        assert_eq!(said(6, Some(1)), ["Worn by 6", ""]);
        assert_eq!(said(2, Some(2))[1], "and in 1 other level");
        assert_eq!(said(2, Some(12))[1], "and in 11 other levels");
    }
}
