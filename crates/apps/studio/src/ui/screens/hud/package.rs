//! The values of a piece of a package's HUD, which are its file's
//! (`app::package_hud`), and what the HUD is drawn at: one of the layouts it
//! can be placed by, at a moment its package names.

use dear_imgui_rs::{Key, Ui};
use hud_edit::Mode;
use hud_kit::layout::Profile;
use hud_kit::model::{Art, Element};
use serde_json::{Value as Json, json};

use super::values::{CORNERS, LINES_UP, Look, SHAPES, Values, pair};
use super::{Desk, Facts};
use crate::app::package_hud::{LAYOUTS, PLACES, PackageHudAction, art_words, field, held_to};
use crate::app::menus::kit::{Ask, Tab};
use crate::app::package_hud::parts::drift_words;
use crate::app::pieces::Piece;
use crate::app::{Action, App};
use crate::ui::kit::button::Button;
use crate::ui::kit::field::{Change, Combo, TextField};
use crate::ui::kit::form::{Property, RowHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tabs;
use crate::ui::kit::tips::Tip;
use crate::ui::screens::parts::{button, fact, words_in};
use crate::ui::shell::Cx;

const LAYOUT_TABS: [(&str, &str); 3] = [
    ("Halo 1", "Placed round the first game's HUD"),
    ("Halo 2", "Placed round the second game's HUD, as its file has it"),
    ("Halo 3", "Placed round the third game's HUD"),
];
const FONTS: [(&str, &str); 2] = [("hud", "The HUD's"), ("lcd", "The weapon counters'")];
const JUSTIFY: [&str; 3] = ["start", "centre", "end"];
const NO_CORNER: &str = "It sits beside the grenades, not at a corner";
const ONE_SHAPE: &str = "It is drawn in this shape always";

/// The piece whose values are shown.
struct Of<'a> {
    name: &'a str,
    piece: &'a str,
    e: Element,
    why: Option<String>,
    off: Option<&'a str>,
}

/// A field as it is and as it was when the HUD was opened.
struct Stands {
    first: Option<Json>,
    change: Change,
    was: String,
    value: String,
}

/// A value of the file in words.
fn said(v: &Json) -> String {
    match v {
        Json::Null => "none".into(),
        Json::String(s) => s.clone(),
        Json::Array(all) => all.iter().map(said).collect::<Vec<_>>().join(", "),
        v => v.to_string(),
    }
}

impl Of<'_> {
    fn stands(&self, app: &App, name: &str) -> Stands {
        let now = field(&self.e, self.why.as_deref(), name);
        let first = app.package_was(self.name, self.piece, name);
        let changed = first.as_ref().is_some_and(|f| *f != now);
        Stands {
            change: if changed { Change::Everywhere } else { Change::None },
            was: first.as_ref().filter(|_| changed).map(said).unwrap_or_default(),
            value: said(&now),
            first,
        }
    }

    fn send(&self, cx: &mut Cx<'_, '_>, fields: Vec<(String, Json)>, run: Option<u64>) {
        cx.actions.push(set(self.name, self.piece, fields, run));
    }

    /// A press on a row's mark puts its field back.
    fn back(&self, cx: &mut Cx<'_, '_>, name: &str, stands: &Stands, hit: &RowHit) {
        if hit.reset
            && let Some(first) = &stands.first
        {
            self.send(cx, vec![(name.to_owned(), first.clone())], None);
        }
    }
}

fn set(name: &str, piece: &str, fields: Vec<(String, Json)>, run: Option<u64>) -> Action {
    Action::PackageHud(name.to_owned(), PackageHudAction::Set { piece: piece.to_owned(), fields, run })
}

fn hold(cx: &mut Cx<'_, '_>, name: &str, e: &Element, to: usize) {
    if let Some(fields) = held_to(e, to) {
        cx.actions.push(set(name, e.id, fields, None));
    }
}

impl Values {
    pub(super) fn package(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, piece: &Piece, name: &str) {
        let Some(e) = cx.app.package_huds.piece(name, &piece.id).cloned() else { return };
        let why = cx.app.package_huds.read(name).and_then(|r| r.why(&piece.id)).map(str::to_owned);
        let of = Of { name, piece: &piece.id, e, why, off: f.off() };
        let ui = cx.ui;
        self.package_part(cx, &of);
        if self.band(ui, "Place", false) {
            if of.e.kind.is_channel() {
                words_in(ui, "The game places it where it places its own");
            } else {
                self.package_place(cx, desk, &of);
                self.box_of(cx, f, desk, piece, 2);
                super::over::inline(cx, f, desk, false);
                self.margins(cx, f, desk, piece);
            }
        }
        if let Some(art) = of.e.kind.art()
            && self.band(ui, "Looks", false)
        {
            self.package_art(cx, &of, &art);
        }
        if of.e.kind.longest().is_some() && self.band(ui, "Text", false) {
            self.package_text(cx, desk, &of);
        }
        // Only a copy of a piece of the game's can be unlike it.
        if (of.why.is_some() || matches!(of.e.kind.art(), Some(Art::Widget { .. }))) && self.band(ui, "Unlike the game's", false) {
            let tip = Tip::new("Reason", "Why it is not placed as the piece of the game it copies");
            self.package_line(cx, &of, "why", tip, "Say why", false);
        }
    }

    /// The part of the kit the piece is of, and what of it has moved.
    fn package_part(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>) {
        let ui = cx.ui;
        let Some(on) = cx.app.package_huds.use_of(of.piece).cloned() else { return };
        if !self.band(ui, "Part", false) {
            return;
        }
        let words = cx.app.package_huds.part(&on.part).map_or_else(|| on.part.clone(), |p| p.words.clone());
        fact(ui, "package-part", "Is", "What the kit calls it", &words);
        fact(ui, "package-part-id", "Name here", "What the names of its pieces start with in the HUD's file", &on.id);
        for d in &on.drift {
            words_in(ui, &format!("{} is {} from its place in the part", d.piece, drift_words(d)));
        }
        if !on.drift.is_empty() {
            let does = "Moves every piece of it back to where the part has it";
            if button(ui, Button::new("package-part-back", "Put its pieces back", does).off(of.off)) {
                cx.actions.push(Action::PackageHud(of.name.to_owned(), PackageHudAction::Straighten(of.piece.to_owned())));
            }
        }
        if on.pieces.len() > 1 {
            words_in(ui, "Its pieces move as one. The offsets under Place move this one alone");
            let all = cx.app.package_huds.all();
            let whole = on.pieces.iter().all(|p| all.iter().any(|id| id == p)).then_some("All of it is picked");
            let does = "Picks every piece of it, to copy or delete it as one";
            if button(ui, Button::new("package-part-all", "Pick the whole part", does).off(whole)) {
                let all = on.pieces.iter().map(|p| (*p).to_owned()).collect();
                cx.actions.push(Action::PackageHud(of.name.to_owned(), PackageHudAction::PickAll { on: of.piece.to_owned(), all }));
            }
        }
        let does = "Brings the Kit forward with it picked: what it is, and the HUDs that have it";
        if button(ui, Button::new("package-part-show", "Show it in the Kit", does)) {
            cx.app.menus.kit = Some(Ask { tab: Tab::Parts, name: Some(on.part) });
        }
    }

    fn package_place(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, of: &Of<'_>) {
        let ui = cx.ui;
        let stands = of.stands(cx.app, "at.anchor");
        let on = of.e.at.anchor as usize;
        let off = of.off.or(held_to(&of.e, on).is_none().then_some(NO_CORNER));
        let tip = Tip::new("Held to", "The corner its place is counted from. Changing it leaves the piece where it is");
        let mut to = None;
        let row = Property { id: "package-anchor", tip, change: stands.change, was: &stands.was, value: CORNERS[on], off, ..Property::default() };
        let hit = row.show(ui, |w, _| {
            to = Combo::new("package-anchor", tip, CORNERS[on], w).change(stands.change).off(off).choose(ui, &CORNERS, on);
        });
        if hit.reset {
            let first = stands.first.as_ref().and_then(Json::as_str);
            to = first.and_then(|first| (0..CORNERS.len()).find(|n| held_to(&of.e, *n).is_some_and(|f| f[0].1 == first)));
        }
        if let Some(to) = to {
            hold(cx, of.name, &of.e, to);
        }
        let mode = cx.app.package_mode(of.name);
        super::values::offset_head(ui);
        for ((shape, at), (_, words)) in Mode::ALL.into_iter().zip(PLACES).zip(SHAPES) {
            let stands = of.stands(cx.app, at);
            let does = "How far it is from where it is held, right and down";
            let tip = Tip::new(words, does);
            let row = Property { id: at, tip, change: stands.change, was: &stands.was, value: &stands.value, selected: shape == mode, off: of.off, ..Property::default() };
            let mut sent = None;
            let hit = match of.e.at.offset(shape) {
                Some((x, y)) => {
                    let mut v = [f32::from(x), f32::from(y)];
                    row.show(ui, |w, _| {
                        if pair(ui, at, w, &mut v, Look { does, step: (0.25, 0), unit: "px", change: stands.change, off: of.off }) {
                            sent = Some((json!(v.map(|v| v.round() as i64)), desk.run.typed()));
                        }
                    })
                }
                None => row.show(ui, |w, _| {
                    let does = "Gives it a place in this shape of the screen, the same as in Full";
                    if Button::new(at, "Draw it here", does).width(w).off(of.off).show(ui) {
                        sent = Some((field(&of.e, None, PLACES[0]), None));
                    }
                }),
            };
            if let Some((to, run)) = sent {
                of.send(cx, vec![(at.to_owned(), to)], run);
            }
            of.back(cx, at, &stands, &hit);
        }
        if of.e.kind.art().is_some() {
            self.package_hung(cx, desk, of);
        }
    }

    /// The point of the picture that is put at its place.
    fn package_hung(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, of: &Of<'_>) {
        const AT: &str = "at.registration";
        let ui = cx.ui;
        let stands = of.stands(cx.app, AT);
        let mut v = of.e.at.registration.map(|v| v * 100.0);
        let tip = Tip::new("By its", "The point of the picture put there: 0 is its left or top, 100 its right or bottom");
        let mut moved = false;
        let row = Property { id: AT, tip, change: stands.change, was: &stands.was, value: &stands.value, off: of.off, ..Property::default() };
        let hit = row.show(ui, |w, _| {
            let does = "How far into the picture the point is";
            moved = pair(ui, AT, w, &mut v, Look { does, step: (0.5, 1), unit: "%", change: stands.change, off: of.off });
        });
        if moved {
            let to = v.map(|v| (f64::from(v) * 10.0).round() / 1000.0);
            of.send(cx, vec![(AT.to_owned(), json!(to))], desk.run.typed());
        }
        of.back(cx, AT, &stands, &hit);
    }

    /// What its picture is a copy of.
    fn package_art(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, art: &Art) {
        const AT: &str = "art.name";
        let ui = cx.ui;
        let Art::Widget { hud, name } = art else {
            return words_in(ui, &format!("{}. Its kind of picture is set in its file", art_words(art)));
        };
        if self.arts.as_ref().is_none_or(|(at, _)| at != hud) {
            self.arts = Some((hud.clone(), crate::app::hud_kit::widgets_of(hud)));
        }
        let names: Vec<&str> = self.arts.iter().flat_map(|(_, names)| names).map(String::as_str).collect();
        let on = names.iter().position(|n| n == name);
        let stands = of.stands(cx.app, AT);
        let off = of.off.or(on.is_none().then_some("The checks have no copy of that HUD to choose from"));
        let words = art_words(art);
        let tip = Tip::new("Picture", "The piece of the game whose picture and material it draws").note(&words);
        let mut to = None;
        let row = Property { id: AT, tip, change: stands.change, was: &stands.was, value: name, off, ..Property::default() };
        let hit = row.show(ui, |w, _| {
            to = Combo::new(AT, tip, name, w).change(stands.change).off(off).choose(ui, &names, on.unwrap_or(0));
        });
        if let Some(to) = to.and_then(|n| names.get(n)) {
            of.send(cx, vec![(AT.to_owned(), json!(to))], None);
        }
        of.back(cx, AT, &stands, &hit);
    }

    fn package_text(&mut self, cx: &mut Cx<'_, '_>, desk: &Desk, of: &Of<'_>) {
        let tip = Tip::new("Longest", "The widest words it is given. The checks keep room for them");
        self.package_line(cx, of, "longest", tip, "The widest words", desk.type_it);
        if !matches!(of.e.kind, hud_kit::model::Kind::Text { .. }) {
            return;
        }
        let tip = Tip::new("Font", "The font it is written in");
        choice(cx, of, "font", tip, &FONTS);
        let ways: Vec<(&str, &str)> = JUSTIFY.into_iter().zip(LINES_UP).collect();
        let tip = Tip::new("Lines up", "Which part of the text is put at its place");
        choice(cx, of, "justify", tip, &ways);
    }

    /// A field that is a line of words. They are the file's once the field
    /// is left. Escape puts them back.
    fn package_line(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, name: &str, tip: Tip<'_>, hint: &str, type_it: bool) {
        let ui = cx.ui;
        let stands = of.stands(cx.app, name);
        let now = field(&of.e, of.why.as_deref(), name).as_str().unwrap_or_default().to_owned();
        let id = format!("package-{}-{name}", of.piece);
        let mut text = self.line.as_ref().filter(|(at, _)| *at == id).map_or_else(|| now.clone(), |(_, text)| text.clone());
        let mut done = None;
        let row = Property { id: name, tip, change: stands.change, was: &stands.was, value: &stands.value, selected: type_it, off: of.off, ..Property::default() };
        let hit = row.show(ui, |w, _| {
            if type_it {
                ui.set_keyboard_focus_here();
            }
            TextField::new(&id, tip, hint, w).change(stands.change).off(of.off).show(ui, &mut text);
            if ui.is_item_active() {
                self.line = Some((id.clone(), text.clone()));
            } else if ui.is_item_deactivated() {
                self.line = None;
                done = (!ui.is_key_pressed(Key::Escape) && text != now).then(|| text.clone());
            }
        });
        if let Some(text) = done {
            // No words at all is no field: the file refuses an empty reason.
            let to = if text.trim().is_empty() && name == "why" { Json::Null } else { json!(text) };
            of.send(cx, vec![(name.to_owned(), to)], None);
        }
        of.back(cx, name, &stands, &hit);
    }
}

/// A field that is one of a few words: as the file has them, and as they
/// are shown.
fn choice(cx: &mut Cx<'_, '_>, of: &Of<'_>, name: &str, tip: Tip<'_>, all: &[(&str, &str)]) {
    let ui: &Ui = cx.ui;
    let stands = of.stands(cx.app, name);
    let on = all.iter().position(|(word, _)| *word == stands.value).unwrap_or(0);
    let shown: Vec<&str> = all.iter().map(|(_, words)| *words).collect();
    let mut to = None;
    let row = Property { id: name, tip, change: stands.change, was: &stands.was, value: shown[on], off: of.off, ..Property::default() };
    let hit = row.show(ui, |w, _| {
        to = Combo::new(name, tip, shown[on], w).change(stands.change).off(of.off).choose(ui, &shown, on);
    });
    if let Some((word, _)) = to.and_then(|n| all.get(n)) {
        of.send(cx, vec![(name.to_owned(), json!(word))], None);
    }
    of.back(cx, name, &stands, &hit);
}

/// The rows of a piece's menu that only a package's has: the corner it is
/// held to, and whether it is drawn in the shape shown.
pub(super) fn holds(cx: &mut Cx<'_, '_>, name: &str, p: &Piece, off: Option<&str>) {
    let ui = cx.ui;
    let Some(e) = cx.app.package_huds.piece(name, &p.id).cloned() else { return };
    let on = e.at.anchor as usize;
    let no = if e.kind.is_channel() { p.stays } else { held_to(&e, on).is_none().then_some(NO_CORNER) };
    menu::sub(ui, "hud-menu-hold", "Hold it to", "Counts its place from another corner, and leaves it where it is", off.or(no), || {
        for (n, corner) in CORNERS.iter().enumerate() {
            if MenuRow::new(&format!("hud-hold-{n}"), corner).does("Leaves it where it is").radio(on == n).show(ui) {
                hold(cx, name, &e, n);
            }
        }
    });
    let mode = cx.app.package_mode(name);
    let drawn = e.at.offset(mode).is_some();
    let no = if e.kind.is_channel() { p.stays } else { (mode == Mode::Full).then_some(ONE_SHAPE) };
    if MenuRow::new("hud-menu-shape", "Draw it in this shape").does("Gives it a place in this shape of the screen, or takes it away").check(drawn).off(off.or(no)).show(ui) {
        let to = if drawn { Json::Null } else { field(&e, None, PLACES[0]) };
        cx.actions.push(set(name, e.id, vec![(PLACES[mode as usize].to_owned(), to)], None));
    }
}

/// The row that puts a piece back as it was when its HUD was opened.
pub(super) fn back(cx: &mut Cx<'_, '_>, name: &str, p: &Piece, off: Option<&str>) {
    let new = cx.app.package_was(name, &p.id, PLACES[0]).is_none();
    let off = off.or(new.then_some("It is new. Delete takes it away")).or((!p.changed).then_some("It is as it was"));
    if MenuRow::new("hud-menu-back", "Put it back").does("Makes the piece as it was before any edit").icon(Icon::Undo).off(off).show(cx.ui) {
        cx.actions.push(Action::PackageHud(name.to_owned(), PackageHudAction::PutBack(p.id.clone())));
    }
}

/// The layout and the moment it is drawn at.
pub(super) fn state(cx: &mut Cx<'_, '_>, name: &str) {
    let ui = cx.ui;
    let on = cx.app.package_huds.layout;
    let tip = Tip::new("Layout", "The game whose HUD it is placed round");
    let mut to = None;
    Property { id: "package-layout", tip, fixed: true, ..Property::default() }.show(ui, |_, _| {
        to = tabs::switch(ui, "package-layout", &LAYOUT_TABS, on);
    });
    if let Some(n) = to {
        cx.actions.push(Action::PackageHud(name.to_owned(), PackageHudAction::Layout(n)));
    }
    let Some(read) = cx.app.package_huds.read(name) else { return };
    let states: Vec<&str> = read.states.iter().map(String::as_str).collect();
    let now = cx.app.package_huds.state.as_str();
    let at = states.iter().position(|s| *s == now).unwrap_or(0);
    let none = (states.len() < 2).then_some("Its package names no other");
    let tip = Tip::new("Moment", "What is going on in the game it is drawn for");
    let mut to = None;
    Property { id: "package-state", tip, fixed: true, off: none, ..Property::default() }.show(ui, |w, _| {
        to = Combo::new("package-state", tip, now, w).off(none).choose(ui, &states, at);
    });
    if let Some(state) = to.and_then(|n| states.get(n)) {
        cx.actions.push(Action::PackageHud(name.to_owned(), PackageHudAction::State((*state).to_owned())));
    }
    if on != 1 && Profile::named(LAYOUTS[on]).is_some() {
        words_in(ui, "A move is written as Halo 2's. This layout shifts the whole of it");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_reads_as_it_is_typed() {
        assert_eq!(said(&json!([12, -40])), "12, -40");
        assert_eq!(said(&json!("top-left")), "top-left");
        assert_eq!(said(&Json::Null), "none");
    }

    #[test]
    fn every_layout_has_its_words() {
        assert_eq!(LAYOUT_TABS.len(), LAYOUTS.len());
        assert!(LAYOUTS.iter().all(|l| Profile::named(l).is_some()));
    }
}
