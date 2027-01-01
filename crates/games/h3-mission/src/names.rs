//! What a script can name in the level, and the value Halo 2 holds for it
//! (`docs/games/h1/campaign/scripts.md`, "Step 4").

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Seek};

use h1_store::Refs;
use h3_convert::scenario::folder_mark;
use h3_convert::scenario::squad_starts::{ride_name, rides};
use h3_convert::structure::key;
use h3_map::H3Map;
use h3_map::tag::Struct;
use map::FourCC;
use map::build::Block;
use tags::repo::TagKey;

use crate::blocks::{at, half, int, name32, name_in, put_rows, put3, rows, split, text};
use crate::cast::{Cast, DIFFICULTIES};
use crate::films::Films;
use crate::ground::{Points, Seats};
use crate::lines::Lines;
use crate::orders::Objectives;

/// Halo 2 reads an enum, or an index of a name, from the low half.
const HALF: u32 = 0xffff_0000;
/// A device group's value is its datum: the salt of row 0.
const DEVICE_GROUP: u32 = 0xe564;
/// The teams both games have, in their order.
const TEAMS: [&str; 9] =
    ["default", "player", "human", "covenant", "flood", "sentinel", "heretic", "prophet", "guilty"];
const MODEL_STATES: [&str; 5] = ["standard", "minor damage", "medium damage", "major damage", "destroyed"];
/// The scenario blocks whose rows can carry an object name and sit in an
/// editor folder.
const PLACED: [&str; 10] = [
    "scenery", "bipeds", "vehicles", "equipment", "weapons", "machines", "controls", "crates",
    "sound_scenery", "effect_scenery",
];
/// The tag groups a script's tag type can name.
fn groups(ty: &str) -> &'static [[u8; 4]] {
    match ty {
        "sound" => const { &[*b"snd!"] },
        "looping_sound" => const { &[*b"lsnd"] },
        "effect" => const { &[*b"effe"] },
        "damage" | "damage_effect" => const { &[*b"jpt!"] },
        "animation_graph" => const { &[*b"jmad"] },
        "render model" => const { &[*b"mode"] },
        "bitmap" => const { &[*b"bitm"] },
        "object_definition" => {
            const { &[*b"weap", *b"vehi", *b"bipd", *b"eqip", *b"scen", *b"bloc", *b"mach", *b"ctrl", *b"proj", *b"crea"] }
        }
        _ => &[],
    }
}

/// The name of a flag of ours that stands on a script point.
const ON_POINT: char = '@';

/// The level's names. The tags and the flags a script asks for are noted as
/// they are asked, to be written after.
#[derive(Default)]
pub struct Names {
    /// Every object name, and whether the level places it.
    pub objects: Vec<(String, bool)>,
    pub volumes: Vec<String>,
    pub flags: Vec<String>,
    pub cameras: Vec<String>,
    pub titles: Vec<String>,
    pub device_groups: Vec<String>,
    pub profiles: Vec<String>,
    /// Each editor folder, with the names of what is in it and how many
    /// more in it have none.
    pub folders: Vec<(String, Vec<String>, usize)>,
    /// The folders whose nameless objects the import gave a name that
    /// starts with [`folder_mark`].
    pub marked: BTreeSet<usize>,
    /// The empty vehicles of the squads, which the import placed.
    pub ridden: Vec<Ridden>,
    pub points: Points,
    pub seats: Seats,
    pub cast: Cast,
    pub objectives: Objectives,
    pub lines: Lines,
    pub films: Films,
    pub written: BTreeSet<TagKey>,
    pub prefix: String,
    pub(crate) asked_tags: RefCell<Vec<TagKey>>,
    pub(crate) asked_flags: RefCell<Vec<(usize, usize)>>,
    pub command_scripts: HashMap<String, u32>,
}

/// An empty vehicle a squad starts with.
#[derive(Clone, Debug, PartialEq)]
pub struct Ridden {
    /// The squad's row in Halo 3's scenario, and the start's name.
    pub squad: usize,
    pub start: String,
    pub object: String,
    pub place_on: u16,
}

/// The first of the values that stand for a tag until its reference is
/// written.
const TAG: u32 = 0xfb00_0000;

impl Names {
    pub fn read<R: Read + Seek>(map: &H3Map<R>, scenario: &Struct, root: &Block) -> Self {
        let named = |field: &str| {
            rows(scenario, field)
                .iter()
                .map(|r| map.string_id(int(r, "name") as u32).unwrap_or_default().to_owned())
                .collect::<Vec<_>>()
        };
        let texts = |field: &str| rows(scenario, field).iter().map(|r| text(r, "name")).collect::<Vec<_>>();
        let objects: Vec<_> =
            split(root, at::OBJECT_NAMES).iter().map(|o| (name_in(o, 0), half(o, 0x20) != u16::MAX)).collect();
        let mut folders: Vec<(String, Vec<String>, usize)> = texts("editor_folders").into_iter().map(|name| (name, Vec::new(), 0)).collect();
        for row in PLACED.iter().flat_map(|block| rows(scenario, block)) {
            let Ok(folder) = usize::try_from(int(row, "editor_folder_index")) else { continue };
            let Some((_, held, unnamed)) = folders.get_mut(folder) else { continue };
            let name = usize::try_from(int(row, "name_index")).ok().and_then(|n| objects.get(n));
            match name {
                Some((name, true)) => held.push(name.clone()),
                _ => *unnamed += 1,
            }
        }
        let mut marked = BTreeSet::new();
        for (i, (_, _, unnamed)) in folders.iter_mut().enumerate() {
            let mark = folder_mark(i);
            let named = objects.iter().filter(|(name, placed)| *placed && name.starts_with(&mark)).count();
            if named > 0 {
                marked.insert(i);
                *unnamed = unnamed.saturating_sub(named);
            }
        }
        let squads = rows(scenario, "squads");
        let ridden = rides(scenario).into_iter().enumerate().filter_map(|(i, ride)| {
            let object = ride_name(i);
            objects.iter().any(|(name, placed)| *placed && *name == object).then_some(())?;
            let [squad, team, start] = ride.at;
            let start = &rows(&rows(squads.get(squad)?, "fire_teams")[team], "starting_locations")[start];
            let start = map.string_id(int(start, "name") as u32).unwrap_or_default().to_owned();
            Some(Ridden { squad, start, object, place_on: ride.place_on })
        });
        let ridden = ridden.collect();
        Self {
            ridden,
            objects,
            volumes: named("trigger_volumes"),
            flags: named("cutscene_flags"),
            device_groups: texts("device_groups"),
            profiles: texts("player_starting_profile"),
            folders,
            marked,
            ..Self::default()
        }
    }

    pub fn object(&self, name: &str) -> Option<u32> {
        let i = self.objects.iter().position(|(n, _)| n.eq_ignore_ascii_case(name))?;
        self.objects[i].1.then_some(HALF | i as u32)
    }

    /// The flag that stands on a point, for the builtins of Halo 2 that take
    /// a flag where Halo 3's take a point.
    pub fn flag_on(&self, point: (usize, usize)) -> String {
        let mut asked = self.asked_flags.borrow_mut();
        if !asked.contains(&point) {
            asked.push(point);
        }
        format!("{ON_POINT}{}/{}", point.0, point.1)
    }

    fn flag(&self, name: &str) -> Option<u32> {
        let Some(point) = name.strip_prefix(ON_POINT) else { return place(&self.flags, name) };
        let (set, point) = point.split_once('/')?;
        let point = (set.parse().ok()?, point.parse().ok()?);
        let i = self.asked_flags.borrow().iter().position(|p| *p == point)?;
        Some((self.flags.len() + i) as u32)
    }

    fn tag(&self, ty: &str, name: &str) -> Option<u32> {
        let name = tag_path(name);
        let tag = groups(ty).iter().map(|&g| key(&self.prefix, FourCC(g), name)).find(|k| self.written.contains(k))?;
        let mut asked = self.asked_tags.borrow_mut();
        let i = asked.iter().position(|k| *k == tag).unwrap_or_else(|| {
            asked.push(tag);
            asked.len() - 1
        });
        Some(TAG + i as u32)
    }

    /// The empty vehicles of what a script calls by an AI's name: a start, a
    /// squad or a group.
    pub fn ridden(&self, name: &str) -> Vec<&Ridden> {
        if self.ridden.is_empty() {
            return Vec::new();
        }
        let start = name.split_once('/').map(|(_, start)| start);
        let squads = self.cast.units_of(name);
        let named = |r: &&Ridden| start.is_none_or(|start| r.start.eq_ignore_ascii_case(start));
        self.ridden.iter().filter(|r| squads.contains(&r.squad)).filter(named).collect()
    }

    /// The tag a value of [`Self::value`] stands for.
    pub fn tag_of(&self, value: u32) -> Option<TagKey> {
        self.asked_tags.borrow().get(value.checked_sub(TAG)? as usize).cloned()
    }

    /// The value Halo 2 holds for `name` where a value of type `ty` (by
    /// Halo 2's name for it) is wanted; `None` when the level has no such
    /// thing.
    pub fn value(&self, ty: &str, name: &str) -> Option<u32> {
        if name.is_empty() || name == "none" {
            // An empty string ID is nothing, and so is a run of no seats.
            return Some(if matches!(ty, "string_id" | "unit_seat_mapping") { 0 } else { u32::MAX });
        }
        match ty {
            "ai" => self.cast.value(name),
            // An order is only ever named by a script of ours, by its row.
            "ai_orders" => {
                let row: usize = name.strip_prefix('#')?.parse().ok()?;
                (row < self.objectives.orders).then_some(row as u32)
            }
            "object_name" | "unit_name" | "vehicle_name" | "weapon_name" | "device_name" | "scenery_name" => {
                self.object(name)
            }
            "trigger_volume" => place(&self.volumes, name),
            "cutscene_flag" => self.flag(name),
            "cutscene_camera_point" => place(&self.cameras, name),
            "cutscene_title" => place(&self.titles, name),
            "device_group" => place(&self.device_groups, name).map(|i| (DEVICE_GROUP + i) << 16 | i),
            "starting_profile" => place(&self.profiles, name),
            "point reference" => self.points.value(name),
            "unit_seat_mapping" => self.seats.value(name),
            "ai_command_script" => self.command_scripts.get(name).copied(),
            // Its text is written over the value ([`crate::script::install`]).
            "string_id" => Some(0),
            "navpoint" => (name == "default").then_some(0),
            "game_difficulty" => among(&DIFFICULTIES, name),
            "team" => among(&TEAMS, name),
            "model_state" => among(&MODEL_STATES, name),
            ty => self.tag(ty, name),
        }
    }

    /// Adds the flags that stand on points after the level's own.
    pub fn write_flags(&self, root: &mut Block) {
        let asked = self.asked_flags.borrow();
        if asked.is_empty() {
            return;
        }
        let mut flags = split(root, at::FLAGS);
        for &point in asked.iter() {
            let p = self.points.at(point);
            let mut b = Block::zeroed(at::FLAGS.1);
            name32(&mut b, 4, &self.points.name(point).replace('/', "_"));
            put3(&mut b, 0x24, p.position);
            b.put_f32(0x30, p.facing[0]).put_f32(0x34, p.facing[1]);
            flags.push(b);
        }
        put_rows(root, at::FLAGS, flags);
    }

    /// The references of every tag the scripts name, with each one's value.
    pub fn tag_ids(&self, refs: &mut Refs) -> BTreeMap<u32, (FourCC, map::TagId)> {
        let asked = self.asked_tags.borrow();
        asked.iter().enumerate().map(|(i, key)| (TAG + i as u32, (key.group, refs.id(key)))).collect()
    }
}

/// A tag's path as a script says it, without the kind some are said with
/// (`invented\boom.effect`).
pub fn tag_path(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((path, kind)) if !kind.contains('\\') => path,
        _ => name,
    }
}

/// The row of a name, or `#row` itself.
fn place(names: &[String], name: &str) -> Option<u32> {
    let row = match name.strip_prefix('#') {
        Some(row) => row.parse().ok().filter(|&r| r < names.len()),
        None => names.iter().position(|n| n.eq_ignore_ascii_case(name)),
    };
    row.map(|i: usize| i as u32)
}

fn among(names: &[&str], name: &str) -> Option<u32> {
    names.iter().position(|n| *n == name).map(|i| HALF | i as u32)
}

/// The name of an enum's value, where the source kept only its number.
pub fn enum_name(ty: &str, value: usize) -> Option<&'static str> {
    let names: &[&str] = match ty {
        "game_difficulty" => &DIFFICULTIES,
        "team" => &TEAMS,
        "model_state" => &MODEL_STATES,
        _ => return None,
    };
    names.get(value).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ground::{Point, PointSet};

    fn names() -> Names {
        Names {
            objects: vec![("crate_a".into(), true), ("crate_b".into(), false)],
            volumes: vec!["tv_hall".into(), "tv_hall".into()],
            flags: vec!["fl_gate".into()],
            device_groups: vec!["dg_lift".into(), "dg_lamp".into()],
            points: Points {
                before: 1,
                sets: vec![PointSet {
                    name: "ps".into(),
                    bsp: None,
                    flags: 0,
                    points: vec![Point { name: "p0".into(), position: [4.0, 5.0, 6.0], facing: [1.0, 0.0] }],
                }],
            },
            written: BTreeSet::from([TagKey::new(FourCC(*b"effe"), r"halo3\invented\boom")]),
            prefix: r"halo3\".into(),
            ..Names::default()
        }
    }

    #[test]
    fn each_type_has_its_own_value() {
        let n = names();
        assert_eq!(n.value("object_name", "Crate_A"), Some(0xffff_0000));
        assert_eq!(n.value("object_name", "crate_b"), None, "named, and not in the level");
        assert_eq!(n.value("trigger_volume", "tv_hall"), Some(0));
        assert_eq!(n.value("trigger_volume", "#1"), Some(1));
        assert_eq!(n.value("trigger_volume", "#2"), None);
        assert_eq!(n.value("device_group", "dg_lamp"), Some(0xe565 << 16 | 1));
        assert_eq!(n.value("team", "covenant"), Some(0xffff_0003));
        assert_eq!(n.value("game_difficulty", "heroic"), Some(0xffff_0002));
        assert_eq!(n.value("ai", "none"), Some(u32::MAX));
        assert_eq!(n.value("string_id", ""), Some(0));
        assert_eq!(n.value("style", "invented"), None);
    }

    #[test]
    fn a_tag_said_with_its_kind_is_the_same_tag() {
        assert_eq!(tag_path(r"invented\boom.effect"), r"invented\boom");
        assert_eq!(tag_path(r"invented.v2\boom"), r"invented.v2\boom");
    }

    #[test]
    fn a_tag_the_import_did_not_write_is_not_named() {
        let n = names();
        let boom = n.value("effect", r"Invented\Boom").unwrap();
        assert_eq!(n.tag_of(boom).unwrap().path, r"halo3\invented\boom");
        assert_eq!(n.value("effect", r"invented\other"), None);
        assert_eq!(n.value("sound", r"invented\boom"), None);
        assert_eq!(n.tag_ids(&mut Refs::new()).len(), 1);
    }

    #[test]
    fn a_point_gets_a_flag_when_one_is_asked_for() {
        let n = names();
        let flag = n.flag_on((0, 0));
        assert_eq!(n.flag_on((0, 0)), flag);
        assert_eq!(n.value("cutscene_flag", &flag), Some(1), "after the level's own");
        let mut root = Block::zeroed(0x400);
        put_rows(&mut root, at::FLAGS, vec![Block::zeroed(at::FLAGS.1)]);
        n.write_flags(&mut root);
        let flags = split(&root, at::FLAGS);
        assert_eq!(flags.len(), 2);
        assert_eq!(name_in(&flags[1], 4), "ps_p0");
        assert_eq!(flags[1].bytes[0x24..0x28], 4.0f32.to_le_bytes());
    }
}
