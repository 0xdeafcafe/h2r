use super::*;
use h3_map::TagId;
use h3_map::campaign::squads::{Condition, Group, Loadout};

fn child(b: &Block, offset: u32) -> (u32, &Block) {
    b.fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { count, child } if f.offset == offset => Some((*count, child)),
            _ => None,
        })
        .unwrap()
}

fn half(b: &Block, off: usize) -> i16 {
    i16::from_le_bytes(b.bytes[off..off + 2].try_into().unwrap())
}

fn entry(index: usize, path: &str) -> Palette {
    Palette {
        index,
        id: TagId::new(index as u16, 2),
        path: path.into(),
    }
}

fn fixture() -> (Converted, Allies) {
    let empty = Loadout {
        character: None,
        primary: None,
        secondary: None,
        equipment: None,
        vehicle: None,
        grenades: 0,
        vehicle_variant: String::new(),
    };
    let start = Start {
        index: 0,
        name: "johnson".into(),
        name_sid: 1687,
        place_on: 0,
        flags: 4,
        position: [1.5, -2.5, 3.0],
        facing: [0.25, -0.5],
        roll: 0.1,
        bsp: 0,
        reference_frame: -1,
        seat: 0,
        loadout: empty.clone(),
        actor_variant: "sg1".into(),
        script: -1,
        activity_name: String::new(),
        activity: 0,
        activity_variant: 0,
    };
    let johnson = Fireteam {
        index: 0,
        place_on: 0,
        count: 1,
        major_upgrade: 0,
        loadout: Loadout {
            character: Some(entry(8, "johnson")),
            primary: Some(entry(10, "rifle")),
            ..empty
        },
        script: -1,
        activity_name: "stand".into(),
        activity: 0,
        starts: vec![start],
    };
    let mut marines = johnson.clone();
    marines.index = 1;
    marines.loadout.character = Some(entry(0, "marine"));
    marines.starts[0].name = "marine".into();
    marines.starts[0].loadout.primary = Some(entry(3, "pistol"));
    marines.starts[0].loadout.secondary = Some(entry(10, "rifle"));
    let allies = Allies {
        groups: vec![Group {
            index: 4,
            name: "allies".into(),
            parent: -1,
            objective: -1,
        }],
        squads: vec![Squad {
            index: 1,
            name: "squad".into(),
            condition: Condition::Solo,
            expression: TagId::new(17, 2),
            flags: 0,
            team: 0,
            parent: 4,
            zone: 0,
            trigger: 0,
            objective: 0,
            task: -1,
            fireteams: vec![johnson, marines],
        }],
    };
    let mut refs = Refs::new();
    let mut root = fresh_root();
    let key = |g, p: &str| crate::structure::key(Game::Halo3.prefix(), g, p);
    let mut existing = Block::zeroed(0x28);
    existing.tag_ref(0, refs.id(&key(WEAP, "rifle")));
    root.block(WEAPONS, 1, existing);
    (
        Converted {
            root,
            refs,
            key: key(FourCC(*b"scnr"), r"levels\solo\010_jungle\010_jungle"),
            report: Report::default(),
        },
        allies,
    )
}

#[test]
fn remaps_sparse_slots_and_keeps_script_placement() {
    let (mut c, a) = fixture();
    let written = required(&a).unwrap();
    let b = write(&mut c, &a, &written).unwrap();
    assert_eq!(b.groups[&4], 0);
    assert_eq!(b.squads[&1], 0);
    assert_eq!(b.starts[&(1, 1, 0)], 1);
    assert_eq!(b.placements[0].1.condition, Condition::Solo);
    assert_eq!(child(&c.root, WEAPONS).0, 2);
    assert_eq!(child(&c.root, CHARACTERS).0, 2);
    let (_, s) = child(&c.root, SQUADS);
    assert_eq!((half(s, 0x2c), half(s, 0x2e)), (2, 2));
    assert_eq!(half(s, 0x26), 0);
    for off in [0x34, 0x36, 0x38, 0x3c, 0x3e, 0x42, 0x70] {
        assert_eq!(half(s, off), -1)
    }
    let (n, p) = child(s, 0x48);
    assert_eq!(n, 2);
    assert_eq!((half(p, 0x20), half(p, 0x22), half(p, 0x24)), (1, 0, -1));
    assert_eq!((half(p, 0x84), half(p, 0x86), half(p, 0x88)), (0, 1, 0));
    assert_eq!(&p.bytes[0x18..0x1c], &(-0.5_f32).to_le_bytes());
    assert_eq!(half(p, 0x60), -1);
    assert!(
        p.fixups
            .iter()
            .any(|f| f.offset == 0x30 && f.kind == FixupKind::StringId("sg1".into()))
    );
    assert!(write(&mut c, &a, &written).is_err());
}

#[test]
fn no_unit_or_other_game_substitution_and_no_partial_writes() {
    let (mut c, mut a) = fixture();
    let before = c.root.clone();
    let mut written = required(&a).unwrap();
    let johnson = crate::structure::key(Game::Halo3.prefix(), CHAR, "johnson");
    assert!(written.remove(&johnson));
    written.insert(TagKey::new(FourCC(*b"bipd"), &johnson.path));
    written.insert(TagKey::new(CHAR, "johnson"));
    assert!(
        write(&mut c, &a, &written)
            .unwrap_err()
            .to_string()
            .contains("johnson")
    );
    assert_eq!(c.root, before);
    written.insert(johnson);
    a.squads[0].fireteams[1].count = 0;
    assert!(write(&mut c, &a, &written).is_err());
    assert_eq!(c.root, before);
    a.squads[0].fireteams[1].count = 1;
    a.squads[0].fireteams[1].loadout.character = Some(entry(8, "marine"));
    assert!(required(&a).is_err());
}

#[test]
fn arbiter_squad_is_solo_only_and_marines_stop_after_two_players() {
    assert!(placed(Condition::Always, 4));
    assert!(placed(Condition::Solo, 1));
    assert!(!placed(Condition::Solo, 2));
    assert!(placed(Condition::AtMostPlayers(2), 2));
    assert!(!placed(Condition::AtMostPlayers(2), 3));
}
