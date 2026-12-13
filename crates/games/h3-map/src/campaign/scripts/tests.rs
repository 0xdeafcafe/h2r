use super::*;
use crate::{
    FourCc, def,
    tag::{self, TagMemory},
};

struct Bytes(Vec<u8>);

impl TagMemory for Bytes {
    fn read_addr(&mut self, addr: u32, len: usize) -> Result<Vec<u8>> {
        Ok(self.0[addr as usize..][..len].to_vec())
    }
}

impl Bytes {
    fn words(&mut self, offset: usize, words: &[u32]) {
        for (word, bytes) in words.iter().zip(self.0[offset..].chunks_exact_mut(4)) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
    }

    fn parse(mut self) -> Result<Program> {
        let def = def::group(FourCc::new("scnr").unwrap()).unwrap();
        Program::read(&tag::read_root(&mut self, TagId(0), 0, def)?.root)
    }
}

const NODES: usize = 0x1000;
const NULL: u32 = u32::MAX;
fn id(i: u16) -> u32 {
    TagId::new(i, 0xe000 + i).0
}

// Invented source. boot wakes task, then invokes helper. The last slot
// contains invalid data and is reachable only in a damaged fixture.
fn fixture() -> Bytes {
    let mut b = Bytes(vec![0; 0x1200]);
    let tokens = b"begin\0wake\0task\0helper\0";
    b.words(0x3e0, &[tokens.len() as u32, 0, 0, 0x800]);
    b.0[0x800..0x800 + tokens.len()].copy_from_slice(tokens);
    b.words(0x3f4, &[3, 0x900]);
    for (i, (name, kind, root)) in [("boot", 0, 0), ("task", 1, 7), ("helper", 3, 9)]
        .into_iter()
        .enumerate()
    {
        let off = 0x900 + 0x34 * i;
        b.0[off..off + name.len()].copy_from_slice(name.as_bytes());
        b.words(off + 0x20, &[kind << 16 | 4, id(root)]);
    }
    b.words(0x4a4, &[12, NODES as u32]);
    for (i, (opcode, ty, flags, next, token, value)) in [
        (0, 4, 8, NULL, 0, id(1)),
        (0, 2, 9, id(2), 0, 0),
        (22, 4, 8, id(5), 0, id(3)),
        (22, 2, 9, id(4), 6, 0),
        (10, 10, 9, NULL, 11, 0x1ffff),
        (2, 4, 10, NULL, 0, id(6)),
        (2, 2, 9, NULL, 16, 0),
        (0, 4, 8, NULL, 0, id(8)),
        (0, 2, 9, NULL, 0, 0),
        (0, 4, 8, NULL, 0, id(10)),
        (0, 2, 9, NULL, 0, 0),
    ]
    .into_iter()
    .enumerate()
    {
        b.words(
            NODES + 24 * i,
            &[
                (0xe000 + i as u32) << 16 | opcode,
                ty << 16 | flags,
                next,
                token,
                value,
            ],
        );
    }
    b.words(NODES + 24 * 11, &[0xe00bbaba, 0xbaba0000]);
    b
}

#[test]
fn calls_keep_their_own_arguments_and_distinguish_script_references() {
    let p = fixture().parse().unwrap();
    let body = &p.scripts[0].root;
    assert_eq!(body.args.len(), 2);
    assert_eq!(body.args[0].kind, Kind::Builtin);
    assert_eq!(body.args[0].args[0].kind, Kind::Script(1));
    assert_eq!(body.args[1].kind, Kind::Call(2));
    assert_eq!(
        body.walk().map(|n| n.id.index()).collect::<Vec<_>>(),
        [0, 2, 4, 5]
    );
}

#[test]
fn malformed_links_call_heads_and_bindings_fail_at_the_source() {
    for (row, offset, word, reason) in [
        (0, 16, id(1) ^ 0x10000, "invalid expression"),
        (1, 8, id(0), "repeated expression"),
        (1, 8, id(23), "out of range"),
        (2, 16, id(4), "invalid call head"),
        (3, 12, u32::MAX, "missing function"),
        (4, 16, 0x2ffff, "script_name"),
        (4, 4, 7 << 16 | 9, "invalid wake"),
        (5, 0, 0xe0050001, "invalid call head"),
        (6, 12, 11, "script_name"),
        (6, 8, id(11), "unknown type"),
    ] {
        let mut b = fixture();
        b.words(NODES + 24 * row + offset, &[word]);
        let error = b.parse().unwrap_err().to_string();
        assert!(
            error.contains(reason),
            "row {row} expected {reason}, got {error}"
        );
    }
}

#[test]
#[ignore = "reads Sierra 117 on the Halo 3 disc ($H3_ISO)"]
fn disc_sierra_opening_dependencies_and_checkpoint_continuation() {
    let image = || crate::tests::image().expect("set H3_ISO to the Halo 3 Xbox 360 disc");
    let entry = crate::campaign::inventory(image())
        .unwrap()
        .into_iter()
        .find(|e| e.info.map_id == 3010)
        .unwrap();
    let mut set = crate::disc::open_set(|| Ok(image()), &entry.info.scenario).unwrap();
    let mission = crate::campaign::read_mission(&mut set.main, &entry).unwrap();
    let trace = sierra_117_scripts(&set.main, &mission).unwrap();
    assert_eq!(trace.startup, [34, 372]);
    assert_eq!(trace.continuous, [35, 36, 37, 38, 437, 466, 471]);
    assert_eq!(
        (trace.insertion, trace.insertion_global, trace.encounter),
        (362, 109, 373)
    );
    assert_eq!(trace.squads, [1, 0, 2]);
    assert_eq!(
        (
            trace.before.volume,
            trace.before.interval,
            trace.before.expression.index()
        ),
        (24, 1, 17309)
    );
    assert_eq!((trace.control_global, trace.save.index()), (110, 17325));
    assert_eq!(
        (
            trace.resume.volume,
            trace.resume.interval,
            trace.resume.expression.index()
        ),
        (25, 1, 17327)
    );
    let route = trace.jungle_route(&set.main, &mission).unwrap();
    assert_eq!((route.crater.len(), route.jungle.len()), (10, 3));
    assert_eq!(route.after_placements.len(), 5);
    assert_eq!(route.path_entrance.expression.index(), 17106);
    assert_eq!(route.path_a.len(), 9);
    for (i, gate) in route.path_a.iter().enumerate() {
        assert_eq!(gate.volumes, [(format!("tv_pa_{:02}", i + 1), 62 + i)]);
        assert_eq!(gate.value as usize, i + 1);
        assert_eq!((gate.save, gate.interval), (i < 3, None));
    }
    assert_eq!((route.substation_entrance.volume, route.substation_entrance.interval), (71, 1));
    assert_eq!(route.substation.len(), 10);
    for (i, gate) in route.substation.iter().enumerate() {
        assert_eq!(gate.volumes, [(format!("tv_ss_{:02}", i + 1), 72 + i)]);
        assert_eq!(gate.value as usize, i + 1);
        assert_eq!((gate.save, gate.interval), (i != 2, None));
    }
    assert_eq!(route.path_b_entrance.expression.index(), 17148);
    assert_eq!((route.path_b_entrance.volume, route.path_b_entrance.interval), (85, 1));
    assert_eq!(route.path_b.len(), 7);
    for (i, volume) in [86, 132, 133, 134, 135, 136, 159].into_iter().enumerate() {
        let gate = &route.path_b[i];
        assert_eq!(gate.volumes, [(format!("tv_pb_{:02}", i + 1), volume)]);
        assert_eq!(gate.value as usize, i + 1);
        assert_eq!((gate.save, gate.interval), (i % 2 == 0, None));
    }
    let ambush = &route.ambush;
    assert_eq!((ambush.entrance.expression.index(), ambush.entrance.volume), (17169, 87));
    for (i, expected) in [
        &[88, 89][..], &[89, 90, 91], &[141, 90, 91, 92, 93, 94],
        &[90, 91, 92, 93, 94], &[91, 92, 93, 94],
    ].into_iter().enumerate() {
        let gates = &ambush.gates[i];
        assert!(gates.iter().map(|(_, w)| w.volume).eq(expected.iter().copied()));
        assert!(gates.iter().all(|(_, w)| w.interval == 5 && w.expression == gates[0].1.expression));
    }
    assert!(ambush.transition.iter().map(|g| (g.gate.volume, g.save))
        .eq([(137, false), (138, true), (139, false), (140, true)]));
    assert_eq!(route.camp.entrance.expression.index(), 17085);
    assert_eq!(route.camp.entrance.interval, 1);
    assert_eq!(route.camp.initial.volume, 122);
    assert_eq!(route.camp.gates.iter().map(Vec::len).collect::<Vec<_>>(), [1, 2, 2, 3, 2]);
    assert_eq!(route.camp.gates[0][0].1.volume, 52);
    assert_eq!(route.camp.gates[2][1].1.volume, 56);
    assert!(route.camp.gates.iter().flatten().all(|(_, w)| w.interval == 5));
    for (step, (value, expression, indices, interval, save)) in route.after_placements.iter().zip([
        (4, 17745, &[42][..], Some(1), true),
        (5, 17774, &[43][..], None, false),
        (6, 17789, &[44, 151][..], Some(1), true),
        (7, 17812, &[45][..], Some(1), true),
        (8, 17830, &[46][..], Some(1), false),
    ]) {
        assert_eq!((step.value, step.expression.index()), (value, expression));
        assert_eq!((step.interval, step.save), (interval, save));
        assert!(
            step.volumes
                .iter()
                .map(|(_, i)| *i)
                .eq(indices.iter().copied())
        );
    }
    let opening = &trace.opening;
    assert_eq!(
        (
            opening.scripts.len(),
            opening.globals.len(),
            opening.expressions.len(),
            opening.builtins.len()
        ),
        (34, 26, 1804, 107)
    );
    assert_eq!(trace.background.scripts.len(), 15);
    assert!(opening.scripts.contains(&86));
    assert!(!opening.scripts.contains(&366), "alternate insertion");
    let mut saves = Vec::new();
    let mut reverts = Vec::new();
    for (i, script) in trace.program.scripts.iter().enumerate() {
        for node in script.root.walk().filter(|e| e.kind == Kind::Builtin) {
            match node.checkpoint_call() {
                Some(CheckpointCall::Save | CheckpointCall::Immediate)
                    if opening.expressions.contains(&node.id) =>
                {
                    saves.push((i, node.id.index()))
                }
                Some(CheckpointCall::Revert) => {
                    assert!(!opening.expressions.contains(&node.id));
                    assert!(!trace.background.expressions.contains(&node.id));
                    reverts.push((i, node.id.index()));
                }
                _ => {}
            }
        }
    }
    assert_eq!(saves, [(5, 72), (16, 819), (87, 4602), (373, 17325)]);
    assert_eq!(reverts, [(11, 316)]);
}
