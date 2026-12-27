//! The parts of a HUD in the Kit (docs/apps/studio/design/hud-ui.md,
//! "Parts"), in place of a page's while a HUD is picked: each drawn alone
//! over the game's own, to put or carry on the HUD that is open, the HUDs
//! that have it, and a new one made of pieces of that HUD.

use std::collections::BTreeSet;

use super::kit::{KEY, title};
use super::parts::{OfKit, put, tiles};
use crate::app::Action;
use crate::app::menus::MenusAction;
use crate::app::menus::places::name_of;
use crate::app::package_hud::PackageHudAction;
use crate::app::package_hud::parts::parts_stay;
use crate::app::pieces::Front;
use crate::app::slug::slug_of;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::TextField;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::scroll;
use crate::ui::screens::parts::{button, fact, opens, words_in};
use crate::ui::shell::Cx;
use hud_kit::parts::Part;

/// What was worked out for a part, and what of: the HUD, its drawing, the
/// parts there are and the part.
type For<T> = Option<((Front, Option<u64>, u64, String), T)>;
/// A part to be made: its pieces, its name, its words and what it is.
type Asked = (Vec<String>, String, String, String);

#[derive(Default)]
pub(super) struct Shelf {
    part: Option<String>,
    reveal: bool,
    /// Why it does not go on the HUD that is open.
    off: For<Option<String>>,
    /// The HUDs that have it.
    uses: For<Vec<String>>,
    making: bool,
    /// The HUD the pieces are of, and those ticked.
    from: Option<Front>,
    of: BTreeSet<String>,
    words: String,
    does: String,
    /// What the new one would be, or why it can't be: the HUDs it changes.
    made: For<(Asked, Result<Vec<String>, String>)>,
}

/// What `kept` has for `at`, worked out again when that is another.
fn known<T>(kept: &mut For<T>, at: (Front, Option<u64>, u64, String), of: impl FnOnce() -> T) -> &T {
    if kept.as_ref().is_some_and(|(was, _)| *was != at) {
        *kept = None;
    }
    &kept.get_or_insert_with(|| (at, of())).1
}

impl Shelf {
    pub(super) fn go(&mut self, name: &str) {
        (self.part, self.reveal) = (Some(name.to_owned()), true);
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, typed: &mut String, front: &Front, foot: f32) {
        let (ui, room) = (cx.ui, cx.room);
        let all = cx.app.hud_parts();
        let of: Vec<OfKit<'_>> = all.iter().map(|p| OfKit { name: &p.name, words: &p.words, does: &p.does }).collect();
        let fonts = cx.app.kit_fonts();
        let hit = tiles(cx, &of, typed, &mut self.part, &mut self.reveal, &mut |cx, name| {
            let rev = cx.app.package_huds.parts_rev();
            Some(match cx.app.package_huds.part_picture(name, fonts)?.clone() {
                Ok(picture) => (cx.studio.map_list.picture(cx.gpu, &format!("{KEY}hud part {name} {rev} {fonts}"), &picture), "Nothing to see"),
                Err(_) => (None, "It could not be drawn"),
            })
        });
        if let Some(name) = &hit.put {
            put(cx, Some(front), name);
        }
        cx.room = [room[0], foot];
        scroll(ui, "##menus-kit-one-part", cx.room, || {
            if let Some(why) = cx.app.package_huds.parts_why() {
                feedback::message(ui, Level::Warning, why, ui.content_region_avail()[0]);
            }
            if let Some(part) = self.part.as_ref().and_then(|name| all.iter().find(|p| p.name == *name)) {
                self.one(cx, part, front);
            }
            self.make(cx, front);
            ui.dummy([1.0, space::WORD]);
        });
        // One a frame: each is a whole HUD.
        if let Some(name) = hit.wanted {
            cx.app.draw_hud_part(&name);
            crate::perf::keep_drawing("kit");
        }
    }

    fn at(cx: &mut Cx<'_, '_>, front: &Front, name: &str) -> (Front, Option<u64>, u64, String) {
        (front.clone(), cx.app.flat_rev(front), cx.app.package_huds.parts_rev(), name.to_owned())
    }

    /// The part picked: what it is, the way onto the HUD, and the HUDs that
    /// have it.
    fn one(&mut self, cx: &mut Cx<'_, '_>, part: &Part, front: &Front) {
        let ui = cx.ui;
        title(cx, &part.words, "");
        words_in(ui, &part.does);
        let at = Self::at(cx, front, &part.name);
        let off = known(&mut self.off, at.clone(), || cx.app.menus_part_to(Some(front), &part.name, None).err());
        let does = "Puts it where there is room, or where the game has its own. It moves as one, and can be dragged there too";
        if button(ui, Button::new("menus-kit-put-part", "Put it on this HUD", does).tone(Tone::Primary).off(off.as_deref())) {
            put(cx, Some(front), &part.name);
        }
        fact(ui, "menus-kit-part-name", "Name", "What its file is called, and its pieces start with", &part.name);
        let pieces: Vec<&str> = part.hud.elements.iter().map(|e| e.id).collect();
        fact(ui, "menus-kit-part-pieces", "Pieces", "What it draws, by the names in its file", &pieces.join(", "));
        row::group(ui, "On these HUDs");
        let uses = known(&mut self.uses, at, || cx.app.hud_part_uses(&part.name));
        if uses.is_empty() {
            words_in(ui, "No HUD has it yet");
        }
        for (n, hud) in uses.iter().enumerate() {
            let to = Front::Package(hud.clone());
            let hit = Row::new(&format!("menus-kit-part-on-{n}"), &name_of(&to)).list().icon(Icon::Picture).note(hud).does("Goes to it").show(ui);
            if hit.clicked || hit.opened {
                cx.actions.push(Action::Menus(MenusAction::Design(to)));
            }
        }
    }

    /// A part made of pieces of the HUD that is open.
    fn make(&mut self, cx: &mut Cx<'_, '_>, front: &Front) {
        let ui = cx.ui;
        let ticked = if self.of.is_empty() { String::new() } else { format!("{} picked", self.of.len()) };
        if !opens(ui, "menus-kit-make", "Make one of this HUD", &ticked, &mut self.making) {
            return;
        }
        if let Some(why) = parts_stay() {
            return words_in(ui, why);
        }
        let Front::Package(name) = front else {
            return words_in(ui, "Pick a HUD of a package. Its pieces make a part");
        };
        let can = cx.app.package_part_pieces(name);
        if self.from.as_ref() != Some(front) {
            // What is picked in the picture is where it starts.
            self.of = cx.app.package_huds.all().into_iter().collect();
            self.from = Some(front.clone());
        }
        self.of.retain(|id| can.iter().any(|c| c == id));
        if can.is_empty() {
            return words_in(ui, "It has no piece that stands on the screen, or none that can be changed");
        }
        words_in(ui, "Tick the pieces that belong together. They are kept as they lie");
        for (n, id) in can.iter().enumerate() {
            let on = self.of.contains(*id);
            let does = "Whether it is one of the part's pieces";
            if Row::new(&format!("menus-kit-piece-{n}"), id).list().tick(on).does(does).show(ui).clicked && !self.of.remove(*id) {
                self.of.insert((*id).to_owned());
            }
        }
        let slug = if self.words.trim().is_empty() { String::new() } else { slug_of(&self.words) };
        let tip = Tip::new("Called", "Its name in this list. Its file has it in small letters with dashes");
        let now = self.words.clone();
        Property { id: "menus-kit-called", tip, value: &now, note: &slug, ..Property::default() }.show(ui, |w, _| {
            TextField::new("menus-kit-called", tip, "A name for it", w).show(ui, &mut self.words);
        });
        let tip = Tip::new("What it is", "What this list says of it");
        let now = self.does.clone();
        Property { id: "menus-kit-does", tip, value: &now, ..Property::default() }.show(ui, |w, _| {
            TextField::new("menus-kit-does", tip, "A number in a pill", w).show(ui, &mut self.does);
        });
        let asked: Asked = (self.of.iter().cloned().collect(), slug.clone(), self.words.trim().to_owned(), self.does.trim().to_owned());
        let first = [(asked.0.is_empty(), "Tick a piece first"), (slug.is_empty(), "Give it a name first"), (asked.3.is_empty(), "Say what it is first")];
        let missing = first.iter().find(|(no, _)| *no).map(|(_, why)| (*why).to_owned());
        let at = Self::at(cx, front, "");
        if self.made.as_ref().is_some_and(|(_, (of, _))| *of != asked) {
            self.made = None;
        }
        let made = match missing {
            Some(why) => Err(why),
            None => known(&mut self.made, at, || {
                let (ids, part, words, does) = &asked;
                let made = cx.app.package_part_made(name, ids, part, words, does).and_then(|(_, changes)| {
                    let file = |path: &str| path.rsplit('/').next().unwrap_or(path).trim_end_matches(".hud.yaml").to_owned();
                    changes.iter().map(|c| c.after.as_ref().map(|_| file(&c.hud)).map_err(|why| format!("{} can't have it. {why}", file(&c.hud)))).collect()
                });
                (asked.clone(), made)
            })
            .1
            .clone(),
        };
        let again = cx.app.package_huds.part(&slug).is_some();
        if let (true, Ok(huds)) = (again, &made) {
            let words = match huds.as_slice() {
                [] => "There is a part of this name. No HUD changes with it".to_owned(),
                all => format!("There is a part of this name. These change with it: {}", all.join(", ")),
            };
            feedback::message(ui, Level::Info, &words, ui.content_region_avail()[0]);
        }
        let (words, does) = if again {
            ("Make it again", "Puts it in place of the part of this name, in every HUD that has it. One step of Undo")
        } else {
            ("Make the part", "Writes its file among the HUD parts. The HUD keeps its pieces. One step of Undo")
        };
        if button(ui, Button::new("menus-kit-make-part", words, does).tone(Tone::Primary).off(made.as_ref().err().map(String::as_str))) {
            let (ids, part, words, does) = asked;
            self.go(&part);
            cx.actions.push(Action::PackageHud(name.clone(), PackageHudAction::MakePart { ids, part, words, does }));
            self.of.clear();
            self.words.clear();
            self.does.clear();
        }
    }
}
