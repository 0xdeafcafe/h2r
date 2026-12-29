//! Check the scenario tables independently of collision and seam composition.
//! Only the geometry descriptors and tag resolvers are fixtures.
use super::*;
use h3_map::campaign as source;

fn block(root: &Block, offset: u32) -> (u32, &Block) {
    root.fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { count, child } if f.offset == offset => Some((*count, child)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing block {offset:#x}"))
}

fn check_handoff(root: &Block, stem: &str, pitch: i16) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Pass, Vm, VmImage};

    // These expectations come from the named helper each retail insertion
    // calls. The writer reads the arguments from the source expression tree.
    let (helper, release, duration, waits): (_, _, _, &[u32]) =
        ("cinematic_fade_to_title", 15, 15, &[15, 1, 1, 15]);
    let scenario = fade::tests::decode(root);
    assert_eq!(scenario.scripts().len(), 1, "{stem}");
    let script = scenario.script(helper).unwrap();
    assert_eq!(script.kind(), 0);
    // The VM log only contains engine calls. Check the final waits too.
    let get = |id| scenario.node(id).unwrap();
    let mut next = get(hs::Datum(get(script.root()).data())).next();
    let mut sleeps = Vec::new();
    for _ in 0..waits.len() + 3 {
        let node = get(next);
        if node.opcode() == 19 {
            let value = get(hs::Datum(node.data())).next();
            sleeps.push(get(value).data());
        }
        next = node.next();
    }
    assert_eq!(next, hs::Datum::NULL, "{stem}");
    assert_eq!(sleeps, waits, "{stem}");
    let global = &scenario.globals()[0];
    assert_eq!(scenario.node(global.root()).unwrap().data() as i16, pitch);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut vm = Vm::new(&scenario, &catalog, &image);
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 10;
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    for tick in 0..=180 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
    }
    assert!(vm.faults().is_empty(), "{stem}: {:?}", vm.faults());
    let calls: Vec<_> = host
        .log
        .iter()
        .map(|c| (c.tick, c.index, c.arguments.clone()))
        .collect();
    assert_eq!(
        calls,
        [
            (release, 555, vec![]),
            (release, 449, vec![0]),
            (release + 2, 552, vec![0, 0, 0, duration]),
        ],
        "{stem}"
    );
}

#[test]
#[ignore = "reads the Halo 3 disc and runs opening camera handoffs on the Halo 2 script VM"]
fn disc_campaign_source_scenarios() {
    let Some(path) = crate::tests::iso_path() else {
        return;
    };
    let image = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let mut count = 0;
    for entry in source::inventory(image().unwrap()).unwrap() {
        let stem = entry.info.scenario.as_str();
        if stem == "010_jungle" || !source::campaign_map(stem) {
            continue;
        }
        let mut set = h3_map::disc::open_set(image, stem).unwrap();
        let map = &mut set.main;
        let mission = source::read_mission(map, &entry).unwrap();
        let film = source::cutscene_level(stem);
        let opening = if film {
            let scene = source::cutscene(map, &mission).unwrap();
            let bsp_index = scene.members[0].bsp_index;
            // The floor itself needs the collision, which this test leaves out.
            scene.opening(std::array::from_fn(|_| source::PlayerStart {
                player_type: 0,
                bsp_index,
                flag_index: source::PlayerStart::NO_FLAG,
                position: [0.; 3],
                facing: [0.; 2],
            }))
        } else {
            source::mission_opening(map, &mission).unwrap()
        };
        let prefix = Game::Halo3.prefix();
        let bsps: Vec<_> = opening
            .members
            .iter()
            .map(|m| {
                let name = map.tag_name(m.bsp).unwrap();
                let len = mission.bsps[m.bsp_index].clusters as usize;
                BspRef {
                    sbsp: crate::structure::key(prefix, FourCC(*b"sbsp"), name),
                    ltmp: crate::structure::key(prefix, FourCC(*b"ltmp"), name),
                    checksum: 0,
                    centroids: vec![[0.; 3]; len],
                    acoustics: crate::acoustics::Acoustics {
                        clusters: vec![[-1, -1]; len],
                        ..Default::default()
                    },
                    camera_slots: 0,
                }
            })
            .collect();
        let path = map.tag_name(mission.scenario.id).unwrap();
        let mut level = Level {
            key: crate::structure::key(prefix, FourCC(*b"scnr"), path),
            bsps: &bsps,
            fog: None,
            items: &|o| Ok(o.key(Game::Halo3.prefix())),
            objects: &|o| Ok(o.key(Game::Halo3.prefix())),
            skies: &|o| {
                Ok(crate::structure::key(
                    Game::Halo3.prefix(),
                    FourCC(*b"sky "),
                    &o.path,
                ))
            },
            sound_scenery: &|_| Err("sound conversion outside this test".into()),
        };
        let c = convert(map, &mission, &opening, &level).unwrap_or_else(|e| panic!("{stem}: {e}"));
        match stem {
            "020_base" => crows_nest::check(&c, map, &mission, opening.script_pitch),
            "030_outskirts" => tsavo::check(&c.root, map, &mission, opening.script_pitch),
            "040_voi" => storm::check(&c, map, &mission, opening.script_pitch),
            "110_hc" => cortana::check(&c.root, map, &mission, opening.script_pitch),
            "120_halo" => halo::check(&c, map, &mission, &opening),
            // Workertown runs its linked encounter and display together in its own test.
            "050_floodvoi" => {}
            "070_waste" => ark::check(&c.root, map, &mission, opening.script_pitch),
            "100_citadel" => covenant::check(&c.root, map, &mission, &opening),
            _ if film => {
                let scenario = fade::tests::decode(&c.root);
                assert!(scenario.script("film_level_start").is_some(), "{stem}");
            }
            _ => check_handoff(&c.root, stem, opening.script_pitch),
        }
        let scenario = &mission.scenario.root;
        assert_eq!(block(&c.root, BSPS).0 as usize, bsps.len(), "{stem}");
        assert_eq!(block(&c.root, 0x100).0, 4, "{stem}");
        assert_eq!(
            block(&c.root, PROFILES).0 as usize,
            rows(scenario, "player_starting_profile").unwrap().len().max(usize::from(film)),
            "{stem}"
        );
        let (n, volumes) = block(&c.root, flocks::TRIGGER_VOLUMES);
        let src = rows(scenario, "trigger_volumes").unwrap();
        assert_eq!(n as usize, src.len(), "{stem}");
        for (i, volume) in src.iter().enumerate() {
            let offset = i * flocks::TRIGGER_VOLUME + 4;
            assert_eq!(
                &volumes.bytes[offset..offset + 2],
                &(int(volume, "object_name_index").unwrap() as i16).to_le_bytes(),
                "{stem} volume {i}"
            );
        }
        assert!(
            c.to_store()
                .unwrap_or_else(|e| panic!("{stem}: {e}"))
                .templates
                .is_empty()
        );
        level.bsps = &bsps[..bsps.len() - 1];
        assert!(
            convert(map, &mission, &opening, &level).is_err(),
            "{stem} accepted incomplete BSPs"
        );
        if stem == "070_waste" {
            ark_flights::check(&c, &mut set, &mission, &opening);
        }
        count += 1;
    }
    assert_eq!(count, 10);
}
