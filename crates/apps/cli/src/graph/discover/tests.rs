use super::batches::{candidates, toward};
use super::*;
use analyze::prune::{Node, keep_in};

pub(super) fn graph() -> Graph {
    let mut g = Graph::default();
    // Two independent entry points, a private cycle and a shared helper.
    for (a, source, targets) in [
        (10, Source::Entry, vec![20, 30]),
        (20, Source::Call, vec![40, 60]),
        (30, Source::Call, vec![60]),
        (40, Source::Call, vec![50]),
        (50, Source::Call, vec![40]),
        (60, Source::Call, vec![]),
    ] {
        g.functions.insert(
            a,
            Node {
                source,
                targets: targets.into_iter().collect(),
                refs: Entries::new(),
                data_refs: Entries::new(),
                data_addrs: Entries::new(),
                bytes: 10,
            },
        );
    }
    g
}

#[test]
fn the_module_has_two_interfaces_and_a_shared_helper() {
    let g = graph();
    let keep = keep_in(&g, &Entries::new(), &Entries::new());
    let links = Links::build(&g, &keep, &Entries::new());
    let members = Entries::from([20, 30, 40, 50, 60]);
    let groups = BTreeMap::from([((Kind::Module, "team".into()), members.clone())]);
    let batches = candidates(&keep, &links, &members, groups);
    let b = batches.iter().find(|b| b.kind == Kind::Module).unwrap();
    assert_eq!(b.ports, Entries::from([20, 30]));
    assert_eq!(b.estimate, members);
    assert!(!links.doms.dominated(20).unwrap().contains(&60));
    assert!(!links.doms.dominated(30).unwrap().contains(&60));
    let (ports, steps) = toward(&batches, &links, 1);
    assert_eq!(ports, b.ports);
    assert_eq!(steps.len(), 1);
    assert!(toward(&batches, &links, 6).0.is_empty());
    let after = keep_in(&g, &b.ports, &Entries::new());
    assert_eq!(after.kept, Entries::from([10]));
}

#[test]
fn a_dsp_word_does_not_make_an_ordinary_callee_a_callback() {
    let mut g = graph();
    g.stored.insert(50);
    g.stored_at.insert(0x830, 50);
    g.dolby_only.insert(50);
    let keep = keep_in(&g, &Entries::new(), &Entries::new());
    let links = Links::build(&g, &keep, &Entries::new());
    assert!(links.incoming[&50].slots.is_empty());
    assert!(links.doms.dominated(20).unwrap().contains(&50));
    assert!(!links.edges.contains(&(0x830, "stored", 50, 50)));
}

#[test]
fn dispatcher_entry_pins_its_owner_without_a_stored_edge() {
    let mut g = graph();
    g.interior.extend([(41, 40), (42, 40)]);
    g.jump_targets.insert(41);
    let keep = keep_in(&g, &Entries::new(), &Entries::new());
    let links = Links::build(&g, &keep, &Entries::new());
    assert_eq!(links.incoming[&40].interior, Entries::from([41]));
    assert!(links.incoming[&40].pinned());
}

#[test]
fn no_island_claims_a_shared_callback_or_resume() {
    let mut g = graph();
    g.stored.insert(50);
    g.stored_at.insert(0x830, 50);
    g.interior.insert(41, 40);
    g.functions.get_mut(&30).unwrap().refs.insert(41);
    let extra = Entries::from([22]);
    let keep = keep_in(&g, &Entries::new(), &extra);
    let links = Links::build(&g, &keep, &extra);
    assert_eq!(links.incoming[&20].rust, extra);
    assert!(links.incoming[&40].pinned());
    assert!(links.edges.contains(&(30, "held", 41, 40)));
    assert_eq!(links.incoming[&50].slots, Entries::from([0x830]));
    assert_eq!(links.doms.dominated(20).unwrap(), [20]);
    assert_eq!(links.doms.dominated(40).unwrap(), [40]);
}

#[test]
fn the_first_keep_reason_does_not_hide_another_table_reader() {
    let mut g = graph();
    g.stored.insert(60);
    g.stored_at.extend([(100, 50), (104, 60)]);
    for entry in [20, 30] {
        let n = g.functions.get_mut(&entry).unwrap();
        n.targets.remove(&60);
        n.data_refs.insert(100);
    }
    let keep = keep_in(&g, &Entries::new(), &Entries::new());
    let links = Links::build(&g, &keep, &Entries::new());
    for from in [20, 30] {
        assert!(links.edges.contains(&(from, "table", 60, 60)));
    }
    assert_eq!(links.incoming[&60].callers, Entries::from([20, 30]));
}
