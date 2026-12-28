//! What is said of the piece that is picked, of who else wears its place, of
//! what is wrong with the wrap, and every piece as a small card.

use std::collections::HashSet;

use dear_imgui_rs::Ui;

use super::super::parts::{property, thousands, tidy, words_in};
use super::super::Facts;
use super::super::side::Side;
use super::hand::Hold;
use super::{Lay, ONE_POINT, What, Wrong, repeats, sheet_of};
use crate::app::frame::plural;
use crate::app::model_view::laid::points::project::Seen;
use crate::app::model_view::laid::{EVEN, Laid, Row as Piece, Survey};
use crate::app::model_view::wrap_edit::{NO_EDGE, WrapOp, percent};
use crate::app::model_view::wrap_paint::{MOST_ROOM, Paint};
use crate::theme;
use crate::ui::kit::button::{self, Button};
use crate::ui::kit::easel::Corners;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::piece::{PIECE, PieceCard};
use crate::ui::kit::row::Row;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, text};
use crate::ui::shell::Cx;

/// Between two rows of cards, and the least between two of a row.
const APART: f32 = 6.0;
/// The rows of cards that show until all of them are asked for.
const ROWS: usize = 3;
const PIN: &str = "What is picked stays where it lies: a move goes without it, and Lay flat brings the rest to it. It is known while the level is open";
const UNPIN: &str = "It can be moved again";
const PACK: &str = "Puts every piece on the picture beside the others. Those that share a place still do. When they don't fit at their size, you choose what to do";
const OWN_PICTURE: &str = "Its material gets a copy of each picture others wear, as it is painted now. Those others keep theirs. A weapon's other model gets it too when it has the same material";
const OWN_PACK: &str = "Its material gets a copy of its pictures, with nothing else on them, and the pieces are packed there. The level gets larger by the copies. Undo takes back the packing, and then the pictures";
const SMALL: &str = "Packs them where they are. They have fewer pixels then, so they look softer";
/// The two models of a weapon, as the switch has them.
const MODELS: [(&str, &str); 2] = [
    ("In your hands", "The model of it that you see when you hold it"),
    ("Held", "The model of it that everybody else sees, and that lies on the ground"),
];
const TWO: &str = "A weapon has one model in your hands and one for everybody else, and each lies on its pictures in a way of its own";
const MATCH: &str = "What was moved here since the level was opened goes to the same place there, with the copies drawn from further away. The pictures are left as they are";
/// What becomes of the paint, as the switch has it.
const PAINT: [(&str, &str); 2] = [
    ("Moves with it", "What it shows is painted where it goes, on every picture of the material, so it looks as it did"),
    ("Stays", "The pictures are left as they are: it shows what is painted where it goes"),
];

/// A piece as its card shows it, in the order of [`Survey::rows`].
pub(super) struct Cut {
    piece: u32,
    faces: Vec<Corners>,
    ends: [[f32; 2]; 2],
    words: String,
    ink: [f32; 4],
    there: usize,
    pub wrong: bool,
}

/// How sharp a piece is beside the usual: `1.3×`.
fn sharp(piece: &Piece) -> String {
    format!("{:.1}\u{d7}", piece.sharp)
}

/// A piece is wrong when its pixels are far wider than the others', when it
/// is a little over the edge, or when one of its faces is stretched far off
/// or has no place.
fn wrong(laid: &Laid, survey: &Survey) -> HashSet<u32> {
    let coarse = survey.rows.iter().filter(|r| r.sharp < EVEN[0]).map(|r| r.piece);
    let over = survey.over.iter().map(|(p, _)| *p);
    coarse.chain(over).chain(survey.far.iter().chain(&survey.nowhere).filter_map(|n| laid.piece_of(*n))).collect()
}

pub(super) fn cards(laid: &Laid, survey: &Survey) -> Vec<Cut> {
    let bad = wrong(laid, survey);
    let cut = |r: &Piece| Cut {
        piece: r.piece,
        faces: laid.lie(&laid.faces_in(r.piece)),
        ends: r.ends,
        words: sharp(r),
        ink: if r.sharp < EVEN[0] { t::ERROR } else if r.sharp > EVEN[1] { t::LINK } else { t::LABEL },
        there: r.there,
        wrong: bad.contains(&r.piece),
    };
    survey.rows.iter().map(cut).collect()
}

pub(super) fn name_of(wrong: Wrong) -> &'static str {
    match wrong {
        Wrong::Far => "Stretched far off",
        Wrong::Shared => "Pieces that share a place",
        Wrong::Outside => "Pieces that go round the picture",
        Wrong::Nowhere => "Faces with no place",
        Wrong::Over => "Over the edge",
    }
}

/// A row of Check: its words, its count, what they mean and what it picks.
struct Said {
    icon: Icon,
    words: String,
    note: String,
    does: &'static str,
    about: Option<Wrong>,
}

/// The rows of Check: what is there to see to, or that nothing is.
fn check(survey: &Survey) -> Vec<Said> {
    let faces = |of: &[u32]| if of.len() == 1 { "1 face".to_owned() } else { format!("{} faces", thousands(of.len())) };
    let fine = |words: &str, does| Said { icon: Icon::Done, words: words.to_owned(), note: String::new(), does, about: None };
    let row = |icon, about, note, does| Said { icon, words: name_of(about).to_owned(), note, does, about: Some(about) };
    let mut out = Vec::new();
    match survey.far.as_slice() {
        [] => out.push(fine("Nothing is stretched far off", "Every face has pixels about as wide as the others'")),
        far => out.push(row(Icon::Warning, Wrong::Far, faces(far), "Their pixels are over twice as wide or as narrow as usual here. Press to pick them")),
    }
    if !survey.nowhere.is_empty() {
        out.push(row(Icon::Warning, Wrong::Nowhere, faces(&survey.nowhere), "They lie on a line or a point of the picture, and show one colour. Press to pick them"));
    }
    if let Some((piece, dots)) = survey.over.first() {
        let dots = plural(dots.round().max(1.0) as usize, "dot", "dots");
        let note = match (survey.over.len(), survey.row(*piece)) {
            (1, Some((n, _))) => format!("Piece {}", n + 1),
            (n, _) => plural(n, "piece", "pieces"),
        };
        let words = format!("Over the edge by {dots}");
        out.push(Said { words, ..row(Icon::Warning, Wrong::Over, note, "What is past the edge shows the other side of the picture. Press to pick it") });
    }
    if survey.places < survey.rows.len() {
        let note = format!("{} in {}", thousands(survey.rows.len()), thousands(survey.places));
        out.push(row(Icon::Info, Wrong::Shared, note, "What is painted on one shows on the others. That is no fault. Press to pick them"));
    }
    match survey.outside.as_slice() {
        [] if survey.over.is_empty() => out.push(fine("All inside the picture", "No face goes past its edge")),
        [] => {}
        outside => out.push(row(Icon::Info, Wrong::Outside, faces(outside), "The picture starts again there. That is no fault. Press to pick them")),
    }
    out
}

/// A row that only says something.
fn fact(ui: &Ui, id: &str, name: &str, does: &str, words: &str) {
    Property { id, tip: Tip::new(name, does), fixed: true, ..Property::default() }.show(ui, |w, _| {
        let [x, y] = ui.cursor_screen_pos();
        text(ui, &theme::paint(), x, y, size::FIELD, w, t::TEXT, words);
        ui.dummy([w, size::FIELD]);
    });
}

impl Lay {
    /// Draws the pane at the right.
    pub(in crate::ui::screens::model) fn side(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, bands: &mut Side) {
        let ui = cx.ui;
        self.two(cx, f, bands);
        if self.shows.is_none() {
            return words_in(ui, "Nothing it shows has a material. Pick a version of a part that draws something.");
        }
        if let Some(off) = &self.off {
            words_in(ui, &format!("{off}."));
        }
        self.refresh();
        self.offered(cx, bands);
        self.place(cx, bands);
        self.after(cx, bands);
        self.piece(ui, bands);
        self.worn(cx, bands);
        self.check(ui, bands);
        self.cards(cx, bands);
    }

    /// Which of the two models of a weapon this is about, and how the other
    /// lies.
    fn two(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, bands: &mut Side) {
        let ui = cx.ui;
        let Some(two) = cx.app.wrap_two(&f.setup.target) else { return };
        if !bands.band(ui, "lay-two", "Its two models", "", true) {
            return;
        }
        let tip = Tip::new("Shows", TWO);
        let mut to = None;
        property(ui, "lay-hands-row", tip, "", None, |_| to = tabs::switch(ui, "lay-hands", &MODELS, usize::from(!two.hands)));
        let other = if two.hands { "Held" } else { "In your hands" };
        fact(ui, "lay-other", other, "What the other one wears", if two.same { "The same picture" } else { "Other pictures" });
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        let words = if two.hands { "Match the held one" } else { "Match the one in your hands" };
        let matches = Button::new("lay-match", words, MATCH).off(two.off.as_deref()).show(ui);
        end_at(ui, [x, y + size::BUTTON + space::ICON]);
        if two.same {
            words_in(ui, "A piece moved on one is not moved on the other. Until they match, the other shows what is painted at its old place.");
        }
        if let Some(n) = to {
            cx.app.model_view.state.show_hands(n == 0);
        }
        if matches {
            self.match_other(cx, f.tag);
        }
    }

    /// What can be done when the pieces don't fit packed at their size.
    fn offered(&mut self, cx: &mut Cx<'_, '_>, bands: &mut Side) {
        let ui = cx.ui;
        let Some(fits) = self.offer else { return };
        if !bands.band(ui, "lay-offer", "They don't fit", "", true) {
            return;
        }
        words_in(ui, &format!("{}.", fits.words()));
        let (mut own, mut small) = (false, false);
        if fits.own.is_some() {
            let off = self.own_off(cx.app);
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
            own = Button::new("lay-offer-own", "Pack on its own picture", OWN_PACK).key(Bound::Own("Return")).off(off.as_deref()).show(ui);
            end_at(ui, [x, (y + space::icon() + size::button()).max(ui.item_rect_max()[1] + space::icon())]);
        }
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
        let leave = crate::ui::kit::bar::action_group_spaced(ui, space::word(), |row| {
            if let Some(now) = fits.now {
                small = row.show(Button::new("lay-offer-small", &format!("Pack at {}", percent(now)), SMALL));
            }
            row.show(Button::new("lay-offer-leave", "Leave it", "Nothing is moved").key(Bound::Own("Escape")))
        });
        end_at(ui, [x, (y + 2.0 * space::icon() + size::button()).max(ui.item_rect_max()[1] + space::icon())]);
        if own {
            self.pack_on_its_own(cx);
        } else if small {
            self.change(cx, WrapOp::PackSmall);
        } else if leave {
            self.offer = None;
        }
    }

    /// Where what is held lies, and what moves it.
    fn place(&mut self, cx: &mut Cx<'_, '_>, bands: &mut Side) {
        let ui = cx.ui;
        let others = self.also.as_ref().and_then(|(_, (wearers, _))| wearers.many()).filter(|_| self.paint != Paint::Stays);
        let pack = format!("{PACK}{}", others.map_or_else(String::new, |many| format!(". Its pictures are painted anew, and {many} wear them too")));
        let even = if self.plan.is_some() { "Keep it" } else { "Even out" };
        let shows = self.shows.as_ref();
        let (Some(held), Some(shows)) = (Hold::of(&self.loose, &self.held), shows) else {
            // With nothing picked they are all moved at once.
            if !bands.band(ui, "lay-place", "Place", "every piece", true) {
                return;
            }
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
            let off = self.off.as_deref();
            let (packs, evens, unpins) = crate::ui::kit::bar::action_group_spaced(ui, space::word(), |row| {
                let packs = row.show(Button::new("lay-pack", "Pack", &pack).key(Bound::Own("P")).off(off));
                let evens = row.show(Button::new("lay-even", even, "Makes every piece as sharp as the others, and packs them again. The new places show as outlines first").key(Bound::Own("E")).off(off));
                let mut unpins = false;
                if shows.is_some_and(|s| !s.laid.pins.is_empty()) {
                    unpins = row.show(Button::new("lay-pin", "Unpin all", "Every pinned point can be moved again").key(Bound::Own("Shift+P")).off(off));
                }
                (packs, evens, unpins)
            });
            end_at(ui, [x, (y + 2.0 * space::icon() + size::button()).max(ui.item_rect_max()[1] + space::icon())]);
            if packs || evens || unpins {
                self.change(cx, if packs { WrapOp::Pack } else if evens { WrapOp::Even } else { WrapOp::Pin });
            }
            return;
        };
        let what = match (&self.loose, self.picked) {
            (Some(_), Some(What::Several(_))) => shows.several.words(),
            (Some(_), _) => "round its pins".to_owned(),
            _ => String::new(),
        };
        if !bands.band(ui, "lay-place", "Place", &what, true) {
            return;
        }
        let off = self.off.as_deref();
        let still = off.or(held.stays().filter(|_| self.loose.is_some()));
        let one = still.or((!held.spreads()).then_some(ONE_POINT));
        let ends = held.ends();
        let size = shows.laid.size.map(|v| v.max(1) as f32);
        let mut asked = None;
        for (i, id, name, does) in [
            (0, "lay-across", "Across", "Where its left edge is, 0 to 1 from the picture's own"),
            (1, "lay-down", "Down", "Where its top is, 0 to 1 from the picture's own"),
        ] {
            let (tip, now) = (Tip::new(name, does), ends[0][i] / size[i]);
            property(ui, &format!("{id}-row"), tip, "", still, |w| {
                if let Some(to) = self.draft.number(ui, id, tip, now, w, |n| n.step(0.001, 3).off(still)) {
                    let mut by = [0.0; 2];
                    by[i] = (to - now) * size[i];
                    asked = Some(WrapOp::Move(by));
                }
            });
        }
        let tip = Tip::new("Turn", "Turns it by this much about its middle, clockwise");
        property(ui, "lay-turn-row", tip, "", one, |w| {
            let to = self.draft.number(ui, "lay-turn", tip, 0.0, w, |n| n.step(0.5, 1).unit("\u{b0}").off(one));
            asked = to.map(WrapOp::Turn).or(asked);
        });
        let tip = Tip::new("Size", "Makes it this many times as large about its middle, for more pixels or fewer");
        property(ui, "lay-size-row", tip, "", one, |w| {
            let to = self.draft.number(ui, "lay-size", tip, 1.0, w, |n| n.step(0.005, 3).unit("\u{d7}").ends([0.01, 100.0]).off(one));
            asked = to.map(|v| WrapOp::Size([v; 2])).or(asked);
        });
        let seam = off.or(self.edges().is_empty().then_some(NO_EDGE));
        let (pin, pins) = if self.all_pinned() { ("Unpin", UNPIN) } else { ("Pin", PIN) };
        let rows: [&[(&str, &str, &str, Option<&str>, WrapOp)]; 5] = [
            &[
                ("lay-mirror", "Mirror", "Turns the whole piece over, left to right", None, WrapOp::Mirror),
                ("lay-straighten", "Straighten", "The least turn of the whole piece that lines the edge that is picked up with the picture, or else its longest side", None, WrapOp::Straighten),
                ("lay-pack", "Pack", &pack, Some("P"), WrapOp::Pack),
            ],
            &[
                ("lay-flat", "Lay flat", "Lays the picked faces out again from the model, as sharp as the rest, cut where they bend and where you cut", Some("U"), WrapOp::Flat),
                ("lay-even", even, "Makes what is picked as sharp as usual here, or every piece when nothing is, and packs them all again. The new places show as outlines first", Some("E"), WrapOp::Even),
            ],
            &[
                ("lay-ahead", "From ahead", "Lays the picked faces out as one, as they are seen from where they look to", None, WrapOp::Lay(Seen::Ahead)),
                ("lay-sides", "From six sides", "Lays each of the picked faces out from the side it looks to", None, WrapOp::Lay(Seen::Sides)),
                ("lay-round", "Round it", "Lays the picked faces out as a label goes round a tin, cut open once", None, WrapOp::Lay(Seen::Round)),
            ],
            &[
                ("lay-cut", "Cut here", "Cuts the piece along the edges that are picked, or round the faces. Nothing moves yet: what is cut off is a piece of its own", Some("C"), WrapOp::Cut),
                ("lay-join", "Join", "Lays the smaller piece along the larger where they are one edge of the model, with its paint. The edge it goes to is lit, dashed", Some("Shift+C"), WrapOp::Join),
            ],
            &[("lay-pin", pin, pins, Some("Shift+P"), WrapOp::Pin)],
        ];
        for row in rows {
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
            crate::ui::kit::bar::action_group_spaced(ui, space::word(), |group| {
                for (id, words, does, key, op) in row {
                    let off = if matches!(op, WrapOp::Cut | WrapOp::Join) { seam } else { off };
                    let button = Button::new(id, words, does).key(key.map_or(Bound::None, Bound::Own)).off(off);
                    if group.show(button) {
                        asked = Some(*op);
                    }
                }
            });
            end_at(ui, [x, (y + space::icon() + size::button()).max(ui.item_rect_max()[1] + space::icon())]);
        }
        let [x, y] = ui.cursor_screen_pos();
        end_at(ui, [x, y + space::ICON]);
        words_in(ui, match &self.loose {
            Some(l) if l.fixed => "It is all pinned, so it stays where it is.",
            Some(_) => "It moves on every picture of the material, and the faces round it stretch after it.",
            None => "It moves on every picture of the material.",
        });
        if let Some(op) = asked {
            self.change(cx, op);
        }
    }

    /// What becomes of the paint when something is moved.
    fn after(&mut self, cx: &mut Cx<'_, '_>, bands: &mut Side) {
        let ui = cx.ui;
        if !bands.band(ui, "lay-after", "After a move", "", true) {
            return;
        }
        let mut own = false;
        if self.off.is_none() && self.paint != Paint::Stays {
            match self.others(cx.app) {
                Some(Ok((also, off))) => {
                    if let Some(many) = also.many() {
                        fact(ui, "lay-also", "Also worn by", &also.names(), &many);
                        words_in(ui, "What is painted for this one shows there too. With Stays, its pictures are left as they are.");
                        let [x, y] = ui.cursor_screen_pos();
                        ui.set_cursor_screen_pos([x + space::EDGE, y]);
                        own = Button::new("lay-own-picture", "Give it its own picture", OWN_PICTURE).off(off.as_deref()).show(ui);
                        end_at(ui, [x, y + size::BUTTON + space::ICON]);
                    }
                }
                Some(Err(why)) => words_in(ui, &format!("Who else wears its pictures can't be read: {why}.")),
                None => words_in(ui, "Finding who else wears its pictures."),
            }
        }
        if own {
            self.own_picture(cx, false);
        }
        let off = self.off.as_deref();
        let stays = self.paint == Paint::Stays;
        let tip = Tip::new("Your paint", "What becomes of what is painted on the faces that are moved");
        property(ui, "lay-paint-row", tip, "", off, |_| {
            match tabs::switch(ui, "lay-paint", &PAINT, usize::from(stays)) {
                Some(0) => self.paint = Paint::default(),
                Some(_) => self.paint = Paint::Stays,
                None => {}
            }
        });
        let Paint::Along { room } = self.paint else {
            return words_in(ui, "The pictures are left as they are: the faces show what is painted where they go.");
        };
        let tip = Tip::new("Room round it", "How many rings of its colours are painted round it, so none of what is beside it shows at its edge");
        property(ui, "lay-room-row", tip, "", off, |w| {
            let to = self.draft.number(ui, "lay-room", tip, room as f32, w, |n| n.step(1.0, 0).unit("dots").ends([0.0, MOST_ROOM as f32]).off(off));
            if let Some(to) = to {
                self.paint = Paint::Along { room: (to.round().max(0.0) as u32).min(MOST_ROOM) };
            }
        });
        words_in(ui, "What other faces show is never painted over, and what was painted at its old place is left there.");
    }

    fn piece(&mut self, ui: &Ui, bands: &mut Side) {
        let Some(shows) = &self.shows else { return };
        let survey = shows.survey();
        let Some((n, row)) = self.picked.and_then(|w| shows.piece(w)).and_then(|p| survey.row(p)) else {
            if bands.band(ui, "lay-piece", "This piece", "none picked", true) {
                let several = self.picked.is_some() && shows.several.pieces.len() > 1;
                words_in(ui, if several { "What is picked is of more pieces than one." } else { "Press the picture or the model. The switch at the top says whether that picks a point, an edge, a face or a whole piece." });
                let made = self.read.as_ref().and_then(|r| r.made.iter().find(|m| m.material == shows.material));
                if let Some(sheet) = made.and_then(|m| sheet_of(&m.sheets, self.sheet.as_deref())) {
                    words_in(ui, &format!("{}.", repeats(sheet.tile)));
                }
            }
            return;
        };
        if !bands.band(ui, "lay-piece", "This piece", &format!("{} of {}", thousands(n + 1), thousands(survey.rows.len())), true) {
            return;
        }
        fact(ui, "lay-faces", "Faces", "How many faces hang together in it", &thousands(row.faces));
        fact(ui, "lay-covers", "Covers", "How much of the picture it lies on", &format!("{}% of the picture", tidy(row.covers * 100.0)));
        fact(ui, "lay-sharp", "Sharpness", "How many pixels it has for its size, beside the others here", &format!("{} the usual", sharp(row)));
        let worn = plural(row.there, "place", "places");
        fact(ui, "lay-worn-in", "Worn in", "How many pieces of the model lie on this place", &worn);
        if row.round > 1 {
            fact(ui, "lay-round", "Goes round", "How often it lies on its own place: what is painted there shows as often", &format!("{} times", row.round));
        }
    }

    fn worn(&mut self, cx: &mut Cx<'_, '_>, bands: &mut Side) {
        let ui = cx.ui;
        let Some(shows) = &self.shows else { return };
        let survey = shows.survey();
        let Some((piece, (_, row))) = self.picked.and_then(|w| shows.piece(w)).and_then(|p| Some((p, survey.row(p)?))) else { return };
        let n = row.there;
        if n < 2 || !bands.band(ui, "lay-worn", &format!("Worn in {n} places"), "", true) {
            return;
        }
        let words = if n == 2 { "Pick both".to_owned() } else { format!("Pick all {n}") };
        let all = self.picked == Some(What::Place(piece));
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + size::LABEL_W + space::TAB, y + 1.0]);
        let button = Button::new("lay-pick-place", &words, "Picks every piece that wears this place").off(all.then_some("They are picked"));
        if button.show(ui) {
            self.picked = Some(What::Place(piece));
        }
        end_at(ui, [x, y + size::BUTTON + 2.0]);
        words_in(ui, "What is painted on one of them shows on the others.");
        let Some(held) = self.held.as_ref().filter(|_| !all) else { return };
        let room = *self.own.get_or_init(|| shows.laid.own_place(held).is_some());
        let off = self.off.as_deref().or((!room).then_some("There is no room for it on the picture. Make it or others smaller first"));
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + size::LABEL_W + space::TAB, y + 1.0]);
        let does = "Moves this one to where nothing lies, so it can be painted alone";
        let own = Button::new("lay-own", "Give this its own", does).off(off).show(ui);
        end_at(ui, [x, y + size::BUTTON + 2.0]);
        let [w, h] = held.size();
        let needs = w * h / shows.laid.size.iter().map(|v| *v as f32).product::<f32>().max(1.0);
        words_in(ui, &format!("It needs {}% of the picture, and {}% is free.", tidy(needs * 100.0), tidy(survey.free * 100.0)));
        if own {
            self.change(cx, WrapOp::Own);
        }
    }

    fn check(&mut self, ui: &Ui, bands: &mut Side) {
        let Some(shows) = &self.shows else { return };
        let rows = check(shows.survey());
        let sees = rows.iter().filter(|r| r.icon == Icon::Warning).count();
        let note = if sees == 0 { "nothing wrong".to_owned() } else { sees.to_string() };
        if !bands.band(ui, "lay-check", "Check", &note, true) {
            return;
        }
        for (n, said) in rows.into_iter().enumerate() {
            let about = said.about.map(What::Wrong);
            let on = about.is_some() && self.picked == about;
            let hit = Row::new(&format!("lay-check-{n}"), &said.words).icon(said.icon).list().note(&said.note).does(said.does).selected(on, true).show(ui);
            if about.is_some() {
                if hit.at.hovered {
                    self.next = about;
                }
                if hit.clicked {
                    self.picked = about.filter(|_| !on);
                }
            }
        }
    }

    fn cards(&mut self, cx: &mut Cx<'_, '_>, bands: &mut Side) {
        let ui = cx.ui;
        let picture = self.texture(cx);
        let Some(shows) = &self.shows else { return };
        let cards = shows.cards();
        if !bands.band(ui, "lay-pieces", "Pieces", &thousands(cards.len()), true) {
            return;
        }
        let bad = cards.iter().filter(|c| c.wrong).count();
        let [x, y] = ui.cursor_screen_pos();
        let room = ui.content_region_avail()[0] - 2.0 * space::EDGE;
        let top = y + space::ICON;
        let shown: Vec<(usize, &Cut)> = cards.iter().enumerate().filter(|(_, c)| c.wrong || !self.wrong_only).collect();
        let across = (((room + APART) / (PIECE[0] + APART)) as usize).max(1);
        let gap = if across > 1 { (room - across as f32 * PIECE[0]) / (across - 1) as f32 } else { 0.0 };
        let high = PIECE[1] + APART;
        let (view, view_h) = (ui.window_pos()[1], ui.window_size()[1]);
        let on = |c: &Cut| match self.picked {
            Some(What::Place(p)) => shows.survey().there(p).contains(&c.piece),
            Some(What::Several(_)) => shows.several.pieces.contains(&c.piece),
            Some(what) => shows.piece(what) == Some(c.piece),
            None => false,
        };
        let picked: Vec<bool> = shown.iter().map(|(_, c)| on(c)).collect();
        if std::mem::take(&mut self.to_card)
            && let Some(at) = picked.iter().position(|p| *p)
        {
            self.all |= at >= across * ROWS;
            let y = top + (at / across) as f32 * high;
            if y < view || y + high > view + view_h {
                ui.set_scroll_y((ui.scroll_y() + y - view - view_h * 0.4).max(0.0));
            }
        }
        let some = if self.all { shown.len() } else { shown.len().min(across * ROWS) };
        let mut taken = None;
        for (at, (n, card)) in shown.iter().enumerate().take(some) {
            let y = top + (at / across) as f32 * high;
            // One row past the edge is drawn too, for the arrows to go to.
            if y + 2.0 * high < view || y - high > view + view_h {
                continue;
            }
            ui.set_cursor_screen_pos([(x + space::EDGE + (at % across) as f32 * (PIECE[0] + gap)).round(), y]);
            let name = format!("Piece {}", n + 1);
            let does = match card.there {
                0 | 1 => format!("{}. A press picks it, with Shift beside what is picked", plural(card.faces.len(), "face", "faces")),
                there => format!("{}. {there} pieces wear its place. A press picks it, with Shift beside what is picked", plural(card.faces.len(), "face", "faces")),
            };
            let id = format!("lay-piece-{}", card.piece);
            let small = PieceCard { id: &id, tip: Tip::new(&name, &does), picture, size: shows.laid.size, faces: &card.faces, ends: card.ends, words: &card.words, ink: card.ink, times: card.there, on: picked[at] };
            let hit = small.show(ui);
            if hit.hovered {
                self.next = Some(if card.there > 1 { What::Place(card.piece) } else { What::Piece(card.piece) });
            }
            if hit.clicked {
                taken = Some(What::Piece(card.piece));
            }
        }
        let foot = top + some.div_ceil(across) as f32 * high;
        ui.set_cursor_screen_pos([x + space::EDGE, foot + (size::BUTTON - size::CHECK) * 0.5]);
        let none = (bad == 0 && !self.wrong_only).then_some("Nothing is wrong with any of them");
        let tip = Tip::new("Only what is wrong", "Leaves out the pieces nothing is wrong with. N goes through those that are");
        let mut only = self.wrong_only;
        if button::check(ui, "lay-wrong-only", &tip, &mut only, false, none) {
            self.wrong_only = only;
        }
        if shown.len() > across * ROWS {
            let words = if self.all { "Show fewer" } else { "Show all" };
            let more = Button::new("lay-all", words, "Shows every piece, or the first rows alone");
            ui.set_cursor_screen_pos([x + space::EDGE + room - more.natural(ui), foot]);
            if more.show(ui) {
                self.all ^= true;
            }
        }
        end_at(ui, [x, foot + size::BUTTON + space::ICON]);
        if taken.is_some() {
            self.pick(taken, ui.io().key_shift());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(piece: u32, sharp: f32, there: usize) -> Piece {
        Piece { piece, faces: 2, covers: 0.1, round: 1, sharp, ends: [[0.0; 2]; 2], place: 0, there }
    }

    #[test]
    fn what_is_no_fault_is_said_as_none() {
        let clean = Survey { rows: vec![row(0, 1.0, 1)], places: 1, ..Survey::default() };
        assert!(check(&clean).iter().all(|r| r.icon == Icon::Done && r.about.is_none()));
        let shared = Survey { rows: vec![row(0, 1.0, 2), row(1, 1.0, 2)], places: 1, outside: vec![4], ..Survey::default() };
        let rows = check(&shared);
        assert!(rows.iter().all(|r| r.icon != Icon::Warning), "neither is a fault");
        assert_eq!(rows.iter().map(|r| r.note.as_str()).collect::<Vec<_>>(), ["", "2 in 1", "1 face"]);
        let far = Survey { far: vec![1, 2], nowhere: vec![3], over: vec![(1, 2.2)], outside: Vec::new(), ..shared };
        let rows = check(&far);
        assert_eq!(rows.iter().map(|r| r.about).collect::<Vec<_>>(), [Wrong::Far, Wrong::Nowhere, Wrong::Over, Wrong::Shared].map(Some));
        assert_eq!((rows[2].words.as_str(), rows[2].note.as_str()), ("Over the edge by 2 dots", "Piece 2"));
    }
}
