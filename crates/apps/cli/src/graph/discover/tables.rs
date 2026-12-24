//! Attribute contiguous runs of stored code addresses. An address inside
//! the run counts against the entire run, including earlier slots.
use std::collections::BTreeMap;
use std::fmt::Write as _;

use analyze::prune::{Graph, Keep};

use super::{Entries, Links, addresses};

const HEADER: &str =
    "first_slot\tlast_slot\tlive_readers\tdropped_readers\tnative_readers\tpointed_slots\tlive_targets\n";

/// One contiguous run of stored words that point at live code.
struct Run<'a> {
    first: u32,
    last: u32,
    live: Entries,
    dropped: Entries,
    /// Dropped readers that a native replacement now owns, with its feature.
    native: Vec<(u32, &'a str)>,
    pinned: Entries,
    targets: Entries,
}

impl Run<'_> {
    /// Every known reader was dropped. Its replacement can still use the table.
    fn only_dropped_readers(&self) -> bool {
        self.live.is_empty() && self.pinned.is_empty() && !self.dropped.is_empty()
    }

    fn write_row(&self, out: &mut String) {
        let native = self
            .native
            .iter()
            .map(|(e, feature)| format!("{e:08x}={feature}"))
            .collect::<Vec<_>>()
            .join(",");
        writeln!(
            out,
            "{:08x}\t{:08x}\t{}\t{}\t{}\t{}\t{}",
            self.first,
            self.last,
            addresses(&self.live),
            addresses(&self.dropped),
            native,
            addresses(&self.pinned),
            addresses(&self.targets)
        )
        .unwrap();
    }
}

fn readers_by_slot(g: &Graph) -> BTreeMap<u32, Entries> {
    let mut readers = BTreeMap::<u32, Entries>::new();
    for (&e, n) in &g.functions {
        for &slot in &n.data_refs {
            readers.entry(slot).or_default().insert(e);
        }
    }
    readers
}

fn analyze_runs<'a>(g: &Graph, keep: &Keep, plan: &'a emit::pruned::Replaced) -> Vec<Run<'a>> {
    let readers = readers_by_slot(g);
    let mut found = Vec::new();
    let mut words = g.stored_at.iter().peekable();
    while let Some((&first, _)) = words.peek().copied() {
        let mut last = first;
        let mut users = Entries::new();
        let mut pinned = Entries::new();
        let mut targets = Entries::new();
        while let Some((&at, &target)) = words.peek().copied() {
            if at != first && last.checked_add(4) != Some(at) {
                break;
            }
            last = at;
            if let Some(from) = readers.get(&at) {
                users.extend(from);
            }
            if g.data_pointed.contains(&at) {
                pinned.insert(at);
            }
            if keep.kept.contains(&target) {
                targets.insert(target);
            }
            words.next();
        }
        if targets.is_empty() {
            continue;
        }
        let (live, dropped): (Entries, Entries) = users.into_iter().partition(|a| keep.kept.contains(a));
        // A replaced constructor can still pass a table to guest code.
        // Show its owner beside the original readers, even on a full cut.
        let native = dropped
            .iter()
            .filter_map(|e| {
                let root = plan.entries.get(e).or_else(|| plan.declared.get(e))?;
                Some((*e, root.feature.as_str()))
            })
            .collect();
        found.push(Run {
            first,
            last,
            live,
            dropped,
            native,
            pinned,
            targets,
        });
    }
    found
}

pub(super) fn report(g: &Graph, keep: &Keep, links: &Links, plan: &emit::pruned::Replaced) -> (String, Entries) {
    let found = analyze_runs(g, keep, plan);
    let mut runs = String::from(HEADER);
    let mut candidates = Entries::new();
    let mut blocked = Entries::new();
    for run in &found {
        run.write_row(&mut runs);
        if run.only_dropped_readers() {
            candidates.extend(run.targets.iter().copied());
        } else {
            // One shared or unexplained slot vetoes a callback, even when
            // another table has only replaced consumers.
            blocked.extend(run.targets.iter().copied());
        }
    }
    candidates.retain(|a| !blocked.contains(a) && links.incoming[a].callers.is_empty() && !links.incoming[a].pinned());
    (runs, candidates)
}

#[test]
fn shared_unknown_and_indirect_tables_veto_a_callback() {
    use super::tests::graph;
    let mut g = graph();
    g.stored_at.extend([
        (100, 20),
        (104, 30),
        (108, 40),
        (112, 50),
        (200, 30),
        (300, 40),
        (400, 50),
    ]);
    g.stored.extend([20, 30, 40, 50]);
    g.functions.get_mut(&60).unwrap().data_refs.extend([100, 300]);
    g.functions.get_mut(&10).unwrap().data_refs.insert(400);
    g.data_pointed.insert(300);
    for f in g.functions.values_mut() {
        f.targets.clear();
    }
    let keep = analyze::prune::keep_in(&g, &Entries::new(), &Entries::new());
    let links = Links::build(&g, &keep, &Entries::new());
    let mut plan = emit::pruned::Replaced::default();
    plan.entries.insert(
        60,
        emit::pruned::Root {
            entry: 60,
            point: "constructor".into(),
            feature: "host:lifetime".into(),
        },
    );
    let (runs, candidates) = report(&g, &keep, &links, &plan);
    assert!(runs.contains("0000003c=host:lifetime"));
    assert_eq!(runs.lines().count(), 5);
    assert_eq!(candidates, Entries::from([20]));
}
