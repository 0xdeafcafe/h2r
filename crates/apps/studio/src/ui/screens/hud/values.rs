//! What the piece picked is: where it is, what it draws, what it reads and
//! when it shows. A HUD's are fields of its tag, a menu's too, and those of
//! a screen of ours are its file's.

use std::collections::BTreeMap;
use std::sync::Arc;

use dear_imgui_rs::{InputTextMultilineFlags, Key, StyleVar, Ui};
use hud_edit::layout::offset_keys;
use hud_kit::model::HudRef;
use hud_edit::{Mode, Value, Widget, WidgetKey, WidgetKind};
use map::{FourCC, TagId};
use serde_json::json;

use super::picture::bitmap_of;
use super::{Desk, Facts, block_of, over};
use crate::app::art_reads::is_reading;
use crate::app::map_pack::Picture;
use crate::app::menus::kit::{Ask as KitAsk, Tab};
use crate::app::menus::measure;
use crate::app::menus::parts::OnScreen;
use crate::app::pieces::{Front, Piece, Sort, key_of};
use crate::app::string_ids::{Ask, Field};
use crate::app::ui_screens::edit::EditAction;
use crate::app::{Action, App, TagAction, TagDoc, tag_api};
use crate::fields::string_id::find;
use crate::ui::kit::bar;
use crate::ui::kit::layout::{self, Len, Pad};
use crate::ui::kit::button::Button;
use crate::ui::kit::flags::{Flag, flags};
use crate::ui::kit::feedback;
use crate::ui::kit::field::{Change, Combo, Number, TagField, TagHit, area_flags, note};
use crate::ui::kit::form::{Property, RowHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::string_id::{StringField, StringHit};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::screens::menus;
use crate::ui::screens::model::parts::Draft;
use crate::ui::screens::parts::{button, fact, leaf, open_tag, opens, words_in};
use crate::ui::screens::pick::Pick;
use crate::ui::shell::Cx;

/// The corners of the screen a piece is held to, by their number.
pub(super) const CORNERS: [&str; 5] = ["Top right corner", "Top left corner", "Bottom left corner", "Bottom right corner", "Middle"];
pub(super) const LINES_UP: [&str; 3] = ["Starts there", "Is centred there", "Ends there"];
const FONTS: [&str; 3] = ["None", "Font 6", "Font 8"];
/// The shapes as the tag names their fields, and as a row does.
pub(super) const SHAPES: [(&str, &str); 3] = [("full", "Full"), ("half", "Half"), ("quarter", "Quarter")];

/// The values the game is known to hand a piece.
const READS: [(u8, &str); 9] = [
    (0, "Always 0"),
    (1, "Always 1"),
    (16, "Shield"),
    (17, "Health"),
    (20, "Frag grenades"),
    (21, "Plasma grenades"),
    (0x31, "Heat"),
    (0x36, "Rounds in the weapon"),
    (0x38, "Battery"),
];

/// The conditions whose meaning is known, all of them in the first word.
const KNOWN: [(u32, &str, &str); 3] = [
    (0x04, "Frag grenades", "While frag grenades are the ones in the hand"),
    (0x08, "Plasma grenades", "While plasma grenades are the ones in the hand"),
    (0x40, "Not through a sight", "While nothing is looked at through a sight"),
];

const SHOW: [&str; 4] = ["show_a", "show_b", "show_c", "show_d"];
const HIDE: [&str; 4] = ["hide_a", "hide_b", "hide_c", "hide_d"];

fn condition_count(widget: &Widget, keys: [&str; 4]) -> usize {
    keys.into_iter().filter_map(|field| match widget.get(field) {
        Some(Value::Int(bits)) => Some((bits as u16).count_ones() as usize),
        _ => None,
    }).sum()
}

const MIRRORS: [Flag<'static>; 2] = [
    Flag { bit: 0, name: "Left to right", does: "Draws the picture the other way round" },
    Flag { bit: 1, name: "Top to bottom", does: "Draws the picture upside down" },
];
const WRITES: [Flag<'static>; 4] = [
    Flag { bit: 0, name: "The number", does: "Writes the first value it reads, not its words" },
    Flag { bit: 1, name: "Two digits", does: "Puts noughts before it until it has two" },
    Flag { bit: 2, name: "Three digits", does: "Puts noughts before it until it has three" },
    Flag { bit: 3, name: "The player's name", does: "Writes who is playing" },
];

pub(super) fn read_name(n: u8) -> Option<&'static str> {
    READS.iter().find(|(at, _)| *at == n).map(|(_, name)| *name)
}

/// The sixteen conditions of word `word`, 0 to 3. Those nobody knows the
/// meaning of have no name.
pub(super) fn conditions(word: usize) -> Vec<Flag<'static>> {
    let named = |bit: u32| KNOWN.iter().find(|(mask, _, _)| word == 0 && *mask == 1 << bit);
    (0..16).map(|bit| named(bit).map_or(Flag { bit, name: "", does: "What this one means is not known" }, |(_, name, does)| Flag { bit, name, does })).collect()
}

/// The piece as a place in its tag.
struct Of<'a> {
    tag: TagId,
    base: String,
    off: Option<&'a str>,
    /// It is of the map the HUD page has open for itself, not of the level.
    own: bool,
}

/// The document `of` is read from.
fn doc<'a>(app: &'a App, of: &Of<'_>) -> &'a TagDoc {
    if of.own { &app.hud.fields } else { app.shown_tags() }
}

/// Sends a write to the document `of` is in, as one step.
fn send(cx: &mut Cx<'_, '_>, of: &Of<'_>, action: Action) {
    match action {
        #[cfg(feature = "native")]
        Action::Tag(TagAction::Write(write)) if of.own => cx.actions.push(Action::HudWrite(write)),
        action => cx.actions.extend([action, Action::Tag(TagAction::Seal)]),
    }
}

impl Of<'_> {
    fn path(&self, field: &str) -> String {
        if self.base.is_empty() { field.to_owned() } else { format!("{}.{field}", self.base) }
    }
}

#[derive(Default)]
pub(super) struct Values {
    pick: Pick,
    draft: Draft,
    /// The bands that are open, by their words.
    open: BTreeMap<&'static str, bool>,
    /// The picture the piece draws, by its tag's name.
    thumb: Option<(String, Option<Arc<Picture>>)>,
    /// The line of a package's piece being typed, by its field.
    pub(super) line: Option<(String, String)>,
    /// The pictures the art of a piece can be, by the HUD they are of.
    pub(super) arts: Option<(HudRef, Vec<String>)>,
}

/// A press on a row's mark puts its value back.
fn back(cx: &mut Cx<'_, '_>, of: &Of<'_>, path: &str, hit: &RowHit) {
    if hit.reset {
        let action = cx.studio.tags.panel.put_back(doc(cx.app, of), of.tag, path);
        match action {
            Some(action) => send(cx, of, action),
            None => cx.actions.push(Action::Tag(TagAction::Seal)),
        }
    }
}

/// Sets the field at `path`, as one step.
fn set(cx: &mut Cx<'_, '_>, of: &Of<'_>, path: &str, to: &serde_json::Value) {
    match tag_api::set_field(doc(cx.app, of), of.tag, path, to) {
        Ok(action) => send(cx, of, Action::Tag(action)),
        Err(why) => cx.app.error(why),
    }
}

fn now(doc: &TagDoc, tag: TagId, path: &str) -> Option<serde_json::Value> {
    let (at, _, f) = tag_api::resolve(doc, tag, path).ok()?;
    Some(tag_api::value(doc, tag, at, &f))
}

/// How two numbers side by side look.
#[derive(Clone, Copy)]
pub(super) struct Look<'a> {
    pub does: &'a str,
    /// How far a drag of a point goes, and the decimals shown.
    pub step: (f32, usize),
    pub unit: &'a str,
    pub change: Change,
    pub off: Option<&'a str>,
}

/// Across and down, side by side. Whether one was changed.
pub(super) fn pair(ui: &Ui, id: &str, w: f32, v: &mut [f32; 2], look: Look<'_>) -> bool {
    let half = ((w - space::FIELD) * 0.5).max(1.0);
    let mut moved = false;
    bar::action_group_spaced(ui, space::FIELD, |row| {
        for i in 0..2 {
            let id = format!("{id}-{i}");
            let tip = Tip::new(["Across", "Down"][i], look.does);
            moved |= row.item(half, |ui| Number::new(&id, tip, half).step(look.step.0, look.step.1).unit(look.unit).change(look.change).off(look.off).show(ui, &mut v[i]));
        }
    });
    moved
}

pub(super) fn offset_head(ui: &Ui) {
    let tip = Tip::new("Offsets", "Distance in pixels from the point the piece is held to. Negative values go left or up");
    Property { id: "hud-offsets", tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        layout::across(ui, [w, size::field()], &[Len::REST; 2], space::FIELD, |n, cell| {
            let words = crate::ui::kit::words::fit(ui, ["Across", "Down"][n], cell.width());
            note(ui, &words);
        });
    });
}

impl Values {
    /// A band, and whether it is open. All but `folded` start open.
    pub(super) fn band(&mut self, ui: &Ui, words: &'static str, folded: bool) -> bool {
        self.counted_band(ui, words, folded, 0)
    }

    fn counted_band(&mut self, ui: &Ui, words: &'static str, folded: bool, count: usize) -> bool {
        let open = self.open.entry(words).or_insert(!folded);
        let note = if count == 0 { String::new() } else { count.to_string() };
        opens(ui, &format!("hud-band-{words}"), words, &note, open)
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, words: &mut super::Said<'_>) {
        let ui = cx.ui;
        let Some(piece) = f.piece() else {
            // A screen of ours is what its view and its options make it.
            if let Front::Ours(screen) = &f.front {
                let mut on = false;
                scroll(ui, "##hud-view", cx.room, || {
                    on = menus::kit::of_screen(cx, &mut self.draft, screen, f.off());
                    if on {
                        words_in(ui, "Press a piece in the picture for its own values");
                    }
                });
                if on {
                    return;
                }
            }
            let hint = "Press one in the picture, or in the list of pieces";
            feedback::empty(ui, "hud-none-picked", Icon::Select, "No piece is picked", hint, None, cx.room);
            return;
        };
        scroll(ui, "##hud-values", cx.room, || {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            for note in &piece.notes {
                feedback::message(ui, feedback::Level::Info, note, cx.room[0]);
            }
            if piece.text.is_some() && !matches!(f.front, Front::Ours(_)) {
                words(cx, &f.front, piece);
                over::inline(cx, f, desk, true);
            }
            match &f.front {
                Front::Hud(_) => self.hud(cx, f, desk, piece),
                Front::Package(name) => self.package(cx, f, desk, piece, name),
                Front::Parts => {}
                _ => self.menu(cx, f, desk, piece),
            }
        });
        desk.type_it = false;
    }

    fn hud(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, piece: &Piece) {
        let Some(key) = key_of(&piece.id) else { return };
        let own = cx.app.hud.own().and_then(|s| s.current);
        let Some(tag) = own.or(cx.app.hud.follows.as_ref().map(|h| h.tag)) else { return };
        let Some(w) = cx.app.hud.session.as_ref().and_then(|s| s.hud()?.widget(key)).cloned() else { return };
        let of = Of { tag, base: format!("{}[{}]", block_of(key.kind), key.index), off: f.off(), own: own.is_some() };
        let ui = cx.ui;
        if self.band(ui, "Place", false) {
            self.place(cx, desk, &of, key, &w);
            let [l, t, r, b] = piece.at;
            fact(ui, "hud-size", "Size", piece.keeps.unwrap_or("The size of the piece in pixels"), &format!("{:.0} × {:.0} px", r - l, b - t));
            over::inline(cx, f, desk, false);
        }
        match key.kind {
            WidgetKind::Bitmap => {
                if self.band(ui, "Looks", false) {
                    self.looks(cx, desk, &of, key, &w);
                }
            }
            WidgetKind::Text => {
                if self.band(ui, "Text", false) {
                    self.text(cx, desk, &of, key, &w);
                }
            }
        }
        let reads = w.inputs().into_iter().filter(|input| *input != 0).count();
        if self.counted_band(ui, "Reads", true, reads) {
            self.reads(cx, &of, key, &w);
        }
        if self.counted_band(ui, "Shows when", true, condition_count(&w, SHOW)) {
            self.shows(cx, desk, &of, key, &w, "show");
        }
        if self.counted_band(ui, "Hides when", true, condition_count(&w, HIDE)) {
            self.shows(cx, desk, &of, key, &w, "hide");
        }
        if self.band(ui, "More", true) {
            if self.band(ui, "Margins", true) {
                self.margins(cx, f, desk, piece);
            }
            self.more(cx, desk, &of, key, &w);
        }
    }

    /// What the game draws the piece as, and the way to what this pane has
    /// no row for.
    fn more(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, of: &Of<'_>, key: WidgetKey, w: &Widget) {
        let ui = cx.ui;
        if key.kind == WidgetKind::Bitmap {
            let active = cx.app.hud.state.mode;
            for mode in Mode::ALL.into_iter().filter(|mode| *mode != active) {
                self.sequence(cx, desk, of, key, w, mode);
            }
            let tip = Tip::new("Mirrored", "Draws the picture turned over");
            self.bits(cx, desk, of, key, ("flags", "flags"), w.flags(), tip, &MIRRORS);
        }
        if let Some(Value::Int(now)) = w.get("special") {
            let path = of.path("special");
            let stands = cx.studio.tags.panel.stands(doc(cx.app, of), of.tag, &path);
            let tip = Tip::new("Special", "How the game draws it when it is not a plain picture. 0 is plain, and 5 is the shield's meter").note(&path);
            let (mut v, value) = (now as f32, now.to_string());
            let mut moved = false;
            let row = Property { id: &path, tip, change: stands.change, was: &stands.was, value: &value, off: of.off, ..Property::default() };
            let hit = row.show(ui, |w, _| {
                moved = Number::new(&path, tip, w).step(0.05, 0).ends([0.0, 65535.0]).change(stands.change).off(of.off).show(ui, &mut v);
            });
            if moved {
                let to = Value::Int(v.round().clamp(0.0, 65535.0) as i64);
                cx.actions.push(Action::HudPut(key, vec![("special", to)], "special".into(), desk.run.typed()));
            }
            back(cx, of, &path, &hit);
        }
        if of.own {
            fact(ui, "hud-name", "Name", "What the map calls the piece", &w.name);
        } else if button(ui, Button::new("hud-all-fields", "All its fields", "Shows every field of the HUD's tag by its name, its effects with them")) {
            crate::ui::screens::tag::show(cx.app, "data");
        }
    }

    fn place(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, of: &Of<'_>, key: WidgetKey, w: &Widget) {
        let anchor = usize::from(w.anchor());
        let shown = CORNERS.get(anchor).copied().unwrap_or("Another place");
        let tip = Tip::new("Held to", "The corner its place is counted from. Changing it leaves the piece where it is");
        if let Some(n) = self.choice(cx, of, "anchor", tip, shown, &CORNERS, anchor) {
            let fields = crate::app::hud_doc::held_to(w, n as u16).unwrap_or_else(|| vec![("anchor", Value::Int(n as i64))]);
            cx.actions.push(Action::HudPut(key, fields, "corner".into(), None));
        }
        let ui = cx.ui;
        offset_head(ui);
        for (mode, (field, words)) in Mode::ALL.into_iter().zip(SHAPES) {
            let path = of.path(&format!("offset_{field}"));
            let stands = cx.studio.tags.panel.stands(doc(cx.app, of), of.tag, &path);
            let (x, y) = w.offset(mode);
            let mut v = [f32::from(x), f32::from(y)];
            let value = format!("{x}, {y}");
            let does = "How far it is from its corner, right and down";
            let tip = Tip::new(words, does).note(&path);
            let mut moved = false;
            let row = Property { id: &path, tip, change: stands.change, was: &stands.was, value: &value, selected: cx.app.hud.state.mode == mode, off: of.off, ..Property::default() };
            let hit = row.show(ui, |w, _| {
                moved = pair(ui, &path, w, &mut v, Look { does, step: (0.25, 0), unit: "px", change: stands.change, off: of.off });
            });
            if moved {
                let (across, down) = offset_keys(mode);
                let to = v.map(|v| Value::Int(v.round() as i64));
                cx.actions.push(Action::HudPut(key, vec![(across, to[0]), (down, to[1])], "place".into(), desk.run.typed()));
            }
            back(cx, of, &path, &hit);
        }
        if key.kind == WidgetKind::Bitmap {
            self.hung(cx, desk, of, key, w);
        }
    }

    /// The point of the picture that is put at its place, for the shape
    /// shown.
    fn hung(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, of: &Of<'_>, key: WidgetKey, w: &Widget) {
        const KEYS: [[&str; 2]; 3] = [["rx0", "ry0"], ["rx1", "ry1"], ["rx2", "ry2"]];
        let ui = cx.ui;
        let mode = cx.app.hud.state.mode;
        let path = of.path(&format!("registration_{}", SHAPES[mode as usize].0));
        let stands = cx.studio.tags.panel.stands(doc(cx.app, of), of.tag, &path);
        let mut v = w.registration(mode).map(|v| v * 100.0);
        let value = format!("{:.1} %, {:.1} %", v[0], v[1]);
        let does = "The point of the picture that is put there: 0 is its left or top, 100 its right or bottom";
        let tip = Tip::new("By its", "The point of the picture that is put at its place, in the shape shown").note(does);
        let mut moved = false;
        let row = Property { id: &path, tip, change: stands.change, was: &stands.was, value: &value, off: of.off, ..Property::default() };
        let hit = row.show(ui, |w, _| {
            let does = "How far into the picture the point is";
            moved = pair(ui, &path, w, &mut v, Look { does, step: (0.5, 1), unit: "%", change: stands.change, off: of.off });
        });
        if moved {
            let keys = KEYS[mode as usize];
            cx.actions.push(Action::HudPut(key, vec![(keys[0], Value::Float(v[0] / 100.0)), (keys[1], Value::Float(v[1] / 100.0))], "picture's point".into(), desk.run.typed()));
        }
        back(cx, of, &path, &hit);
    }

    /// A field that is one of a few things.
    #[allow(clippy::too_many_arguments)]
    fn choice(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, field: &str, tip: Tip<'_>, shown: &str, all: &[&str], on: usize) -> Option<usize> {
        let ui = cx.ui;
        let path = of.path(field);
        let stands = cx.studio.tags.panel.stands(doc(cx.app, of), of.tag, &path);
        let mut to = None;
        let row = Property { id: &path, tip, change: stands.change, was: &stands.was, value: shown, off: of.off, ..Property::default() };
        let hit = row.show(ui, |w, _| {
            to = Combo::new(&path, tip, shown, w).change(stands.change).off(of.off).choose(ui, all, on);
        });
        back(cx, of, &path, &hit);
        to
    }

    /// The bits of a field.
    #[allow(clippy::too_many_arguments)]
    fn bits(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, of: &Of<'_>, key: WidgetKey, field: (&str, &'static str), now: u16, tip: Tip<'_>, list: &[Flag<'_>]) {
        let ui = cx.ui;
        let path = of.path(field.0);
        let stands = cx.studio.tags.panel.stands(doc(cx.app, of), of.tag, &path);
        let mut v = u32::from(now);
        let mut moved = false;
        let row = Property { id: &path, tip, change: stands.change, was: &stands.was, off: of.off, ..Property::default() };
        let hit = row.show(ui, |w, _| moved = flags(ui, &path, &mut v, None, list, w, None, of.off));
        if moved {
            cx.actions.push(Action::HudPut(key, vec![(field.1, Value::Int(v.into()))], tip.name.to_lowercase(), desk.run.typed()));
        }
        back(cx, of, &path, &hit);
    }

    fn looks(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, of: &Of<'_>, key: WidgetKey, w: &Widget) {
        self.tag(cx, of, "bitmap", "Picture", "The bitmap it draws", *b"bitm");
        self.tag(cx, of, "shader", "Material", "What the picture is drawn with", *b"shad");
        let mode = cx.app.hud.state.mode;
        self.sequence(cx, desk, of, key, w, mode);
    }

    fn sequence(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, of: &Of<'_>, key: WidgetKey, w: &Widget, mode: Mode) {
        let ui = cx.ui;
        let (field, words) = SHAPES[mode as usize];
        let key_name = ["seq0", "seq1", "seq2"][mode as usize];
        let path = of.path(&format!("sequence_{field}"));
        let stands = cx.studio.tags.panel.stands(doc(cx.app, of), of.tag, &path);
        let mut v = f32::from(w.sequence(mode));
        let value = format!("{v:.0}");
        let name = format!("Image, {}", words.to_lowercase());
        let tip = Tip::new(&name, "Which of the bitmap's images it draws in this shape of the screen").note(&path);
        let mut moved = false;
        let row = Property { id: &path, tip, change: stands.change, was: &stands.was, value: &value, selected: cx.app.hud.state.mode == mode, off: of.off, ..Property::default() };
        let hit = row.show(ui, |w, _| {
            moved = Number::new(&path, tip, w).step(0.05, 0).change(stands.change).off(of.off).show(ui, &mut v);
        });
        if moved {
            let to = v.round().clamp(-1.0, 127.0) as i64;
            cx.actions.push(Action::HudPut(key, vec![(key_name, Value::Int(to))], "image".into(), desk.run.typed()));
        }
        back(cx, of, &path, &hit);
    }

    fn text(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, of: &Of<'_>, key: WidgetKey, w: &Widget) {
        self.string(cx, desk, of, "text", "The words it writes, by the name the level has for them");
        let tip = Tip::new("Writes", "What it writes instead of its words");
        self.bits(cx, desk, of, key, ("flags", "flags"), w.flags(), tip, &WRITES);
        let on = usize::from(w.justification());
        let tip = Tip::new("Lines up", "Which part of the text is put at its place");
        if let Some(n) = self.choice(cx, of, "justification", tip, LINES_UP.get(on).copied().unwrap_or("Another way"), &LINES_UP, on) {
            cx.actions.push(Action::HudPut(key, vec![("justify", Value::Int(n as i64))], "lines up".into(), None));
        }
        for (mode, ((field, words), key_name)) in Mode::ALL.into_iter().zip(SHAPES.into_iter().zip(["font0", "font1", "font2"])) {
            let font = w.font(mode);
            let on = usize::try_from(i16::from(font) + 1).ok().filter(|n| *n < FONTS.len()).unwrap_or(0);
            let name = format!("Font, {}", words.to_lowercase());
            let tip = Tip::new(&name, "The font in this shape of the screen. With none it is not drawn");
            if let Some(n) = self.choice(cx, of, &format!("font_{field}"), tip, FONTS[on], &FONTS, on) {
                cx.actions.push(Action::HudPut(key, vec![(key_name, Value::Int(n as i64 - 1))], "font".into(), None));
            }
        }
        self.tag(cx, of, "shader", "Material", "What the text is drawn with. With none it is not drawn", *b"shad");
    }

    fn reads(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, key: WidgetKey, w: &Widget) {
        const KEYS: [&str; 4] = ["in0", "in1", "in2", "in3"];
        for (n, input) in w.inputs().into_iter().enumerate() {
            let (gives, from) = cx.app.hud.state.input(input);
            let known = read_name(input);
            let shown = known.map_or_else(|| format!("Value {input}"), str::to_owned);
            let mut all: Vec<&str> = READS.iter().map(|(_, name)| *name).collect();
            let mut on = READS.iter().position(|(at, _)| *at == input);
            if on.is_none() {
                on = Some(all.len());
                all.push(&shown);
            }
            let said = match from {
                hud_edit::state::Source::Unknown => "Nobody knows yet what the game hands it. It is drawn as 1".to_owned(),
                _ => format!("{gives:.2} in the state shown"),
            };
            let name = format!("Value {}", n + 1);
            let tip = Tip::new(&name, "What the game hands the material, such as how full a bar is").note(&said);
            if let Some(to) = self.choice(cx, of, &format!("input_{}", n + 1), tip, &shown, &all, on.unwrap_or(0))
                && let Some((input, _)) = READS.get(to)
            {
                cx.actions.push(Action::HudPut(key, vec![(KEYS[n], Value::Int(i64::from(*input)))], "value".into(), None));
            }
        }
    }

    fn shows(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, of: &Of<'_>, key: WidgetKey, w: &Widget, which: &str) {
        const NAMES: [&str; 4] = ["Any of", "Or any of", "Or any of these", "Or any of those"];
        let keys = if which == "show" { SHOW } else { HIDE };
        for (n, field) in keys.into_iter().enumerate() {
            let now = match w.get(field) {
                Some(Value::Int(v)) => v as u16,
                _ => continue,
            };
            let path = format!("{which}_when_{}", ["a", "b", "c", "d"][n]);
            let does = if which == "show" { "It shows while one of these is so, unless one that hides it is" } else { "It is hidden while one of these is so" };
            let tip = Tip::new(NAMES[n], does);
            self.bits(cx, desk, of, key, (&path, field), now, tip, &conditions(n));
        }
    }

    /// A field that names a tag, on one line, its picture in its tooltip.
    fn tag(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, field: &str, name: &str, does: &str, group: [u8; 4]) {
        let ui = cx.ui;
        let path = of.path(field);
        let group = FourCC(group);
        let class = group.to_string();
        let Some(value) = now(doc(cx.app, of), of.tag, &path) else { return };
        let full = value.as_str().unwrap_or_default().to_owned();
        let at = full.split_once(':').map_or(full.as_str(), |(_, path)| path);
        let leaf = at.rsplit(['\\', '/']).next().unwrap_or(at);
        let missing = !at.is_empty() && tag_api::find_tag(doc(cx.app, of), &full).is_none();
        let picture = if class == "bitm" && !of.own { self.thumb(cx, at) } else { None };
        let stands = cx.studio.tags.panel.stands(doc(cx.app, of), of.tag, &path);
        let tip = Tip::new(name, does).note(at).picture(picture);
        let list = format!("##{path}-tags");
        let (mut hit, mut picked) = (None, None);
        let row = Property { id: &path, tip, change: stands.change, was: &stands.was, value: &full, off: of.off, ..Property::default() };
        let done = row.show(ui, |w, _| {
            let icon = crate::ui::tags::class::icon(group);
            hit = TagField { id: &path, tip, icon, path: at, class: &class, missing, takes: &[&class], width: w, change: stands.change, off: of.off }.show_named(ui, leaf);
            if matches!(hit, Some(TagHit::Pick)) {
                self.pick.open(ui, &list);
            }
            picked = self.pick.show(ui, doc(cx.app, of), &list, &[group], at);
        });
        match hit {
            Some(TagHit::Open) if of.own => cx.app.error("It is a tag of the map shown here. Open that map to go to it"),
            Some(TagHit::Open) => open_tag(cx.app, group, at, cx.actions),
            Some(TagHit::Clear) => set(cx, of, &path, &json!(null)),
            Some(TagHit::Drop(dropped)) => {
                let to = if dropped.contains(':') { dropped } else { format!("{class}:{dropped}") };
                set(cx, of, &path, &json!(to));
            }
            _ => {}
        }
        if let Some(to) = picked {
            set(cx, of, &path, &json!(format!("{class}:{to}")));
        }
        back(cx, of, &path, &done);
    }

    /// The picture of the bitmap named `path`.
    fn thumb(&mut self, cx: &mut Cx<'_, '_>, path: &str) -> Option<dear_imgui_rs::TextureId> {
        if self.thumb.as_ref().is_none_or(|(of, _)| of != path) {
            let id = tag_api::find_tag(cx.app.shown_tags(), &format!("bitm:{path}"));
            let read = id.map(|id| cx.app.disc().read(("hud picture", u64::from(id.0)), || cx.app.bitmap_picture(id, 0)));
            // It is asked for again until it is here.
            if matches!(&read, Some(Err(why)) if is_reading(why)) {
                return None;
            }
            let picture = read.and_then(Result::ok).map(Arc::new);
            self.thumb = Some((path.to_owned(), picture));
        }
        let picture = self.thumb.as_ref()?.1.as_ref()?;
        cx.studio.map_list.picture(cx.gpu, "hud-thumb", picture)
    }

    /// The words a piece writes, by the name the level has for them.
    fn string(&mut self, cx: &mut Cx<'_, '_>, desk: &Desk, of: &Of<'_>, field: &str, does: &str) {
        let ui = cx.ui;
        let path = of.path(field);
        if of.own {
            // A map's own strings are changed in the level that has it open.
            let value = now(doc(cx.app, of), of.tag, &path);
            let value = value.as_ref().and_then(|v| v.as_str()).unwrap_or("None");
            return fact(ui, &path, "String ID", does, value);
        }
        let doc = cx.app.shown_tags();
        let Ok((at, _, f)) = tag_api::resolve(doc, of.tag, &path) else { return };
        let address = at + f.offset;
        let id = doc.read(of.tag, address, 4).and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes);
        let value = doc.string(id).unwrap_or_default().to_owned();
        let uses = doc.string_uses_kept();
        if uses.counting {
            crate::perf::keep_drawing("string uses");
        }
        let used = doc.string_id(&value).and_then(|name| uses.used(name));
        let stamp = doc.rev() + uses.turn();
        let stands = cx.studio.tags.panel.stands(doc, of.tag, &path);
        let tip = Tip::new("String ID", does).note(&path);
        let mut hit = None;
        let row = Property { id: &path, tip, change: stands.change, was: &stands.was, value: &value, selected: desk.type_it, off: of.off, ..Property::default() };
        let done = row.show(ui, |w, _| {
            if desk.type_it {
                ui.set_keyboard_focus_here();
            }
            let field = StringField { id: &path, tip, value: &value, used, stamp, width: w, change: stands.change, off: of.off };
            hit = field.show(ui, &mut cx.studio.tags.panel.typing, |text| find(doc, &uses, text));
        });
        match hit {
            Some(StringHit::Set(text) | StringHit::New(text)) => {
                let label = format!("words set to {text}");
                cx.actions.push(Action::Tag(TagAction::SetString { tag: of.tag, address, text, label }));
            }
            Some(StringHit::Open) => {
                let field = Field { tag: of.tag, address, label: field.to_owned(), off: of.off.map(str::to_owned) };
                cx.actions.push(Action::StringIds(Ask::Show { name: value.clone(), field }));
            }
            None => {}
        }
        back(cx, of, &path, &done);
    }

    /// The part or the icon of the kit the piece is of.
    fn part(&mut self, cx: &mut Cx<'_, '_>, on: &OnScreen) {
        let ui = cx.ui;
        if !self.band(ui, if on.icon { "Icon" } else { "Part" }, false) {
            return;
        }
        fact(ui, "hud-part", "Is", "What the kit calls it", &on.words);
        fact(ui, "hud-part-id", "Name here", "What the screen's file calls it", &on.id);
        if !on.icon {
            words_in(ui, "Its pieces move, copy and go together");
        }
        let does = "Brings the Kit forward with it picked: what it is for, and the screens that have it";
        if button(ui, Button::new("hud-part-show", "Show it in the Kit", does)) {
            let tab = if on.icon { Tab::Icons } else { Tab::Parts };
            cx.app.menus.kit = Some(KitAsk { tab, name: Some(on.name.clone()) });
        }
    }

    fn menu(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, piece: &Piece) {
        let ui = cx.ui;
        let on = cx.app.menus_part(&f.front, piece);
        if let Some(on) = &on {
            self.part(cx, on);
        }
        if self.band(ui, "Place", false) {
            self.box_of(cx, f, desk, piece, 0);
            self.margins(cx, f, desk, piece);
            over::inline(cx, f, desk, false);
        }
        let Front::Menu(_) = &f.front else {
            if piece.text.is_some() && self.band(ui, "Text", false) {
                self.typed(cx, desk, piece, on.and_then(|on| on.own));
                over::inline(cx, f, desk, true);
            }
            return self.drawn_by_ours(cx, f, piece);
        };
        let Some(tag) = crate::ui::screens::tag::entry(cx.app).map(|t| t.id) else { return };
        let of = Of { tag, base: String::new(), off: f.off(), own: false };
        if let Ok(path) = crate::app::screen_kit::ui_kit::preview::retail_string_field(0, &piece.id)
            && self.band(ui, "Text", false)
        {
            self.string(cx, desk, &of, &path, "The words it writes, by the name the level has for them");
        }
        if piece.sort == Sort::Picture
            && let Ok((list, index)) = crate::app::screen_kit::ui_kit::preview::retail_block(0, &piece.id)
            && self.band(ui, "Looks", false)
        {
            let of = Of { tag, base: format!("{list}[{index}]"), off: f.off(), own: false };
            self.tag(cx, &of, "bitmap", "Picture", "The bitmap it draws", *b"bitm");
            self.image(cx, &of, piece);
        }
    }

    /// Which image of its bitmap a menu's picture is.
    fn image(&mut self, cx: &mut Cx<'_, '_>, of: &Of<'_>, piece: &Piece) {
        let ui = cx.ui;
        let path = of.path("image");
        let Some(value) = now(cx.app.shown_tags(), of.tag, &path).and_then(|v| v.as_i64()) else { return };
        let stands = cx.studio.tags.panel.stands(cx.app.shown_tags(), of.tag, &path);
        let tip = Tip::new("Image", "Which of the bitmap's images it draws").note(&path);
        let said = value.to_string();
        let mut to = None;
        let row = Property { id: &path, tip, change: stands.change, was: &stands.was, value: &said, off: of.off, ..Property::default() };
        let hit = row.show(ui, |w, _| {
            to = self.draft.number(ui, &path, tip, value as f32, w, |n| n.step(0.05, 0).change(stands.change).off(of.off));
        });
        if let Some(to) = to {
            cx.actions.push(Action::UiEdit(EditAction::SetImage { id: piece.id.clone(), image: to.round().max(0.0) as i16 }));
        }
        back(cx, of, &path, &hit);
    }

    /// How far a piece is from the edges of the panel it is in, or of the
    /// screen. One of them set moves it.
    pub(super) fn margins(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, piece: &Piece) {
        const ROWS: [&str; 4] = ["Left margin", "Top margin", "Right margin", "Bottom margin"];
        let ui = cx.ui;
        let off = f.off().or(piece.stays);
        let screen = measure::screen(&f.front, cx.app.flat_mode(&f.front));
        let all = measure::gaps(piece.at, &[], cx.app.menus_panel(&f.front), screen);
        for (n, (name, gap)) in ROWS.into_iter().zip(all).enumerate() {
            let does = match gap.end {
                measure::End::Panel => "How far it is from that side of its panel. A change moves it",
                _ => "How far it is from that side of a 4:3 screen. A change moves it",
            };
            let id = format!("hud-margin-{n}");
            let tip = Tip::new(name, does);
            let value = format!("{:.0}", gap.px);
            let mut to = None;
            let row = Property { id: &id, tip, value: &value, off, ..Property::default() };
            row.show(ui, |w, _| {
                to = self.draft.number(ui, &id, tip, gap.px, w, |field| field.step(0.25, 0).unit("px").off(off));
            });
            if let Some(to) = to {
                cx.actions.extend(cx.app.piece_put(&f.front, piece, measure::margin(piece.at, &gap, to.round()), desk.step(false), false));
            }
        }
    }

    /// The box of a piece, in pixels of the picture, from row `first`: a
    /// HUD's is counted from its corner, and has its size alone here.
    pub(super) fn box_of(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk, piece: &Piece, first: usize) {
        const ROWS: [(&str, &str); 4] = [
            ("Left", "How far its left side is from the picture's"),
            ("Top", "How far its top is from the picture's"),
            ("Width", "How wide it is"),
            ("Height", "How tall it is"),
        ];
        let ui = cx.ui;
        let [left, top, right, bottom] = piece.at;
        let now = [left, top, right - left, bottom - top];
        for (n, (name, does)) in ROWS.into_iter().enumerate().skip(first) {
            let off = f.off().or(if n < 2 { piece.stays } else { piece.keeps });
            let id = format!("hud-box-{n}");
            let tip = Tip::new(name, does);
            let change = if piece.changed { Change::Everywhere } else { Change::None };
            let value = format!("{:.0}", now[n]);
            let mut to = None;
            // The whole box is put back at once, by its first row.
            let row = Property { id: &id, tip, change: if n == 0 { change } else { Change::None }, value: &value, off, ..Property::default() };
            let hit = row.show(ui, |w, _| {
                to = self.draft.number(ui, &id, tip, now[n], w, |field| field.step(0.25, 0).unit("px").off(off));
            });
            if let Some(to) = to {
                let mut v = now;
                v[n] = to.round();
                let at = [v[0], v[1], v[0] + v[2].max(1.0), v[1] + v[3].max(1.0)];
                cx.actions.extend(cx.app.piece_put(&f.front, piece, at, desk.step(false), false));
            }
            if hit.reset {
                cx.actions.extend(App::piece_put_back(&f.front, piece));
            }
        }
    }

    /// The words of a piece of ours. They are the app's until Return, so a
    /// save has them. `own` is what the part it is of says there, to put
    /// back.
    fn typed(&mut self, cx: &mut Cx<'_, '_>, desk: &Desk, piece: &Piece, own: Option<String>) {
        let ui = cx.ui;
        let Some(on) = cx.app.ui_screens.pick.clone() else { return };
        let shown = piece.text.clone().unwrap_or_default();
        let tip = Tip::new("Words", "Return keeps it, Control+Return starts another line, Escape puts it back");
        let mut done = None;
        let was = own.unwrap_or_else(|| shown.clone());
        let change = if was == shown { Change::None } else { Change::Everywhere };
        let hit = Property { id: "hud-words", tip, change, was: &was, value: &shown, selected: desk.type_it, ..Property::default() }.show(ui, |w, _| {
            note(ui, &crate::ui::kit::words::fit(ui, &piece.name, w));
        });
        layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |column| column.put(|w| {
            let field = cx.app.ui_screens.edit.text_field(&on, &piece.id, &shown);
            let id = format!("hud-words-{}", field.generation);
            if desk.type_it || hit.edit {
                ui.set_keyboard_focus_here();
            }
            let flags = InputTextMultilineFlags::WORD_WRAP | InputTextMultilineFlags::CTRL_ENTER_FOR_NEW_LINE;
            area_flags(ui, &id, tip, &mut field.text, [w, size::DIALOG_FOOT], flags);
            if ui.is_item_deactivated() {
                done = Some(if ui.is_key_pressed(Key::Escape) { EditAction::DropText } else { EditAction::CommitText });
            }
        })));
        cx.actions.extend(done.map(Action::UiEdit));
        if hit.reset && change != Change::None {
            cx.actions.extend([EditAction::DropText, EditAction::SetText { id: piece.id.clone(), text: was }].map(Action::UiEdit));
        }
    }

    /// What a picture of ours draws, which its code picks.
    fn drawn_by_ours(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, piece: &Piece) {
        let ui = cx.ui;
        if piece.sort != Sort::Picture || !self.band(ui, "Looks", false) {
            return;
        }
        match bitmap_of(cx.app, &f.front, piece) {
            Some(path) => {
                let words = format!("It draws {}. The screen's code picks its picture", leaf(&path));
                super::super::parts::words_in(ui, &words);
            }
            None => super::super::parts::words_in(ui, "The screen's code draws it"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_value_the_state_gives_has_a_name() {
        for n in 0..=u8::MAX {
            assert_eq!(read_name(n).is_some(), hud_edit::state::input_name(n).is_some(), "{n:#x}");
        }
    }

    #[test]
    fn the_known_conditions_are_the_ones_the_state_sets() {
        let mut state = hud_edit::HudState::default();
        assert_eq!(state.masks()[0], 0x44, "a frag grenade, and no sight");
        state.zoomed = true;
        state.grenade = hud_edit::state::Grenade::Plasma;
        assert_eq!(state.masks()[0], 0x08);
        let named = |word| conditions(word).iter().filter(|c| !c.name.is_empty()).map(|c| 1u32 << c.bit).sum::<u32>();
        assert_eq!((named(0), named(1)), (0x4c, 0));
        assert_eq!(conditions(2).len(), 16);
    }

    #[test]
    fn a_field_is_named_from_the_piece() {
        let id = TagId(0xe174_0000);
        assert_eq!(Of { tag: id, base: "text_widgets[2]".into(), off: None, own: false }.path("text"), "text_widgets[2].text");
        assert_eq!(Of { tag: id, base: String::new(), off: None, own: false }.path("header"), "header");
    }
}
