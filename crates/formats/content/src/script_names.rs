//! The words compiled scripts hold for a level's things, by their names
//! (docs/tools/scenario-edit/scenario-editor.md, "Names").
//!
//! A script keeps a thing's place, never its text, so the source of one is
//! looked up again whenever it is compiled: by the editor, and by the build
//! of a package that has it (docs/tools/scenario-edit/level-document.md,
//! "The scripts"). Both ask [`ScriptNames`], so both get the same words.
use std::borrow::Cow;

use map::scenario_layout::{self as layout, BlockKind};

use crate::level_doc::encounters::{Encounters, lists};
use crate::level_doc::{Element, Level, shapes};

/// The salt of the engine's first device group datum. A script holds a
/// group's datum, not its index alone (V: every device group atom of
/// three retail levels; `h1_campaign::scripts::level`).
const DEVICE_GROUP_SALT: u32 = 0xe564;

/// The word for object name `index`.
pub const fn object(index: usize) -> u32 {
    0xffff_0000 | (index as u32 & 0xffff)
}

/// The word for trigger volume, squad or recording `index`.
pub const fn place(index: usize) -> u32 {
    index as u32 & 0xffff
}

/// The word for squad group `index`.
pub const fn squad_group(index: usize) -> u32 {
    0x4000_0000 | (index as u32 & 0xffff)
}

/// The word for device group `index`.
pub const fn device_group(index: usize) -> u32 {
    let index = index as u32 & 0xffff;
    ((DEVICE_GROUP_SALT + index) & 0xffff) << 16 | index
}

/// A word scripts read as a value, whatever has it for a name.
pub fn is_value(text: &str) -> bool {
    ["none", "true", "false"]
        .iter()
        .any(|w| text.eq_ignore_ascii_case(w))
}

/// What a level calls the things its scripts may name, each list in the
/// level's order. One with no name is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptNames<'a> {
    /// The object names, each with the type of the object it names; none for
    /// one that names nothing.
    pub objects: Vec<(Cow<'a, str>, Option<i16>)>,
    pub volumes: Vec<Cow<'a, str>>,
    pub squads: Vec<Cow<'a, str>>,
    pub squad_groups: Vec<Cow<'a, str>>,
    pub device_groups: Vec<Cow<'a, str>>,
    pub recordings: Vec<Cow<'a, str>>,
}

/// The place of the one name that is `token`.
fn only<'n>(names: impl Iterator<Item = &'n str>, token: &str) -> Option<usize> {
    let mut found = names
        .enumerate()
        .filter(|(_, name)| name.eq_ignore_ascii_case(token));
    let (at, _) = found.next()?;
    found.next().is_none().then_some(at)
}

fn texts<'n>(names: &'n [Cow<'_, str>]) -> impl Iterator<Item = &'n str> {
    names.iter().map(|n| &**n)
}

/// The 32 bytes of text at the start of `row`.
pub fn text32(row: &[u8]) -> &str {
    let text = row.get(..0x20).unwrap_or_default();
    let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
    std::str::from_utf8(&text[..end]).unwrap_or_default()
}

/// The name of a row of the encounters, which its element has as a label or,
/// for one that is no plain text, as its bytes.
fn label(e: &Element) -> &str {
    e.texts.get(&0).map_or_else(|| text32(&e.bytes), String::as_str)
}

impl<'a> ScriptNames<'a> {
    /// Those of `level`, with its `encounters` and the names of its
    /// `recordings`.
    pub fn of(level: &'a Level, encounters: &'a Encounters, recordings: &'a [String]) -> Self {
        let rows = |name: &str| {
            let at = shapes().iter().position(|s| s.name == name);
            at.and_then(|i| level.blocks.get(i))
                .map_or(&[][..], |b| b.elements.as_slice())
        };
        let entries = |name: &str| -> Vec<Cow<'a, str>> {
            let at = lists().iter().position(|l| l.shape.name == name);
            let rows = at.and_then(|i| encounters.lists.get(i));
            let rows = rows.map_or(&[][..], Vec::as_slice);
            rows.iter().map(|r| label(&r.element).into()).collect()
        };
        let object = |entry: &'a Vec<u8>| {
            let word = |at: usize| {
                let b = entry.get(at..at + 2)?;
                Some(i16::from_le_bytes([b[0], b[1]]))
            };
            let named = word(layout::OBJECT_NAME_PLACEMENT).is_some_and(|p| p >= 0);
            let ty = word(layout::OBJECT_NAME_TYPE).filter(|_| named);
            (text32(entry).into(), ty)
        };
        let volume = |e: &'a Element| e.texts.get(&0).map_or("", String::as_str).into();
        let groups = rows(BlockKind::DeviceGroups.name()).iter();
        Self {
            objects: level.names.iter().map(object).collect(),
            volumes: rows("trigger_volumes").iter().map(volume).collect(),
            squads: entries("squads"),
            squad_groups: entries("groups"),
            device_groups: groups.map(|e| text32(&e.bytes).into()).collect(),
            recordings: recordings.iter().map(|name| name.as_str().into()).collect(),
        }
    }

    /// The word a script's literal `token` of type `type_name` gets. `None`
    /// for a type this does not name, a name nothing has, one two things
    /// share, and an object of another type than the literal's. A squad's
    /// starting locations are not looked up: how a script spells one is not
    /// established.
    pub fn value(&self, type_name: &str, token: &str) -> Option<u32> {
        if is_value(token) || token.is_empty() {
            return None;
        }
        // The object types (the type table `0x00468630`) each name type
        // takes; none listed takes them all.
        let types: &[i16] = match type_name {
            "trigger_volume" => return only(texts(&self.volumes), token).map(place),
            "ai" => {
                let of = texts(&self.squads).chain(texts(&self.squad_groups));
                let at = only(of, token)?;
                return Some(match at.checked_sub(self.squads.len()) {
                    None => place(at),
                    Some(group) => squad_group(group),
                });
            }
            "device_group" => return only(texts(&self.device_groups), token).map(device_group),
            "cutscene_recording" => return only(texts(&self.recordings), token).map(place),
            "object_name" => &[],
            "unit_name" => &[0, 1],
            "vehicle_name" => &[1],
            "weapon_name" => &[2],
            "device_name" => &[7, 8, 9],
            "scenery_name" => &[6],
            _ => return None,
        };
        let named = self.objects.iter().enumerate().filter_map(|(i, (name, ty))| {
            let ty = (*ty)?;
            name.eq_ignore_ascii_case(token).then_some((i, ty))
        });
        let found: Vec<(usize, i16)> = named.collect();
        let [(at, ty)] = found[..] else { return None };
        (types.is_empty() || types.contains(&ty)).then(|| object(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> ScriptNames<'static> {
        ScriptNames {
            objects: vec![
                ("ghost".into(), Some(1)),
                ("Crate".into(), Some(11)),
                ("ghost".into(), None),
                ("twice".into(), Some(6)),
                ("twice".into(), Some(6)),
            ],
            volumes: vec!["".into(), "door".into()],
            squads: vec!["grunts".into(), "both".into()],
            squad_groups: vec!["covenant".into(), "both".into()],
            device_groups: vec!["lift".into(), "gate".into()],
            recordings: vec!["arrive".into(), "same".into(), "Same".into(), "fresh".into()],
        }
    }

    #[test]
    fn a_name_gives_the_word_a_script_holds() {
        let n = names();
        let is = |ty, token, word| assert_eq!(n.value(ty, token), word, "{ty} {token}");
        is("trigger_volume", "Door", Some(1));
        is("ai", "grunts", Some(0));
        is("ai", "covenant", Some(0x4000_0000));
        is("device_group", "gate", Some(0xe565_0001));
        is("cutscene_recording", "Fresh", Some(3));
        is("object_name", "crate", Some(0xffff_0001));
        // An entry that names nothing is not looked at.
        is("vehicle_name", "ghost", Some(0xffff_0000));
    }

    #[test]
    fn a_name_that_says_no_one_thing_gives_none() {
        let n = names();
        for (ty, token) in [
            ("trigger_volume", ""),
            ("trigger_volume", "none"),
            ("ai", "both"),
            ("cutscene_recording", "same"),
            ("object_name", "twice"),
            ("scenery_name", "crate"),
            ("sound", "ghost"),
        ] {
            assert_eq!(n.value(ty, token), None, "{ty} {token}");
        }
    }
}
