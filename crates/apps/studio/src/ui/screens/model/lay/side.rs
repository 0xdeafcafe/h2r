//! What is said of the piece that is picked, of who else wears its place, of
//! what is wrong with the wrap, and every piece as a small card.

use std::collections::HashSet;

use bitmap_edit::density;
use dear_imgui_rs::{ListClipper, Ui};

use super::super::parts::{find, property, short, thousands, tidy, words_in};
use super::super::{Desk, Facts};
use super::super::side::{Side, names_tag};
use super::hand::Hold;
use super::{Lay, ONE_POINT, What, Wrong, page, repeats, sheet_of, sheet_word};
use crate::app::edit_lines::tag_ref;
use crate::app::frame::plural;
use crate::app::model_view::bench::Wearing;
use crate::app::model_view::laid::points::project::Seen;
use crate::app::model_view::laid::{EVEN, Laid, Row as Piece, Survey};
use crate::app::model_view::wrap_edit::{NO_EDGE, WrapOp, percent};
use crate::app::model_view::wrap_paint::{MOST_ROOM, Paint};
use crate::ui::kit::{bar, feedback, menu, pane, words};
use crate::ui::kit::button::{self, Button, Tone, Tool};
use crate::ui::kit::easel::Corners;
use crate::ui::kit::field::Combo;
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::piece::{PIECE, PieceCard, PieceLayout};
use crate::ui::kit::row::Row;
use crate::ui::kit::tabs;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::shell::Cx;

const COMPACT_ROWS: usize = 2;
const SORT_WIDTH: f32 = size::MODEL_OPTION;
const INSPECTOR_GRID_PAD: Pad = Pad::sides(space::WORD + space::FIELD, space::EDGE);
const EVEN_OUT: &str = "Makes what is picked as sharp as Make it says, or every piece when nothing is, and packs them all again. The new places show as outlines first";
/// The least and the most Make it takes.
const MAKE: [f32; 2] = [0.1, 4.0];
const JOIN: &str = "Lays the smaller piece along the larger where they are one edge of the model, with its paint. The edge it goes to is lit, dashed";
const MIRROR: (&str, &str, &str, WrapOp) = ("lay-mirror", "Mirror", "Turns the whole piece over, left to right", WrapOp::Mirror);
const STRAIGHTEN: (&str, &str, &str, WrapOp) = ("lay-straighten", "Straighten", "The least turn of the whole piece that lines the edge that is picked up with the picture, or else its longest side", WrapOp::Straighten);
const CUT: (&str, &str, &str, &str, WrapOp) = ("lay-cut", "Cut here", "Cuts the piece along the edges that are picked, or round the faces. Nothing moves yet: what is cut off is a piece of its own", "C", WrapOp::Cut);
fn flat(wearing: Wearing) -> (&'static str, &'static str, &'static str, &'static str, WrapOp) {
    ("lay-flat", "Lay flat", "Lays the picked faces out again from the model, as sharp as the rest, cut where they bend and where you cut", "U", wearing.flat())
}
const PROJECT: [(&str, &str, &str, Seen); 3] = [
    ("lay-ahead", "From ahead", "Lays the picked faces out as one, as they are seen from where they look to", Seen::Ahead),
    ("lay-sides", "From six sides", "Lays each of the picked faces out from the side it looks to", Seen::Sides),
    ("lay-round", "Round it", "Lays the picked faces out as a label goes round a tin, cut open once", Seen::Round),
];

#[derive(Clone, Copy, Default)]
pub(super) enum CardOrder {
    #[default]
    Size,
    Sharpness,
}

const ORDER: [&str; 2] = ["Size", "Sharpness"];
const PIN: &str = "What is picked stays where it lies: a move goes without it, and Lay flat brings the rest to it. It is known while the level is open";
const UNPIN: &str = "It can be moved again";
const PACK: &str = "Puts every piece on the picture beside the others. Those that share a place still do. When they don't fit at their size, you choose what to do";
const OWN_PICTURE: &str = "Its material gets a copy of each picture others wear, as it is painted now. Those others keep theirs. A weapon's other model gets it too when it has the same material";
const OWN_PACK: &str = "Its material gets a copy of its pictures, with nothing else on them, and the pieces are packed there. The level gets larger by the copies. Undo takes back the packing, and then the pictures";
const SMALL: &str = "Packs them where they are. They have fewer pixels then, so they look softer";
/// The two models of a weapon, as the switch has them.
pub(super) const MODELS: [(&str, &str); 2] = [
    ("In your hands", "The model of it that you see when you hold it"),
    ("Held", "The model of it that everybody else sees, and that lies on the ground"),
];
pub(super) const TWO: &str = "A weapon has one model in your hands and one for everybody else, and each lies on its pictures in a way of its own";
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
    face_count: usize,
    ends: [[f32; 2]; 2],
    words: String,
    sharpness: f32,
    covers: f32,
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
        face_count: r.faces,
        ends: r.ends,
        words: sharp(r),
        sharpness: r.sharp,
        covers: r.covers,
        ink: if r.sharp < EVEN[0] { t::ERROR } else if r.sharp > EVEN[1] { t::LINK } else { t::LABEL },
        there: r.there,
        wrong: bad.contains(&r.piece),
    };
    survey.rows.iter().map(cut).collect()
}

pub(super) fn name_of(wrong: Wrong) -> &'static str {
    match wrong {
        Wrong::Far => "Stretched far off",
        Wrong::Shared => "Faces on the same spot",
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
    let shared = survey.rows.iter().filter(|r| r.there > 1);
    if survey.places < survey.rows.len() || !survey.sides.is_empty() {
        let (note, does) = if shared.clone().all(|r| survey.sides.contains(&r.place)) {
            ("both sides".to_owned(), "The left of the model and the right of it show the same half of the picture. That is no fault. Press to pick them")
        } else {
            let note = format!("{} in {}", thousands(survey.rows.len()), thousands(survey.places));
            (note, "What is painted on one shows on the others. That is no fault. Press to pick them")
        };
        out.push(row(Icon::Info, Wrong::Shared, note, does));
    }
    match survey.outside.as_slice() {
        [] if survey.over.is_empty() => out.push(fine("All inside the picture", "No face goes past its edge")),
        [] => {}
        outside => out.push(row(Icon::Info, Wrong::Outside, faces(outside), "The picture starts again there. That is no fault. Press to pick them")),
    }
    out
}

fn actions<R>(ui: &Ui, body: impl FnOnce(&mut bar::ActionGroup<'_>) -> R) -> R {
    let indent = size::LABEL_W + space::tab();
    layout::column(ui, |column| {
        let left = if column.width() >= 2.0 * indent { indent } else { 0.0 };
        column.inset(Pad { left, ..Pad::default() }, |inner| {
            inner.put(|_| bar::action_group_spaced(ui, space::FIELD, body))
        })
    })
}

fn note(ui: &Ui, words: &str) {
    words_in(ui, words);
}

/// A row that only says something.
fn fact(ui: &Ui, id: &str, name: &str, does: &str, words: &str) {
    Property { id, tip: Tip::new(name, does), fixed: true, ..Property::default() }.show(ui, |w, _| {
        let field = Area::here(ui, [w, size::field()]);
        field.draw(ui, |field| {
            field.stick(Stick::Left, [w, ui.text_line_height()]).draw(ui, |line| {
                words::coloured(ui, t::TEXT, words::fit(ui, words, line.width()));
            });
        });
    });
}

impl Lay {
    /// Draws the pane at the right.
    pub(in crate::ui::screens::model) fn side(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, bands: &mut Side, desk: &mut Desk) {
        let ui = cx.ui;
        if self.shows.is_none() {
            let [why, then] = self.bare();
            return note(ui, &format!("{why}. {then}."));
        }
        if let Some(off) = &self.off {
            feedback::explain(ui, feedback::Level::Info, &format!("{off}."), ui.content_region_avail()[0]);
        }
        self.refresh();
        self.offered(cx, bands);
        self.place(cx, bands, f);
        if self.ways.look == super::Look::Stretch && !page::weapon(f) {
            self.sharpness(cx, bands);
        } else {
            self.piece(ui, bands);
            if page::weapon(f) {
                self.worn(cx, bands);
                if f.setup.target.other.is_some() {
                    self.two(cx, f, bands);
                } else {
                    self.after(cx, bands);
                }
            } else {
                self.cuts(cx, bands);
            }
        }
        self.check(ui, bands);
        if !page::weapon(f) && self.ways.look != super::Look::Stretch {
            self.pictures(cx, bands, desk);
        }
        if page::weapon(f) || !self.footer {
            self.inspector_cards(cx, bands);
        }
    }

    /// Which of the two models of a weapon this is about, and how the other
    /// lies.
    fn two(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, bands: &mut Side) {
        let ui = cx.ui;
        let Some(two) = cx.app.wrap_two(&f.setup.target) else { return };
        let other = if two.hands { "Held by someone else" } else { "In your hands" };
        if !bands.band(ui, "lay-two", other, "", true) {
            return;
        }
        let shared = match &two.same {
            Ok(true) => "Same picture",
            Ok(false) => "Other pictures",
            Err(why) => why.as_str(),
        };
        let about = match &two.faces {
            Ok(1) => format!("{shared}, 1 face"),
            Ok(n) => format!("{shared}, {} faces", thousands(*n)),
            Err(_) => shared.to_owned(),
        };
        fact(ui, "lay-other", "Its wrap", "What the other model wears and how many faces its usual look has", &about);
        if let Err(why) = &two.faces {
            note(ui, why);
        }
        let words = if two.hands { "Match the held one" } else { "Match the one in your hands" };
        let matches = Button::new("lay-match", words, MATCH).off(two.off.as_deref());
        let mut hit = false;
        super::super::parts::actions(ui, 0.0, [matches], |_| hit = true);
        if hit {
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
        note(ui, &format!("{}.", fits.words()));
        let (mut own, mut small) = (false, false);
        if fits.own.is_some() {
            let off = self.own_off(cx.app);
            own = Button::new("lay-offer-own", "Pack on its own picture", OWN_PACK).key(Bound::Own("Return")).off(off.as_deref()).show(ui);
        }
        let leave = crate::ui::kit::bar::action_group_spaced(ui, space::word(), |row| {
            if let Some(now) = fits.now {
                small = row.show(Button::new("lay-offer-small", &format!("Pack at {}", percent(now)), SMALL));
            }
            row.show(Button::new("lay-offer-leave", "Leave it", "Nothing is moved").key(Bound::Own("Escape")))
        });
        if own {
            self.pack_on_its_own(cx);
        } else if small {
            self.change(cx, WrapOp::PackSmall);
        } else if leave {
            self.offer = None;
        }
    }

    /// Where what is held lies, and what moves it.
    fn place(&mut self, cx: &mut Cx<'_, '_>, bands: &mut Side, f: &Facts) {
        let ui = cx.ui;
        let weapon = page::weapon(f);
        let stretch = self.ways.look == super::Look::Stretch && !weapon;
        let separate_cuts = !weapon && !stretch;
        let separate_paint = weapon && f.setup.target.other.is_none();
        let held = Hold::of(&self.loose, &self.held);
        let what = match (&self.loose, self.picked, held) {
            (Some(_), Some(What::Several(_)), _) => self.shows.as_ref().map(|s| s.several.words()).unwrap_or_default(),
            (Some(_), _, _) => "round its pins".to_owned(),
            (_, _, None) => "every piece".to_owned(),
            _ => String::new(),
        };
        let mut open = self.place_open;
        let mut more = false;
        form::band_with(ui, "lay-place", "Place", &what, &mut open, size::TOOL, || {
            more = Tool::new("lay-more", Icon::Down, "Place menu", "More ways to lay out the wrap, and what moves with it").show(ui);
        });
        self.place_open = open;
        let mut asked = None;
        button::fly_out(ui, "lay-more", more, || {
            asked = self.place_menu(cx, separate_cuts, separate_paint, stretch);
        });
        if !open {
            if let Some(op) = asked {
                self.change(cx, op);
            }
            return;
        }
        let wearers = self.also.as_ref().and_then(|(_, (wearers, _))| wearers.many()).filter(|_| self.paint != Paint::Stays);
        let pack = format!("{PACK}{}", wearers.map_or_else(String::new, |many| format!(". Its pictures are painted anew, and {many} wear them too")));
        let off = self.off.as_deref();
        if let (Some(held), Some(shows)) = (Hold::of(&self.loose, &self.held), self.shows.as_ref()) {
            let still = off.or(held.stays().filter(|_| self.loose.is_some()));
            let one = still.or((!held.spreads()).then_some(ONE_POINT));
            let ends = held.ends();
            let size = shows.laid.size.map(|v| v.max(1) as f32);
            for (i, id, label, does) in [
                (0, "lay-across", "Across", "Where its left edge is, 0 to 1 from the picture's own"),
                (1, "lay-down", "Down", "Where its top is, 0 to 1 from the picture's own"),
            ] {
                let (tip, now) = (Tip::new(label, does), ends[0][i] / size[i]);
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
                let to = self.draft.number(ui, "lay-turn", tip, 0.0, w, |n| n.step(0.5, 1).unit("°").off(one));
                asked = to.map(WrapOp::Turn).or(asked);
            });
            let tip = Tip::new("Size", "Makes it this many times as large about its middle, for more pixels or fewer");
            property(ui, "lay-size-row", tip, "", one, |w| {
                let to = self.draft.number(ui, "lay-size", tip, 1.0, w, |n| n.step(0.005, 3).unit("×").ends([0.01, 100.0]).off(one));
                asked = to.map(|v| WrapOp::Size([v; 2])).or(asked);
            });
            if !stretch {
                actions(ui, |row| {
                    for (id, label, does, op) in [MIRROR, STRAIGHTEN] {
                        if row.show(Button::new(id, label, does).off(off)) {
                            asked = Some(op);
                        }
                    }
                    if row.show(Button::new("lay-pack", "Pack", &pack).key(Bound::Own("P")).off(off)) {
                        asked = Some(WrapOp::Pack);
                    }
                });
            }
        } else if !stretch && actions(ui, |row| row.show(Button::new("lay-pack", "Pack", &pack).key(Bound::Own("P")).off(off))) {
            asked = Some(WrapOp::Pack);
        }
        if let Some(op) = asked {
            self.change(cx, op);
        }
    }

    fn place_menu(&mut self, cx: &mut Cx<'_, '_>, separate_cuts: bool, separate_paint: bool, stretch: bool) -> Option<WrapOp> {
        let ui = cx.ui;
        let mut asked = None;
        {
            let off = self.off.as_deref();
            let no_edge = off.or(self.edges().is_empty().then_some(NO_EDGE));
            let (pin, pins) = if self.picked.is_none() { ("Unpin all", "Every pinned point can be moved again") }
                else if self.all_pinned() { ("Unpin", UNPIN) } else { ("Pin", PIN) };
            let even = if self.plan.is_some() { "Keep it" } else { "Even out" };
            let has_piece = Hold::of(&self.loose, &self.held).is_some();
            let pin_off = off.or((!has_piece && self.shows.as_ref().is_none_or(|s| s.laid.pins.is_empty())).then_some("Nothing is pinned"));
            if stretch {
                for (id, words, does, op) in [MIRROR, STRAIGHTEN] {
                    if menu::MenuRow::from_label(&format!("{words}###{id}")).does(does).off(off.or((!has_piece).then_some("Pick a piece"))).show(ui) {
                        asked = Some(op);
                    }
                }
                if menu::MenuRow::from_label("Pack###lay-pack").does(PACK).key(Bound::Own("P")).off(off).show(ui) {
                    asked = Some(WrapOp::Pack);
                }
            } else if menu::MenuRow::from_label(&format!("{even}###lay-even")).does(EVEN_OUT).key(Bound::Own("E")).off(off).show(ui) {
                asked = Some(WrapOp::Even(self.sharp));
            }
            if !separate_cuts {
                for (id, words, does, key, op) in [CUT, flat(cx.app.model_view.wearing)] {
                    let why = if op == WrapOp::Cut { no_edge } else { off };
                    if menu::MenuRow::from_label(&format!("{words}###{id}")).does(does).key(Bound::Own(key)).off(why.or((!has_piece).then_some("Pick a piece"))).show(ui) {
                        asked = Some(op);
                    }
                }
            }
            for (id, words, does, seen) in PROJECT {
                if menu::MenuRow::from_label(&format!("{words}###{id}")).does(does).off(off.or((!has_piece).then_some("Pick a piece"))).show(ui) {
                    asked = Some(WrapOp::Lay(seen));
                }
            }
            if menu::MenuRow::from_label("Join###lay-join").does(JOIN).key(Bound::Own("Shift+C")).off(no_edge).show(ui) {
                asked = Some(WrapOp::Join);
            }
            if menu::MenuRow::from_label(&format!("{pin}###lay-pin")).does(pins).key(Bound::Own("Shift+P")).off(pin_off).show(ui) {
                asked = Some(WrapOp::Pin);
            }
        }
        if !self.weapon && self.shared_piece().is_some() {
            menu::sub(ui, "lay-worn", "Worn in several places", "Picks what shares this place or gives this piece room of its own", None, || self.worn_actions(cx));
        }
        if !separate_paint {
            menu::sub(ui, "lay-after", "After a move", "What becomes of the paint when a piece moves", None, || self.paint_controls(cx, true));
        }
        asked
    }

    fn cuts(&mut self, cx: &mut Cx<'_, '_>, bands: &mut Side) {
        let ui = cx.ui;
        let picked = Hold::of(&self.loose, &self.held).is_some();
        if !bands.band(ui, "lay-cuts", "Cut and lay flat", "", picked) {
            return;
        }
        let off = self.off.as_deref().or((!picked).then_some("Pick a piece"));
        let seam = off.or(self.edges().is_empty().then_some(NO_EDGE));
        let wearing = &mut cx.app.model_view.wearing;
        let bends = Tip::new("Bends over", "Lay flat cuts between faces that bend further than this");
        property(ui, "lay-bends-row", bends, "", off, |w| {
            if let Some(angle) = self.draft.number(ui, "lay-bends", bends, wearing.bends(), w, |n| n.step(1.0, 0).unit("°").ends(Wearing::BEND_RANGE).off(off)) {
                let _ = wearing.set_bends(angle);
            }
        });
        let gap = Tip::new("Gap", "The requested dots between pieces that Lay flat makes").note("The square limits how wide a gap can fit");
        property(ui, "lay-gap-row", gap, "", off, |w| {
            if let Some(dots) = self.draft.number(ui, "lay-gap", gap, wearing.gap(), w, |n| n.step(1.0, 0).unit(" dots").ends(Wearing::GAP_RANGE).off(off)) {
                let _ = wearing.set_gap(dots);
            }
        });
        let mut asked = None;
        actions(ui, |row| {
            for (id, words, does, key, op) in [CUT, flat(*wearing)] {
                let (off, tone) = if op == WrapOp::Cut { (seam, Tone::Plain) } else { (off, Tone::Primary) };
                if row.show(Button::new(id, words, does).tone(tone).key(Bound::Own(key)).off(off)) {
                    asked = Some(op);
                }
            }
        });
        if let Some(op) = asked {
            self.change(cx, op);
        }
    }

    fn sharpness(&mut self, cx: &mut Cx<'_, '_>, bands: &mut Side) {
        let ui = cx.ui;
        let Some(shows) = &self.shows else { return };
        let survey = shows.survey();
        let picked = self.picked.and_then(|w| shows.piece(w)).and_then(|p| survey.row(p)).map(|(_, row)| row);
        if !bands.band(ui, "lay-sharpness", "Sharpness", "", true) {
            return;
        }
        if let Some(row) = picked {
            fact(ui, "lay-sharp", "Now", "How many pixels it has for its size, beside the others here", &format!("{} the usual", sharp(row)));
        }
        let needs = picked.and_then(|row| density::needs(row.sharp, self.sharp, row.covers, survey.free));
        let off = self.off.clone();
        let off = off.as_deref();
        let tip = Tip::new("Make it", "How sharp Even out makes it, beside the usual for this material. Drag for sharper or coarser");
        property(ui, "lay-make-row", tip, "", off, |w| {
            let to = self.draft.number(ui, "lay-make", tip, self.sharp, w, |n| n.step(0.01, 1).unit("×").ends(MAKE).off(off));
            if let Some(to) = to {
                // The outlines that show are of what was asked for before.
                (self.sharp, self.plan) = (to, None);
            }
        });
        let pending = self.plan.is_some();
        let (one, all) = actions(ui, |row| {
            let one = if pending || picked.is_some() {
                let words = if pending { "Keep it" } else { "Even out this" };
                row.show(Button::new("lay-even", words, EVEN_OUT).tone(Tone::Primary).key(Bound::Own("E")).off(off))
            } else {
                false
            };
            let all = !pending && row.show(Button::new("lay-even-all", "Even out all", EVEN_OUT).key(Bound::Own("Shift+E")).off(off));
            (one, all)
        });
        if let Some(needs) = needs {
            note(ui, &needs);
        }
        if one || all {
            self.change_wrap(cx, WrapOp::Even(self.sharp), all);
        }
    }

    /// What becomes of the paint when something is moved.
    fn after(&mut self, cx: &mut Cx<'_, '_>, bands: &mut Side) {
        if bands.band(cx.ui, "lay-after", "After a move", "", true) {
            self.paint_controls(cx, false);
        }
    }

    fn paint_controls(&mut self, cx: &mut Cx<'_, '_>, in_menu: bool) {
        let ui = cx.ui;
        let mut own = false;
        if self.off.is_none() && self.paint != Paint::Stays {
            match self.others(cx.app) {
                Some(Ok((also, off))) => {
                    if let Some(many) = also.many() {
                        fact(ui, "lay-also", "Also worn by", &also.names(), &many);
                        note(ui, "What is painted for this one shows there too. With Stays, its pictures are left as they are.");
                        own = Button::new("lay-own-picture", "Give it its own picture", OWN_PICTURE).off(off.as_deref()).show(ui);
                    }
                }
                Some(Err(why)) => note(ui, &format!("Who else wears its pictures can't be read: {why}.")),
                None => note(ui, "Finding who else wears its pictures."),
            }
        }
        if own {
            self.own_picture(cx, false);
        }
        let off = self.off.as_deref();
        let stays = self.paint == Paint::Stays;
        let selected = usize::from(stays);
        let mut to = None;
        if in_menu {
            for (n, (words, does)) in PAINT.into_iter().enumerate() {
                if menu::MenuRow::from_label(&format!("{words}###lay-paint-{n}")).does(does).radio(n == selected).off(off).show(ui) {
                    to = Some(n);
                }
            }
        } else {
            let tip = Tip::new("Your paint", "What becomes of what is painted on the faces that are moved");
            property(ui, "lay-paint-row", tip, "", off, |_| to = tabs::switch(ui, "lay-paint", &PAINT, selected));
        }
        if let Some(to) = to {
            self.paint = if to == 0 { Paint::default() } else { Paint::Stays };
        }
        let Paint::Along { room } = self.paint else {
            return note(ui, "The pictures are left as they are: the faces show what is painted where they go.");
        };
        let tip = Tip::new("Room round it", "How many rings of its colours are painted round it, so none of what is beside it shows at its edge");
        property(ui, "lay-room-row", tip, "", off, |w| {
            let to = self.draft.number(ui, "lay-room", tip, room as f32, w, |n| n.step(1.0, 0).unit("dots").ends([0.0, MOST_ROOM as f32]).off(off));
            if let Some(to) = to {
                self.paint = Paint::Along { room: (to.round().max(0.0) as u32).min(MOST_ROOM) };
            }
        });
        note(ui, "What other faces show is never painted over, and what was painted at its old place is left there.");
    }

    fn pictures(&mut self, cx: &mut Cx<'_, '_>, bands: &mut Side, desk: &mut Desk) {
        let ui = cx.ui;
        let Some(made) = self.read.as_ref().and_then(|r| r.made.iter().find(|m| Some(m.material) == self.material)) else { return };
        if made.sheets.is_empty() || !bands.band(ui, "lay-pictures", "Picture", "", true) {
            return;
        }
        let material = made.material;
        let mut to = None;
        for sheet in &made.sheets {
            let Some(now) = tag_ref(cx.app.shown_tags(), sheet.bitmap) else { continue };
            let label = if sheet_word(&sheet.name) == "Colour" { "Picture" } else { sheet_word(&sheet.name) };
            let tip = Tip::new(label, "The picture all with this material wear. Pick or drop another here, or drop one on the model");
            let id = format!("lay-picture-{}", sheet_word(&sheet.name).to_lowercase());
            if let Some(path) = names_tag(cx, desk, &id, tip, &["bitm"], Some(&now), self.off.as_deref()) {
                to = Some((sheet.name.clone(), path));
            }
        }
        match to {
            Some((name, Some(path))) => match find(cx.app.shown_tags(), &path).map(|t| t.id) {
                Some(bitmap) => self.put_on(cx, material, &name, bitmap),
                None => self.refuse(cx.app, format!("{} is not on the level", short(&path))),
            },
            Some((_, None)) => self.refuse(cx.app, "A material needs a picture there. Pick another, or take it out on the material's page".to_owned()),
            None => {}
        }
        if let Some(Ok((also, _))) = self.others(cx.app)
            && let Some(many) = also.many()
        {
            fact(ui, "lay-also-picture", "Also worn by", &also.names(), &many);
        }
    }

    fn piece(&mut self, ui: &Ui, bands: &mut Side) {
        let Some(shows) = &self.shows else { return };
        let survey = shows.survey();
        let Some((n, row)) = self.picked.and_then(|w| shows.piece(w)).and_then(|p| survey.row(p)) else {
            if bands.band(ui, "lay-piece", "This piece", "none picked", true) {
                let several = self.picked.is_some() && shows.several.pieces.len() > 1;
                note(ui, if several { "What is picked is of more pieces than one." } else { "Press the picture or the model. The switch at the top says whether that picks a point, an edge, a face or a whole piece." });
                let made = self.read.as_ref().and_then(|r| r.made.iter().find(|m| m.material == shows.material));
                if let Some(sheet) = made.and_then(|m| sheet_of(&m.sheets, self.sheet.as_deref())) {
                    note(ui, &format!("{}.", repeats(sheet.tile)));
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
        let sides = survey.sides.contains(&row.place);
        if sides {
            fact(ui, "lay-sides", "Sides", "What is painted on it shows on the left of the model and on the right", "share one half");
        } else {
            let worn = plural(row.there, "place", "places");
            fact(ui, "lay-worn-in", "Worn in", "How many pieces of the model lie on this place", &worn);
        }
        if row.round > 1 && !sides {
            fact(ui, "lay-round", "Goes round", "How often it lies on its own place: what is painted there shows as often", &format!("{} times", row.round));
        }
    }

    fn shared_piece(&self) -> Option<(u32, usize)> {
        let shows = self.shows.as_ref()?;
        let piece = shows.piece(self.picked?)?;
        let (_, row) = shows.survey().row(piece)?;
        (row.there > 1).then_some((piece, row.there))
    }

    fn worn(&mut self, cx: &mut Cx<'_, '_>, bands: &mut Side) {
        let Some((_, n)) = self.shared_piece() else { return };
        if bands.band(cx.ui, "lay-worn", &format!("Worn in {n} places"), "", true) {
            self.worn_actions(cx);
        }
    }

    fn worn_actions(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some((piece, n)) = self.shared_piece() else { return };
        let Some(shows) = &self.shows else { return };
        let survey = shows.survey();
        let words = if n == 2 { "Pick both".to_owned() } else { format!("Pick all {n}") };
        let all = self.picked == Some(What::Place(piece));
        let pick = Button::new("lay-pick-place", &words, "Picks every piece that wears this place").off(all.then_some("They are picked"));
        let Some(held) = self.held.as_ref().filter(|_| !all) else {
            if pick.show(ui) {
                self.picked = Some(What::Place(piece));
            }
            return;
        };
        let room = *self.own.get_or_init(|| shows.laid.own_place(held).is_some());
        let off = self.off.as_deref().or((!room).then_some("There is no room for it on the picture. Make it or others smaller first"));
        let does = "Moves this one to where nothing lies, so it can be painted alone";
        let (both, own) = bar::action_group_spaced(ui, space::FIELD, |row| {
            let both = row.show(pick);
            let own = row.show(Button::new("lay-own", "Give this its own", does).tone(Tone::Primary).off(off));
            (both, own)
        });
        let [w, h] = held.size();
        let needs = w * h / shows.laid.size.iter().map(|v| *v as f32).product::<f32>().max(1.0);
        note(ui, &format!("Its own place lets you paint this piece alone. It needs {}% of the picture, and {}% is free.", tidy(needs * 100.0), tidy(survey.free * 100.0)));
        if both {
            self.picked = Some(What::Place(piece));
        } else if own {
            self.change(cx, WrapOp::Own);
        }
    }

    fn check(&mut self, ui: &Ui, bands: &mut Side) {
        let Some(shows) = &self.shows else { return };
        let rows = check(shows.survey());
        let note = rows.len().to_string();
        if !bands.band(ui, "lay-check", "Check", &note, true) {
            return;
        }
        for (n, said) in rows.into_iter().enumerate() {
            let about = said.about.map(What::Wrong);
            let on = about.is_some() && self.picked == about;
            let hit = Row::new(&format!("lay-check-{n}"), &said.words).icon(said.icon).list().pitch(size::MESSAGE_ROW).note(&said.note).does(said.does).selected(on, true).show(ui);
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

    fn inspector_cards(&mut self, cx: &mut Cx<'_, '_>, bands: &mut Side) {
        let ui = cx.ui;
        let Some(shows) = &self.shows else { return };
        let count = shows.cards().len();
        if bands.band(ui, "lay-pieces", "Pieces", &thousands(count), true) {
            layout::column(ui, |column| {
                column.inset(INSPECTOR_GRID_PAD, |cards| {
                    let more = cards.put(|width| self.cards(cx, width, false));
                    // The clipped grid's final row already reserves one grid gap.
                    cards.gap(space::EDGE - space::WRAP_GRID);
                    cards.put(|width| {
                        let (words, tip) = self.more_words();
                        let show = Button::new("lay-all", words, tip).tone(Tone::Link);
                        let gap = space::word();
                        let show_width = show.natural(ui);
                        let only = "Only what is wrong";
                        let check_width = (size::CHECK + space::tab() + ui.calc_text_size(only)[0]).ceil();
                        let sizes = [
                            [check_width.max(width - gap - show_width), size::button()],
                            [show_width, size::button()],
                        ];
                        layout::flow(ui, width, [gap; 2], &sizes[..1 + usize::from(more)], |n, _| {
                            if n == 0 {
                                self.wrong_filter(ui);
                            } else if show.show(ui) {
                                self.all ^= true;
                            }
                        });
                    });
                });
            });
        }
    }

    pub(super) fn pieces_pane(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        pane::window::fixed(ui, "lay-pieces-pane", area.size(), || {
            pane::ground(ui, area.size(), false);
            let mut pane = Dock::new(ui, Area::here(ui, area.size()));
            pane.top(size::PANE_TITLE, |title| self.pieces_title(ui, title.width()));
            if let Some(shows) = &self.shows {
                let count = plural(shows.cards().len(), "piece", "pieces");
                pane.top(size::PANE_TOOLS, |bar| self.pieces_filters(ui, bar.width(), &count));
                pane.rest().scroll(ui, "lay-piece-cards", |column| {
                    column.inset(Pad::all(space::edge()), |cards| {
                        cards.put(|width| self.cards(cx, width, true));
                    });
                });
            }
        });
    }

    fn pieces_title(&mut self, ui: &Ui, width: f32) {
        let title = pane::Title {
            id: "lay-pieces", words: "Pieces of the wrap", focused: false,
            pin: pane::Pin::None, menu: true, closes: false, moves: false, fills: false,
            key: Bound::None,
        };
        let menu = title.show(ui, width) == Some(pane::PaneHit::Menu);
        button::fly_out(ui, "lay-pieces-pane", menu, || {
            let (words, tip) = self.more_words();
            if menu::MenuRow::from_label(&format!("{words}###lay-all")).does(tip).show(ui) {
                self.all ^= true;
            }
        });
    }

    fn pieces_filters(&mut self, ui: &Ui, width: f32, count: &str) {
        let sharpness = "1.0× is the usual sharpness";
        bar::pane_bar(ui, "lay-piece-filters", width, ui.calc_text_size(sharpness)[0].ceil(), |end, _| match end {
            bar::End::Left => {
                bar::word(ui, count);
                bar::gap(ui);
                bar::word(ui, "Sorted by");
                let order = self.card_order as usize;
                let tip = Tip::new("Sorted by", "The order of the pieces in this pane");
                if let Some(n) = Combo::new("lay-sort", tip, ORDER[order], SORT_WIDTH).bar().choose(ui, &ORDER, order) {
                    self.card_order = if n == 0 { CardOrder::Size } else { CardOrder::Sharpness };
                }
                bar::next(ui);
                bar::gap(ui);
                self.wrong_filter(ui);
            }
            bar::End::Right => bar::said(ui, sharpness),
        });
    }

    fn wrong_filter(&mut self, ui: &Ui) {
        let bad = self.shows.as_ref().is_some_and(|s| s.cards().iter().any(|c| c.wrong));
        let none = (!bad && !self.wrong_only).then_some("Nothing is wrong with any of them");
        let tip = Tip::new("Only what is wrong", "Leaves out the pieces nothing is wrong with. N goes through those that are");
        button::check(ui, "lay-wrong-only", &tip, &mut self.wrong_only, false, none);
    }

    fn more_words(&self) -> (&'static str, &'static str) {
        let words = if self.all { "Show fewer" } else { "Show all" };
        (words, "Shows every piece, or the first rows alone")
    }

    fn cards(&mut self, cx: &mut Cx<'_, '_>, width: f32, footer: bool) -> bool {
        let ui = cx.ui;
        let picture = self.texture(cx);
        let Some(shows) = &self.shows else { return false };
        if width < PIECE[0] {
            return false;
        }
        let (cols, gap) = if footer { (10, space::edge()) } else { (5, space::WRAP_GRID) };
        // The number of cards in each clipped row is also the unit for reveal.
        let across = layout::tile_columns(width, PIECE[0], gap, cols);
        let limit = across * if footer { 1 } else { COMPACT_ROWS };
        let mut shown: Vec<_> = shows.cards().iter().enumerate().filter(|(_, c)| c.wrong || !self.wrong_only).collect();
        if footer && matches!(self.card_order, CardOrder::Sharpness) {
            shown.sort_by(|(_, a), (_, b)| b.sharpness.total_cmp(&a.sharpness));
        }
        let on = |c: &Cut| match self.picked {
            Some(What::Place(p)) => shows.survey().there(p).contains(&c.piece),
            Some(What::Several(_)) => shows.several.pieces.contains(&c.piece),
            Some(what) => shows.piece(what) == Some(c.piece),
            None => false,
        };
        let reveal = if std::mem::take(&mut self.to_card) {
            shown.iter().position(|(_, c)| on(c))
        } else {
            None
        };
        self.all |= reveal.is_some_and(|i| i >= limit);
        let more = shown.len() > limit;
        let count = if self.all { shown.len() } else { shown.len().min(limit) };
        let rows = count.div_ceil(across);
        let card_layout = if self.weapon {
            PieceLayout::Weapon
        } else {
            PieceLayout::Vehicle { coverage: "", faces: "", sharpness: "" }
        };
        let height = card_layout.size(width)[1];
        let pitch = if footer && rows == 1 { height } else { height + gap };
        let mut taken = None;
        let cells = vec![Len::REST; across];
        // Keep the grid's inset as ImGui advances to the next clipped row.
        let grid = ui.begin_group();
        let mut clip = ListClipper::new(rows).items_height(pitch).begin(ui);
        if let Some(i) = reveal {
            clip.include_item_by_index(i / across);
        }
        while clip.step() {
            for row in clip.display_range() {
                let start = row * across;
                layout::across(ui, [width, pitch], &cells, gap, |col, cell| {
                    let Some((n, card)) = shown[..count].get(start + col) else { return };
                    cell.stick(Stick::Top, [cell.width(), height]).draw(ui, |card_area| {
                        let name = format!("Piece {}", n + 1);
                        let faces = plural(card.face_count, "face", "faces");
                        let shares = (card.there > 1).then(|| format!(" {} pieces wear its place.", card.there)).unwrap_or_default();
                        let does = format!("{faces}, {}% of the picture, {} the usual sharpness.{shares} A press picks it, with Shift beside what is picked", tidy(100.0 * card.covers), card.words);
                        let id = format!("lay-piece-{}", card.piece);
                        let coverage = percent(card.covers);
                        let (words, layout) = match card_layout {
                            PieceLayout::Vehicle { .. } => (name.as_str(), PieceLayout::Vehicle { coverage: &coverage, faces: &faces, sharpness: &card.words }),
                            PieceLayout::Weapon => (card.words.as_str(), PieceLayout::Weapon),
                        };
                        let card_view = PieceCard { id: &id, tip: Tip::new(&name, &does), picture, size: shows.laid.size, faces: &card.faces, ends: card.ends, words, ink: card.ink, times: card.there, on: on(card) };
                        let hit = card_view.show_in(ui, card_area.width(), layout);
                        if hit.hovered {
                            self.next = Some(if card.there > 1 { What::Place(card.piece) } else { What::Piece(card.piece) });
                        }
                        if hit.clicked {
                            taken = Some(What::Piece(card.piece));
                        }
                        if reveal == Some(start + col) {
                            ui.set_scroll_here_y(0.4);
                        }
                    });
                });
            }
        }
        drop(clip);
        drop(grid);
        if taken.is_some() {
            let adds = ui.io().key_shift();
            self.pick(taken, adds);
            self.near |= !adds;
        }
        more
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
        let sides = Survey { sides: [0].into(), ..shared.clone() };
        assert_eq!(check(&sides)[1].note, "both sides");
        let far = Survey { far: vec![1, 2], nowhere: vec![3], over: vec![(1, 2.2)], outside: Vec::new(), ..shared };
        let rows = check(&far);
        assert_eq!(rows.iter().map(|r| r.about).collect::<Vec<_>>(), [Wrong::Far, Wrong::Nowhere, Wrong::Over, Wrong::Shared].map(Some));
        assert_eq!((rows[2].words.as_str(), rows[2].note.as_str()), ("Over the edge by 2 dots", "Piece 2"));
    }
}
