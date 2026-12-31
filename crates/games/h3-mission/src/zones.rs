//! Zone sets, as Halo 2's structures.
//!
//! The level's writer gives each zone set it converts one structure, or
//! several where its collision needs parts, and a row for each trigger
//! volume that changes structure by itself. Zone sets with the same rooms
//! can share their structures: a global says which of them is loaded.
//!
//! Halo 3's scripts ask for zone sets by name, read which one is loaded, and
//! turn those volumes on and off. Halo 2's rows can not be turned off, so a
//! volume a script turns off leaves the rows and is watched by a script of
//! ours.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use h3_map::campaign::Mission;
use map::build::Block;

use crate::blocks::{at, half, index, put_rows, rows, split};
use crate::ground::Slot;
use crate::text::Node;

/// A trigger volume that loads a zone set when a player enters it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Commit {
    volume: usize,
    zone: usize,
    /// From structure to structure, as the level's writer worked it out.
    changes: Vec<(u16, u16)>,
}

/// One of the level's structures.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    /// The zone sets it stands for, never none.
    zones: Vec<usize>,
    /// The mission's structures in it, and whether each is there whole.
    rooms: Vec<(usize, bool)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Zones {
    slots: Vec<Part>,
    commits: Vec<Commit>,
    /// The volumes a script of ours watches, by index in `commits`.
    watched: BTreeSet<usize>,
    asked: BTreeSet<usize>,
}

/// The generated scripts' names.
pub const CURRENT: &str = "h3_zone_set";
const WATCH: &str = "h3_zone_volumes";

fn number(n: impl std::fmt::Display) -> Node {
    Node::atom(n.to_string())
}

fn here() -> Node {
    Node::call("structure_bsp_index", [])
}

impl Zones {
    pub fn read(mission: &Mission, slots: &[Slot], root: &Block) -> Self {
        let switches = split(root, at::SWITCHES);
        let scenario = &mission.scenario.root;
        let volumes = rows(scenario, "trigger_volumes").len();
        let commits: Vec<_> = rows(scenario, "zone_set_switch_trigger_volumes").iter().filter_map(|row| {
            let volume = index(row, "trigger_volume_index", volumes)?;
            let own = switches.iter().filter(|s| usize::from(half(s, 0)) == volume);
            Some(Commit {
                volume,
                zone: index(row, "commit_zone_set_index", mission.zones.len())?,
                changes: own.map(|s| (half(s, 2), half(s, 4))).collect(),
            })
        }).collect();
        let slots = slots.iter().map(|s| Part {
            zones: std::iter::once(s.zone).chain(s.shared.iter().copied()).collect(),
            rooms: s.members.iter().map(|m| (m.bsp, m.whole)).collect(),
        });
        let mut zones = Self { slots: slots.collect(), commits, ..Self::default() };
        // One with no row, though the level has where it leads, is ours to
        // watch from the start. So is one to a zone set that shares its
        // structures: a row can not say which it is.
        let ours = |c: &Commit| zones.stands(c.zone) && (c.changes.is_empty() || zones.which(c.zone).is_some());
        let watched = zones.commits.iter().enumerate().filter(|(_, c)| ours(c)).map(|(i, _)| i).collect();
        zones.watched = watched;
        zones
    }

    /// Whether the level has the zone set.
    fn stands(&self, zone: usize) -> bool {
        self.slots.iter().any(|s| s.zones.contains(&zone))
    }

    /// The global that says which zone set is loaded, of those that share
    /// their structures with this one.
    fn which(&self, zone: usize) -> Option<String> {
        let part = self.slots.iter().find(|s| s.zones.len() > 1 && s.zones.contains(&zone))?;
        Some(shared(part.zones[0]))
    }

    /// The statement that loads a zone set, if the level has it. Asking for
    /// the one that is loaded does nothing.
    pub fn load(&mut self, zone: usize) -> Option<Node> {
        if !self.stands(zone) {
            return None;
        }
        self.asked.insert(zone);
        Some(Node::call(&load_name(zone), []))
    }

    /// The statement that turns the volumes called `name` on or off, `None`
    /// when none of them loads anything. `volumes` are the level's names.
    pub fn enable(&mut self, name: &str, on: &Node, volumes: &[String]) -> Option<Node> {
        let family = name.strip_suffix('*');
        let called = |v: &String| v == name || family.is_some_and(|f| v.starts_with(f));
        let found: Vec<_> = self
            .commits
            .iter()
            .enumerate()
            .filter(|(_, c)| volumes.get(c.volume).is_some_and(called))
            .filter(|(_, c)| self.stands(c.zone))
            .map(|(i, _)| i)
            .collect();
        if found.is_empty() {
            return None;
        }
        self.watched.extend(&found);
        Some(Node::begin(found.iter().map(|i| Node::call("set", [Node::atom(gate(*i)), on.clone()]))))
    }

    /// The globals the scripts need, with their type and first value: the
    /// volumes' watch, each on until a script says no, and which of the zone
    /// sets of shared structures is loaded.
    pub fn globals(&self) -> Vec<(&'static str, String, String)> {
        let gates = self.watched.iter().map(|&i| ("boolean", gate(i), "true".to_owned()));
        let many = self.slots.iter().filter(|s| s.zones.len() > 1).map(|s| s.zones[0]);
        let which = many.collect::<BTreeSet<_>>().into_iter().map(|zone| ("short", shared(zone), zone.to_string()));
        gates.chain(which).collect()
    }

    /// The scripts the statements above call.
    pub fn scripts(&self) -> Vec<(&'static str, String, Node)> {
        let mut out = vec![("static short", CURRENT.to_owned(), self.current())];
        let watch = self.watched.iter().map(|&i| self.watch(i));
        let watch = Node::begin(watch.collect::<Vec<_>>());
        let loaded = self.asked.iter().copied().chain(self.watched.iter().map(|&i| self.commits[i].zone));
        for zone in loaded.collect::<BTreeSet<_>>() {
            out.push(("static void", load_name(zone), self.load_script(zone)));
        }
        if !watch.is_nothing() {
            let pause = Node::call("sleep", [number(3)]);
            out.push(("continuous", WATCH.to_owned(), Node::begin([pause, watch])));
        }
        out
    }

    /// Which zone set is loaded: the one the structure stands for.
    fn current(&self) -> Node {
        let zone = |s: &Part| if s.zones.len() > 1 { Node::atom(shared(s.zones[0])) } else { number(s.zones[0]) };
        let Some((last, before)) = self.slots.split_last() else { return number(-1) };
        before.iter().enumerate().rev().fold(zone(last), |rest, (slot, s)| {
            let test = Node::call("=", [here(), number(slot)]);
            Node::call("if", [test, zone(s), rest])
        })
    }

    /// The statement that says which zone set is loaded, where the
    /// structure does not.
    fn say(&self, zone: usize) -> Node {
        self.which(zone).map_or(Node::Nothing, |name| Node::call("set", [Node::atom(name), number(zone)]))
    }

    fn load_script(&self, zone: usize) -> Node {
        let own: Vec<_> = (0..self.slots.len()).filter(|&i| self.slots[i].zones.contains(&zone)).collect();
        let loaded = own.iter().map(|&i| Node::call("=", [here(), number(i)]));
        let loaded = match own.len() {
            1 => loaded.collect::<Vec<_>>().remove(0),
            _ => Node::call("or", loaded),
        };
        let load = |slot: usize| Node::call("switch_bsp", [number(slot)]);
        // A player stays in a room he is in: not every part has it whole.
        let others = (0..self.slots.len()).rev().filter(|from| !own.contains(from));
        let elsewhere = others.map(|from| (from, self.landing(from, &own))).filter(|&(_, to)| to != own[0]);
        let load = elsewhere.fold(load(own[0]), |rest, (from, to)| {
            Node::call("if", [Node::call("=", [here(), number(from)]), load(to), rest])
        });
        let load = Node::when(Node::call("not", [loaded]), load);
        if self.which(zone).is_none() {
            return load;
        }
        Node::begin([self.say(zone), load])
    }

    /// Which of the structures `own` a player goes to from another: the first
    /// with the most of the rooms he can be in whole.
    fn landing(&self, from: usize, own: &[usize]) -> usize {
        let there = &self.slots[from].rooms;
        let best = own.iter().max_by_key(|&&to| {
            let whole = self.slots[to].rooms.iter().filter(|r| r.1);
            let kept: Vec<_> = whole.filter_map(|r| there.iter().find(|t| t.0 == r.0)).collect();
            (kept.iter().filter(|t| t.1).count(), kept.len(), Reverse(to))
        });
        best.copied().unwrap_or(own[0])
    }

    fn watch(&self, i: usize) -> Node {
        let commit = &self.commits[i];
        let entered = Node::call(
            "volume_test_objects",
            [Node::name(&by_place(commit.volume)), Node::call("players", [])],
        );
        let changes = commit.changes.iter().map(|&(from, to)| {
            let test = Node::call("=", [here(), number(from)]);
            Node::when(test, Node::call("switch_bsp", [number(to)]))
        });
        let mut change = Node::begin(changes);
        if change.is_nothing() {
            change = Node::call(&load_name(commit.zone), []);
        }
        if !commit.changes.is_empty() && self.which(commit.zone).is_some() {
            change = Node::begin([self.say(commit.zone), change]);
        }
        Node::when(Node::call("and", [Node::atom(gate(i)), entered]), change)
    }

    /// Takes the watched volumes out of the rows that switch by themselves.
    pub fn write(&self, root: &mut Block) {
        let watched: BTreeSet<_> = self.watched.iter().map(|&i| self.commits[i].volume).collect();
        let kept = split(root, at::SWITCHES).into_iter().filter(|s| !watched.contains(&usize::from(half(s, 0))));
        let kept = kept.collect();
        put_rows(root, at::SWITCHES, kept);
    }
}

fn load_name(zone: usize) -> String {
    format!("h3_load_zone_{zone}")
}

/// Which of the zone sets that share the structures of `zone` is loaded.
fn shared(zone: usize) -> String {
    format!("h3_zone_of_{zone}")
}

fn gate(i: usize) -> String {
    format!("h3_zone_volume_{i}_on")
}

/// A thing named by its row, for the ones whose name another row has too.
pub fn by_place(row: usize) -> String {
    format!("#{row}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(zones: &[usize], rooms: &[(usize, bool)]) -> Part {
        Part { zones: zones.to_vec(), rooms: rooms.to_vec() }
    }

    fn zones() -> Zones {
        Zones {
            slots: vec![part(&[3], &[(0, true), (1, false)]), part(&[3], &[(0, false), (1, true)]), part(&[5], &[(1, true)])],
            commits: vec![
                Commit { volume: 9, zone: 5, changes: vec![(0, 2), (1, 2)] },
                Commit { volume: 11, zone: 3, changes: Vec::new() },
                Commit { volume: 12, zone: 8, changes: Vec::new() },
            ],
            ..Zones::default()
        }
    }

    #[test]
    fn a_zone_set_is_the_structures_that_stand_for_it() {
        let mut z = zones();
        assert_eq!(z.load(3).unwrap().to_string(), "(h3_load_zone_3)");
        assert_eq!(z.load(8), None, "not converted");
        let scripts = z.scripts();
        assert_eq!(
            scripts[0].2.to_string(),
            "(if (= (structure_bsp_index) 0) 3 (if (= (structure_bsp_index) 1) 3 5))"
        );
        assert_eq!(
            scripts[1].2.to_string(),
            "(if (not (or (= (structure_bsp_index) 0) (= (structure_bsp_index) 1))) \
             (if (= (structure_bsp_index) 2) (switch_bsp 1) (switch_bsp 0)))",
            "to the part that has the room the two share"
        );
        assert_eq!(scripts.len(), 2, "nothing to watch");
    }

    #[test]
    fn a_global_says_which_zone_set_shared_structures_stand_for() {
        let row = |volume, zone, changes| Commit { volume, zone, changes };
        let mut z = Zones {
            slots: vec![part(&[1, 2], &[(0, true)]), part(&[4], &[(0, true), (1, true)])],
            commits: vec![row(9, 2, vec![(1, 0)]), row(10, 1, Vec::new())],
            watched: [0, 1].into(),
            ..Zones::default()
        };
        assert_eq!(z.globals()[2], ("short", "h3_zone_of_1".to_owned(), "1".to_owned()));
        assert_eq!(z.current().to_string(), "(if (= (structure_bsp_index) 0) h3_zone_of_1 4)");
        assert!(z.load(2).is_some() && z.load(4).is_some());
        assert_eq!(
            z.load_script(2).to_string(),
            "(begin (set h3_zone_of_1 2) (if (not (= (structure_bsp_index) 0)) (switch_bsp 0)))"
        );
        assert_eq!(z.load_script(4).to_string(), "(if (not (= (structure_bsp_index) 1)) (switch_bsp 1))");
        assert_eq!(
            z.watch(0).to_string(),
            "(if (and h3_zone_volume_0_on (volume_test_objects \"#9\" (players))) \
             (begin (set h3_zone_of_1 2) (if (= (structure_bsp_index) 1) (switch_bsp 0))))"
        );
        assert!(z.watch(1).to_string().ends_with("(h3_load_zone_1))"), "which says it itself");
    }

    #[test]
    fn a_volume_a_script_turns_off_is_watched_and_leaves_the_rows() {
        let mut z = zones();
        let mut names = vec![String::new(); 13];
        names[9] = "zone_set:hall:*".into();
        names[11] = "zone_set:yard".into();
        names[12] = "zone_set:nowhere".into();
        let off = Node::atom("false");
        assert_eq!(z.enable("zone_set:hall:*", &off, &names).unwrap().to_string(), "(set h3_zone_volume_0_on false)");
        assert!(z.enable("zone_set:yard", &off, &names).is_some());
        assert_eq!(z.enable("begin_zone_set:yard", &off, &names), None, "only gets it ready");
        assert_eq!(z.enable("zone_set:nowhere", &off, &names), None);
        let watch = z.scripts().pop().unwrap();
        assert_eq!(watch.0, "continuous");
        assert_eq!(
            watch.2.to_string(),
            "(begin (sleep 3) (if (and h3_zone_volume_0_on (volume_test_objects \"#9\" (players))) \
             (begin (if (= (structure_bsp_index) 0) (switch_bsp 2)) (if (= (structure_bsp_index) 1) (switch_bsp 2)))) \
             (if (and h3_zone_volume_1_on (volume_test_objects \"#11\" (players))) (h3_load_zone_3)))"
        );

        let mut root = Block::zeroed(0x400);
        let row = |volume: u16| {
            let mut b = Block::zeroed(at::SWITCHES.1);
            b.put_u16(0, volume);
            b
        };
        put_rows(&mut root, at::SWITCHES, vec![row(9), row(20)]);
        z.write(&mut root);
        let left = split(&root, at::SWITCHES);
        assert_eq!((left.len(), half(&left[0], 0)), (1, 20));
    }
}
