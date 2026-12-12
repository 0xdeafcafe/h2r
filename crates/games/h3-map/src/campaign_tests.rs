//! Synthetic source maps and an opt-in inventory of the owner's disc.
use super::*;
use std::io::Cursor;

fn put(bytes: &mut [u8], offset: usize, words: &[u32]) {
    for (i, word) in words.iter().enumerate() {
        let start = offset + 4 * i;
        bytes[start..start + 4].copy_from_slice(&word.to_be_bytes());
    }
}

#[test]
fn manifest_preserves_source_order_and_rejects_ambiguous_or_truncated_chunks() {
    let mut file = vec![0; 0x30 + 0x1318 + 12];
    file[..4].copy_from_slice(b"_blf");
    put(&mut file, 4, &[0x30]);
    file[0x30..0x34].copy_from_slice(b"cmpn");
    put(&mut file, 0x34, &[0x1318, 0x0001_0001, 7]);
    put(&mut file, 0x30 + 0x1214, &[98, 21]);
    file[0x1348..0x134c].copy_from_slice(b"_eof");
    put(&mut file, 0x134c, &[12]);
    assert_eq!(manifest(&file).unwrap(), (7, vec![98, 21]));
    for (at, bad) in [(4, 0), (0x34, u32::MAX), (0x38, 2), (0x1244, 0), (0x1248, 98)] {
        let mut damaged = file.clone();
        put(&mut damaged, at, &[bad]);
        assert!(manifest(&damaged).is_err(), "{at:#x}");
    }
    assert!(manifest(&file[..file.len() - 1]).is_err());
    file.extend_from_within(0x30..);
    assert!(manifest(&file).is_err());
}

// Addresses equal file offsets. The two structures are lit by rows 2 and 0.
// The switch begins a load but doesn't commit it. One script calls a named
// function through a child link, then visits the parent's next expression.
fn invented() -> Vec<u8> {
    let mut b = crate::testing::shared_map(&[]);
    b.resize(0x6000, 0);
    let path = br"levels\solo\invented\invented";
    put(&mut b, 8, &[0x6000]);
    put(&mut b, 0x10, &[0x4000, 0x4000, 0x2000]);
    put(&mut b, 0x13c, &[0]);
    b[0x1b0..0x1b0 + path.len()].copy_from_slice(path);
    put(&mut b, 0x2e8, &[0x4000]);
    put(&mut b, 0x47c, &[0x3000, 0x1000, 0, 0, 0x4000, 0x2000]);
    put(&mut b, 0x2b4, &[1, 0x3020, 32, 0x3000]);
    b[0x3020..0x3020 + path.len()].copy_from_slice(path);
    put(&mut b, 0x158, &[1, 5, 0x3004, 0x3040]);
    b[0x3040..0x3044].copy_from_slice(b"both");
    put(&mut b, 0x4000, &[4, 0x4020, 5, 0x4060]);
    for (i, code) in [b"scnr", b"matg", b"sbsp", b"sLdT"].iter().enumerate() {
        let at = 0x4020 + i * 16;
        b[at..at + 4].copy_from_slice(*code);
    }
    for (i, (group, at)) in [(0u32, 0x4100), (1, 0x4900), (2, 0x4a00), (2, 0x4c00), (3, 0x4e00)]
        .into_iter()
        .enumerate()
    {
        put(&mut b, 0x4060 + i * 8, &[group << 16 | 1, at]);
    }
    put(&mut b, 0x4104, &[7, 98]);
    put(&mut b, 0x4114, &[2, 0x5400]);
    for (i, at) in [0x5400, 0x546c].into_iter().enumerate() {
        b[at..at + 4].copy_from_slice(b"sbsp");
        put(&mut b, at + 12, &[0x10002 + i as u32]);
    }
    b[0x47f0..0x47f4].copy_from_slice(b"sLdT");
    put(&mut b, 0x47fc, &[0x10004]);
    put(&mut b, 0x4e04, &[3, 0x4e80]);
    put(&mut b, 0x4e80, &[1]);
    put(&mut b, 0x4e80 + 0x1b4, &[5]);
    put(&mut b, 0x4154, &[1, 0x5500]);
    put(&mut b, 0x550c, &[3]);
    put(&mut b, 0x4360, &[1, 0x5600]);
    put(&mut b, 0x4378, &[1, 0x5700]);
    put(&mut b, 0x5704, &[0xffff]);
    put(&mut b, 0x44e0, &[9, 0, 0, 0x5800]);
    b[0x5800..0x5809].copy_from_slice(b"one\0next\0");
    put(&mut b, 0x44f4, &[1, 0x5900]);
    put(&mut b, 0x5924, &[0x8000_0000]);
    put(&mut b, 0x45a4, &[3, 0x5a00]);
    put(&mut b, 0x5a00, &[0x8000_0000, 0, 0x8002_0002, u32::MAX, 0x8001_0001]);
    put(&mut b, 0x5a18, &[0x8001_0000, 0x20001, u32::MAX, 0]);
    put(&mut b, 0x5a30, &[0x8002_0000, 0x20001, u32::MAX, 4]);
    b
}

fn read(bytes: Vec<u8>) -> Result<Mission> {
    let mut map = H3Map::open(Cursor::new(bytes))?;
    let info = LevelInfo {
        scenario: "invented".into(),
        map_id: 98,
        names: vec![],
        descriptions: vec![],
        picture: "test".into(),
    };
    read_mission(
        &mut map,
        &Entry {
            campaign_id: 7,
            info,
            picture: vec![],
        },
    )
}

#[test]
fn two_bsps_match_lighting_by_index_and_walk_salted_children_before_siblings() {
    let m = read(invented()).unwrap();
    assert_eq!(m.bsps.iter().map(|b| b.lightmap_row).collect::<Vec<_>>(), [2, 0]);
    assert_eq!(m.surplus_lighting, [(1, 5)]);
    assert_eq!(m.zones[0].mask, 3);
    assert_eq!(m.zones[0].name, "both");
    assert_eq!(m.groups["sbsp"].count, 2);
    let s = &m.scenario.root;
    assert_eq!(
        script_atoms(s, &s.block("scripts").unwrap()[0]).unwrap(),
        ["one", "next"]
    );
}

#[test]
fn selected_zone_keeps_source_indices_and_requires_matching_starts() {
    let mut b = invented();
    // Select only the second structure. Its lighting is in row zero.
    put(&mut b, 0x550c, &[2]);
    put(&mut b, 0x4354, &[1, 0x5b00]);
    put(&mut b, 0x4530, &[1, 0x5c00]);
    put(&mut b, 0x5b00, &[1f32.to_bits(), 0, 0, 0, 0.25f32.to_bits(), 1 << 16]);
    put(&mut b, 0x5c08, &[1f32.to_bits()]);
    let m = read(b.clone()).unwrap();
    assert!(m.zone_members(1).is_err());
    let members = m.zone_members(0).unwrap();
    assert_eq!(
        members,
        [ZoneMember {
            bsp_index: 1,
            bsp: TagId(0x10003),
            lighting: TagId(0x10004),
            lightmap_row: 0,
        }]
    );
    let start = |bytes| {
        let mission = read(bytes).unwrap();
        let s = &mission.scenario.root;
        placement(
            &s.block("player_starting_locations").unwrap()[0],
            &s.block("cutscene_flags").unwrap()[0],
            0,
            &members,
        )
    };
    assert_eq!(start(b.clone()).unwrap().facing, [0.0, 0.25]);
    for (at, bad) in [
        (0x5b14, 0),
        (0x5c08, 0),
        (0x5c14, 1f32.to_bits()),
        (0x5b10, f32::NAN.to_bits()),
    ] {
        let mut damaged = b.clone();
        put(&mut damaged, at, &[bad]);
        assert!(start(damaged).is_err(), "at {at:#x}");
    }
}

#[test]
fn rejects_bad_identity_lighting_switches_and_script_links() {
    for (offset, bad, reason) in [
        (0x13c, 1 << 16, "header"),
        (0x3020, 0, "expected"),
        (0x4104, 3, "campaign"),
        (0x4108, 21, "map"),
        (0x540c, 0x20002, "structure_bsp"),
        (0x4e80, 0, "duplicate lighting"),
        (0x4e80, 3, "no lighting"),
        (0x4e80, 0xffff, "lighting row"),
        (0x550c, 4, "zone mask"),
        (0x550c, 0, "zone mask"),
        (0x5700, 1, "begin_zone_set_index"),
        (0x5704, 0x1ffff, "trigger_volume_index"),
        (0x5704, 1, "commit_zone_set_index"),
        (0x5924, 0x8001_0000, "expression"),
        (0x5a10, 0x8001_0003, "out of range"),
        (0x5a20, 0x8000_0000, "repeated expression"),
        (0x5a24, 20, "function name"),
        (0x45a8, 0x5fff, "tag range"),
    ] {
        let mut b = invented();
        put(&mut b, offset, &[bad]);
        let err = read(b).unwrap_err().to_string();
        assert!(err.contains(reason), "at {offset:#x} wanted {reason}, got {err}");
    }
}

#[test]
#[ignore = "reads all eleven campaign maps on the Halo 3 disc ($H3_ISO)"]
fn disc_campaign_inventory_and_sierra_117() {
    // Source ID, file, English title, then counts in the order assembled below.
    let expected = [
        (
            3005,
            "005_intro",
            "Arrival",
            [3, 1, 0, 1, 101, 12084, 2, 11, 0, 6510, 106],
        ),
        (
            3010,
            "010_jungle",
            "Sierra 117",
            [13, 13, 25, 185, 474, 27619, 4, 5, 0, 14345, 111],
        ),
        (
            3020,
            "020_base",
            "Crow's Nest",
            [10, 12, 27, 188, 632, 49744, 8, 17, 0, 16402, 114],
        ),
        (
            3030,
            "030_outskirts",
            "Tsavo Highway",
            [6, 7, 14, 171, 517, 31688, 1, 2, 0, 14351, 114],
        ),
        (
            3040,
            "040_voi",
            "The Storm",
            [9, 18, 13, 162, 536, 33447, 5, 12, 0, 17193, 114],
        ),
        (
            3050,
            "050_floodvoi",
            "Floodgate",
            [9, 9, 28, 93, 432, 32939, 6, 19, 1, 15830, 111],
        ),
        (
            3070,
            "070_waste",
            "The Ark",
            [13, 13, 25, 323, 918, 60311, 4, 10, 1, 17433, 114],
        ),
        (
            3100,
            "100_citadel",
            "The Covenant",
            [16, 19, 29, 250, 755, 58522, 12, 26, 0, 17367, 116],
        ),
        (
            3110,
            "110_hc",
            "Cortana",
            [8, 7, 17, 134, 340, 22871, 15, 20, 0, 9694, 110],
        ),
        (
            3120,
            "120_halo",
            "Halo",
            [11, 8, 17, 262, 729, 54764, 6, 27, 5, 13614, 113],
        ),
        (
            3130,
            "130_epilogue",
            "Epilogue",
            [4, 4, 0, 0, 118, 14493, 3, 10, 0, 5886, 100],
        ),
    ];
    let image = || crate::tests::image().expect("set H3_ISO to the Halo 3 Xbox 360 disc");
    let entries = inventory(image()).unwrap();
    assert_eq!(entries.len(), expected.len());
    for (entry, (id, stem, title, counts)) in entries.iter().zip(expected) {
        assert_eq!((entry.campaign_id, entry.info.map_id), (1, id));
        assert_eq!(entry.info.scenario, stem);
        assert_eq!(entry.info.names[0], title);
        assert!(entry.picture.starts_with(&[0xff, 0xd8]));
        let mut set = disc::open_set(|| Ok(image()), stem).unwrap();
        let map = &mut set.main;
        let m = read_mission(map, entry).unwrap_or_else(|e| panic!("{stem}: {e}"));
        let rows = |name| m.scenario.root.block(name).unwrap().len();
        let mut defined = 0;
        let mut gaps = 0;
        for (group, coverage) in &m.groups {
            if coverage.defined {
                defined += coverage.count;
            } else {
                gaps += coverage.count;
            }
            eprintln!("{stem} {group} {} defined={}", coverage.count, coverage.defined);
        }
        assert_eq!(defined + gaps, map.tags().iter().filter(|t| t.group >= 0).count());
        let actual = [
            m.bsps.len(),
            m.zones.len(),
            rows("zone_set_switch_trigger_volumes"),
            rows("squads"),
            rows("scripts"),
            rows("script_expressions"),
            m.groups["cine"].count,
            m.groups["cisc"].count,
            m.surplus_lighting.len(),
            defined + gaps,
            m.groups.len(),
        ];
        assert_eq!(actual, counts, "{stem}");
        for (i, zone) in m.zones.iter().enumerate() {
            let members = m.zone_members(i).unwrap();
            assert_eq!(members.len(), zone.mask.count_ones() as usize);
            for member in members {
                assert_eq!(member.bsp, m.bsps[member.bsp_index].tag);
                assert_eq!(member.lightmap_row, m.bsps[member.bsp_index].lightmap_row);
                assert_eq!(map.tag_group(member.lighting).unwrap(), FourCc::new("sLdT").unwrap());
            }
        }
        assert_eq!(rows("cinematics"), m.groups["cine"].count);
        assert_eq!(rows("player_starting_locations"), 4);
        if id == 3010 {
            assert_eq!(entry.info.picture, "c_010");
            sierra(map, &m);
        } else if id == 3130 {
            assert_eq!(entry.info.picture, "c_120");
            assert_eq!(m.bsps.iter().map(|b| b.lightmap_row).collect::<Vec<_>>(), [2, 0, 3, 1]);
        }
    }
}

fn sierra<R: Read + Seek>(map: &H3Map<R>, m: &Mission) {
    let s = &m.scenario.root;
    let opening = sierra_117_opening(map, m).unwrap();
    assert_eq!(opening.zone_index, 1);
    assert_eq!(
        opening
            .members
            .iter()
            .map(|p| (p.bsp_index, p.lightmap_row))
            .collect::<Vec<_>>(),
        [(0, 0), (1, 1)]
    );
    assert_eq!(
        (opening.solo_profile, opening.coop_profile, opening.script_pitch),
        (0, 11, -16)
    );
    for (i, start) in opening.starts.iter().enumerate() {
        assert_eq!(
            (start.player_type, start.flag_index, start.bsp_index),
            ([0, 1, 4, 4][i], 9 + i, 0)
        );
        assert!((start.facing[1] + 0.00456925).abs() < 1e-6);
        let flag = &s.block("cutscene_flags").unwrap()[start.flag_index];
        assert_eq!(&start.position[..], flag.floats("position").unwrap());
    }
    let rows = |name| s.block(name).unwrap();
    let name = |row: &Struct| map.string_id(row.int("name").unwrap() as u32).unwrap();
    let zones: Vec<_> = m.zones[..3].iter().map(|z| (z.name.as_str(), z.mask)).collect();
    assert_eq!(
        zones,
        [("set_null", 1), ("set_chief_crater", 3), ("set_jungle_walk", 7)]
    );
    for (i, (path, clusters, instances)) in [("010_bsp_000", 11, 829), ("010_bsp_010", 17, 802)]
        .into_iter()
        .enumerate()
    {
        let b = &m.bsps[i];
        assert!(map.tag_name(b.tag).unwrap().ends_with(path));
        assert_eq!((b.clusters, b.instances, b.pathfinding), (clusters, instances, 1));
    }
    let switches: Vec<_> = rows("zone_set_switch_trigger_volumes")[..2]
        .iter()
        .map(|r| ["begin_zone_set_index", "trigger_volume_index", "commit_zone_set_index"].map(|f| r.int(f).unwrap()))
        .collect();
    assert_eq!(switches, [[2, 1, -1], [-1, 2, 2]]);
    let profile = &rows("player_starting_profile")[0];
    assert_eq!(profile.text("name").unwrap(), "chief_initial");
    for (field, suffix) in [("primary_weapon", "assault_rifle"), ("secondary_weapon", "magnum")] {
        assert!(
            map.tag_name(fields(profile).datum(field).unwrap())
                .unwrap()
                .ends_with(suffix)
        );
    }
    let flag = &rows("cutscene_flags")[9];
    let start = &rows("player_starting_locations")[0];
    assert_eq!(name(flag), "player0_cc_start");
    assert_eq!(start.int("bsp_index"), Some(0));
    assert_eq!(start.int("campaign_player_type"), Some(0));
    assert_eq!(flag.floats("position"), start.floats("position"));
    assert_eq!(start.floats("position").unwrap(), &[-9.135266, 175.68587, 4.7638044]);
    assert!((start.floats("facing").unwrap()[1] + 0.00456925).abs() < 1e-6);
    assert_eq!(name(&rows("trigger_volumes")[24]), "tv_cc_01");
    assert_eq!(name(&rows("trigger_volumes")[25]), "tv_cc_02");
    assert_eq!(name(&rows("ai_objectives")[0]), "obj_cc_allies");
    assert_eq!(rows("object_names")[0].text("name").unwrap(), "jw_phantom_anchor");
    assert_eq!(rows("device_groups")[0].text("name").unwrap(), "dg_cov_dam_generator");
    for (i, squad) in ["sq_arbiter", "sq_johnson_marines", "sq_marines"].iter().enumerate() {
        assert_eq!(rows("squads")[i].text("name").unwrap(), *squad);
    }

    let scripts = rows("scripts");
    let startup: Vec<_> = scripts
        .iter()
        .enumerate()
        .filter(|(_, r)| r.int("script_type") == Some(0))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(startup, [34, 372]);
    // Insertion point zero in "start" dispatches the crater script. Its
    // compiled script index must agree with the name used by the reader.
    let dispatch = primitives(s, &scripts[371]).unwrap();
    let branch = dispatch
        .windows(6)
        .find(|args| {
            args[0].name == Some("if")
                && args[1].name == Some("=")
                && args[2].name == Some("game_insertion_point_get")
                && args[3].expr.enum_name("value_type") == Some("short")
                && short_operand(args[3].expr).unwrap() == 0
                && args[4].name == Some("begin")
        })
        .unwrap();
    assert_eq!(branch[5].name, Some("ins_chief_crater"));
    assert_eq!(branch[5].expr.int("opcode"), Some(362));
    let trace = |i: usize, script_name: &str, expected: &[&str]| {
        assert_eq!(scripts[i].text("script_name").unwrap(), script_name);
        let mut atoms = script_atoms(s, &scripts[i]).unwrap().into_iter();
        for &atom in expected {
            assert!(atoms.any(|a| a == atom), "{script_name} missing {atom} in order");
        }
    };
    trace(34, "beginning_mission_segment", &[]);
    trace(372, "mission_jungle", &["start", "enc_chief_crater"]);
    trace(371, "start", &["ins_chief_crater"]);
    trace(
        362,
        "ins_chief_crater",
        &[
            "switch_zone_set",
            "set_chief_crater",
            "chief_initial",
            "player0_cc_start",
        ],
    );
    trace(86, "md_cc_fade_in", &["cinematic_fade_to_title"]);
    trace(
        373,
        "enc_chief_crater",
        &[
            "sq_johnson_marines",
            "sq_arbiter",
            "sq_marines",
            "md_cc_fade_in",
            "tv_cc_01",
            "g_cc_obj_control",
            "game_save",
            "tv_cc_02",
        ],
    );
}
