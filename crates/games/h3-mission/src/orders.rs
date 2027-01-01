//! A mission's AI objectives, and Halo 2's orders for their tasks.
//!
//! A Halo 3 squad belongs to an objective, a tree of tasks, and moves among
//! the tasks as their conditions change. A Halo 2 squad has one order: the
//! areas it holds. So each task a squad can stand in is an order, and
//! [`crate::tasks`] writes the scripts that hand them out.

use std::collections::BTreeSet;
use std::io::{Read, Seek};

use h3_map::H3Map;
use h3_map::tag::{Struct, Value};
use map::build::Block;

use crate::blocks::{at, index, int, name32, put_rows, rows};
use crate::cast::{Cast, Squad, Unit};
use crate::losses::Losses;

/// A task's flags, by bit.
mod flag {
    pub const LATCH_ON: i64 = 1 << 0;
    pub const LATCH_OFF: i64 = 1 << 1;
    pub const SINGLE_USE: i64 = 1 << 3;
    pub const SUPPRESS_COMBAT: i64 = 1 << 4;
    pub const ACTIVE_CAMO: i64 = 1 << 5;
    pub const DISABLED: i64 = 1 << 10;
    /// Of `inhibit_groups`.
    pub const NO_VEHICLES: i64 = 1 << 2;
}

/// An order's flags, by bit (`crates/formats/tag-defs-data/defs/scnr.txt`).
mod order_flag {
    pub const FOLLOW_CLOSEST_PLAYER: u32 = 1 << 4;
    pub const FOLLOW_SQUAD: u32 = 1 << 5;
    pub const ACTIVE_CAMO: u32 = 1 << 6;
    pub const SUPPRESS_COMBAT: u32 = 1 << 7;
    pub const NO_VEHICLES: u32 = 1 << 8;
}

/// What a task keeps of having been open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Latch {
    #[default]
    None,
    /// Once open it stays so.
    On,
    /// Once shut after being open it stays so.
    Off,
}

/// Which squads a task takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    Anyone,
    OnFoot,
    InVehicle,
    Team(u16),
    /// The word in the name of the character, or of the vehicle.
    Character(&'static str),
    Vehicle(&'static str),
    /// It asks what an actor is doing. Halo 2's scripts can not.
    Unknown,
}

impl Filter {
    /// By the value of the field, as the definition lists them.
    fn read(value: i64) -> Self {
        match value {
            0 => Self::Anyone,
            7 => Self::OnFoot,
            14..=19 => Self::Team(value as u16 - 12),
            20 => Self::Character("elite"),
            21 => Self::Character("jackal"),
            22 => Self::Character("grunt"),
            23 => Self::Character("hunter"),
            24 => Self::Character("marine"),
            27 => Self::Character("sentinel"),
            28 => Self::Character("brute"),
            30 => Self::Character("bugger"),
            33 => Self::Character("sniper"),
            34 => Self::InVehicle,
            35 => Self::Vehicle("scorpion"),
            36 => Self::Vehicle("ghost"),
            37 => Self::Vehicle("warthog"),
            39 => Self::Vehicle("wraith"),
            40 => Self::Vehicle("phantom"),
            41 => Self::Vehicle("pelican"),
            42 => Self::Vehicle("banshee"),
            43 => Self::Vehicle("hornet"),
            44 => Self::Vehicle("chopper"),
            45 => Self::Vehicle("mauler"),
            46 => Self::Vehicle("mongoose"),
            _ => Self::Unknown,
        }
    }

    fn takes(self, squads: &[&Squad]) -> bool {
        let mut starts = squads.iter().flat_map(|s| &s.starts);
        match self {
            Self::Anyone | Self::Unknown => true,
            Self::OnFoot => starts.all(|s| s.vehicle.is_none()),
            Self::InVehicle => starts.any(|s| s.vehicle.is_some()),
            Self::Team(team) => squads.iter().any(|s| s.team == team),
            Self::Character(word) => starts.any(|s| s.character.path.contains(word)),
            Self::Vehicle(word) => starts.any(|s| s.vehicle.as_ref().is_some_and(|v| v.path.contains(word))),
        }
    }
}

/// An area a task holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub zone: usize,
    pub area: usize,
    /// Halo 2's kind: where to be, where to look, or where to get to.
    pub kind: u16,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Task {
    pub name: String,
    pub parent: Option<usize>,
    /// In the order squads are offered to them.
    pub children: Vec<usize>,
    /// Its row among Halo 2's orders. One with children holds nobody itself.
    pub order: Option<usize>,
    /// Scripts, by index in the mission's.
    pub condition: Option<usize>,
    pub entry: Option<usize>,
    pub command: Option<usize>,
    pub exhaustion: Option<usize>,
    pub latch: Latch,
    /// Shut until a script opens it.
    pub disabled: bool,
    /// How many bodies it wants at least, and takes at most. 0 is any.
    pub least: u16,
    pub most: u16,
    /// How many may die before it is given up. 0 is any.
    pub deaths: u16,
    /// The part of them that must be left for it to go on. 0 is any.
    pub strength: f32,
    pub filter: Filter,
    /// The squad group its squads must be in.
    pub group: Option<usize>,
    pub flags: u32,
    pub follow_squad: Option<usize>,
    pub follow_radius: f32,
    pub areas: Vec<Area>,
}

impl Task {
    /// Whether it can be given up.
    pub fn limited(&self) -> bool {
        self.deaths > 0 || self.strength > 0.0
    }

    pub fn takes(&self, unit: &Unit, cast: &Cast) -> bool {
        let squads: Vec<_> = unit.squads.iter().map(|&s| &cast.squads[s]).collect();
        let grouped = self.group.is_none_or(|group| squads.iter().any(|s| cast.within(s.parent, group)));
        grouped && self.filter.takes(&squads)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Objective {
    pub name: String,
    pub tasks: Vec<Task>,
    /// The tasks under none, in the order squads are offered to them.
    pub roots: Vec<usize>,
}

impl Objective {
    /// The tasks under one that hold squads, or it alone.
    pub fn leaves(&self, task: usize) -> Vec<usize> {
        let children = &self.tasks[task].children;
        if children.is_empty() {
            return vec![task];
        }
        children.iter().flat_map(|&c| self.leaves(c)).collect()
    }
}

/// What an `ai` name reaches that is no squad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    Objective(usize),
    Task(usize, usize),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Objectives {
    pub all: Vec<Objective>,
    /// How many orders their tasks have.
    pub orders: usize,
}

impl Objectives {
    pub fn read<R: Read + Seek>(map: &H3Map<R>, scenario: &Struct, scripts: usize, losses: &mut Losses) -> Self {
        let source = Source {
            zones: rows(scenario, "zones"),
            squads: rows(scenario, "squads").len(),
            groups: rows(scenario, "squad_groups").len(),
            scripts,
        };
        let name = |row: &Struct| map.string_id(int(row, "name") as u32).unwrap_or_default().to_owned();
        let mut out = Self::default();
        for row in rows(scenario, "ai_objectives") {
            let own = rows(row, "tasks");
            let tasks: Vec<_> = own.iter().map(|t| Task { name: name(t), ..source.task(t, losses) }).collect();
            let links: Vec<_> = own
                .iter()
                .map(|t| Link {
                    child: index(t, "first_child_index", own.len()),
                    next: index(t, "next_sibling_index", own.len()),
                    priority: int(t, "priority"),
                })
                .collect();
            out.add(name(row), tasks, &links, index(row, "first_task_index", own.len()));
        }
        out
    }

    /// Adds an objective, its tasks put in a tree by their links.
    pub fn add(&mut self, name: String, mut tasks: Vec<Task>, links: &[Link], first: Option<usize>) {
        let mut seen = vec![false; tasks.len()];
        let roots = siblings(links, first, &mut seen);
        let mut open = roots.clone();
        while let Some(task) = open.pop() {
            let children = siblings(links, links[task].child, &mut seen);
            for &c in &children {
                tasks[c].parent = Some(task);
            }
            open.extend(&children);
            tasks[task].children = children;
        }
        // In reading order, so that a task's order is found beside its own.
        for (task, _) in tasks.iter_mut().zip(&seen).filter(|(t, seen)| **seen && t.children.is_empty()) {
            task.order = Some(self.orders);
            self.orders += 1;
        }
        self.all.push(Objective { name, tasks, roots });
    }

    pub fn named(&self, name: &str) -> Option<Named> {
        let (objective, task) = name.split_once('/').map_or((name, None), |(o, t)| (o, Some(t)));
        let o = self.all.iter().position(|a| a.name.eq_ignore_ascii_case(objective))?;
        let Some(task) = task else { return Some(Named::Objective(o)) };
        let t = self.all[o].tasks.iter().position(|t| t.name.eq_ignore_ascii_case(task))?;
        Some(Named::Task(o, t))
    }

    /// The zones the tasks hold areas of.
    pub fn zones(&self) -> BTreeSet<usize> {
        self.all.iter().flat_map(|o| &o.tasks).flat_map(|t| &t.areas).map(|a| a.zone).collect()
    }

    /// Writes an order for each task that holds squads. `zones` are the rows
    /// each zone was written to, one for every structure it stands in: the
    /// engine passes over those of a structure that is not loaded
    /// (`0x262180`), so an order names an area in all of them.
    pub fn write(&self, root: &mut Block, cast: &Cast, zones: &[Vec<u16>]) {
        let mut all: Vec<(usize, Block)> = Vec::with_capacity(self.orders);
        for (o, objective) in self.all.iter().enumerate() {
            for (t, task) in objective.tasks.iter().enumerate() {
                if let Some(row) = task.order {
                    all.push((row, order(&format!("{o}_{t}_{}", task.name), task, cast, zones)));
                }
            }
        }
        all.sort_by_key(|(row, _)| *row);
        put_rows(root, at::ORDERS, all.into_iter().map(|(_, b)| b).collect());
    }
}

/// How a task stands among the others of its objective.
#[derive(Clone, Copy, Debug, Default)]
pub struct Link {
    pub child: Option<usize>,
    pub next: Option<usize>,
    pub priority: i64,
}

/// A run of siblings, the highest priority number first and as they are
/// linked within one: a task for anybody comes after those for some. Every
/// run on the disc is linked so. A task met before ends the run.
fn siblings(links: &[Link], mut next: Option<usize>, seen: &mut [bool]) -> Vec<usize> {
    let mut out = Vec::new();
    while let Some(task) = next.filter(|&t| !std::mem::replace(&mut seen[t], true)) {
        out.push(task);
        next = links[task].next;
    }
    out.sort_by_key(|&t| std::cmp::Reverse(links[t].priority));
    out
}

/// What a task's indices are checked against.
struct Source<'a> {
    zones: &'a [Struct],
    squads: usize,
    groups: usize,
    scripts: usize,
}

impl Source<'_> {
    fn task(&self, row: &Struct, losses: &mut Losses) -> Task {
        let flags = int(row, "flags").max(0);
        let has = |bit: i64| flags & bit != 0;
        let mut order = 0;
        for (on, bit) in [
            (has(flag::ACTIVE_CAMO), order_flag::ACTIVE_CAMO),
            (has(flag::SUPPRESS_COMBAT), order_flag::SUPPRESS_COMBAT),
            (int(row, "inhibit_groups").max(0) & flag::NO_VEHICLES != 0, order_flag::NO_VEHICLES),
        ] {
            order |= if on { bit } else { 0 };
        }
        let follow = int(row, "follow");
        let follow_squad = index(row, "follow_squad_index", self.squads).filter(|_| follow == 2);
        order |= match follow {
            1 | 3 => order_flag::FOLLOW_CLOSEST_PLAYER,
            2 if follow_squad.is_some() => order_flag::FOLLOW_SQUAD,
            _ => 0,
        };
        let filter = Filter::read(int(row, "filter").max(0));
        if filter == Filter::Unknown {
            losses.add("a task takes only squads that are doing something Halo 2's scripts can not ask: it takes any");
        }
        let count = |n: i64| u16::try_from(n).unwrap_or(0);
        let (least, most) = match row.get("capacity") {
            Some(Value::Ints(range)) if range.len() == 2 => (range[0].max(0) as u16, range[1].max(0) as u16),
            _ => (0, 0),
        };
        // The two limits are near enough one: how many it may use up.
        let limits = [int(row, "maximum_body_count"), int(row, "lifetime_count")].map(count);
        let script = |field: &str| index(row, field, self.scripts);
        let areas = rows(row, "areas").iter().filter_map(|a| {
            let zone = index(a, "zone_index", self.zones.len())?;
            let area = index(a, "area_index", rows(&self.zones[zone], "areas").len())?;
            let goal = int(a, "flags").max(0) & 1 != 0;
            let kind = if goal { 2 } else { u16::from(int(a, "area_type") == 1) };
            Some(Area { zone, area, kind })
        });
        let latch = if has(flag::LATCH_ON) {
            Latch::On
        } else if has(flag::LATCH_OFF | flag::SINGLE_USE) {
            Latch::Off
        } else {
            Latch::None
        };
        Task {
            condition: script("script_index"),
            entry: script("entry_script_index"),
            command: script("command_script_index"),
            exhaustion: script("exhaustion_script_index"),
            latch,
            disabled: has(flag::DISABLED),
            least,
            most,
            deaths: limits.into_iter().filter(|&n| n > 0).min().unwrap_or(0),
            strength: row.float("minimum_strength").filter(|s| *s > 0.0 && *s <= 1.0).unwrap_or(0.0),
            filter,
            group: index(row, "squad_group_filter_index", self.groups),
            flags: order,
            follow_squad,
            follow_radius: row.float("follow_radius").filter(|r| r.is_finite() && *r > 0.0).unwrap_or(0.0),
            areas: areas.collect(),
            ..Task::default()
        }
    }
}

fn order(name: &str, task: &Task, cast: &Cast, zones: &[Vec<u16>]) -> Block {
    let mut b = Block::zeroed(at::ORDERS.1);
    name32(&mut b, 0, name);
    let follow = task.follow_squad.and_then(|s| cast.units.get(s)?.squads.first());
    // No style: the character's own. No entry script: the scripts that hand
    // the order out run the task's.
    b.put_u16(0x20, u16::MAX)
        .put_u32(0x24, task.flags)
        .put_u16(0x4c, u16::MAX)
        .put_u16(0x4e, follow.map_or(u16::MAX, |&s| s as u16))
        .put_f32(0x50, task.follow_radius);
    let mut areas = Vec::new();
    for a in &task.areas {
        for &zone in zones.get(a.zone).map(Vec::as_slice).unwrap_or_default() {
            let mut b = Block::zeroed(8);
            b.put_u16(0, a.kind).put_u16(4, zone).put_u16(6, a.area as u16);
            areas.push(b);
        }
    }
    put_rows(&mut b, (0x54, 8), areas);
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::{half, name_in, split};
    use crate::cast::tests::cast;

    fn task(name: &str) -> Task {
        Task { name: name.into(), ..Task::default() }
    }

    /// A gate over two tasks, and one beside it.
    pub fn objectives() -> Objectives {
        let mut out = Objectives::default();
        let areas = vec![Area { zone: 0, area: 3, kind: 0 }, Area { zone: 1, area: 1, kind: 2 }];
        let tasks = vec![task("gate"), Task { areas, ..task("back") }, task("front"), task("last")];
        let link = |child, next, priority| Link { child, next, priority };
        let links = [link(Some(1), Some(3), 0), link(None, Some(2), 1), link(None, None, 5), link(None, None, 0)];
        out.add("obj_yard".into(), tasks, &links, Some(0));
        out
    }

    #[test]
    fn tasks_stand_in_a_tree_by_priority() {
        let all = objectives();
        let yard = &all.all[0];
        assert_eq!(yard.roots, [0, 3]);
        assert_eq!(yard.tasks[0].children, [2, 1], "the higher number first");
        assert_eq!(yard.leaves(0), [2, 1]);
        assert_eq!(yard.tasks.iter().map(|t| t.order).collect::<Vec<_>>(), [None, Some(0), Some(1), Some(2)]);
        assert_eq!(all.named("OBJ_yard/front"), Some(Named::Task(0, 2)));
        assert_eq!(all.named("obj_yard"), Some(Named::Objective(0)));
        assert_eq!(all.named("obj_yard/none"), None);
    }

    #[test]
    fn links_that_go_round_end() {
        let links = [Link { child: Some(0), next: Some(1), priority: 0 }, Link { child: None, next: Some(0), priority: 0 }];
        let mut out = Objectives::default();
        out.add("round".into(), vec![task("a"), task("b")], &links, Some(0));
        assert_eq!(out.all[0].roots, [0, 1]);
        assert!(out.all[0].tasks[0].children.is_empty());
    }

    #[test]
    fn an_order_names_its_areas_in_every_copy_of_the_zone() {
        let mut root = Block::zeroed(0x400);
        objectives().write(&mut root, &cast(), &[vec![0, 2], vec![1]]);
        let orders = split(&root, at::ORDERS);
        assert_eq!(orders.len(), 3);
        assert_eq!(name_in(&orders[0], 0), "0_1_back");
        let areas = split(&orders[0], (0x54, 8));
        let areas: Vec<_> = areas.iter().map(|a| [half(a, 0), half(a, 4), half(a, 6)]).collect();
        assert_eq!(areas, [[0, 0, 3], [0, 2, 3], [2, 1, 1]]);
    }

    #[test]
    fn a_filter_goes_by_who_the_squad_is() {
        let c = cast();
        let one: Vec<_> = c.squads.iter().take(1).collect();
        assert!(Filter::Anyone.takes(&one) && Filter::OnFoot.takes(&one) && Filter::Unknown.takes(&one));
        assert!(!Filter::InVehicle.takes(&one) && !Filter::Character("grunt").takes(&one));
        assert!(Filter::Character("actor").takes(&one));
        assert_eq!(Filter::read(15), Filter::Team(3), "the Covenant's");
        assert!(Filter::Team(3).takes(&one));
    }
}
