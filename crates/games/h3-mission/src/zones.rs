//! Zone sets, as Halo 2's structures.
//!
//! The level's writer gives each zone set it converts one structure, or
//! several where its collision needs parts, and a row for each trigger
//! volume that changes structure by itself. Halo 3's scripts ask for zone
//! sets by name, read which one is loaded, and turn those volumes on and
//! off. Halo 2's rows can not be turned off, so a volume a script turns off
//! leaves the rows and is watched by a script of ours.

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Zones {
    /// The zone set each structure stands for.
    slots: Vec<usize>,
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
        let slots: Vec<_> = slots.iter().map(|s| s.zone).collect();
        // One with no row, though the level has where it leads, is ours to
        // watch from the start.
        let watched = commits.iter().enumerate().filter(|(_, c)| c.changes.is_empty() && slots.contains(&c.zone));
        let watched = watched.map(|(i, _)| i).collect();
        Self { slots, commits, watched, ..Self::default() }
    }

    /// The statement that loads a zone set, if the level has it. Asking for
    /// the one that is loaded does nothing.
    pub fn load(&mut self, zone: usize) -> Option<Node> {
        if !self.slots.contains(&zone) {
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
            .filter(|(_, c)| self.slots.contains(&c.zone))
            .map(|(i, _)| i)
            .collect();
        if found.is_empty() {
            return None;
        }
        self.watched.extend(&found);
        Some(Node::begin(found.iter().map(|i| Node::call("set", [Node::atom(gate(*i)), on.clone()]))))
    }

    /// The globals the volumes' watch needs, each on until a script says no.
    pub fn globals(&self) -> Vec<String> {
        self.watched.iter().map(|&i| gate(i)).collect()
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
        let Some((&last, before)) = self.slots.split_last() else { return number(-1) };
        before.iter().enumerate().rev().fold(number(last), |rest, (slot, &zone)| {
            let test = Node::call("=", [here(), number(slot)]);
            Node::call("if", [test, number(zone), rest])
        })
    }

    fn load_script(&self, zone: usize) -> Node {
        let own: Vec<_> = (0..self.slots.len()).filter(|&i| self.slots[i] == zone).collect();
        let loaded = own.iter().map(|&i| Node::call("=", [here(), number(i)]));
        let loaded = match own.len() {
            1 => loaded.collect::<Vec<_>>().remove(0),
            _ => Node::call("or", loaded),
        };
        let load = Node::call("switch_bsp", [number(own[0])]);
        Node::when(Node::call("not", [loaded]), load)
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

    fn zones() -> Zones {
        Zones {
            slots: vec![3, 3, 5],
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
            "(if (not (or (= (structure_bsp_index) 0) (= (structure_bsp_index) 1))) (switch_bsp 0))"
        );
        assert_eq!(scripts.len(), 2, "nothing to watch");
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
