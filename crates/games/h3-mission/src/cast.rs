//! Every squad group, squad, fireteam and start of a mission, whatever
//! script places them, as Halo 2's squads.
//!
//! A Halo 3 squad holds fireteams, each with its own count and its own
//! starts; a Halo 2 squad has one count over all its starts. So each
//! fireteam is a squad, and a squad of several is also a squad group of its
//! own name: what a script does to the name reaches all of them.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use h1_store::Refs;
use h3_convert::scenario::squad_starts::stands;
use h3_convert::structure::key;
use h3_map::H3Map;
use h3_map::tag::Struct;
use map::FourCC;
use map::build::Block;
use tags::repo::TagKey;

use crate::blocks::{at, extend_palette, floats, index, int, name32, put_rows, put3, rows, text};
use crate::losses::Losses;
use crate::{Result, invalid};

const CHAR: FourCC = FourCC(*b"char");
const VEHI: FourCC = FourCC(*b"vehi");
const WEAP: FourCC = FourCC(*b"weap");

/// The difficulties of `place_on`, in bit order. No bit is all of them.
pub const DIFFICULTIES: [&str; 4] = ["easy", "normal", "heroic", "legendary"];
const NORMAL: u16 = 1 << 1;
const LEGENDARY: u16 = 1 << 3;

/// How a script's AI value says what it names (`docs/games/h1/campaign/scripts.md`,
/// "Step 4"): a squad is its bare index.
const GROUP: u32 = 0x4000_0000;
const START: u32 = 0xc000_0000;

#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub name: String,
    pub position: [f32; 3],
    pub facing: [f32; 2],
    pub flags: u32,
    pub place_on: u16,
    pub character: TagKey,
    pub primary: Option<TagKey>,
    pub secondary: Option<TagKey>,
    pub vehicle: Option<TagKey>,
    pub seat: u16,
    pub swarm: u16,
    pub variant: String,
    pub vehicle_variant: String,
    pub distance: f32,
    pub movement: u16,
    /// The command script it runs when it is placed.
    pub script: Option<String>,
}

/// One Halo 2 squad: a fireteam.
#[derive(Clone, Debug, PartialEq)]
pub struct Squad {
    pub name: String,
    /// Its squad group, by index in [`Cast::groups`].
    pub parent: Option<usize>,
    pub flags: u32,
    pub team: u16,
    pub count: u16,
    pub upgrade: u16,
    pub grenades: u16,
    pub zone: i16,
    pub place_on: u16,
    pub starts: Vec<Start>,
}

/// One Halo 3 squad: what an objective hands from task to task.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unit {
    pub name: String,
    /// Its fireteams, by index in [`Cast::squads`].
    pub squads: Vec<usize>,
    /// The squad group it is in, not the one made of its fireteams.
    pub parent: Option<usize>,
    /// The objective it belongs to until a script says another.
    pub objective: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub parent: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cast {
    pub groups: Vec<Group>,
    pub squads: Vec<Squad>,
    /// Halo 3's squads, in the mission's order.
    pub units: Vec<Unit>,
    /// Each Halo 3 squad's own, by its name in lower case.
    pub fireteams: BTreeMap<String, Vec<usize>>,
    /// The Halo 3 squads the level places by itself as it starts.
    pub at_start: Vec<String>,
}

/// The tag a palette's row names, if this import wrote it.
struct Palettes<'a, R> {
    map: &'a H3Map<R>,
    scenario: &'a Struct,
    written: &'a BTreeSet<TagKey>,
    prefix: &'a str,
}

/// What a row asks for from a palette.
enum Pick {
    /// The row leaves it to the fireteam, or the fireteam to no one.
    Unset,
    Found(TagKey),
    /// Its tag did not convert.
    Lost(String),
}

impl<R: Read + Seek> Palettes<'_, R> {
    fn pick(&self, row: &Struct, field: &str, block: &str, tag: &str, group: FourCC) -> Pick {
        let palette = rows(self.scenario, block);
        let Some(i) = index(row, field, palette.len()) else { return Pick::Unset };
        let path = palette[i].tag_ref(tag).and_then(|r| self.map.tag_name(r.datum));
        let Some(path) = path else { return Pick::Lost(format!("{block} row {i}")) };
        let key = key(self.prefix, group, path);
        if !self.written.contains(&key) {
            return Pick::Lost(key.to_string());
        }
        Pick::Found(key)
    }

    /// The start's own, else its fireteam's.
    fn either(&self, start: &Struct, team: &Struct, field: &str, block: &str, tag: &str, group: FourCC) -> Pick {
        match self.pick(start, field, block, tag, group) {
            Pick::Unset => self.pick(team, field, block, tag, group),
            picked => picked,
        }
    }

    fn string(&self, row: &Struct, field: &str) -> String {
        let id = row.int(field).unwrap_or(0) as u32;
        self.map.string_id(id).unwrap_or_default().to_owned()
    }

    fn start(&self, start: &Struct, team: &Struct, losses: &mut Losses) -> Option<Start> {
        let Some((position, facing)) = stands(self.scenario, start) else {
            losses.add("a start rides a giant, which Halo 2's squads have no frame for: left out");
            return None;
        };
        let character = match self.either(start, team, "character_type_index", "character_palette", "character", CHAR) {
            Pick::Found(key) => key,
            // An empty vehicle, which is placed as one ([`crate::names::Ridden`]).
            Pick::Unset if [start, team].iter().any(|row| int(row, "vehicle_type_index") != -1) => return None,
            Pick::Unset => {
                losses.add("a start names no character: left out");
                return None;
            }
            Pick::Lost(tag) => {
                losses.add(format!("{tag} is not converted: the starts that need it are left out"));
                return None;
            }
        };
        let vehicle = match self.either(start, team, "vehicle_type_index", "vehicle_palette", "vehicle", VEHI) {
            Pick::Found(key) => Some(key),
            Pick::Unset => None,
            Pick::Lost(tag) => {
                losses.add(format!("{tag} is not converted: the starts in one are left out"));
                return None;
            }
        };
        let mut weapon = |field| match self.either(start, team, field, "weapon_palette", "weapon", WEAP) {
            Pick::Found(key) => Some(key),
            Pick::Unset => None,
            Pick::Lost(tag) => {
                losses.add(format!("{tag} is not converted: its bearer has the character's own weapon"));
                None
            }
        };
        let (primary, secondary) = (weapon("initial_weapon_index"), weapon("initial_secondary_weapon_index"));
        if int(start, "initial_equipment_index") != -1 || int(team, "initial_equipment_index") != -1 {
            losses.add("a start carries equipment, which Halo 2's actors do not use");
        }
        let vehicle_variant = match self.string(start, "vehicle_variant_name") {
            own if own.is_empty() => self.string(team, "vehicle_variant_name"),
            own => own,
        };
        let script = [start, team].into_iter().map(|row| text(row, "placement_script_name")).find(|s| !s.is_empty());
        Some(Start {
            name: self.string(start, "name"),
            position,
            facing,
            flags: start_flags(int(start, "flags").max(0) as u32, losses),
            place_on: int(start, "place_on") as u16,
            character,
            primary,
            secondary,
            vehicle,
            seat: int(start, "seat_type").max(0) as u16,
            swarm: int(start, "swarm_count").max(0) as u16,
            variant: self.string(start, "actor_variant_name"),
            vehicle_variant,
            distance: start.float("initial_movement_distance").filter(|d| d.is_finite() && *d >= 0.0).unwrap_or(0.0),
            movement: int(start, "initial_movement_mode").max(0) as u16,
            script,
        })
    }
}

/// Halo 2's bit for each of Halo 3's start flags, as its engine reads them.
/// `squad_get_actor_starting_location` (`0x2039d0`) ranks a start with bit 3
/// over every seat, so it is always used; `actor_place` (`0x1e0850`) hides
/// the object of one with bit 4. Bit 0 there is Halo 2's own, asleep.
fn start_flags(halo3: u32, losses: &mut Losses) -> u32 {
    const BITS: [(u32, u32); 2] = [(2, 3), (3, 4)];
    if halo3 & 1 != 0 {
        losses.add("a start whose infection forms burst when placed: they are placed whole");
    }
    if halo3 & 0b11_0000 != 0 {
        losses.add("a start whose vehicle is open, or is destroyed with no driver: Halo 2 has no flag for it");
    }
    moved(halo3, &BITS)
}

/// Halo 2's bit for each of Halo 3's squad flags, as its engine reads them:
/// `squad_new` (`0x200c20`) copies 8 and 9 to the bits `ai_set_blind` and
/// `ai_set_deaf` write (`ai_script_state_methods/squads.rs`), `actor_place`
/// hands 10 to a new actor as its idle bit (`sim-ai/src/spawn.rs`), and
/// `squad_create` (`0x201520`) sets for 13 what `unit_set_enterable_by_player`
/// clears on the squad's vehicle. Bit 12 places a squad as the level starts
/// (`0x200d80`), but on every difficulty, so a script does that instead
/// ([`Cast::at_start`]).
fn squad_flags(halo3: u32) -> u32 {
    const BITS: [(u32, u32); 4] = [(1, 8), (2, 9), (3, 10), (5, 13)];
    moved(halo3, &BITS)
}

/// The bits of `from`, each at its other place.
fn moved(from: u32, places: &[(u32, u32)]) -> u32 {
    places.iter().filter(|(bit, _)| from & (1 << bit) != 0).fold(0, |all, (_, to)| all | 1 << to)
}

/// The name of a squad's fireteam `team`, within Halo 2's 31 letters.
fn fireteam_name(squad: &str, team: usize) -> String {
    let tail = format!("_ft{team}");
    let head: String = squad.chars().take(31 - tail.len()).collect();
    format!("{head}{tail}")
}

impl Cast {
    pub fn read<R: Read + Seek>(
        map: &H3Map<R>,
        scenario: &Struct,
        written: &BTreeSet<TagKey>,
        prefix: &str,
        losses: &mut Losses,
    ) -> Self {
        let palettes = Palettes { map, scenario, written, prefix };
        let source_groups = rows(scenario, "squad_groups");
        let mut cast = Self {
            groups: source_groups
                .iter()
                .map(|g| Group { name: text(g, "name"), parent: index(g, "parent_index", source_groups.len()) })
                .collect(),
            ..Self::default()
        };
        let zones = rows(scenario, "zones").len();
        let objectives = rows(scenario, "ai_objectives").len();
        for row in rows(scenario, "squads") {
            let name = text(row, "name");
            let teams = rows(row, "fire_teams");
            let parent = index(row, "parent_squad_group_index", source_groups.len());
            let own = if teams.len() > 1 {
                cast.groups.push(Group { name: name.clone(), parent });
                Some(cast.groups.len() - 1)
            } else {
                parent
            };
            let flags = int(row, "flags").max(0) as u32;
            if flags & (1 << 4) != 0 {
                cast.at_start.push(name.clone());
            }
            let first = cast.squads.len();
            for (i, team) in teams.iter().enumerate() {
                let starts: Vec<_> =
                    rows(team, "starting_locations").iter().filter_map(|s| palettes.start(s, team, losses)).collect();
                cast.squads.push(Squad {
                    name: if teams.len() > 1 { fireteam_name(&name, i) } else { name.clone() },
                    parent: own,
                    flags: squad_flags(flags),
                    team: int(row, "team").max(0) as u16,
                    count: int(team, "normal_difficulty_count").max(0) as u16,
                    upgrade: int(team, "major_upgrade").max(0) as u16,
                    grenades: grenades(int(team, "grenade_type"), losses),
                    zone: index(row, "initial_zone_index", zones).map_or(-1, |z| z as i16),
                    place_on: int(team, "place_on") as u16 & 0xf,
                    starts,
                });
            }
            let squads: Vec<_> = (first..cast.squads.len()).collect();
            let objective = index(row, "initial_objective_index", objectives)
                .or_else(|| inherited(source_groups, parent, objectives));
            cast.units.push(Unit { name: name.clone(), squads: squads.clone(), parent, objective });
            cast.fireteams.insert(name.to_ascii_lowercase(), squads);
        }
        cast
    }

    /// The value a script holds for an AI's name: a start's, a squad's, or a
    /// group's.
    pub fn value(&self, name: &str) -> Option<u32> {
        if let Some((squad, start)) = name.split_once('/') {
            return self.start(squad, start);
        }
        match self.fireteams.get(&name.to_ascii_lowercase()).map(Vec::as_slice) {
            Some(&[only]) => Some(only as u32),
            Some([]) => None,
            Some(_) => self.group(name).map(|i| GROUP | i as u32),
            // One fireteam, by the name it has here, or a group.
            None => {
                let team = self.squads.iter().position(|s| s.name.eq_ignore_ascii_case(name));
                team.map(|i| i as u32).or_else(|| self.group(name).map(|i| GROUP | i as u32))
            }
        }
    }

    fn group(&self, name: &str) -> Option<usize> {
        // A squad's own group is after every one the level names.
        self.groups.iter().rposition(|g| g.name.eq_ignore_ascii_case(name))
    }

    fn start(&self, squad: &str, start: &str) -> Option<u32> {
        let teams = self.fireteams.get(&squad.to_ascii_lowercase())?;
        let all = || teams.iter().flat_map(|&t| self.squads[t].starts.iter().enumerate().map(move |(i, s)| (t, i, s)));
        let named = all().find(|(_, _, s)| s.name.eq_ignore_ascii_case(start));
        let (team, i, _) = named.or_else(|| all().nth(start.parse().ok()?))?;
        // The value holds 14 bits of squad.
        (team < 0x4000).then_some(START | (team as u32) << 16 | i as u32)
    }

    /// The squads a name places: a squad's fireteams, or every squad of a
    /// group and the groups in it.
    pub fn placed_by(&self, name: &str) -> Vec<&Squad> {
        if let Some(teams) = self.fireteams.get(&name.to_ascii_lowercase()) {
            return teams.iter().map(|&t| &self.squads[t]).collect();
        }
        let Some(group) = self.group(name) else { return Vec::new() };
        self.squads.iter().filter(|s| self.within(s.parent, group)).collect()
    }

    /// The squads of Halo 3's a name reaches: one, one that has the start
    /// named, or all in a group.
    pub fn units_of(&self, name: &str) -> Vec<usize> {
        let squad = name.split_once('/').map_or(name, |(squad, _)| squad);
        if let Some(unit) = self.units.iter().position(|u| u.name.eq_ignore_ascii_case(squad)) {
            return vec![unit];
        }
        let Some(group) = self.group(name) else { return Vec::new() };
        (0..self.units.len()).filter(|&u| self.within(self.units[u].parent, group)).collect()
    }

    pub fn within(&self, mut parent: Option<usize>, group: usize) -> bool {
        for _ in 0..=self.groups.len() {
            let Some(p) = parent else { return false };
            if p == group {
                return true;
            }
            parent = self.groups[p].parent;
        }
        false
    }

    /// Writes the groups, the squads and what their palettes need.
    /// `command` is a command script's index among the compiled scripts.
    pub fn write(&self, root: &mut Block, refs: &mut Refs, command: impl Fn(&str) -> Option<u16>) -> Result<()> {
        if self.squads.len() > usize::from(u16::MAX >> 1) || self.groups.len() > usize::from(u16::MAX >> 1) {
            return Err(invalid("the mission has more squads than Halo 2 can number"));
        }
        let starts = || self.squads.iter().flat_map(|s| &s.starts);
        let characters = extend_palette(root, refs, at::CHARACTERS, CHAR, starts().map(|s| s.character.clone()))?;
        let weapons = starts().flat_map(|s| s.primary.iter().chain(&s.secondary)).cloned();
        let weapons = extend_palette(root, refs, at::WEAPONS, WEAP, weapons)?;
        let vehicles = extend_palette(root, refs, at::VEHICLES, VEHI, starts().filter_map(|s| s.vehicle.clone()))?;
        let place = |palette: &BTreeMap<TagKey, i16>, key: Option<&TagKey>| {
            key.and_then(|k| palette.get(k)).copied().unwrap_or(-1) as u16
        };
        let location = |s: &Start| {
            let mut b = Block::zeroed(0x64);
            put3(&mut b, 4, s.position);
            b.put_u16(0x10, u16::MAX)
                .put_f32(0x14, s.facing[0])
                .put_f32(0x18, s.facing[1])
                .put_u32(0x1c, s.flags)
                .put_u16(0x20, place(&characters, Some(&s.character)))
                .put_u16(0x22, place(&weapons, s.primary.as_ref()))
                .put_u16(0x24, place(&weapons, s.secondary.as_ref()))
                .put_u16(0x28, place(&vehicles, s.vehicle.as_ref()))
                .put_u16(0x2a, s.seat)
                .put_u16(0x2e, s.swarm)
                .put_f32(0x38, s.distance)
                .put_u16(0x3c, u16::MAX)
                .put_u16(0x3e, s.movement)
                .put_u16(0x60, u16::MAX);
            for (offset, name) in [(0, &s.name), (0x30, &s.variant), (0x34, &s.vehicle_variant)] {
                if !name.is_empty() {
                    b.string_id(offset, name);
                }
            }
            if let Some((name, script)) = s.script.as_deref().and_then(|n| Some((n, command(n)?))) {
                name32(&mut b, 0x40, name);
                b.put_u16(0x60, script);
            }
            b
        };
        let squad = |s: &Squad| {
            let mut b = Block::zeroed(0x74);
            name32(&mut b, 0, &s.name);
            let on = |bit: u16| s.starts.iter().filter(|l| l.place_on == 0 || l.place_on & bit != 0).count() as u16;
            // A squad of one character says so: some of the engine asks the
            // squad and no start of it.
            let one = s.starts.first().filter(|first| s.starts.iter().all(|l| l.character == first.character));
            b.put_u32(0x20, s.flags)
                .put_u16(0x24, s.team)
                .put_u16(0x26, s.parent.map_or(u16::MAX, |p| p as u16))
                .put_u16(0x2c, s.count.min(on(NORMAL)))
                .put_u16(0x2e, s.count.min(on(LEGENDARY)))
                .put_u16(0x30, s.upgrade)
                .put_u16(0x36, place(&characters, one.map(|l| &l.character)))
                .put_u16(0x38, s.zone as u16)
                .put_u16(0x40, s.grenades);
            for unset in [0x34, 0x3c, 0x3e, 0x42, 0x70] {
                b.put_u16(unset, u16::MAX);
            }
            put_rows(&mut b, (0x48, 0x64), s.starts.iter().map(location).collect());
            b
        };
        let group = |g: &Group| {
            let mut b = Block::zeroed(at::SQUAD_GROUPS.1);
            name32(&mut b, 0, &g.name);
            b.put_u16(0x20, g.parent.map_or(u16::MAX, |p| p as u16)).put_u16(0x22, u16::MAX);
            b
        };
        let squads = self.squads.iter().map(squad).collect();
        put_rows(root, at::SQUAD_GROUPS, self.groups.iter().map(group).collect());
        put_rows(root, at::SQUADS, squads);
        Ok(())
    }
}

/// The objective of the nearest group that has one.
fn inherited(groups: &[Struct], mut group: Option<usize>, objectives: usize) -> Option<usize> {
    for _ in 0..groups.len() {
        let row = &groups[group?];
        if let Some(objective) = index(row, "initial_objective_index", objectives) {
            return Some(objective);
        }
        group = index(row, "parent_index", groups.len());
    }
    None
}

/// Halo 2 has the first two kinds. A Brute's own throw as plasma.
fn grenades(halo3: i64, losses: &mut Losses) -> u16 {
    match halo3 {
        1 | 2 => halo3 as u16,
        3 | 4 => {
            losses.add("a fireteam throws spike or fire grenades, which Halo 2's actors throw as plasma");
            2
        }
        _ => 0,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn start(name: &str, place_on: u16) -> Start {
        Start {
            name: name.into(),
            position: [1.0, 2.0, 3.0],
            facing: [0.5, 0.0],
            flags: 0,
            place_on,
            character: TagKey::new(CHAR, r"halo3\invented\actor"),
            primary: None,
            secondary: None,
            vehicle: None,
            seat: 0,
            swarm: 0,
            variant: String::new(),
            vehicle_variant: String::new(),
            distance: 0.0,
            movement: 0,
            script: (name == "scout").then(|| "cs_look_about".into()),
        }
    }

    fn squad(name: &str, parent: Option<usize>, starts: Vec<Start>) -> Squad {
        Squad {
            name: name.into(),
            parent,
            flags: 0,
            team: 3,
            count: 2,
            upgrade: 0,
            grenades: 0,
            zone: -1,
            place_on: 0,
            starts,
        }
    }

    pub fn cast() -> Cast {
        Cast {
            groups: vec![
                Group { name: "everyone".into(), parent: None },
                Group { name: "sq_two".into(), parent: Some(0) },
            ],
            squads: vec![
                squad("sq_one", Some(0), vec![start("scout", 0), start("", 12)]),
                squad("sq_two_ft0", Some(1), vec![start("first", 0)]),
                squad("sq_two_ft1", Some(1), vec![start("second", 0)]),
            ],
            units: vec![
                Unit { name: "sq_one".into(), squads: vec![0], parent: Some(0), objective: None },
                Unit { name: "sq_two".into(), squads: vec![1, 2], parent: Some(0), objective: Some(0) },
            ],
            fireteams: BTreeMap::from([("sq_one".into(), vec![0]), ("sq_two".into(), vec![1, 2])]),
            at_start: Vec::new(),
        }
    }

    #[test]
    fn an_objective_takes_squads_whole() {
        let c = cast();
        assert_eq!(c.units_of("everyone"), [0, 1]);
        assert_eq!(c.units_of("sq_two"), [1], "both of its fireteams are one");
        assert_eq!(c.units_of("sq_one/scout"), [0]);
        assert!(c.units_of("nobody").is_empty());
    }

    #[test]
    fn a_name_reaches_a_start_a_squad_and_every_fireteam() {
        let c = cast();
        assert_eq!(c.value("SQ_one"), Some(0));
        assert_eq!(c.value("sq_two"), Some(GROUP | 1), "both fireteams");
        assert_eq!(c.value("everyone"), Some(GROUP));
        assert_eq!(c.value("sq_two/second"), Some(START | 2 << 16));
        assert_eq!(c.value("sq_one/1"), Some(START | 1), "a start with no name by its place");
        assert_eq!(c.value("sq_two_ft1"), Some(2), "one of them");
        assert_eq!(c.value("sq_none"), None);
        let names = |n: &str| c.placed_by(n).iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        assert_eq!(names("sq_two"), ["sq_two_ft0", "sq_two_ft1"]);
        assert_eq!(names("everyone"), ["sq_one", "sq_two_ft0", "sq_two_ft1"]);
    }

    #[test]
    fn a_squad_asks_for_no_more_than_a_difficulty_can_place() {
        let mut root = Block::zeroed(0x400);
        let mut refs = Refs::new();
        cast().write(&mut root, &mut refs, |name| (name == "cs_look_about").then_some(9)).unwrap();
        let squads = crate::blocks::split(&root, at::SQUADS);
        let half = |at: usize| crate::blocks::half(&squads[0], at);
        assert_eq!((half(0x2c), half(0x2e)), (1, 2), "the second start is for heroic and legendary");
        assert_eq!(half(0x36), 0, "one character");
        let starts = crate::blocks::split(&squads[0], (0x48, 0x64));
        assert_eq!(starts.len(), 2);
        assert_eq!(crate::blocks::half(&starts[0], 0x60), 9);
        assert_eq!(crate::blocks::name_in(&starts[0], 0x40), "cs_look_about");
        assert_eq!(crate::blocks::half(&starts[1], 0x60), u16::MAX);
        assert_eq!(crate::blocks::half(&starts[1], 0x20), 0);
    }

    #[test]
    fn flags_land_on_halo_2s_bits() {
        assert_eq!(squad_flags(0b10_1110), 1 << 8 | 1 << 9 | 1 << 10 | 1 << 13);
        assert_eq!(squad_flags(1 << 4), 0, "placed by a script instead");
        let mut losses = Losses::default();
        assert_eq!(start_flags(0b1100, &mut losses), 0b1_1000);
        assert!(losses.is_empty());
        assert_eq!(start_flags(0b1_0001, &mut losses), 0);
        assert_eq!(losses.lines().len(), 2);
        assert_eq!(fireteam_name(&"a".repeat(31), 12).len(), 31);
    }
}
