//! A plain value of an effect or a part of one in a row: a number, a few
//! of them, a choice, options, a colour or a tag. The same field draws an
//! effect's own (`effect_edit::Field`) and any other tag's, by its path.

use dear_imgui_rs::Ui;
use effect_edit::Plain;
use map::{FourCC, TagId};
use serde_json::{Value, json};
use tags::registry::{self, Hint, Kind};

use crate::app::{App, TagDoc, tag_api};
use crate::fields::row::is_angle;
use crate::fields::write_action;
use crate::ui::kit::button::check;
use crate::ui::kit::flags::{Flag, flags};
use crate::ui::kit::field::{self, Change, Combo, Number, TagField, TagHit, Vector};
use crate::ui::kit::form::{Property, RowHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::screens::parts::{open_tag, row};
use crate::ui::screens::pick::Pick;
use crate::ui::shell::Cx;
use crate::ui::tags::class;

/// The most a value's field takes of a form.
pub(super) const WIDE: f32 = crate::ui::kit::tokens::size::DIALOG_PREVIEW;

/// How a plain value is drawn.
#[derive(Clone, Copy)]
pub(in crate::ui::screens) struct Plainly<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub choices: &'a [&'a str],
    /// It is kept in radians.
    pub angle: bool,
    pub colour: bool,
    pub change: Change,
    pub off: Option<&'a str>,
}

/// The field, `w` wide: the value it was changed to.
pub(in crate::ui::screens) fn field(ui: &Ui, f: &Plainly<'_>, value: &Plain, w: f32) -> Option<Plain> {
    let w = w.min(WIDE);
    let (shown, kept): (fn(f32) -> f32, fn(f32) -> f32) = if f.angle { (f32::to_degrees, f32::to_radians) } else { (|v| v, |v| v) };
    let (unit, speed, places) = if f.angle { ("\u{b0}", 0.5, 1) } else { ("", 0.01, 3) };
    match value {
        Plain::Number(v) => {
            let mut now = shown(*v);
            let moved = Number::new(f.id, f.tip, w).step(speed, places).unit(unit).change(f.change).off(f.off).show(ui, &mut now);
            moved.then(|| Plain::Number(kept(now)))
        }
        Plain::Numbers(v) if f.colour && v.len() == 3 => {
            let mut c = [v[0], v[1], v[2]];
            field::colour(ui, f.id, f.tip, &mut c, w, f.change, f.off).then(|| Plain::Numbers(c.to_vec()))
        }
        Plain::Numbers(v) => {
            let mut now: Vec<f32> = v.iter().map(|v| shown(*v)).collect();
            let field = Vector { id: f.id, tip: f.tip, width: w, speed, decimals: places, unit, steers: false, change: f.change, off: f.off };
            // Two are the least and the most of one thing, but for a flare's
            // stretch, which is across and up.
            let hit = if now.len() == 2 && !f.id.contains("corona_scale") { field.ends(ui, &mut now) } else { field.show(ui, &mut now) };
            hit.changed.then(|| Plain::Numbers(now.into_iter().map(kept).collect()))
        }
        Plain::Whole(on) if !f.choices.is_empty() => {
            let at = usize::try_from(*on).unwrap_or(usize::MAX);
            let words = f.choices.get(at).copied().unwrap_or("A choice with no name");
            let to = Combo::new(f.id, f.tip, words, w).change(f.change).off(f.off).choose(ui, f.choices, at);
            to.map(|n| Plain::Whole(n as i64))
        }
        Plain::Whole(v) => {
            let mut now = *v as f32;
            let moved = Number::new(f.id, f.tip, w).step(0.2, 0).change(f.change).off(f.off).show(ui, &mut now);
            moved.then(|| Plain::Whole(now.round() as i64))
        }
        Plain::Flags(bits) => {
            let mut now = *bits;
            let list: Vec<Flag<'_>> = f.choices.iter().enumerate().map(|(bit, name)| Flag { bit: bit as u32, name, does: "" }).collect();
            if let [only] = list.as_slice() {
                let mut on = now & 1 != 0;
                let tip = Tip::new(only.name, f.tip.does);
                return check(ui, f.id, &tip, &mut on, f.change != Change::None, f.off).then_some(Plain::Flags(now ^ 1));
            }
            flags(ui, f.id, &mut now, None, &list, w, None, f.off).then_some(Plain::Flags(now))
        }
    }
}

/// A tag's field in a row: what is asked of it.
pub(in crate::ui::screens) struct TagRow<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    /// Its path; "" for none.
    pub now: &'a str,
    pub groups: &'a [FourCC],
    /// Where in the tag it is, for its mark of a change.
    pub path: &'a str,
    pub off: Option<&'a str>,
    /// Its list opens with this frame.
    pub ask: bool,
}

/// What a tag's row is asked: another tag, none, or its old one back.
pub(in crate::ui::screens) enum TagAsked {
    /// Of which group and at which path.
    To(FourCC, String),
    Clear,
    Reset,
}

impl TagRow<'_> {
    /// The row, on tag `of`.
    pub(super) fn show(&self, cx: &mut Cx<'_, '_>, of: TagId, pick: &mut Pick) -> Option<TagAsked> {
        let ui = cx.ui;
        let stands = cx.studio.tags.panel.stands(cx.app.shown_tags(), of, self.path);
        let mut asked = None;
        let p = Property { id: self.id, tip: self.tip, change: stands.change, was: &stands.was, value: self.now, off: self.off, ..Property::default() };
        let hit = row(ui, false, &p, |w| asked = self.control(cx, w, stands.change, pick));
        asked.or(hit.reset.then_some(TagAsked::Reset))
    }

    /// The field alone, `w` wide, for a page that lays its rows out itself.
    pub(in crate::ui::screens) fn control(&self, cx: &mut Cx<'_, '_>, w: f32, change: Change, pick: &mut Pick) -> Option<TagAsked> {
        let ui = cx.ui;
        let doc = cx.app.shown_tags();
        let here = group_of(doc, self.groups, self.now);
        let class = here.or(self.groups.first().copied()).unwrap_or(FourCC(*b"    "));
        let takes: Vec<String> = self.groups.iter().map(FourCC::to_string).collect();
        let takes: Vec<&str> = takes.iter().map(String::as_str).collect();
        let list = format!("##{}-list", self.id);
        let name = class.to_string();
        let field = TagField { id: self.id, tip: self.tip, icon: class::icon(class), path: self.now, class: &name, missing: !self.now.is_empty() && here.is_none(), takes: &takes, width: w, change, off: self.off };
        let mut asked = None;
        ui.group(|| asked = field.show(ui));
        if asked == Some(TagHit::Pick) || self.ask {
            pick.open(ui, &list);
        }
        let picked = pick.show(ui, doc, &list, self.groups, self.now);
        let to = |path: String| {
            let group = group_of(doc, self.groups, &path).unwrap_or(class);
            Some(TagAsked::To(group, path))
        };
        match (asked, picked) {
            (_, Some(path)) => to(path),
            (Some(TagHit::Drop(path)), _) => to(path),
            (Some(TagHit::Clear), _) => Some(TagAsked::Clear),
            (Some(TagHit::Open), _) => {
                open_tag(cx.app, class, self.now, cx.actions);
                None
            }
            _ => None,
        }
    }
}

/// Which of `groups` has a tag at `path` in the level. A field that names no
/// group takes any.
pub(in crate::ui::screens) fn group_of(doc: &TagDoc, groups: &[FourCC], path: &str) -> Option<FourCC> {
    let takes = |group: FourCC| groups.is_empty() || groups.iter().any(|g| *g == group || (*g == FourCC(*b"obje") && tags::object::is_object_group(group)));
    doc.tags().iter().find(|t| t.name.eq_ignore_ascii_case(path) && takes(t.group)).map(|t| t.group)
}

/// A value read from a tag by its path.
pub(in crate::ui::screens) enum Read {
    Plain(Plain),
    Tag(Vec<FourCC>, String),
}

pub(in crate::ui::screens) fn read(doc: &TagDoc, tag: TagId, path: &str) -> Option<(registry::Field, Read)> {
    let (at, _, f) = tag_api::resolve(doc, tag, path).ok()?;
    let raw = doc.read(tag, at + f.offset, f.kind.width())?;
    let float = |n: usize| raw.get(4 * n..4 * n + 4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let whole = |bytes: u8| raw.iter().take(usize::from(bytes)).rev().fold(0_u32, |n, b| n << 8 | u32::from(*b));
    let read = match &f.kind {
        Kind::Float { count: 1, .. } => Read::Plain(Plain::Number(float(0)?)),
        Kind::Float { count, .. } => Read::Plain(Plain::Numbers((0..*count as usize).map(float).collect::<Option<_>>()?)),
        Kind::Enum { bytes, .. } => Read::Plain(Plain::Whole(whole(*bytes).into())),
        Kind::Flags { bytes, .. } => Read::Plain(Plain::Flags(whole(*bytes))),
        Kind::Int { count: 1, .. } => Read::Plain(Plain::Whole(tag_api::value(doc, tag, at, &f).as_i64()?)),
        Kind::TagRef { groups } => {
            let id = TagId(u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]));
            // One that takes any tag stays with the kind it has: several kinds
            // may share a name.
            let here = doc.tag(id);
            let groups = if groups.is_empty() { here.map(|t| t.group).into_iter().collect() } else { groups.clone() };
            Read::Tag(groups, here.map_or_else(String::new, |t| t.name.clone()))
        }
        _ => return None,
    };
    Some((f, read))
}

pub(in crate::ui::screens) fn to_json(value: &Plain) -> Value {
    match value {
        Plain::Number(v) => json!(v),
        Plain::Whole(v) => json!(v),
        Plain::Numbers(v) => json!(v),
        // By number: a bit with no name has only that.
        Plain::Flags(v) => json!((0..u32::BITS).filter(|n| v >> n & 1 == 1).map(|n| format!("bit{n}")).collect::<Vec<_>>()),
    }
}

/// Writes `value` at `path`. A drag is one undo step until its field is
/// let go.
fn write(app: &mut App, tag: TagId, path: &str, value: &Value, actions: &mut Vec<crate::app::Action>) {
    match tag_api::set_field(app.shown_tags(), tag, path, value) {
        Ok(crate::app::TagAction::Write(w)) => actions.push(write_action(tag, w.address, w.bytes, &w.label)),
        Ok(other) => actions.push(crate::app::Action::Tag(other)),
        Err(why) => app.error(why),
    }
}

/// The value at `path` of `tag` in a row of its own, under `words`. Nothing
/// where the tag has no such field.
pub(super) fn by_path(cx: &mut Cx<'_, '_>, tag: TagId, pick: &mut Pick, path: &str, words: &str, does: &str) {
    let ui = cx.ui;
    let doc = cx.app.shown_tags();
    let Some((f, now)) = read(doc, tag, path) else { return };
    let off = doc.refusal(tag);
    let tip = Tip::new(words, does).note(path);
    let id = format!("effect-{path}");
    let value = match now {
        Read::Tag(groups, now) => {
            let asked = TagRow { id: &id, tip, now: &now, groups: &groups, path, off, ask: false }.show(cx, tag, pick);
            match asked {
                Some(TagAsked::To(group, path_to)) => return write(cx.app, tag, path, &json!(format!("{group}:{path_to}")), cx.actions),
                Some(TagAsked::Clear) => return write(cx.app, tag, path, &Value::Null, cx.actions),
                Some(TagAsked::Reset) => return back(cx, tag, path),
                None => return,
            }
        }
        Read::Plain(value) => value,
    };
    let names: Vec<String> = match &f.kind {
        Kind::Enum { values, .. } => values.iter().map(|v| said(v)).collect(),
        Kind::Flags { bits, bytes } => (0..usize::from(*bytes) * 8).map(|n| bits.get(n).filter(|b| *b != "_").map_or_else(String::new, |b| said(b))).collect(),
        _ => Vec::new(),
    };
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let colour = matches!(f.kind, Kind::Float { count: 3, hint: Hint::Colour });
    let stands = cx.studio.tags.panel.stands(doc, tag, path);
    let mut to = None;
    let p = Property { id: &id, tip, change: stands.change, was: &stands.was, off, ..Property::default() };
    let hit: RowHit = row(ui, false, &p, |w| {
        let id = format!("{id}-field");
        to = field(ui, &Plainly { id: &id, tip, choices: &names, angle: is_angle(&f), colour, change: stands.change, off }, &value, w);
    });
    match to {
        Some(to) => write(cx.app, tag, path, &to_json(&to), cx.actions),
        None if hit.reset => back(cx, tag, path),
        None => {}
    }
}

/// Puts the value at `path` back as it was.
pub(super) fn back(cx: &mut Cx<'_, '_>, tag: TagId, path: &str) {
    if let Some(action) = cx.studio.tags.panel.put_back(cx.app.shown_tags(), tag, path) {
        cx.actions.push(action);
    }
}

/// A name of a tag's definition as words.
pub(in crate::ui::screens) fn said(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// The icon of a kind of thing in an effect, for its rows.
pub(super) fn icon_of(kind: effect_edit::Kind) -> Icon {
    use effect_edit::Kind;
    match kind {
        Kind::Particles => Icon::Star,
        Kind::Sound => Icon::Sound,
        Kind::Light => Icon::Light,
        Kind::Flare => Icon::Sun,
        Kind::Decal => Icon::Decal,
        Kind::Object => Icon::Crate,
        Kind::Damage => Icon::Skull,
        Kind::LightVolume => Icon::Spot,
        Kind::Trail => Icon::Path,
        Kind::Beam => Icon::Curve,
        Kind::Push => Icon::Move,
        Kind::Other => Icon::Help,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_of_the_definition_is_said_in_words() {
        assert_eq!(said("violent_only"), "Violent only");
        assert_eq!(said(""), "");
    }

    #[test]
    fn a_plain_value_is_what_tag_set_takes() {
        assert_eq!(to_json(&Plain::Numbers(vec![0.5, 2.0])), json!([0.5, 2.0]));
        assert_eq!(to_json(&Plain::Whole(3)), json!(3));
        assert_eq!(to_json(&Plain::Flags(5)), json!(["bit0", "bit2"]));
    }
}
