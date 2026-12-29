//! The globals by what each value does (docs/apps/studio/globals-editor.md):
//! which tag holds a value, what it is now and what it is everywhere else,
//! and the edits of it. The areas and their words are `game_values`'.

use std::collections::{BTreeMap, BTreeSet};

use game_values::areas::{self, Area, FALL_HURTS, FALL_KILLS, Home, JUMP, Title};
use game_values::difficulty;
use game_values::motion::{Fall, Landing, Refill, fall_edit};
use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Field, Kind};

use super::level_values::{FieldValues, Stamp};
use super::tag_doc::TagWrite;
use super::{App, TagAction, edit_lines, tag_api, tag_structure};
use crate::fields::row::disc_bytes;

const GLOBALS: [u8; 4] = *b"matg";

/// What the page shows.
#[derive(Default)]
pub struct Globals {
    /// The area in front; none for the first.
    pub area: Option<&'static str>,
    /// What the tree and the page are searched for.
    pub search: String,
    pub find: String,
    /// The groups that are open where they start folded, or the other way.
    pub flipped: BTreeSet<&'static str>,
    /// The element picked of each list.
    pub element: BTreeMap<&'static str, usize>,
    /// The difficulty row picked, by its field.
    pub row: Option<&'static str>,
    marks: Marks,
}

/// The level's own values and what is changed, in the tags the globals'
/// values are kept in, read again once one of them may differ.
#[derive(Default)]
struct Marks {
    of: Option<Stamp>,
    own: BTreeMap<(TagId, String), FieldValues>,
    changed: BTreeSet<(Home, String)>,
}

/// What a changed value was.
#[derive(Clone, Debug, PartialEq)]
pub struct Was {
    /// It is the open level's own, and not every level's.
    pub level: bool,
    /// `value` is the disc's.
    pub disc: bool,
    pub value: Value,
}

/// The two falls and the refills "What it comes to" draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Falls {
    pub now: Fall,
    pub disc: Fall,
}

/// Part `part` of a value of several numbers, or the whole of it.
fn part_of(value: Value, part: Option<u8>) -> Value {
    match (part, value) {
        (Some(part), Value::Array(list)) => list.get(usize::from(part)).cloned().unwrap_or(Value::Null),
        (_, value) => value,
    }
}

fn landing(path: &str, part: Option<u8>) -> Option<Landing> {
    match (path, part) {
        (FALL_HURTS, Some(0)) => Some(Landing::Hurts),
        (FALL_HURTS, Some(1)) => Some(Landing::Most),
        (FALL_KILLS, _) => Some(Landing::Kills),
        _ => None,
    }
}

/// The page a globals tag opens on.
fn first() -> &'static Area {
    areas::by_id(areas::FIRST).unwrap_or(&areas::PARTS[0].areas[0])
}

impl App {
    /// The area in front.
    pub fn globals_area(&self) -> &'static Area {
        self.globals.area.and_then(areas::by_id).unwrap_or_else(first)
    }

    /// The globals of the map the tags are of.
    pub fn globals_tag(&self) -> Result<TagId, String> {
        let doc = self.shown_tags();
        let picked = doc.selected.and_then(|id| doc.tag(id)).filter(|t| t.group.0 == GLOBALS);
        let tag = picked.or_else(|| doc.tags().iter().find(|t| t.group.0 == GLOBALS));
        tag.map(|t| t.id).ok_or_else(|| "Open a level first: its globals are in it".to_owned())
    }

    /// The tag the reference at `path` of `tag` names.
    fn globals_named(&self, tag: TagId, path: &str) -> Option<TagId> {
        let doc = self.shown_tags();
        let (at, _, f) = tag_api::resolve(doc, tag, path).ok()?;
        let raw = doc.read(tag, at + f.offset, 8)?;
        let id = TagId(u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]));
        doc.tag(id).map(|t| t.id)
    }

    /// The bodies players have on this level. The globals list one for each
    /// kind of player and name only those of the level: the campaign's Chief
    /// or Arbiter, or multiplayer's Chief and Elite.
    fn globals_bodies(&self, globals: TagId) -> Vec<TagId> {
        const LIST: &str = "player_representations";
        let kinds = tag_structure::list(self.shown_tags(), globals, LIST).map_or(0, |l| l.count);
        let mut bodies: Vec<TagId> = Vec::new();
        for body in (0..kinds).filter_map(|n| self.globals_named(globals, &format!("{LIST}[{n}].unit"))) {
            if !bodies.contains(&body) {
                bodies.push(body);
            }
        }
        if bodies.is_empty() {
            bodies.extend(self.globals_named(globals, "player_information[0].player_biped"));
        }
        bodies
    }

    /// The tag `home` is, or why it is not here. Of several it is the one
    /// whose values are shown.
    pub fn globals_home(&self, home: Home) -> Result<TagId, String> {
        Ok(self.globals_homes(home)?[0])
    }

    /// Every tag `home` is, at least one: a value of the players' body is
    /// written into each body they may have.
    pub fn globals_homes(&self, home: Home) -> Result<Vec<TagId>, String> {
        let globals = self.globals_tag()?;
        let tags: Vec<TagId> = match home {
            Home::Globals => vec![globals],
            Home::Multiplayer => self.globals_named(globals, "multiplayer_globals").into_iter().collect(),
            Home::Biped => self.globals_bodies(globals),
            Home::Model => {
                let mut models: Vec<TagId> = Vec::new();
                for model in self.globals_bodies(globals).into_iter().filter_map(|b| self.globals_named(b, "model")) {
                    if !models.contains(&model) {
                        models.push(model);
                    }
                }
                models
            }
            Home::Fall => self.globals_named(globals, "falling_damage[0].falling_damage").into_iter().collect(),
        };
        (!tags.is_empty()).then_some(tags).ok_or_else(|| {
            match home {
                Home::Globals => "This level has no globals",
                Home::Multiplayer => "This level has no multiplayer globals",
                Home::Biped => "The body players have is not in this level's file",
                Home::Model => "The model of the body players have is not in this level's file",
                Home::Fall => "The globals name no damage for a fall",
            }
            .to_owned()
        })
    }

    /// The field at `path` of `home`, and its element's address.
    pub fn globals_field(&self, home: Home, path: &str) -> Result<(TagId, u32, Field), String> {
        let tag = self.globals_home(home)?;
        let (at, _, field) = tag_api::resolve(self.shown_tags(), tag, path)?;
        Ok((tag, at, field))
    }

    /// The value there, as `tag.get` gives it: part `part` of it.
    pub fn globals_value(&self, home: Home, path: &str, part: Option<u8>) -> Result<Value, String> {
        let (tag, at, field) = self.globals_field(home, path)?;
        Ok(part_of(tag_api::value(self.shown_tags(), tag, at, &field), part))
    }

    /// The number there, as it is kept: an angle is in radians.
    pub fn globals_number(&self, home: Home, path: &str, part: Option<u8>) -> Option<f32> {
        self.globals_value(home, path, part).ok()?.as_f64().map(|v| v as f32)
    }

    /// How many elements the list at `path` has.
    pub fn globals_count(&self, home: Home, path: &str) -> usize {
        self.globals_home(home).ok().and_then(|tag| tag_structure::list(self.shown_tags(), tag, path).ok()).map_or(0, |l| l.count as usize)
    }

    /// What element `n` of `list` is called.
    pub fn globals_title(&self, list: &areas::List, n: usize) -> String {
        let number = || format!("{} {}", list.one, n + 1);
        match list.title {
            Title::Words(words) => words.get(n).map_or_else(number, |w| (*w).to_owned()),
            Title::Field(field) => {
                let value = self.globals_value(list.home, &format!("{}[{n}].{field}", list.path), None);
                let words = value.ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
                let leaf = words.rsplit(['\\', ':']).next().unwrap_or_default().replace('_', " ");
                if leaf.trim().is_empty() { number() } else { leaf }
            }
        }
    }

    /// What writing `value` there writes: one field, or for a fall's speed
    /// the speed and the drop it comes to.
    pub fn globals_writes(&self, home: Home, path: &str, part: Option<u8>, value: f32) -> Result<Vec<TagWrite>, String> {
        if !value.is_finite() {
            return Err("It takes a number".to_owned());
        }
        if home == Home::Globals
            && let Some(which) = landing(path, part)
        {
            let mut writes = Vec::new();
            for w in fall_edit(which, value).iter() {
                writes.extend(self.globals_write(home, w.path, w.part.map(|p| p as u8), &json!(w.value))?);
            }
            return Ok(writes);
        }
        let whole = matches!(self.globals_field(home, path)?.2.kind, Kind::Int { .. });
        let value = if whole { json!(value.round() as i64) } else { json!(value) };
        self.globals_write(home, path, part, &value)
    }

    /// The bytes of `value` at `path`, part `part` of it, for each tag
    /// `home` is.
    fn globals_write(&self, home: Home, path: &str, part: Option<u8>, value: &Value) -> Result<Vec<TagWrite>, String> {
        self.globals_homes(home)?.into_iter().map(|tag| self.globals_write_in(tag, path, part, value)).collect()
    }

    fn globals_write_in(&self, tag: TagId, path: &str, part: Option<u8>, value: &Value) -> Result<TagWrite, String> {
        let doc = self.shown_tags();
        if let Some(why) = doc.refusal(tag) {
            return Err(why.to_owned());
        }
        let mut whole = value.clone();
        if let Some(part) = part {
            let (at, _, field) = tag_api::resolve(doc, tag, path)?;
            whole = tag_api::value(doc, tag, at, &field);
            let at = whole.get_mut(usize::from(part)).ok_or_else(|| format!("{path} has no part {part}"))?;
            *at = value.clone();
        }
        match tag_api::set_field(doc, tag, path, &whole)? {
            TagAction::Write(w) => Ok(w),
            _ => Err(format!("{path} takes no plain value")),
        }
    }

    /// Write `value` there as one undo step.
    pub fn globals_set(&mut self, home: Home, path: &str, part: Option<u8>, value: &Value) -> Result<(), String> {
        let writes = match value.as_f64() {
            Some(v) => self.globals_writes(home, path, part, v as f32)?,
            None => self.globals_write(home, path, part, value)?,
        };
        let label = writes.first().map(|w| w.label.clone()).unwrap_or_default();
        self.tag_step(label, |app| writes.into_iter().try_for_each(|w| app.tag_edit(TagAction::Write(w))))
    }

    /// Put the value there back: as it is everywhere when it is the level's
    /// own, else as the disc has it. One undo step.
    pub fn globals_back(&mut self, home: Home, path: &str, part: Option<u8>) -> Result<(), String> {
        let tags = self.globals_homes(home)?;
        let mark = self.shown_tags().undo_len();
        let mut paths = vec![path.to_owned()];
        if home == Home::Globals
            && let Some(which) = landing(path, part)
        {
            paths = fall_edit(which, 0.0).iter().map(|w| w.path.to_owned()).collect();
        }
        for tag in tags {
            for path in &paths {
                if self.globals_own(tag, path).is_some() {
                    self.level_clear(tag, path)?;
                } else if let Some(action) = tag_api::reset_to(self.shown_tags(), tag, path, true)? {
                    self.tag_step(format!("{path} as the disc has it"), |app| app.tag_edit(action))?;
                }
            }
        }
        if self.shown_tags().undo_len() > mark + 1 {
            self.shown_tags_mut().squash(mark, format!("{path} put back"));
        }
        Ok(())
    }

    /// The level's own value of the field, when it has one.
    fn globals_own(&mut self, tag: TagId, path: &str) -> Option<&FieldValues> {
        self.read_marks();
        let line = self.level_line(tag, path)?;
        self.globals.marks.own.get(&(tag, line))
    }

    fn read_marks(&mut self) {
        let stamp = self.level_stamp();
        if self.globals.marks.of.as_ref() == Some(&stamp) {
            return;
        }
        let mut marks = Marks { of: Some(stamp), ..Marks::default() };
        for home in Home::ALL {
            let Ok(tag) = self.globals_home(home) else { continue };
            // With no level's name there is none of its own.
            for v in self.level_values(Some(tag)).unwrap_or_default().into_iter().filter(FieldValues::is_level) {
                marks.changed.insert((home, v.path.clone()));
                marks.own.insert((tag, v.path.clone()), v);
            }
            let lines = edit_lines::of_one(self.shown_tags(), tag);
            marks.changed.extend(lines.items.into_iter().filter(|i| !i.reset).map(|i| (home, i.line)));
        }
        self.globals.marks = marks;
    }

    /// What the value there was, when it is changed: `None` for one that is
    /// the disc's.
    pub fn globals_was(&mut self, home: Home, path: &str, part: Option<u8>) -> Option<Was> {
        let (tag, at, field) = self.globals_field(home, path).ok()?;
        let doc = self.shown_tags();
        let now = part_of(tag_api::value(doc, tag, at, &field), part);
        let disc = disc_bytes(doc, tag, at, &field).map(|b| part_of(tag_api::value_of(doc, tag, at, &field, &b), part));
        if let Some(own) = self.globals_own(tag, path) {
            let value = part_of(own.everywhere.clone()?, part);
            return (value != now).then(|| Was { level: true, disc: disc.as_ref() == Some(&value), value });
        }
        let value = disc.filter(|disc| *disc != now)?;
        Some(Was { level: false, disc: true, value })
    }

    /// How many values of `area` are changed.
    pub fn globals_changed(&mut self, area: &Area) -> usize {
        self.read_marks();
        // A fall's drop is written with its speed, and is not one more.
        self.globals.marks.changed.iter().filter(|(home, path)| area.holds(*home, path)).count()
    }

    fn globals_disc_number(&self, home: Home, path: &str, part: Option<u8>) -> Option<f32> {
        let (tag, at, field) = self.globals_field(home, path).ok()?;
        let doc = self.shown_tags();
        let bytes = disc_bytes(doc, tag, at, &field)?;
        part_of(tag_api::value_of(doc, tag, at, &field, &bytes), part).as_f64().map(|v| v as f32)
    }

    /// How high a player jumps comes of this speed.
    pub fn globals_jump(&self) -> Option<f32> {
        self.globals_number(Home::Biped, JUMP, None)
    }

    /// What a fall does, now and as the disc has it.
    pub fn globals_falls(&self) -> Option<Falls> {
        let of = |read: &dyn Fn(Home, &str, Option<u8>) -> Option<f32>| {
            Some(Fall {
                hurts: read(Home::Globals, FALL_HURTS, Some(0))?,
                most: read(Home::Globals, FALL_HURTS, Some(1))?,
                kills: read(Home::Globals, FALL_KILLS, None)?,
                damage: [read(Home::Fall, "damage_lower_bound", None)?, read(Home::Fall, "damage_upper_bound", Some(1))?],
            })
        };
        Some(Falls { now: of(&|h, p, n| self.globals_number(h, p, n))?, disc: of(&|h, p, n| self.globals_disc_number(h, p, n))? })
    }

    /// How the shield and the health fill again.
    pub fn globals_refills(&self) -> Option<[Refill; 2]> {
        let of = |field: &str| self.globals_number(Home::Model, &format!("new_damage_info[0].{field}"), None);
        Some([
            Refill { whole: of("maximum_shield_vitality")?, waits: of("shield_stun_time")?, takes: of("shield_recharge_time")? },
            Refill { whole: of("maximum_vitality")?, waits: of("stun_time")?, takes: of("recharge_time")? },
        ])
    }

    /// The four cells of a difficulty row.
    pub fn globals_four(&self, row: &difficulty::Row) -> Option<[f32; 4]> {
        let mut four = [0.0; 4];
        for (n, cell) in four.iter_mut().enumerate() {
            *cell = self.globals_number(Home::Globals, &row.path(n), None)?;
        }
        Some(four)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_falls_speeds_are_known_by_their_field_and_part() {
        assert_eq!(landing(FALL_HURTS, Some(0)), Some(Landing::Hurts));
        assert_eq!(landing(FALL_HURTS, Some(1)), Some(Landing::Most));
        assert_eq!(landing(FALL_KILLS, None), Some(Landing::Kills));
        assert_eq!(landing(areas::RUN, None), None);
    }

    #[test]
    fn a_part_is_taken_of_a_pair_alone() {
        assert_eq!(part_of(json!([1.0, 2.0]), Some(1)), json!(2.0));
        assert_eq!(part_of(json!(3.0), None), json!(3.0));
        assert_eq!(part_of(json!([1.0]), Some(4)), Value::Null);
    }

    #[test]
    fn with_no_level_open_it_says_to_open_one() {
        let app = App::new();
        assert_eq!(app.globals_home(Home::Biped).unwrap_err(), "Open a level first: its globals are in it");
        assert_eq!(app.globals_area().id, areas::FIRST);
    }
}
