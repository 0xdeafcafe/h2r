//! A material of the disc as a form (docs/apps/studio/design/material.md):
//! its pictures, colours and numbers, what moves them, its settings and
//! what has it. Each row is one of the document's edits.

use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::{TextureId, Ui};
use map::TagId;
use shader_edit::instance::{Driver, Edit, Lane, Named, Names, NodeId, Plain, Setting, ShaderTag, Slot, SlotKind, SlotValue, choices, curve_words, not_seen};

use super::disc::Disc;
use super::{preview, words};
use crate::app::material::MaterialAction;
use crate::app::shader::{ShaderRead, SlotKind as ReadKind};
use crate::app::Action;
use crate::ui::kit::button::Tool;
use crate::ui::kit::flags::{Flag, flags};
use crate::ui::kit::colour::{ColourField, Kept};
use crate::ui::kit::field::{self, Change, Combo, Number, Shown, TagField, TagHit, TextField, Vector, note};
use crate::ui::kit::form::{self, Property, RowHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Column, Dock, Edge, Len};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::picture_actions;
use crate::ui::screens::parts::{named as named_field, row, thumbnail};
use crate::ui::screens::pick::Pick;
use crate::ui::shell::Cx;
use crate::ui::tags::go_to_tag;

const SECTIONS: usize = 7;
/// The one of what is not known, which starts folded.
const UNKNOWN: usize = SECTIONS - 1;
/// Rows of the objects that have it before the rest are a count.
const USERS: usize = 12;
/// The object function a curve starts from when it is given one.
const FUNCTION: &str = "shield_vitality";

pub(super) struct Form {
    pick: Pick,
    open: [bool; SECTIONS],
    side_open: bool,
    run: u64,
    typing: bool,
    /// The slots whose seldom changed numbers were asked for.
    more: BTreeSet<Slot>,
    /// The pictures of its bitmaps that are ready, by path.
    pub thumbs: BTreeMap<String, TextureId>,
}

impl Default for Form {
    fn default() -> Self {
        let mut open = [true; SECTIONS];
        open[UNKNOWN] = false;
        Self { pick: Pick::default(), open, side_open: true, run: 0, typing: false, more: BTreeSet::new(), thumbs: BTreeMap::new() }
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

/// What is known of the material's slots.
#[derive(Clone, Copy)]
struct Source<'a> {
    shader: &'a ShaderTag,
    names: &'a Names,
    read: Option<&'a ShaderRead>,
}

/// The slots by where the form shows them.
#[derive(Debug, Default, PartialEq, Eq)]
struct Slots {
    pictures: Vec<Slot>,
    colours: Vec<Slot>,
    numbers: Vec<Slot>,
    unknown: Vec<Slot>,
}

impl Slots {
    /// Numbers that are a colour are with the colours, and a colour of
    /// which one number is read is with the numbers.
    fn of(shader: &ShaderTag, names: &Names) -> Self {
        let mut out = Self::default();
        for kind in [SlotKind::Bitmap, SlotKind::Colour, SlotKind::Vector] {
            for slot in (0..shader.slots(kind)).map(|n| Slot::new(kind, n)) {
                let list = match names.of(slot) {
                    Some(n) if n.known => match (kind, n.colour) {
                        (SlotKind::Bitmap, _) => &mut out.pictures,
                        (_, true) => &mut out.colours,
                        _ => &mut out.numbers,
                    },
                    _ => &mut out.unknown,
                };
                list.push(slot);
            }
        }
        out
    }
}

/// The numbers of a slot in a line.
struct Line<'a> {
    at: &'a str,
    /// What they are the numbers of.
    does: &'a str,
    /// They go from 0 to 1.
    amount: bool,
    change: Change,
    off: Option<&'a str>,
}

impl Line<'_> {
    /// `lanes` of `v` in `w` points, side by side where there is room.
    /// Returns whether a number changed and whether More was pressed.
    fn draw(&self, ui: &Ui, lanes: &[Lane], v: &mut [f32; 4], w: f32, more: Option<Tool<'_>>) -> (bool, bool) {
        let (mut moved, mut opened) = (false, false);
        let mut draw = |lane: &Lane, width: f32| {
            let id = format!("{}-{}", self.at, lane.at);
            let mut field = |width| {
                let number = Number::new(&id, Tip::new(lane.name, self.does), width).change(self.change).off(self.off);
                let number = if self.amount { number.ends([0.0, 1.0]).step(0.01, 2) } else { number.step(0.01, 3) };
                moved |= number.show(ui, &mut v[lane.at]);
            };
            // One alone has the row's own name.
            if lanes.len() == 1 { field(width) } else { named_field(ui, lane.name, width, field) }
        };
        let numbers = lanes.len();
        let field = if numbers == 1 { Len::REST } else { Len::at_least(size::COMBO_MIN) };
        let mut cells = vec![field; numbers];
        let tool = Len::Is(size::field());
        if more.is_some() {
            cells.push(tool);
        }
        let fits = layout::solve(&cells, w, space::WORD).iter().take(numbers).all(|&(_, width)| width >= size::COMBO_MIN);
        if numbers == 1 || fits {
            layout::across(ui, [w, size::field()], &cells, space::WORD, |n, cell| {
                if let Some(lane) = lanes.get(n) {
                    draw(lane, cell.width());
                } else if let Some(more) = &more {
                    opened = more.side(cell.width()).show(ui);
                }
            });
        } else {
            layout::column_wide(ui, w, |column| {
                column.gap(space::FIELD);
                for (n, lane) in lanes.iter().enumerate() {
                    column.put(|width| {
                        if let Some(more) = more.as_ref().filter(|_| n == 0) {
                            layout::across(ui, [width, size::field()], &[Len::REST, tool], space::FIELD, |part, cell| {
                                if part == 0 {
                                    draw(lane, cell.width());
                                } else {
                                    opened = more.side(cell.width()).show(ui);
                                }
                            });
                        } else {
                            draw(lane, width);
                        }
                    });
                }
            });
        }
        (moved, opened)
    }
}

/// What a slot is that has one number of a way: the way's name, and which
/// of its numbers.
fn way(named: &Named) -> Option<(&str, &'static str)> {
    let [_] = named.lanes[..] else { return None };
    let (name, part) = named.name.rsplit_once(", ")?;
    let part = ["Across", "Up", "Out"].into_iter().find(|p| p.eq_ignore_ascii_case(part))?;
    Some((name, part))
}

/// `list` in the form's rows: the slots of one way are in a row together,
/// across first, where the first of them is.
fn rows(names: &Names, list: &[Slot]) -> Vec<Vec<Slot>> {
    let of = |slot: Slot| names.of(slot).and_then(way);
    let mut out: Vec<Vec<Slot>> = Vec::new();
    for &slot in list {
        let same = |row: &&mut Vec<Slot>| of(slot).is_some_and(|(name, part)| of(row[0]).is_some_and(|(n, _)| n == name) && row.iter().all(|s| of(*s).is_none_or(|(_, p)| p != part)));
        match out.iter_mut().find(same) {
            Some(row) => row.push(slot),
            None => out.push(vec![slot]),
        }
    }
    let rank = |slot: &Slot| of(*slot).map(|(_, part)| ["Across", "Up", "Out"].iter().position(|p| *p == part));
    out.iter_mut().filter(|row| row.len() > 1).for_each(|row| row.sort_by_key(rank));
    out
}

/// The numbers few change, and the others.
fn split(lanes: &[Lane]) -> (Vec<Lane>, Vec<Lane>) {
    let (rest, main): (Vec<Lane>, Vec<Lane>) = lanes.iter().copied().partition(|l| l.name.starts_with("Shift ") || l.name.starts_with("Slant"));
    if main.is_empty() { (main, rest) } else { (rest, main) }
}

/// A colour's row, with how much of it where the material reads that.
/// What was asked of the row, and whether the colour was changed.
fn colour(cx: &mut Cx<'_, '_>, at: &str, (named, used): (&Named, &str), c: &mut [f32; 3], much: Option<&mut f32>, of: Of) -> (RowHit, bool) {
    let ui = cx.ui;
    let tip = Tip::new(&named.name, "A colour the material reads").note(used);
    let said = words::hex(*c);
    let stands = cx.studio.tags.panel.stands(cx.app.shown_tags(), of.tag, at);
    let was = was_hex(&stands.was);
    let mut moved = false;
    let hit = row(ui, of.wide, &Property { id: at, tip, change: stands.change, was: &was, value: &said, off: of.off, ..Property::default() }, |w| {
        let field = ColourField::new(at, tip, w, Kept::Screen).change(stands.change).off(of.off);
        moved = match much {
            Some(a) => {
                let mut all = [c[0], c[1], c[2], *a];
                let changed = field.show(ui, &mut all).changed;
                let [r, g, b, much] = all;
                (*c, *a) = ([r, g, b], much);
                changed
            }
            None => field.show(ui, c).changed,
        };
    });
    (hit, moved)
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

/// What a colour was, as its field writes one: the tag has it as one number,
/// or as each part from 0 to 1.
fn was_hex(was: &str) -> String {
    if let Ok(argb) = was.parse::<u32>() {
        return words::hex(colour_of(argb).0);
    }
    let parts: Vec<f32> = was.split(", ").map_while(|v| v.parse().ok()).collect();
    match parts[..] {
        [r, g, b] | [r, g, b, _] => words::hex([r, g, b]),
        _ => was.to_owned(),
    }
}

/// Where in the material a slot is read, in words for its tooltip.
fn used(read: Option<&ShaderRead>, slot: Slot) -> String {
    let kind = match slot.kind {
        SlotKind::Bitmap => ReadKind::Bitmap,
        SlotKind::Colour => ReadKind::Colour,
        SlotKind::Vector => ReadKind::Vector,
    };
    let Some(slot) = read.and_then(|r| r.slots(kind).get(slot.index)) else { return String::new() };
    let by = match slot.used_by.as_slice() {
        [] => return "Nothing reads it near by".to_owned(),
        [one] => format!("Used by {}", one.text()),
        [one, rest @ ..] => format!("Used by {} and {} more", one.text(), rest.len()),
    };
    // The Preview is of the surface in a light.
    ShaderRead::unseen(slot, true).map_or(by.clone(), |why| format!("{why}. {by}"))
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
        let from = Source { shader, names: &disc.names, read: disc.read.as_ref().and_then(|r| r.as_ref().ok()) };
        let Slots { pictures, colours, numbers, unknown: slots } = Slots::of(shader, &disc.names);
        let mut shows = self.open;
        form::form(ui, "material-disc-form", || {
            let lists = [(&pictures, "Pictures"), (&colours, "Colours"), (&numbers, "Numbers")];
            for (n, (list, title)) in lists.into_iter().enumerate() {
                if list.is_empty() {
                    continue;
                }
                form::section(ui, &format!("material-{title}"), title, &list.len().to_string(), &mut shows[n], || {
                    for group in rows(from.names, list) {
                        match group[..] {
                            [slot] => self.slot(cx, from, slot, of),
                            _ => self.ways(cx, from, &group, of),
                        }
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
            let count = slots.len() + unknown.len();
            if count > 0 {
                form::section(ui, "material-unknown", "Not known", &count.to_string(), &mut shows[UNKNOWN], || {
                    for slot in &slots {
                        self.slot(cx, from, *slot, of);
                    }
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
        let from = Source { shader, names: &disc.names, read: disc.read.as_ref().and_then(|r| r.as_ref().ok()) };
        let Some((picked, name, description)) = disc.picked() else {
            super::node::words_in(ui, "Pick a node to see its values");
            return;
        };
        for (id, name, value) in [("material-disc-name", "Name", name), ("material-disc-about", "What it does", description)] {
            let tip = Tip::new(name, "A description of the selected node");
            Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
                Shown::new(id, tip, value, w).show(ui);
            });
        }
        let has_values = matches!(picked, NodeId::Slot(_) | NodeId::Curve(_) | NodeId::Shader);
        if has_values {
            form::band(ui, "material-disc-values", "Values", "", &mut self.side_open);
            if !self.side_open {
                return;
            }
        }
        match picked {
            NodeId::Slot(slot) => self.slot(cx, from, *slot, of),
            NodeId::Curve(index) => self.curve(cx, shader, disc.moved(*index), *index, of),
            NodeId::Shader => {
                for setting in shader.settings() {
                    self.setting(cx, &setting, of);
                }
            }
            _ => {}
        }
    }

    fn slot(&mut self, cx: &mut Cx<'_, '_>, from: Source<'_>, slot: Slot, of: Of) {
        let (Some(value), Some(named)) = (from.shader.value(slot), from.names.of(slot)) else { return };
        let used = used(from.read, slot);
        match value {
            SlotValue::Bitmap { path, image, softness } => self.picture(cx, slot, (named, &used), (path.as_deref().unwrap_or(""), image, softness), of),
            SlotValue::Colour(argb) => {
                let (mut c, mut a) = colour_of(argb);
                if named.colour {
                    let much = named.lanes.iter().any(|l| l.at == 3).then_some(&mut a);
                    let (hit, moved) = colour(cx, &path(slot, "color"), (named, &used), &mut c, much, of);
                    self.end(cx, &path(slot, "color"), &hit, moved.then(|| Edit::Colour { slot: slot.index, argb: argb_of(c, a) }), of);
                } else {
                    // One of its four alone is a number from 0 to 1.
                    let mut v = [c[0], c[1], c[2], a];
                    self.numbers(cx, slot, (named, &used), &mut v, of);
                }
            }
            SlotValue::Vector(mut v) => {
                if named.colour {
                    let [r, g, b, a] = &mut v;
                    let mut c = [*r, *g, *b];
                    let much = named.lanes.iter().any(|l| l.at == 3).then_some(a);
                    let at = path(slot, "vector");
                    let (hit, moved) = colour(cx, &at, (named, &used), &mut c, much, of);
                    (*r, *g, *b) = (c[0], c[1], c[2]);
                    self.end(cx, &at, &hit, moved.then_some(Edit::Vector { slot: slot.index, value: v }), of);
                } else {
                    self.numbers(cx, slot, (named, &used), &mut v, of);
                }
            }
        }
    }

    /// The numbers of a slot, each by its name. What few change, where a
    /// picture starts and its slant, is a line of its own that shows when
    /// it is not 0 or was asked for.
    fn numbers(&mut self, cx: &mut Cx<'_, '_>, slot: Slot, (named, used): (&Named, &str), v: &mut [f32; 4], of: Of) {
        let ui = cx.ui;
        let part = if slot.kind == SlotKind::Colour { "color" } else { "vector" };
        let at = path(slot, part);
        let (rest, main) = split(&named.lanes);
        let opened = self.more.contains(&slot);
        let shows = !rest.is_empty() && (opened || rest.iter().any(|l| v[l.at] != 0.0));
        let does = if named.known { "Numbers the material reads" } else { "Four numbers the material reads: what they do is not known" };
        let tip = Tip::new(&named.name, does).note(used);
        let said = v.map(words::number).join(" ");
        let stands = cx.studio.tags.panel.stands(cx.app.shown_tags(), of.tag, &at);
        let (mut moved, mut more) = (false, false);
        let line = Line { at: &at, does: &named.name, amount: slot.kind == SlotKind::Colour, change: stands.change, off: of.off };
        let hit = row(ui, of.wide, &Property { id: &at, tip, change: stands.change, was: &stands.was, value: &said, off: of.off, ..Property::default() }, |w| {
            if named.lanes.is_empty() {
                moved = Vector { id: &at, tip, width: w, speed: 0.01, decimals: 3, unit: "", steers: false, change: stands.change, off: of.off }.show(ui, v).changed;
                return;
            }
            let asks = !rest.is_empty() && !shows;
            let names = rest.iter().map(|l| l.name.to_lowercase()).collect::<Vec<_>>().join(", ");
            let id = format!("{at}-more");
            let does = format!("Shows {names}");
            let tool = asks.then(|| Tool::new(&id, Icon::More, "More", &does));
            layout::column_wide(ui, w, |column| {
                column.gap(space::FIELD);
                (moved, more) = column.put(|w| line.draw(ui, &main, v, w, tool));
                if shows {
                    moved |= column.put(|w| line.draw(ui, &rest, v, w, None).0);
                }
            });
        });
        if more {
            self.more.insert(slot);
        }
        let edit = moved.then(|| match slot.kind {
            SlotKind::Colour => Edit::Colour { slot: slot.index, argb: argb_of([v[0], v[1], v[2]], v[3]) },
            _ => Edit::Vector { slot: slot.index, value: *v },
        });
        self.end(cx, &at, &hit, edit, of);
    }

    /// A way that is a number each of several slots, in one row.
    fn ways(&mut self, cx: &mut Cx<'_, '_>, from: Source<'_>, slots: &[Slot], of: Of) {
        let parts: Vec<(Slot, usize, [f32; 4], String)> = slots
            .iter()
            .filter_map(|&slot| match from.shader.value(slot)? {
                SlotValue::Vector(v) => Some((slot, from.names.of(slot)?.lanes.first()?.at, v, path(slot, "vector"))),
                _ => None,
            })
            .collect();
        let Some((name, at)) = slots.first().and_then(|s| way(from.names.of(*s)?)).map(|(name, _)| name).zip(parts.first().map(|p| &p.3)) else { return };
        let lanes: Vec<Lane> = slots.iter().filter_map(|s| way(from.names.of(*s)?)).zip(0..).map(|((_, name), at)| Lane { at, name }).collect();
        let mut v = [0.0; 4];
        parts.iter().zip(&mut v).for_each(|((_, lane, value, _), v)| *v = value[*lane]);
        let was = v;
        let used = used(from.read, slots[0]);
        let tip = Tip::new(name, "Numbers the material reads").note(&used);
        let stands: Vec<_> = parts.iter().map(|p| cx.studio.tags.panel.stands(cx.app.shown_tags(), of.tag, &p.3)).collect();
        // The row is marked as the most of them.
        let most = [Change::Level, Change::Everywhere].into_iter().find_map(|c| stands.iter().find(|s| s.change == c));
        let (change, before) = most.map_or((Change::None, ""), |s| (s.change, s.was.as_str()));
        let said = v[..parts.len().min(4)].iter().map(|n| words::number(*n)).collect::<Vec<_>>().join(" ");
        let line = Line { at, does: name, amount: false, change, off: of.off };
        let ui = cx.ui;
        let hit = row(ui, of.wide, &Property { id: at, tip, change, was: before, value: &said, off: of.off, ..Property::default() }, |w| {
            line.draw(ui, &lanes, &mut v, w, None);
        });
        for (n, (slot, lane, mut value, at)) in parts.iter().cloned().enumerate().take(4) {
            let edit = (v[n] != was[n]).then(|| {
                value[lane] = v[n];
                Edit::Vector { slot: slot.index, value }
            });
            self.end(cx, &at, &hit, edit, of);
        }
    }

    /// A picture: itself, small, beside the tag it is, which of its images
    /// draws and which of its smaller copies is loaded.
    fn picture(&mut self, cx: &mut Cx<'_, '_>, slot: Slot, (named, used): (&Named, &str), (now, image, softness): (&str, i32, f32), of: Of) {
        let ui = cx.ui;
        let places = [path(slot, "bitmap"), path(slot, "image"), path(slot, "lod_offset")];
        let [at, image_at, soft_at] = &places;
        let list = format!("##{at}-list");
        let known = cx.app.shown_tags().tags().iter().any(|t| t.group == words::BITM && t.name == now);
        let does = if named.does.is_empty() { "A picture the material reads" } else { named.does };
        let small = self.thumbs.get(now).copied();
        let tip = Tip::new(&named.name, does).note(used).picture(small);
        let stands = places.each_ref().map(|p| cx.studio.tags.panel.stands(cx.app.shown_tags(), of.tag, p));
        // The row is marked as the most of its three.
        let most = [Change::Level, Change::Everywhere].into_iter().find_map(|c| stands.iter().find(|s| s.change == c));
        let (change, was) = most.map_or((Change::None, ""), |s| (s.change, s.was.as_str()));
        let has = if now.is_empty() { 1 } else { cx.app.image_count(now) };
        let (mut asked, mut picked, mut made) = (None, None, None);
        let (mut n, mut levels) = (image as f32, softness);
        let (mut other, mut softer) = (false, false);
        let hit = row(ui, of.wide, &Property { id: at, tip, change, was, value: now, off: of.off, ..Property::default() }, |w| {
            let thumb_height = size::field() + space::FIELD + size::field();
            let make = !now.is_empty() && image >= 0;
            let picture = |area: Area| {
                let mut dock = Dock::new(ui, area);
                dock.gap(space::FIELD);
                let maker = (make && area.width() >= size::TOOL + size::TOOL)
                    .then(|| dock.cut(Edge::Right, Len::Is(size::TOOL)));
                let pressed = dock.fill(|area| thumbnail(ui, &format!("{at}-thumb"), &tip, small, preview::SMALL, area.size())).unwrap_or(false);
                if let Some(maker) = maker {
                    maker.draw(ui, |_| {
                        let target = picture_actions::bitmap_for(cx.app, now, image as usize);
                        let focused = picture_actions::tool(ui, &format!("{at}-maker"), size::TOOL, &target, cx.actions);
                        made = Some((target, focused));
                    });
                }
                pressed
            };
            let mut fields = |column: &mut Column<'_>, pressed, beside| {
                column.gap(space::FIELD);
                column.put(|w| {
                    let field = TagField { id: at, tip, icon: Icon::Picture, path: now, class: "bitm", missing: !now.is_empty() && !known, takes: &["bitm"], width: w, change: stands[0].change, off: of.off };
                    ui.group(|| asked = field.show(ui));
                    if asked == Some(TagHit::Pick) || pressed && of.off.is_none() {
                        self.pick.open(ui, &list);
                    }
                    picked = self.pick.show(ui, cx.app.shown_tags(), &list, &[words::BITM], now);
                });
                let last = has - 1;
                let mut image = |width| named_field(ui, "Image", width, |w| {
                    let tip = Tip::new("Image", "Which of the picture's images it reads");
                    other = Number::new(image_at, tip, w).ends([0.0, f32::from(last)]).step(0.1, 0).unit(&format!("of {last}")).change(stands[1].change).off(of.off).show(ui, &mut n);
                });
                let mut softness = |width| named_field(ui, "Loads smaller by", width, |w| {
                    let tip = Tip::new("Loads smaller by", "How many sizes smaller a copy of the picture the Xbox loads from the same distance").note("The preview has every size, so it looks the same");
                    softer = Number::new(soft_at, tip, w).step(0.05, 2).unit("levels").change(stands[2].change).off(of.off).show(ui, &mut levels);
                });
                if has > 1 && beside {
                    column.put(|w| layout::across(ui, [w, size::field()], &[Len::REST; 2], space::WORD, |n, cell| {
                        if n == 0 { image(cell.width()) } else { softness(cell.width()) }
                    }));
                } else {
                    if has > 1 {
                        column.put(image);
                    }
                    column.put(softness);
                }
            };
            let cells = [Len::Is(size::COMBO_MIN), Len::at_least(size::LIST_SIDE_MIN)];
            let side_by_side = of.wide && layout::solve(&cells, w, space::WORD)[1].1 >= size::LIST_SIDE_MIN;
            if side_by_side {
                let mut dock = Dock::new(ui, Area::here(ui, [w, thumb_height]));
                dock.gap(space::WORD);
                let pressed = dock.left(cells[0], picture).unwrap_or(false);
                dock.fill(|area| layout::column_wide(ui, area.width(), |column| fields(column, pressed, true)));
            } else {
                layout::column_wide(ui, w, |column| {
                    column.gap(space::FIELD);
                    let pressed = column.band(thumb_height, picture).unwrap_or(false);
                    fields(column, pressed, false);
                });
            }
        });
        if let Some((target, focused)) = made {
            picture_actions::remember(cx.app, target, focused);
        }
        let to = match asked {
            Some(TagHit::Open) => {
                super::open_tag(cx.app, words::BITM, now, cx.actions);
                None
            }
            Some(TagHit::Clear) => Some(None),
            Some(TagHit::Drop(path)) => Some(Some(path)),
            _ => picked.map(Some),
        };
        let edits = [
            to.map(|path| {
                let images = path.as_deref().map_or(1, |p| cx.app.image_count(p));
                Edit::Bitmap { slot: slot.index, path, images }
            }),
            other.then(|| Edit::Image { slot: slot.index, image: n.round() as i32 }),
            softer.then_some(Edit::Softness { slot: slot.index, levels }),
        ];
        for ((place, stands), edit) in places.iter().zip(&stands).zip(edits) {
            // The mark puts back each of them that was changed.
            let hit = RowHit { reset: hit.reset && stands.change != Change::None, ..RowHit::default() };
            self.end(cx, place, &hit, edit, of);
        }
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
            pressed = Shown::opens(&format!("{at}-curve"), tip, &shown, w).show(ui).clicked;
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
            let cells = [
                Len::Part { share: 0.45, least: 0.0, most: size::FACT_LABEL[1] },
                Len::REST,
                Len::Is(size::field()),
            ];
            layout::across(ui, [w, size::field()], &cells, space::FIELD, |part, cell| match part {
                0 => {
                    let width = cell.width();
                    if let Some(n) = Combo::new(&format!("{at}-mover"), tip, WORDS[on], width).off(of.off).choose(ui, &WORDS, on)
                        && n != on
                    {
                        to = Some((false, if n == 0 { Driver::Time { seconds: 1.0 } } else { Driver::Object { function: FUNCTION.to_owned(), range: None } }));
                    }
                }
                1 => {
                    let width = cell.width();
                    match &driver {
                        Driver::Time { seconds } => {
                            let mut seconds = *seconds;
                            let tip = Tip::new("Every", "How long it takes from the curve's start to its end");
                            if Number::new(&format!("{at}-every"), tip, width).step(0.05, 2).unit("s").off(of.off).show(ui, &mut seconds) {
                                to = Some((true, Driver::Time { seconds: seconds.max(0.0) }));
                            }
                        }
                        Driver::Object { function, range } => {
                            let mut function = function.clone();
                            let tip = Tip::new("Value", "The object's own value by its name").note("shield_vitality, body_vitality, primary_ammunition");
                            if TextField::new(&format!("{at}-function"), tip, FUNCTION, width).off(of.off).show(ui, &mut function) && !function.trim().is_empty() {
                                to = Some((true, Driver::Object { function, range: range.clone() }));
                            }
                        }
                    }
                }
                _ => {
                    if Tool::new(&format!("{at}-stop"), Icon::Close, "Stop it", "It no longer moves: its own value draws").side(cell.width()).off(of.off).show(ui) {
                        cx.actions.push(once(of.tag, Edit::Stop { curve: index }));
                    }
                }
            });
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
        let tip = Tip::new(setting.label, setting.does).note(at);
        let stands = cx.studio.tags.panel.stands(cx.app.shown_tags(), of.tag, at);
        let mut to = None;
        let id = format!("material-{at}");
        let hit = row(ui, of.wide, &Property { id: at, tip, change: stands.change, was: &stands.was, off: of.off, ..Property::default() }, |w| {
            match &setting.value {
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
            }
            // Changed, and the picture beside it is as it was: say why.
            if stands.change != Change::None && let Some(why) = not_seen(at) {
                layout::column_wide(ui, w, |under| {
                    under.space(space::icon());
                    under.put(|w| crate::ui::kit::words::paragraph(ui, why, t::DIM, w));
                });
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
    for (object, name, placed) in owners.iter().take(USERS) {
        let said = if *placed { "in this level" } else { "" };
        if Row::new(&format!("material-user-{:x}", object.0), words::leaf(name)).icon(Icon::Crate).note(said).does(name).show(ui).clicked {
            go_to_tag(cx.app, *object, cx.actions);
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
            if Shown::opens("material-template-open", tip, &path, w).show(ui).clicked {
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
    fn what_a_colour_was_is_said_as_its_field_says_it() {
        assert_eq!(was_hex("11966815"), words::hex(colour_of(0x00b6_995f).0));
        assert_eq!(was_hex("1, 0, 0, 1"), words::hex([1.0, 0.0, 0.0]));
        assert_eq!(was_hex(""), "");
    }

    #[test]
    fn where_a_picture_starts_is_out_of_the_way() {
        let lane = |at, name| Lane { at, name };
        let tiling = [lane(0, "Across"), lane(1, "Down"), lane(2, "Shift across"), lane(3, "Shift down")];
        let (rest, main) = split(&tiling);
        assert_eq!((rest, main), (tiling[2..].to_vec(), tiling[..2].to_vec()));
        let row = [lane(0, "Scale"), lane(1, "Slant down"), lane(3, "Shift")];
        let (rest, main) = split(&row);
        assert_eq!((rest, main), (vec![row[1]], vec![row[0], row[2]]));
        // Nothing but them is not out of the way.
        assert_eq!(split(&tiling[2..]), (Vec::new(), tiling[2..].to_vec()));
    }

    #[test]
    fn a_way_that_is_a_slot_to_a_number_is_known_by_its_name() {
        let named = |name: &str, lanes: &[usize]| Named { name: name.to_owned(), known: true, does: "", colour: false, lanes: lanes.iter().map(|&at| Lane { at, name: "" }).collect() };
        assert_eq!(way(&named("Way of the main light, across", &[0])), Some(("Way of the main light", "Across")));
        assert_eq!(way(&named("Way of the main light, out", &[2])), Some(("Way of the main light", "Out")));
        assert_eq!(way(&named("Way of the second light", &[0, 1, 2])), None);
        assert_eq!(way(&named("Base tiling, across", &[0, 1, 3])), None, "a row of a tiling has its own");
        assert_eq!(way(&named("Tint, head on", &[3])), None);
    }

    #[test]
    fn a_slot_is_where_tag_set_finds_it() {
        for (kind, part, read) in [(SlotKind::Bitmap, "bitmap", ReadKind::Bitmap), (SlotKind::Colour, "color", ReadKind::Colour), (SlotKind::Vector, "vector", ReadKind::Vector)] {
            assert_eq!(path(Slot::new(kind, 3), part), read.path(3));
        }
    }
}
