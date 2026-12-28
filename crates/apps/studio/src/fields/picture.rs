//! The picture a row of numbers opens under itself
//! (docs/apps/studio/field-pictures.md): a range on a bar, a cone, a
//! chance, a list's weights, a thing's times, and a point, a circle or a
//! box over the tag's own model. The `field-pictures` crate says which a
//! field has; [`crate::ui::kit::field_picture`] draws it. A drag writes the
//! same field the row does and is one step of undo.
//!
//! The model under a picture is drawn by the Tag screen
//! (`ui/screens/tag/ground.rs`), which has the renderer: a picture asks for
//! it ([`Pictures::asked`]) and is drawn alone until it is there.

use std::sync::Arc;

use dear_imgui_rs::{TextureId, Ui};
use field_pictures::bars::{self, Bar};
use field_pictures::{Kind as Shape, Number, Unit as Measure, centres, meaning, on_the_model, other_end, shares, solid};
use map::TagId;
use tags::defs::Unit;
use tags::registry::{Field, Hint, Kind, Layout};

use super::{Cx, RUN_GAP, Row, RowAt, row};
use crate::app::tag_doc::{ManyWrites, TagBytes, TagDoc};
use crate::app::{Action, TagAction, tag_api};
use crate::theme;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field_picture::{self as draw, Asked, Ground, Time};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Len, column_wide};
use crate::ui::kit::steer::Lens;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{disabled, text};

type V3 = [f32; 3];

/// The most of a thing's times on one line, and of a list's entries.
const MOST_TIMES: usize = 8;
const MOST_ENTRIES: u32 = 64;
const TICKS: f32 = 30.0;

/// The tag's model, drawn for a picture of `size`.
#[derive(Clone, Debug)]
pub(crate) struct ModelGround {
    pub tag: TagId,
    pub size: [f32; 2],
    /// The picture and what it is seen through, from its own top left; or
    /// why there is none.
    pub drawn: Result<(TextureId, Lens), String>,
}

/// What the panel keeps of its pictures.
#[derive(Debug, Default)]
pub(crate) struct Pictures {
    /// The field whose picture is open, by its path.
    pub open: Option<(TagId, String)>,
    /// A picture wants the model of a tag under it, so big.
    pub asked: Option<(TagId, [f32; 2])>,
    pub ground: Option<ModelGround>,
    /// A handle is held: the model stays as it was drawn.
    pub held: bool,
    /// The box a picture with no model shows, for the field at an address.
    bare: Option<(u32, V3, V3)>,
    /// One drag over several fields, as the undo knows it.
    run: u64,
}

/// A field of the element, as the pure crate reads it; none for one that
/// is not a run of floats with a name.
fn number(f: &Field) -> Option<Number<'_>> {
    let Kind::Float { count, hint } = f.kind else { return None };
    if !f.named || f.reserved || super::colour::form(f).is_some() {
        return None;
    }
    let unit = match f.unit {
        _ if hint == Hint::Angle && f.unit != Some(Unit::DegreesPerSecond) => Measure::Angle,
        Some(Unit::Degrees) => Measure::Angle,
        Some(Unit::DegreesPerSecond) => Measure::Turning,
        Some(Unit::Seconds) => Measure::Seconds,
        Some(Unit::Ticks) => Measure::Ticks,
        Some(Unit::Fraction) => Measure::Fraction,
        Some(Unit::WorldUnits) => Measure::Length,
        Some(_) => Measure::Other,
        None => Measure::None,
    };
    Some(Number { name: &f.name, count: count as usize, unit, ends: hint == Hint::Bounds || f.axes == ["min", "max"] })
}

fn beside<'f>(layout: &'f Layout, f: &Field, name: &str) -> Option<&'f Field> {
    layout.fields.iter().find(|g| g.name == name && g.section == f.section && g.offset != f.offset)
}

/// The field at the other end of `f`'s range or box, and whether `f` is the
/// upper of the two.
fn paired<'f>(layout: &'f Layout, f: &Field) -> Option<(&'f Field, bool)> {
    let (name, upper) = other_end(&f.name)?;
    beside(layout, f, &name).filter(|g| g.kind == f.kind && !g.reserved).map(|g| (g, upper))
}

/// Which picture field `f` of an element laid out as `layout` has. `entry`
/// is whether the element is one of a list.
pub(crate) fn shape(layout: &Layout, f: &Field, entry: bool) -> Option<Shape> {
    let n = number(f)?;
    match meaning(&n, entry) {
        // One corner of a box is no box.
        Some(Shape::Box) if n.count == 3 && !f.name.ends_with("extents") => paired(layout, f).map(|_| Shape::Box),
        None if n.count == 1 => paired(layout, f).map(|_| Shape::Range),
        kind => kind,
    }
}

/// The times drawn with `f`: those of its own part of the element.
fn times<'f>(layout: &'f Layout, f: &Field) -> Vec<&'f Field> {
    let all: Vec<&Field> = layout.fields.iter()
        .filter(|g| g.section == f.section && number(g).is_some_and(|n| meaning(&n, false) == Some(Shape::Times)))
        .collect();
    let own = all.iter().position(|g| g.offset == f.offset).unwrap_or(0);
    let from = own.saturating_sub(MOST_TIMES / 2).min(all.len().saturating_sub(MOST_TIMES));
    all.into_iter().skip(from).take(MOST_TIMES).collect()
}

/// The names of the fields the picture of `f` shows, `f` among them: what
/// is copied as one.
pub(crate) fn parts(layout: &Layout, f: &Field, entry: bool) -> Vec<String> {
    match shape(layout, f, entry) {
        Some(Shape::Times) => times(layout, f).into_iter().map(|g| g.name.clone()).collect(),
        Some(Shape::Range | Shape::Box) => {
            let mut out = vec![f.name.clone()];
            if let Some((other, upper)) = paired(layout, f).filter(|_| number(f).is_some_and(|n| n.count != 2 && n.count != 6)) {
                out.insert(usize::from(upper), other.name.clone());
                out.sort_by_key(|name| layout.fields.iter().position(|g| &g.name == name));
            }
            out
        }
        _ => vec![f.name.clone()],
    }
}

/// The floats at `address`.
fn floats(doc: &TagDoc, tag: TagId, address: u32, count: usize) -> Vec<f32> {
    let bytes = doc.read(tag, address, 4 * count as u32).unwrap_or_default();
    bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

fn three(v: &[f32]) -> Option<V3> {
    v.get(..3)?.try_into().ok()
}

fn bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// The entries of the list the element at `element` is in, by its path.
struct Listed {
    /// The list's path and the address of its pair.
    path: String,
    pair: u32,
    own: usize,
    /// Each entry's name and the address of its element.
    entries: Vec<(String, u32)>,
}

fn listed(doc: &TagDoc, tag: TagId, element: &str) -> Option<Listed> {
    let (path, index) = element.strip_suffix(']')?.rsplit_once('[')?;
    let (at, _, field) = tag_api::resolve(doc, tag, path).ok()?;
    let Kind::Block(child) = &field.kind else { return None };
    let pair = at + field.offset;
    let (n, first) = doc.block(tag, pair, child)?;
    let own: usize = index.parse().ok()?;
    if n > MOST_ENTRIES || own >= n as usize {
        return None;
    }
    let entries = (0..n).map(|i| {
        let at = first + i * child.size;
        (row::element_title(doc, tag, at, child).unwrap_or_else(|| format!("Entry {i}")), at)
    });
    Some(Listed { path: path.to_owned(), pair, own, entries: entries.collect() })
}

/// The place beside a field its picture's button has.
#[derive(Clone, Copy)]
pub(super) struct Button {
    /// What the field itself has of the width.
    pub width: f32,
    button: Area,
}

impl Cx<'_, '_> {
    fn in_list(&self) -> bool {
        self.prefix.ends_with("].")
    }

    /// The row's picture. A field with **Steer in 3D** has that: one
    /// picture is enough.
    pub(super) fn pictured(&self, layout: &Layout, r: &Row) -> Option<Shape> {
        if !self.form || self.steers(r) {
            return None;
        }
        shape(layout, r.field, self.in_list())
    }

    fn picture_open(&self, r: &Row) -> bool {
        self.st.pictures.open.as_ref().is_some_and(|(tag, path)| *tag == self.tag && *path == r.path)
    }

    /// Room for the button that opens the row's picture.
    pub(super) fn picture_room(&self, layout: &Layout, r: &Row, width: f32) -> Option<Button> {
        self.pictured(layout, r)?;
        let row = Area::here(self.ui, [width, size::field()]);
        let cells = row.columns(&[Len::REST, Len::Is(size::field())], RUN_GAP);
        Some(Button { width: cells[0].width().max(1.0), button: cells[1] })
    }

    /// The button, in a cell of its own: the field stays the last item.
    pub(super) fn picture_beside(&mut self, layout: &Layout, r: &Row, room: Button) {
        let Some(shape) = self.pictured(layout, r) else { return };
        let ui = self.ui;
        let open = self.picture_open(r);
        let does = if open { "Closes the picture under it" } else { "Opens it as a picture, to drag" };
        let mut pressed = false;
        room.button.overlay(ui, |cell| {
            pressed = Tool::new("field-picture", Icon::Picture, shape.words(), does).on(open).side(cell.width()).show(ui);
        });
        let last = self.st.cursor.last_part();
        if !room.button.is_empty() {
            self.part(r, last, room.button);
        }
        if pressed || (last > 0 && self.part_pressed(r) == Some(last)) {
            self.st.pictures.open = (!open).then(|| (self.tag, r.path.clone()));
        }
    }

    /// The numbers a row shows after its own: the other weights of a list.
    pub(super) fn picture_words(&self, layout: &Layout, r: &Row) -> Option<String> {
        if self.pictured(layout, r) != Some(Shape::Shares) {
            return None;
        }
        let list = listed(self.doc, self.tag, self.prefix.trim_end_matches('.'))?;
        let weights: Vec<f32> = list.entries.iter().filter_map(|(_, at)| floats(self.doc, self.tag, at + r.field.offset, 1).first().copied()).collect();
        (weights.len() == list.entries.len()).then(|| shares::others(&weights, list.own))
    }

    /// The bar a range is on, in the units the row shows.
    fn range_bar(&self, f: &Field, shown: &[f32]) -> Bar {
        let known = self.guide(f).filter(|g| g.fills()).and_then(|g| g.span).map(|(lo, hi, _)| (lo as f32, hi as f32));
        Bar::over(shown, known)
    }

    /// The thin track under the two boxes of a range.
    pub(super) fn range_track(&self, r: &Row, shown: &[f32], area: Area) {
        if let [lo, hi] = *shown
            && lo.is_finite()
            && hi.is_finite()
        {
            draw::track(area, [lo.min(hi), hi.max(lo)], self.range_bar(r.field, shown));
        }
    }

    /// The row's picture under it, while it is open.
    pub(super) fn picture_under(&mut self, at: u32, layout: &Arc<Layout>, r: &Row, place: RowAt) {
        if !self.picture_open(r) {
            return;
        }
        let Some(shape) = self.pictured(layout, r) else { return };
        let ui = self.ui;
        let tall = match shape {
            Shape::Times => draw::times_height(times(layout, r.field).len()),
            Shape::Shares => draw::shares_height(listed(self.doc, self.tag, self.prefix.trim_end_matches('.')).map_or(0, |l| l.entries.len())),
            _ => size::FIELD_PICTURE,
        };
        let off = disabled::off(ui, r.read_only);
        let mut said = shape.caption().to_owned();
        column_wide(ui, place.area.width(), |body| {
            let area = Area::here(ui, [body.width(), tall]);
            body.put(|_| {
                let _id = ui.push_id("picture");
                if let Some(why) = self.picture(at, layout, r, shape, area) {
                    said = why;
                }
            });
            body.band(size::form_row(), |line| {
                let ([x, y], _) = line.corners();
                text(ui, &theme::paint(), x, y, line.height(), line.width(), theme::DIM, &said);
            });
            body.space(space::GROUP);
        });
        off.end();
    }

    /// A handle's change: `writes` of the tag, one run of them a drag.
    fn picture_writes(&mut self, r: &Row, writes: Vec<(u32, Vec<f32>)>, held: bool, done: bool) {
        self.st.pictures.held = held;
        if r.read_only.is_some() {
            return;
        }
        match writes.as_slice() {
            [] => {}
            [(address, v)] => self.write(*address, bytes(v), &r.field.name),
            _ => {
                let writes: Vec<TagBytes> = writes.iter().map(|(a, v)| (self.tag, *a, bytes(v))).collect();
                let run = 0x7069_6374_0000_0000 | self.st.pictures.run & 0xffff_ffff;
                self.actions.push(Action::Tag(TagAction::WriteMany(ManyWrites { label: r.field.name.clone(), run, writes })));
            }
        }
        if done {
            self.st.pictures.run += 1;
            self.actions.push(Action::Tag(TagAction::Seal));
        }
    }

    /// What is under a point, a circle or a box, and why the model is not.
    fn ground(&mut self, r: &Row, area: Area, lo: V3, hi: V3) -> (Ground, Option<String>) {
        let pictures = &mut self.st.pictures;
        let mut why = None;
        let of_model = on_the_model(&r.field.name) && (self.prefix.is_empty() || r.field.name == "position_bounds");
        if of_model {
            pictures.asked = Some((self.tag, area.size()));
            match pictures.ground.as_ref().filter(|g| g.tag == self.tag && g.size == area.size()).map(|g| &g.drawn) {
                Some(Ok((picture, lens))) => {
                    let (min, max) = area.corners();
                    return (Ground { picture: Some(*picture), lens: Lens { min, max, ..*lens } }, None);
                }
                Some(Err(no)) => why = Some(format!("Drawn without its model: {no}")),
                None => {}
            }
        }
        // The frame of a bare picture stays while what it shows is in it, so
        // it does not move under a drag.
        let kept = pictures.bare.filter(|(a, l, h)| {
            *a == r.address && (pictures.held || (0..3).all(|i| l[i] <= lo[i] && h[i] >= hi[i] && h[i] - l[i] <= 8.0 * (hi[i] - lo[i]).max(0.25)))
        });
        let (_, l, h) = kept.unwrap_or_else(|| {
            let room = (0..3).map(|i| hi[i] - lo[i]).fold(0.0, f32::max).max(0.1) * 0.25;
            (r.address, lo.map(|v| v - room), hi.map(|v| v + room))
        });
        pictures.bare = Some((r.address, l, h));
        (Ground::bare(area, l, h), why)
    }

    /// Draw it and write what was dragged. A line in place of its caption.
    fn picture(&mut self, at: u32, layout: &Arc<Layout>, r: &Row, shape: Shape, area: Area) -> Option<String> {
        let ui: &Ui = self.ui;
        let (doc, tag, f) = (self.doc, self.tag, r.field);
        let count = number(f)?.count;
        let own = floats(doc, tag, r.address, count);
        if own.len() != count || own.iter().any(|v| !v.is_finite()) {
            self.st.pictures.held = false;
            return Some("One of its numbers is not a number, so there is nothing to draw".into());
        }
        match shape {
            Shape::Range => {
                let degrees = matches!(f.kind, Kind::Float { hint: Hint::Angle, .. });
                let shown = |v: f32| if degrees { v.to_degrees() } else { v };
                let stored = |v: f32| if degrees { v.to_radians() } else { v };
                let two = match own.as_slice() {
                    [a, b] => [(r.address, *a), (r.address + 4, *b)],
                    _ => {
                        let (other, upper) = paired(layout, f)?;
                        let there = (at + other.offset, *floats(doc, tag, at + other.offset, 1).first()?);
                        if upper { [there, (r.address, own[0])] } else { [(r.address, own[0]), there] }
                    }
                };
                let ends = two.map(|(_, v)| shown(v));
                let unit = self.guide(f).and_then(|g| g.word()).unwrap_or_default();
                let unit = if unit.is_empty() || unit.starts_with('\u{b0}') { unit.to_owned() } else { format!(" {unit}") };
                let backwards = ends[0] > ends[1];
                let sorted = [ends[0].min(ends[1]), ends[0].max(ends[1])];
                let asked = draw::range(ui, "range", area, sorted, self.range_bar(f, &sorted), &unit);
                let writes = match asked.to {
                    // Untouched numbers keep their bits, unless both change.
                    Some(to) if own.len() == 2 => vec![(r.address, [0, 1].map(|i| if to[i] == ends[i] { two[i].1 } else { stored(to[i]) }).to_vec())],
                    Some(to) => (0..2).filter(|i| to[*i] != ends[*i]).map(|i| (two[i].0, vec![stored(to[i])])).collect(),
                    None => Vec::new(),
                };
                self.picture_writes(r, writes, asked.held, asked.done);
                backwards.then(|| "The least is over the most. A drag puts them in order".to_owned())
            }
            Shape::Chance => {
                let words = bars::chance_sentence(&f.name, own[0]);
                let asked = draw::chance(ui, "chance", area, own[0], &words);
                self.one(r, asked);
                None
            }
            Shape::Cone => {
                let asked = draw::cone(ui, "cone", area, own[0]);
                self.one(r, asked);
                None
            }
            Shape::Times => self.time_line(at, layout, r, area),
            Shape::Shares => self.shares(r, area),
            Shape::Position => {
                let p = three(&own)?;
                let (ground, why) = self.ground(r, area, p.map(|v| v.min(0.0)), p.map(|v| v.max(0.0)));
                let asked = draw::point(ui, "point", area, &ground, p);
                let writes = asked.to.map(|to| (r.address, (0..3).map(|i| if to[i] == p[i] { own[i] } else { to[i] }).collect()));
                self.picture_writes(r, writes.into_iter().collect(), asked.held, asked.done);
                why
            }
            Shape::Radius => {
                let middle = centres(&f.name).iter().find_map(|name| beside(layout, f, name)).and_then(|g| three(&floats(doc, tag, at + g.offset, 3)));
                let c = middle.unwrap_or([0.0; 3]);
                let far = own[0].abs().max(0.05);
                let (ground, why) = self.ground(r, area, c.map(|v| v - far), c.map(|v| v + far));
                let asked = draw::round(ui, "radius", area, &ground, c, own[0].max(0.0));
                self.one(r, asked);
                why
            }
            Shape::Box => self.cube(at, layout, r, &own, area),
        }
    }

    fn one(&mut self, r: &Row, asked: Asked<f32>) {
        self.picture_writes(r, asked.to.map(|v| (r.address, vec![v])).into_iter().collect(), asked.held, asked.done);
    }

    fn cube(&mut self, at: u32, layout: &Layout, r: &Row, own: &[f32], area: Area) -> Option<String> {
        let (doc, tag, f) = (self.doc, self.tag, r.field);
        // A least and a most for each axis in one field, a size from its own
        // corner, or two fields with a corner each.
        let pair = (own.len() == 3).then(|| paired(layout, f)).flatten().map(|(g, upper)| (at + g.offset, upper));
        let (lo, hi) = match (own, pair) {
            ([x0, x1, y0, y1, z0, z1], _) => ([*x0, *y0, *z0], [*x1, *y1, *z1]),
            (_, Some((other, upper))) => {
                let (mine, there) = (three(own)?, three(&floats(doc, tag, other, 3))?);
                if upper { (there, mine) } else { (mine, there) }
            }
            _ => ([0.0; 3], three(own)?),
        };
        if solid::corners(lo, hi).iter().flatten().any(|v| !v.is_finite()) {
            return Some("One of its numbers is not a number, so there is nothing to draw".into());
        }
        let upper = own.len() == 3 && pair.is_none();
        let (ground, why) = self.ground(r, area, std::array::from_fn(|i| lo[i].min(hi[i])), std::array::from_fn(|i| hi[i].max(lo[i])));
        let asked = draw::cube(self.ui, "box", area, &ground, [lo, hi], upper);
        let writes = asked.to.map_or_else(Vec::new, |[a, b]| match pair {
            _ if own.len() == 6 => vec![(r.address, vec![a[0], b[0], a[1], b[1], a[2], b[2]])],
            Some((other, mine_upper)) => {
                let (low, high) = if mine_upper { (other, r.address) } else { (r.address, other) };
                [(low, a, lo), (high, b, hi)].into_iter().filter(|(_, now, was)| now != was).map(|(at, now, _)| (at, now.to_vec())).collect()
            }
            None => vec![(r.address, b.to_vec())],
        });
        self.picture_writes(r, writes, asked.held, asked.done);
        why
    }

    fn time_line(&mut self, at: u32, layout: &Layout, r: &Row, area: Area) -> Option<String> {
        let (doc, tag) = (self.doc, self.tag);
        let fields = times(layout, r.field);
        let per = |f: &Field| if f.unit == Some(Unit::Ticks) { TICKS } else { 1.0 };
        let labels: Vec<String> = fields.iter().map(|f| row::label(f)).collect();
        let all: Vec<Time<'_>> = fields.iter().zip(&labels)
            .map(|(f, label)| Time { label, name: &f.name, seconds: floats(doc, tag, at + f.offset, 1).first().map_or(0.0, |v| v / per(f)) })
            .collect();
        let asked = draw::time_line(self.ui, "times", area, &all);
        let writes = asked.to.map(|(n, v)| (at + fields[n].offset, vec![v * per(fields[n])]));
        self.picture_writes(r, writes.into_iter().collect(), asked.held, asked.done);
        let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
        (fields.len() > 1 && !field_pictures::times::follows(&names)).then(|| "Each from its own start: nothing here says which comes first".to_owned())
    }

    fn shares(&mut self, r: &Row, area: Area) -> Option<String> {
        let (doc, tag) = (self.doc, self.tag);
        let Some(list) = listed(doc, tag, self.prefix.trim_end_matches('.')) else {
            return Some("The list is too long to draw at once".into());
        };
        let weight = |at: u32| floats(doc, tag, at + r.field.offset, 1).first().copied().unwrap_or_default();
        let entries: Vec<(String, f32)> = list.entries.iter().map(|(name, at)| (name.clone(), weight(*at))).collect();
        let (asked, opened) = draw::whole(self.ui, "shares", area, &entries, list.own);
        let writes = asked.to.map_or_else(Vec::new, |(n, [a, b])| {
            [(n, a), (n + 1, b)].into_iter().map(|(n, v)| (list.entries[n].1 + r.field.offset, vec![v])).collect()
        });
        self.picture_writes(r, writes, asked.held, asked.done);
        if let Some(n) = opened {
            self.st.index.insert((tag, list.pair), n as u32);
            self.st.pictures.open = Some((tag, format!("{}[{n}].{}", list.path, r.path.rsplit('.').next().unwrap_or(&r.field.name))));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::registry::Registry;

    /// The builtin definitions' own fields, by the picture each has.
    #[test]
    fn the_fields_the_drawing_names_have_their_pictures() {
        let registry = Registry::builtin();
        let of = |group: &[u8; 4], block: Option<&str>, name: &str| {
            let root = registry.group(map::FourCC(*group)).expect("a layout");
            let layout = match block {
                Some(block) => match &root.fields.iter().find(|f| f.name == block).expect(block).kind {
                    Kind::Block(child) => child.clone(),
                    other => panic!("{block}: {other:?}"),
                },
                None => root.clone(),
            };
            let f = layout.fields.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("{name}"));
            shape(&layout, f, block.is_some())
        };
        assert_eq!(of(b"weap", None, "bounding_offset"), Some(Shape::Position));
        assert_eq!(of(b"weap", None, "bounding_radius"), Some(Shape::Radius));
        assert_eq!(of(b"weap", None, "autoaim_angle"), Some(Shape::Cone));
        assert_eq!(of(b"weap", None, "water_box_min"), Some(Shape::Box));
        assert_eq!(of(b"itmc", Some("entries"), "weight"), Some(Shape::Shares));
    }
}
