use super::*;
use map::build::FixupKind;

// Lay out just the four fresh HS fields. The real decoder checks the
// roots, salts, function-name children and sibling links on entry.
fn decode(root: &Block) -> hs::Scenario {
    let mut bytes = root.bytes.clone();
    for f in &root.fixups {
        let (count, child) = match &f.kind {
            FixupKind::Block { count, child } => (*count, child),
            FixupKind::Data(data) => (data.bytes.len() as u32, data),
            _ => panic!("unexpected HS fixup"),
        };
        let at = f.offset as usize;
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        let address = bytes.len() as u32;
        bytes[at..at + 4].copy_from_slice(&count.to_le_bytes());
        bytes[at + 4..at + 8].copy_from_slice(&address.to_le_bytes());
        bytes.extend_from_slice(&child.bytes);
    }
    hs::Scenario::decode(&bytes, 0).unwrap()
}

#[test]
fn the_startup_keeps_the_pitch_and_the_ordered_transition_operands() {
    let mut root = Block::zeroed(0x3e0);
    let transition = Transition {
        before: [2, 3, 4, 5],
        colour: [0.25f32.to_bits(), 0.5f32.to_bits(), 1.0f32.to_bits()],
        duration: 11,
        after: 13,
    };
    emit(&mut root, -11, &transition).unwrap();
    let scenario = decode(&root);
    assert_eq!(scenario.globals().len(), 1);
    let pitch = &scenario.globals()[0];
    assert_eq!(pitch.name().unwrap(), "g_player_start_pitch");
    assert_eq!(scenario.node(pitch.root()).unwrap().data() as i16, -11);
    assert_eq!(scenario.scripts().len(), 1);
    let startup = scenario.script(FADE).unwrap();
    assert_eq!((startup.kind(), startup.return_type()), (0, 4));
    let names = scenario.builtin_names().unwrap();
    let get = |id| scenario.node(id).unwrap();
    let begin = get(startup.root());
    assert_eq!(names[&begin.opcode()], "begin");
    let mut call = get(hs::Datum(begin.data())).next();
    for (name, args) in [
        ("sleep", vec![2]),
        ("sleep", vec![3]),
        ("cinematic_stop", vec![]),
        ("camera_control", vec![0]),
        ("sleep", vec![4]),
        ("sleep", vec![5]),
        ("fade_in", vec![0x3e80_0000, 0x3f00_0000, 0x3f80_0000, 11]),
        ("sleep", vec![13]),
    ] {
        let node = get(call);
        assert_eq!(names[&node.opcode()], name);
        let mut operand = get(hs::Datum(node.data())).next();
        for value in args {
            assert_eq!(get(operand).data(), value);
            operand = get(operand).next();
        }
        assert_eq!(operand, hs::Datum::NULL);
        call = node.next();
    }
    assert_eq!(call, hs::Datum::NULL);
    assert!(duration(Op::Short(-1)).is_err());
    assert!(duration(Op::Global(0)).is_err());
}

#[test]
#[ignore = "reads the owner's Halo 3 and Halo 2 discs"]
fn disc_sierra_camera_release_and_fade_run_once_on_the_h2_vm() {
    use h3_map::campaign;
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Pass, Vm, VmImage};
    use std::io::BufReader;
    let path = crate::tests::iso_path().expect("set H3_ISO");
    let open = || std::fs::File::open(&path).map(BufReader::new);
    let entry = campaign::inventory(open().unwrap())
        .unwrap()
        .into_iter()
        .find(|m| m.info.map_id == 3010)
        .unwrap();
    let mut set = h3_map::disc::open_set(open, &entry.info.scenario).unwrap();
    let mission = campaign::read_mission(&mut set.main, &entry).unwrap();
    let scripts = campaign::scripts::sierra_117_scripts(&set.main, &mission).unwrap();
    let mut root = Block::zeroed(0x3e0);
    write(&mut root, scripts.placement.script_pitch, &scripts).unwrap();
    let scenario = decode(&root);

    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let disc = std::env::var_os("H2_DISC")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            [
                here.join("../../../disc/halo2.iso"),
                here.join("../../../../../../disc/halo2.iso"),
            ]
            .into_iter()
            .find(|p| p.exists())
            .expect("set H2_DISC")
        });
    let mut iso = xiso::Xiso::open(BufReader::new(std::fs::File::open(disc).unwrap())).unwrap();
    let entry = iso
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| {
            e.path
                .trim_start_matches(['/', '\\'])
                .eq_ignore_ascii_case("default.xbe")
        })
        .unwrap();
    let bytes = iso.read(&entry).unwrap();
    let executable = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&executable).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    for (index, evaluator) in [
        (0, 0x207c20),
        (19, 0x2087e0),
        (449, 0x2a8970),
        (552, 0x2a9640),
        (555, 0x2a9760),
    ] {
        assert_eq!(catalog.function(index).unwrap().evaluate(), evaluator);
    }
    let image = VmImage::from_xbe(&executable, &catalog).unwrap();
    let mut vm = Vm::new(&scenario, &catalog, &image);
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 10;
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    for tick in 0..90 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
    }
    assert!(vm.faults().is_empty(), "{:?}", vm.faults());
    let calls: Vec<_> = host
        .log
        .iter()
        .map(|call| (call.tick, call.index, call.arguments.clone()))
        .collect();
    assert_eq!(
        calls,
        [
            (30, 555, vec![]),
            (30, 449, vec![0]),
            (32, 552, vec![0, 0, 0, 15])
        ]
    );
}
