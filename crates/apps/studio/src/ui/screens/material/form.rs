//! A material of the disc as a form (docs/apps/studio/design/material.md):
//! its pictures, colours and numbers, what moves them, its settings and
//! what has it. Each row is one of the document's edits.

use std::collections::BTreeMap;

use dear_imgui_rs::{TextureId, Ui};
use map::TagId;
use shader_edit::instance::{Driver, Edit, NodeId, Plain, Setting, ShaderTag, Slot, SlotKind, SlotValue, choices, curve_words};
use tags::registry::Kind;

use super::disc::Disc;
use super::words;
use crate::app::material::MaterialAction;
use crate::app::shader::{ShaderRead, SlotKind as ReadKind};
use crate::app::{Action, NavAction, TagDoc, tag_api};
use crate::ui::kit::button::{Flag, Tool, flags};
use crate::ui::kit::field::{self, Change, Combo, Number, Shown, TagField, TagHit, TextField, Vector, note};
use crate::ui::kit::form::{self, Property, RowHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::pick::Pick;
use crate::ui::shell::Cx;

const SECTIONS: usize = 7;
/// The alpha beside a colour, the list of what moves a curve.
const ALPHA_W: f32 = 60.0;
const MOVER_W: f32 = 128.0;
/// Rows of the objects that have it before the rest are a count.
const USERS: usize = 12;
/// The object function a curve starts from when it is given one.
const FUNCTION: &str = "shield_vitality";

pub(super) struct Form {
    pick: Pick,
    open: [bool; SECTIONS],
    run: u64,
    typing: bool,
    /// The pictures of its bitmaps that are ready, by path.
    pub thumbs: BTreeMap<String, TextureId>,
}

impl Default for Form {
    fn default() -> Self {
        Self { pick: Pick::default(), open: [true; SECTIONS], run: 0, typing: false, thumbs: BTreeMap::new() }
    }
}

/// The tag, why it cannot be changed, and whether there is room for a
/// form's rows.
#[derive(Clone, Copy)]
struct Of {
    tag: TagId,
    off: Option<&'static str>,
    wide: bool,
}

fn row(ui: &Ui, wide: bool, p: &Property<'_>, field: impl FnOnce(f32)) -> RowHit {
    if wide { p.form(ui, |w, _| field(w)) } else { p.show(ui, |w, _| field(w)) }
}

/// Where a slot's part is, as `tag.set` names it.
fn path(slot: Slot, part: &str) -> String {
    let list = match slot.kind {
        SlotKind::Bitmap => "bitmaps",
        SlotKind::Colour => "colors",
        SlotKind::Vector => "vectors",
    };
    format!("postprocess[0].{list}[{}].{part}", slot.index)
}

fn curve_path(curve: usize) -> String {
    format!("postprocess[0].properties[{curve}].function")
}

/// `0xaarrggbb` as red, green, blue and how much there is of it.
fn colour_of(argb: u32) -> ([f32; 3], f32) {
    let byte = |by: u32| ((argb >> by) & 0xff) as f32 / 255.0;
    ([byte(16), byte(8), byte(0)], byte(24))
}

fn argb_of([r, g, b]: [f32; 3], a: f32) -> u32 {
    [a, r, g, b].iter().fold(0, |n, v| n << 8 | (v.clamp(0.0, 1.0) * 255.0).round() as u32)
}

/// How many images the bitmap at `path` has.
fn images(doc: &TagDoc, path: &str) -> u16 {
    let count = || {
        let id = tag_api::find_tag(doc, &format!("bitm:{path}"))?;
        let (at, _, f) = tag_api::resolve(doc, id, "bitmaps").ok()?;
        let Kind::Block(child) = &f.kind else { return None };
        doc.block(id, at + f.offset, child).map(|(n, _)| n.min(u32::from(u16::MAX)) as u16)
    };
    count().unwrap_or(1).max(1)
}

/// Where in the material a slot is read, in words for its tooltip.
fn used(read: Option<&ShaderRead>, slot: Slot) -> String {
    let kind = match slot.kind {
        SlotKind::Bitmap => ReadKind::Bitmap,
        SlotKind::Colour => ReadKind::Colour,
        SlotKind::Vector => ReadKind::Vector,
    };
    let Some(slot) = read.and_then(|r| r.slots(kind).get(slot.index)) else { return String::new() };
    match slot.used_by.as_slice() {
        [] => "Nothing reads it near by".to_owned(),
        [one] => format!("Used by {}", one.text()),
        [one, rest @ ..] => format!("Used by {} and {} more", one.text(), rest.len()),
    }
}

impl Form {
    /// Ends the undo step of a field nobody is in any more.
    pub(super) fn settle(&mut self, ui: &Ui) {
        if self.typing && !ui.is_any_item_active() {
            self.typing = false;
            self.run += 1;
        }
    }

    fn typed(&mut self, tag: TagId, edit: Edit) -> Action {
        self.typing = true;
        Action::Material(MaterialAction::Tag { tag, edits: vec![edit], run: Some(self.run) })
    }

    /// The whole form.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, disc: &mut Disc, tag: TagId) {
        let ui = cx.ui;
        let of = Of { tag, off: cx.app.shown_tags().refusal(tag), wide: true };
        cx.studio.tags.panel.follow_level(cx.app, tag);
        let owners: Vec<(TagId, String, bool)> = disc.owners(cx.app).iter().map(|u| (u.object, u.name.clone(), u.in_scenario)).collect();
        let Some(Ok(open)) = &disc.doc else { return };
        let shader = &open.shader;
        let read = disc.read.as_ref().and_then(|r| r.as_ref().ok());
        let mut shows = self.open;
        form::form(ui, "material-disc-form", || {
            let lists = [(SlotKind::Bitmap, "Pictures"), (SlotKind::Colour, "Colours"), (SlotKind::Vector, "Numbers")];
            for (n, (kind, title)) in lists.into_iter().enumerate() {
                let count = shader.slots(kind);
                if count == 0 {
                    continue;
                }
                form::section(ui, &format!("material-{title}"), title, &count.to_string(), &mut shows[n], || {
                    for index in 0..count {
                        self.slot(cx, shader, read, Slot::new(kind, index), of);
                    }
                });
            }
            let count = shader.curves();
            if count > 0 {
                form::section(ui, "material-moves", "What moves", &count.to_string(), &mut shows[3], || {
                    for index in 0..count {
                        self.curve(cx, shader, disc.moved(index), index, of);
                    }
                });
            }
            form::section(ui, "material-settings", "Settings", "", &mut shows[4], || {
                for setting in shader.settings() {
                    self.setting(cx, &setting, of);
                }
            });
            form::section(ui, "material-users", "Used by", &owners.len().to_string(), &mut shows[5], || users(cx, shader, &owners));
            let unknown = disc.unknown();
            if !unknown.is_empty() {
                form::section(ui, "material-unknown", "Not known", &unknown.len().to_string(), &mut shows[6], || {
                    for (n, line) in unknown.iter().enumerate() {
                        Row::new(&format!("material-unknown-{n}"), line).icon(Icon::Info).does(line).list().show(ui);
                    }
                });
            }
        });
        self.open = shows;
    }

    /// The Properties pane beside the nodes: what is picked among them.
    pub(super) fn side(&mut self, cx: &mut Cx<'_, '_>, disc: &mut Disc, tag: TagId) {
        let ui = cx.ui;
        let of = Of { tag, off: cx.app.shown_tags().refusal(tag), wide: false };
        cx.studio.tags.panel.follow_level(cx.app, tag);
        let Some(Ok(open)) = &disc.doc else { return };
        let shader = &open.shader;
        let read = disc.read.as_ref().and_then(|r| r.as_ref().ok());
        match disc.picked() {
            Some(NodeId::Slot(slot)) => self.slot(cx, shader, read, *slot, of),
            Some(NodeId::Curve(index)) => self.curve(cx, shader, disc.moved(*index), *index, of),
            Some(NodeId::Shader) => {
                for setting in shader.settings() {
                    self.setting(cx, &setting, of);
                }
            }
            Some(_) => super::node::words_in(ui, "It has nothing to set"),
            None => super::node::words_in(ui, "Pick a node to see its values"),
        }
    }

    fn slot(&mut self, cx: &mut Cx<'_, '_>, shader: &ShaderTag, read: Option<&ShaderRead>, slot: Slot, of: Of) {
        let Some(value) = shader.value(slot) else { return };
        let name = shader.name(slot);
        let used = used(read, slot);
        match value {
            SlotValue::Bitmap { path, image, softness } => self.picture(cx, slot, (&name, &used), (path.as_deref().unwrap_or(""), image, softness), of),
            SlotValue::Colour(argb) => {
                let at = path(slot, "color");
                let tip = Tip::new(&name, "A colour the material reads").note(&used);
                let (mut c, mut a) = colour_of(argb);
                let said = words::hex(c);
                let stands = cx.studio.tags.panel.stands(cx.app.shown_tags(), of.tag, &at);
                let mut moved = false;
                let hit = row(cx.ui, of.wide, &Property { id: &at, tip, change: stands.change, was: &stands.was, value: &said, off: of.off, ..Property::default() }, |w| {
                    moved |= field::colour(cx.ui, &at, tip, &mut c, w - ALPHA_W - space::FIELD, stands.change, of.off);
                    cx.ui.same_line_with_spacing(0.0, space::FIELD);
                    let tip = Tip::new("How much", "How much there is of the colour: what the material takes from it is its own").note(&used);
                    moved |= Number::new(&format!("{at}-alpha"), tip, ALPHA_W).ends([0.0, 1.0]).step(0.01, 2).off(of.off).show(cx.ui, &mut a);
                });
                self.end(cx, &at, &hit, moved.then(|| Edit::Colour { slot: slot.index, argb: argb_of(c, a) }), of);
            }
            SlotValue::Vector(mut v) => {
                let at = path(slot, "vector");
                let tip = Tip::new(&name, "Four numbers the material reads").note(&used);
                let said = v.map(words::number).join(" ");
                let stands = cx.studio.tags.panel.stands(cx.app.shown_tags(), of.tag, &at);
                let mut moved = false;
                let hit = row(cx.ui, of.wide, &Property { id: &at, tip, change: stands.change, was: &stands.was, value: &said, off: of.off, ..Property::default() }, |w| {
                    let field = Vector { id: &at, tip, width: w, speed: 0.01, decimals: 3, unit: "", steers: false, change: stands.change, off: of.off };
                    moved = field.show(cx.ui, &mut v).changed;
                });
                self.end(cx, &at, &hit, moved.then_some(Edit::Vector { slot: slot.index, value: v }), of);
            }
        }
    }

    /// A picture, which of its images draws and how soft it is.
    fn picture(&mut self, cx: &mut Cx<'_, '_>, slot: Slot, (name, used): (&str, &str), (now, image, softness): (&str, i32, f32), of: Of) {
        let ui = cx.ui;
        let at = path(slot, "bitmap");
        let list = format!("##{at}-list");
        let known = cx.app.shown_tags().tags().iter().any(|t| t.group == words::BITM && t.name == now);
        let tip = Tip::new(name, "A picture the material reads").note(used).picture(self.thumbs.get(now).copied());
        let stands = cx.studio.tags.panel.stands(cx.app.shown_tags(), of.tag, &at);
        let (mut asked, mut picked) = (None, None);
        let hit = row(ui, of.wide, &Property { id: &at, tip, change: stands.change, was: &stands.was, value: now, off: of.off, ..Property::default() }, |w| {
            let field = TagField { id: &at, tip, icon: Icon::Picture, path: now, class: "bitm", missing: !now.is_empty() && !known, takes: &["bitm"], width: w, change: stands.change, off: of.off };
            ui.group(|| asked = field.show(ui));
            if asked == Some(TagHit::Pick) {
                self.pick.open(ui, &list);
            }
            picked = self.pick.show(ui, cx.app.shown_tags(), &list, &[words::BITM], now);
        });
        let to = match asked {
            Some(TagHit::Open) => {
                super::open_tag(cx.app, words::BITM, now, cx.actions);
                None
            }
            Some(TagHit::Clear) => Some(None),
            Some(TagHit::Drop(path)) => Some(Some(path)),
            _ => picked.map(Some),
        };
        let edit = to.map(|path| {
            let images = path.as_deref().map_or(1, |p| images(cx.app.shown_tags(), p));
            Edit::Bitmap { slot: slot.index, path, images }
        });
        self.end(cx, &at, &hit, edit, of);

        let has = if now.is_empty() { 1 } else { images(cx.app.shown_tags(), now) };
        if has > 1 {
            let at = path(slot, "image");
            let tip = Tip::new("Image", "Which of the picture's images it reads");
            let stands = cx.studio.tags.panel.stands(cx.app.shown_tags(), of.tag, &at);
            let mut n = image as f32;
            let mut moved = false;
            let hit = row(ui, of.wide, &Property { id: &at, tip, change: stands.change, was: &stands.was, off: of.off, ..Property::default() }, |w| {
                let last = f32::from(has - 1);
                moved = Number::new(&format!("{at}-n"), tip, w).ends([0.0, last]).step(0.1, 0).unit(&format!("of {}", has - 1)).change(stands.change).off(of.off).show(ui, &mut n);
            });
            self.end(cx, &at, &hit, moved.then(|| Edit::Image { slot: slot.index, image: n.round() as i32 }), of);
        }
        let at = path(slot, "lod_offset");
        let tip = Tip::new("Softness", "Above 0 it is softer far away, below 0 sharper");
        let stands = cx.studio.tags.panel.stands(cx.app.shown_tags(), of.tag, &at);
        let (mut levels, mut moved) = (softness, false);
        let hit = row(ui, of.wide, &Property { id: &at, tip, change: stands.change, was: &stands.was, off: of.off, ..Property::default() }, |w| {
            moved = Number::new(&format!("{at}-n"), tip, w).step(0.05, 2).unit("levels").change(stands.change).off(of.off).show(ui, &mut levels);
        });
        self.end(cx, &at, &hit, moved.then_some(Edit::Softness { slot: slot.index, levels }), of);
    }

    /// A curve and what moves along it.
    fn curve(&mut self, cx: &mut Cx<'_, '_>, shader: &ShaderTag, name: &str, index: usize, of: Of) {
        let ui = cx.ui;
        let at = curve_path(index);
        let shown = match shader.curve(index) {
            Ok(f) => curve_words(&f),
            Err(why) => why.to_string(),
        };
        let tip = Tip::new(name, "How its value goes from start to end. Press to draw it");
        let mut pressed = false;
        row(ui, of.wide, &Property { id: &at, tip, value: &shown, ..Property::default() }, |w| {
            pressed = Shown::new(&format!("{at}-curve"), tip, &shown, w).show(ui).clicked;
        });
        if pressed {
            match cx.studio.tags.panel.open_curve(cx.app.shown_tags(), of.tag, &at, name) {
                Ok(()) => cx.show_pane("curve"),
                Err(why) => cx.app.error(why),
            }
        }
        let Ok(driver) = shader.driver(index) else { return };
        let mut to = None;
        let tip = Tip::new("Moved by", "The time, over and over, or a value the object gives");
        row(ui, of.wide, &Property { id: &format!("{at}-by"), tip, off: of.off, ..Property::default() }, |w| {
            const WORDS: [&str; 2] = ["Time", "The object"];
            let on = usize::from(matches!(driver, Driver::Object { .. }));
            let mover = MOVER_W.min(w * 0.45);
            if let Some(n) = Combo::new(&format!("{at}-mover"), tip, WORDS[on], mover).off(of.off).choose(ui, &WORDS, on)
                && n != on
            {
                to = Some((false, if n == 0 { Driver::Time { seconds: 1.0 } } else { Driver::Object { function: FUNCTION.to_owned(), range: None } }));
            }
            ui.same_line_with_spacing(0.0, space::FIELD);
            let w = (w - mover - size::FIELD - 2.0 * space::FIELD).max(1.0);
            match &driver {
                Driver::Time { seconds } => {
                    let mut seconds = *seconds;
                    let tip = Tip::new("Every", "How long it takes from the curve's start to its end");
                    if Number::new(&format!("{at}-every"), tip, w).step(0.05, 2).unit("s").off(of.off).show(ui, &mut seconds) {
                        to = Some((true, Driver::Time { seconds: seconds.max(0.0) }));
                    }
                }
                Driver::Object { function, range } => {
                    let mut function = function.clone();
                    let tip = Tip::new("Value", "The object's own value by its name").note("shield_vitality, body_vitality, primary_ammunition");
                    if TextField::new(&format!("{at}-function"), tip, FUNCTION, w).off(of.off).show(ui, &mut function) && !function.trim().is_empty() {
                        to = Some((true, Driver::Object { function, range: range.clone() }));
                    }
                }
            }
            ui.same_line_with_spacing(0.0, space::FIELD);
            if Tool::new(&format!("{at}-stop"), Icon::Close, "Stop it", "It no longer moves: its own value draws").side(size::FIELD).off(of.off).show(ui) {
                cx.actions.push(once(of.tag, Edit::Stop { curve: index }));
            }
        });
        match to {
            Some((true, by)) => {
                let action = self.typed(of.tag, Edit::Drive { curve: index, by });
                cx.actions.push(action);
            }
            Some((false, by)) => cx.actions.push(once(of.tag, Edit::Drive { curve: index, by })),
            None => {}
        }
    }

    fn setting(&mut self, cx: &mut Cx<'_, '_>, setting: &Setting, of: Of) {
        let ui = cx.ui;
        let at = setting.path;
        let tip = Tip::new(setting.label, "One of the material's own settings").note(at);
        let stands = cx.studio.tags.panel.stands(cx.app.shown_tags(), of.tag, at);
        let mut to = None;
        let id = format!("material-{at}");
        let hit = row(ui, of.wide, &Property { id: at, tip, change: stands.change, was: &stands.was, off: of.off, ..Property::default() }, |w| match &setting.value {
            Plain::Number(v) => {
                let mut v = *v;
                if Number::new(&id, tip, w).step(0.01, 3).change(stands.change).off(of.off).show(ui, &mut v) {
                    to = Some(Plain::Number(v));
                }
            }
            Plain::Whole(v) => {
                let mut n = *v as f32;
                if Number::new(&id, tip, w).step(0.2, 0).change(stands.change).off(of.off).show(ui, &mut n) {
                    to = Some(Plain::Whole(n.round() as i64));
                }
            }
            Plain::Colour(c) => {
                let mut c = *c;
                if field::colour(ui, &id, tip, &mut c, w, stands.change, of.off) {
                    to = Some(Plain::Colour(c));
                }
            }
            Plain::Text(text) => {
                let mut text = text.clone();
                if TextField::new(&id, tip, "None", w).change(stands.change).off(of.off).show(ui, &mut text) {
                    to = Some(Plain::Text(text));
                }
            }
            Plain::Choice(on) => {
                let names: Vec<String> = choices(at).iter().map(|c| c.replace('_', " ")).collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let on = *on as usize;
                let shown = names.get(on).copied().unwrap_or("A choice with no name");
                if let Some(n) = Combo::new(&id, tip, shown, w).change(stands.change).off(of.off).choose(ui, &names, on) {
                    to = Some(Plain::Choice(n as u32));
                }
            }
            Plain::Flags(bits) => {
                let mut bits = *bits;
                let names: Vec<String> = choices(at).iter().map(|c| c.replace('_', " ")).collect();
                let list: Vec<Flag<'_>> = names.iter().enumerate().map(|(bit, name)| Flag { bit: bit as u32, name, does: "" }).collect();
                if flags(ui, &id, &mut bits, None, &list, w, None, of.off) {
                    to = Some(Plain::Flags(bits));
                }
            }
        });
        self.end(cx, at, &hit, to.map(|value| Edit::Setting { path: at.to_owned(), value }), of);
    }

    /// What a row asked: its edit, or its value back.
    fn end(&mut self, cx: &mut Cx<'_, '_>, path: &str, hit: &RowHit, edit: Option<Edit>, of: Of) {
        if let Some(edit) = edit {
            let action = self.typed(of.tag, edit);
            cx.actions.push(action);
        } else if hit.reset
            && let Some(action) = cx.studio.tags.panel.put_back(cx.app.shown_tags(), of.tag, path)
        {
            cx.actions.push(action);
        }
    }
}

/// One undo step of its own.
fn once(tag: TagId, edit: Edit) -> Action {
    Action::Material(MaterialAction::Tag { tag, edits: vec![edit], run: None })
}

/// The objects that have the material, and the template it is made from.
fn users(cx: &mut Cx<'_, '_>, shader: &ShaderTag, owners: &[(TagId, String, bool)]) {
    let ui = cx.ui;
    let go = |tag: TagId| Action::Navigate(NavAction::Go { tag, path: None, element: None });
    for (object, name, placed) in owners.iter().take(USERS) {
        let said = if *placed { "in this level" } else { "" };
        if Row::new(&format!("material-user-{:x}", object.0), words::leaf(name)).icon(Icon::Crate).note(said).does(name).show(ui).clicked {
            cx.actions.push(go(*object));
        }
    }
    if owners.is_empty() {
        super::node::words_in(ui, "No object of this level");
    } else if owners.len() > USERS {
        super::node::words_in(ui, &format!("and {} more", owners.len() - USERS));
    }
    let tip = Tip::new("Made from", "The template that says how its parts are drawn");
    Property { id: "material-template", tip, change: Change::None, ..Property::default() }.form(ui, |w, _| match shader.template_path() {
        Some(path) => {
            if Shown::new("material-template-open", tip, &path, w).show(ui).clicked {
                super::open_tag(cx.app, shader_edit::instance::STEM, &path, cx.actions);
            }
        }
        None => note(ui, "None"),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_goes_to_the_tag_and_back() {
        for argb in [0x80ff_4020, 0x0000_0000, 0xffff_ffff, 0x0102_0304] {
            let (c, a) = colour_of(argb);
            assert_eq!(argb_of(c, a), argb, "{argb:#x}");
        }
    }

    #[test]
    fn a_slot_is_where_tag_set_finds_it() {
        for (kind, part, read) in [(SlotKind::Bitmap, "bitmap", ReadKind::Bitmap), (SlotKind::Colour, "color", ReadKind::Colour), (SlotKind::Vector, "vector", ReadKind::Vector)] {
            assert_eq!(path(Slot::new(kind, 3), part), read.path(3));
        }
    }
}
