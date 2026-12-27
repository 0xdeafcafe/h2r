//! The parts of the kit (docs/apps/studio/design/hud-ui.md, "Parts"): each
//! alone on a page, to put or carry on the screen that is open, the screens
//! that have it, and a new one made of pieces of that screen. Those of a HUD
//! are [`super::hud_parts`].

use std::collections::BTreeSet;

use super::fits;
use super::kit::{KEY, WIDE, title};
use crate::app::menus::MenusAction;
use crate::app::menus::places::name_of;
use crate::app::pieces::{Front, Piece};
use crate::app::screen_kit::ui_kit::parts::{self, Change as Changed, Part};
use crate::app::ui_screens::edit::EditAction;
use crate::app::Action;
use crate::app::slug::slug_of;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::TextField;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tile::Plate;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::parts::{button, fact, opens, words_in};
use crate::ui::shell::Cx;
use dear_imgui_rs::{MouseButton, TextureId};

/// What a part is carried as.
pub(super) const PARTS: &str = "kit-parts";
/// The screens a part has that are listed before the rest is a count.
const USES: usize = 12;
/// The screens a part changes that are drawn before and after.
const SHOWN: usize = 3;

/// What was worked out for a part, and what of.
type For<T> = Option<((Option<Front>, Option<u64>, u64, String), T)>;

#[derive(Default)]
pub(super) struct Shelf {
    part: Option<String>,
    /// Bring the one picked into sight.
    reveal: bool,
    /// Why it does not go on the screen that is open.
    off: For<Option<String>>,
    /// One is being made.
    making: bool,
    /// The pieces it can be made of, and those it is.
    can: For<Vec<Piece>>,
    of: BTreeSet<String>,
    words: String,
    /// What the part made again changes, and the count of these.
    changes: Option<((Part, u64), Vec<Changed>)>,
    tries: u64,
}

/// A page that is to be drawn.
enum Wanted {
    Part(String),
    Change { key: String, n: usize, after: bool },
}

/// The page kept as `key` on the graphics card, or why there is none.
/// Nothing while it is to be drawn.
fn page(cx: &mut Cx<'_, '_>, key: &str) -> Option<(Option<TextureId>, &'static str)> {
    let (_, drawn) = cx.app.ui_screens.page(key)?;
    Some(match drawn.clone() {
        Ok(picture) => (cx.studio.map_list.picture(cx.gpu, &format!("{KEY}{key}"), &picture), "Nothing to see"),
        Err(_) => (None, "It could not be drawn"),
    })
}

/// A part as its shelf shows it.
pub(super) struct OfKit<'a> {
    pub(super) name: &'a str,
    pub(super) words: &'a str,
    pub(super) does: &'a str,
}

/// What was done on a shelf.
#[derive(Default)]
pub(super) struct Hit {
    /// This one is to go on what is open.
    pub(super) put: Option<String>,
    /// The picture of this one is to be drawn.
    pub(super) wanted: Option<String>,
}

/// The picture of a part, or why there is none. Nothing while it is to be
/// drawn.
pub(super) type Pictured<'a> = dyn FnMut(&mut Cx<'_, '_>, &str) -> Option<(Option<TextureId>, &'static str)> + 'a;

/// The parts of `all` that `typed` finds, one of them (`on`) picked: a press
/// picks one, two presses put it on what is open, and it can be carried
/// there.
pub(super) fn tiles(cx: &mut Cx<'_, '_>, all: &[OfKit<'_>], typed: &mut String, on: &mut Option<String>, reveal: &mut bool, picture_of: &mut Pictured<'_>) -> Hit {
    let (ui, room) = (cx.ui, cx.room);
    let shown: Vec<_> = all.iter().filter(|p| fits(&format!("{} {} {}", p.name, p.words, p.does), typed)).collect();
    if on.as_ref().is_none_or(|on| all.iter().all(|p| p.name != *on)) {
        *on = all.first().map(|p| p.name.to_owned());
    }
    let mut out = Hit::default();
    scroll(ui, "##menus-kit-parts", room, || {
        if shown.is_empty() {
            let words = format!("Nothing matches \u{201c}{}\u{201d}", typed.trim());
            if feedback::empty(ui, "menus-kit-no-part", Icon::Search, &words, "", Some(("Clear the search", "Lists every part again")), room) {
                typed.clear();
            }
            return;
        }
        let [x, y] = ui.cursor_screen_pos();
        let across = ((room[0] - space::WORD) / (WIDE + space::WORD)).floor().max(1.0);
        let width = ((ui.content_region_avail()[0] - space::WORD) / across - space::WORD).max(1.0).floor();
        let step = Plate::height(width) + space::WORD;
        for (n, part) in shown.iter().enumerate() {
            let cell = [n as f32 % across, (n as f32 / across).floor()];
            ui.set_cursor_screen_pos([x + space::WORD + cell[0] * (width + space::WORD), y + space::ICON + cell[1] * step]);
            let in_view = ui.is_rect_visible([width, Plate::height(width)]);
            let (mut picture, mut nothing) = (None, "");
            if in_view {
                match picture_of(cx, part.name) {
                    Some(got) => (picture, nothing) = got,
                    None => {
                        nothing = "Being drawn";
                        out.wanted.get_or_insert(part.name.to_owned());
                    }
                }
            }
            let picked = on.as_deref() == Some(part.name);
            let id = format!("menus-kit-part-{}", part.name);
            let tip = Tip::new(part.words, part.does).note(part.name);
            let hit = Plate { id: &id, tip, picture, nothing, mark: None, selected: picked }.show(ui, width);
            if hit.clicked {
                *on = Some(part.name.to_owned());
            }
            if picked && std::mem::take(reveal) && !in_view {
                ui.set_scroll_here_y(0.5);
            }
            if hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
                out.put = Some(part.name.to_owned());
            }
            drag::carry(ui, &hit, || Carried {
                what: Cargo::Entry { of: PARTS.to_owned(), key: part.name.to_owned() },
                name: part.words.to_owned(),
                icon: Icon::Package,
                picture,
                count: 1,
            });
        }
        end_at(ui, [x, y + space::ICON + (shown.len() as f32 / across).ceil() * step]);
    });
    out
}

impl Shelf {
    pub(super) fn go(&mut self, name: &str) {
        (self.part, self.reveal) = (Some(name.to_owned()), true);
    }

    fn at(cx: &mut Cx<'_, '_>, front: Option<&Front>, name: &str) -> (Option<Front>, Option<u64>, u64, String) {
        let rev = front.and_then(|front| cx.app.flat_rev(front));
        (front.cloned(), rev, cx.app.ui_screens.edit.ours.parts_rev(), name.to_owned())
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, typed: &mut String, front: Option<&Front>, foot: f32) {
        let (ui, room) = (cx.ui, cx.room);
        let all = parts::all();
        let of: Vec<OfKit<'_>> = all.iter().map(|p| OfKit { name: &p.name, words: &p.words, does: &p.does }).collect();
        let hit = tiles(cx, &of, typed, &mut self.part, &mut self.reveal, &mut |cx, name| {
            let key = cx.app.ui_screens.part_key(name);
            page(cx, &key)
        });
        if let Some(name) = &hit.put {
            put(cx, front, name);
        }
        let mut wanted: Option<Wanted> = hit.wanted.map(Wanted::Part);
        cx.room = [room[0], foot];
        scroll(ui, "##menus-kit-one-part", cx.room, || {
            if let Some(why) = cx.app.ui_screens.edit.ours.parts_why() {
                feedback::message(ui, Level::Warning, why, ui.content_region_avail()[0]);
            }
            if let Some(part) = self.part.as_deref().and_then(parts::named) {
                self.one(cx, &part, front);
            }
            self.make(cx, front, &mut wanted);
            ui.dummy([1.0, space::WORD]);
        });
        // One a frame: each is a whole page.
        if let Some(wanted) = wanted {
            match wanted {
                Wanted::Part(name) => {
                    cx.app.ui_screens.draw_part(&name);
                }
                Wanted::Change { key, n, after } => {
                    let change = self.changes.as_ref().and_then(|(_, all)| all.get(n));
                    if let Some(doc) = change.and_then(|c| if after { c.after.as_ref().ok() } else { Some(&c.before) }) {
                        cx.app.ui_screens.draw_page(&key, doc);
                    }
                }
            }
            crate::perf::keep_drawing("kit");
        }
    }

    /// The part picked: what it is for, the way onto the screen, and the
    /// screens that have it.
    fn one(&mut self, cx: &mut Cx<'_, '_>, part: &Part, front: Option<&Front>) {
        let ui = cx.ui;
        title(cx, &part.words, "");
        words_in(ui, &part.does);
        let at = Self::at(cx, front, &part.name);
        if self.off.as_ref().is_none_or(|(of, _)| *of != at) {
            self.off = Some((at, cx.app.menus_part_to(front, &part.name, None).err()));
        }
        let off = self.off.as_ref().and_then(|(_, off)| off.as_deref());
        let does = "Puts it where there is room, as one piece to move, word and copy. It can be dragged there too";
        if button(ui, Button::new("menus-kit-put-part", "Put it on this screen", does).tone(Tone::Primary).off(off)) {
            put(cx, front, &part.name);
        }
        let [wide, tall] = part.size();
        fact(ui, "menus-kit-part-name", "Name", "What a screen's file calls it", &part.name);
        fact(ui, "menus-kit-part-size", "Size", "How far its pieces reach, in pixels", &format!("{wide} by {tall}"));
        let pieces: Vec<&str> = part.pieces.keys().map(String::as_str).collect();
        fact(ui, "menus-kit-part-pieces", "Pieces", "What it draws, by the names a screen's file words them by", &pieces.join(", "));
        let uses = cx.app.ui_screens.edit.ours.part_uses(&part.name);
        row::group(ui, "On these screens");
        if uses.is_empty() {
            words_in(ui, "No screen has it yet");
        }
        for (n, screen) in uses.iter().take(USES).enumerate() {
            let to = Front::Ours(screen.clone());
            let hit = Row::new(&format!("menus-kit-part-on-{n}"), &name_of(&to)).list().icon(Icon::Picture).note(screen).does("Goes to it").show(ui);
            if hit.clicked || hit.opened {
                cx.actions.push(Action::Menus(MenusAction::Design(to)));
            }
        }
        if uses.len() > USES {
            words_in(ui, &format!("And {} more", uses.len() - USES));
        }
        let off = match (part.name.split_once('/'), uses.len()) {
            (Some((package, _)), _) => Some(format!("It is of the package {package}, whose own file has it")),
            (None, 0) => None,
            (None, _) => Some("Take it off the screens that have it first".to_owned()),
        };
        let does = "The kit has it no more. Undo puts it back, and saving the screens writes it";
        if button(ui, Button::new("menus-kit-drop-part", "Take it out of the kit", does).off(off.as_deref())) {
            cx.actions.push(Action::UiEdit(EditAction::DropPart { name: part.name.clone() }));
        }
    }

    /// A part made of pieces of the screen that is open.
    fn make(&mut self, cx: &mut Cx<'_, '_>, front: Option<&Front>, wanted: &mut Option<Wanted>) {
        let ui = cx.ui;
        let ticked = if self.of.is_empty() { String::new() } else { format!("{} picked", self.of.len()) };
        if !opens(ui, "menus-kit-make", "Make one of this screen", &ticked, &mut self.making) {
            return;
        }
        let Some(front) = front.filter(|front| matches!(front, Front::Ours(_))) else {
            return words_in(ui, "Pick a screen of ours. Its pieces make a part");
        };
        let at = Self::at(cx, Some(front), "");
        if self.can.as_ref().is_none_or(|(of, _)| *of != at) {
            let other = self.can.as_ref().is_none_or(|((of, ..), _)| of.as_ref() != Some(front));
            let can = cx.app.menus_part_pieces(front);
            self.of.retain(|id| can.iter().any(|p| p.id == *id));
            if other {
                // What is picked in the picture is where it starts.
                self.of = cx.app.piece_picked(front).filter(|id| can.iter().any(|p| p.id == *id)).into_iter().collect();
            }
            self.can = Some((at, can));
        }
        let can = self.can.as_ref().map(|(_, can)| can.as_slice()).unwrap_or_default();
        if can.is_empty() {
            return words_in(ui, "It has no text or picture of its own. Its title, its rows and its legend are every screen's");
        }
        words_in(ui, "Tick the texts and pictures that belong together. They are kept as they lie");
        for (n, piece) in can.iter().enumerate() {
            let on = self.of.contains(&piece.id);
            let does = "Whether it is one of the part's pieces";
            if Row::new(&format!("menus-kit-piece-{n}"), &piece.name).list().tick(on).note(piece.sort.words().0).does(does).show(ui).clicked && !self.of.remove(&piece.id) {
                self.of.insert(piece.id.clone());
            }
        }
        let tip = Tip::new("Called", "Its name in this list. A screen's file has it in small letters with dashes");
        let name = if self.words.trim().is_empty() { String::new() } else { slug_of(&self.words) };
        let now = self.words.clone();
        Property { id: "menus-kit-called", tip, value: &now, note: &name, ..Property::default() }.show(ui, |w, _| {
            TextField::new("menus-kit-called", tip, "A name for it", w).show(ui, &mut self.words);
        });
        let ids: Vec<String> = self.of.iter().cloned().collect();
        let made = if ids.is_empty() {
            Err("Tick a piece first".to_owned())
        } else if name.is_empty() {
            Err("Give it a name first".to_owned())
        } else {
            cx.app.menus_part_made(front, &ids, &name, self.words.trim())
        };
        let again = parts::named(&name).is_some();
        if let (true, Ok(part)) = (again, &made) {
            self.changed(cx, part, wanted);
        }
        let (words, does) = if again {
            ("Make it again", "Puts it in place of the part of this name, on every screen that has it. One step of Undo")
        } else {
            ("Make the part", "Adds it to the kit. The screen keeps its pieces. One step of Undo, and saving the screens writes it")
        };
        if button(ui, Button::new("menus-kit-make-part", words, does).tone(Tone::Primary).off(made.as_ref().err().map(String::as_str))) {
            cx.actions.push(Action::UiEdit(EditAction::MakePart { ids, name: name.clone(), words: self.words.trim().to_owned() }));
            self.go(&name);
            self.of.clear();
            self.words.clear();
        }
    }

    /// What `part` in place of the one of its name does to the screens that
    /// have it, before and after.
    fn changed(&mut self, cx: &mut Cx<'_, '_>, part: &Part, wanted: &mut Option<Wanted>) {
        let ui = cx.ui;
        let rev = cx.app.ui_screens.edit.ours.parts_rev();
        if self.changes.as_ref().is_none_or(|((of, at), _)| of != part || *at != rev) {
            self.changes = Some(((part.clone(), rev), parts::changes(part)));
            self.tries += 1;
        }
        let all = self.changes.as_ref().map(|(_, all)| all.as_slice()).unwrap_or_default();
        let words = match all.len() {
            0 => "There is a part of this name, which no screen has. This takes its place".to_owned(),
            1 => "There is a part of this name. One screen changes with it".to_owned(),
            n => format!("There is a part of this name. {n} screens change with it"),
        };
        let room = ui.content_region_avail()[0];
        feedback::message(ui, Level::Info, &words, room);
        let width = ((room - 2.0 * space::EDGE - space::WORD) * 0.5).max(1.0).floor();
        for (n, change) in all.iter().take(SHOWN).enumerate() {
            let name = name_of(&Front::Ours(change.screen.clone()));
            if let Err(why) = &change.after {
                feedback::message(ui, Level::Warning, &format!("{name} can't have it. {why}"), room);
                continue;
            }
            let [x, y] = ui.cursor_screen_pos();
            for (side, after) in [false, true].into_iter().enumerate() {
                // Another part of the name is another picture.
                let key = format!("change {} {} {after}", change.screen, self.tries);
                let got = page(cx, &key);
                if got.is_none() {
                    wanted.get_or_insert(Wanted::Change { key: key.clone(), n, after });
                }
                let (picture, nothing) = got.unwrap_or((None, "Being drawn"));
                ui.set_cursor_screen_pos([x + space::EDGE + side as f32 * (width + space::WORD), y + space::ICON]);
                let words = if after { "After" } else { "Before" };
                let id = format!("menus-kit-change-{n}-{side}");
                Plate { id: &id, tip: Tip::new(words, &name).note(&change.screen), picture, nothing, mark: None, selected: false }.show(ui, width);
            }
            end_at(ui, [x, y + space::ICON + Plate::height(width) + size::ROW * 0.25]);
        }
        if all.len() > SHOWN {
            words_in(ui, &format!("And {} more", all.len() - SHOWN));
        }
    }
}

pub(super) fn put(cx: &mut Cx<'_, '_>, front: Option<&Front>, name: &str) {
    match (cx.app.menus_part_to(front, name, None), front) {
        (Ok(_), Some(front)) => cx.actions.push(Action::Menus(MenusAction::UsePart { front: front.clone(), at: None, part: name.to_owned() })),
        (Err(why), _) => cx.app.error(why),
        _ => {}
    }
}
