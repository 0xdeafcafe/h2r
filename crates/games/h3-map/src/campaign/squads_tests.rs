use super::*;

fn expr(name: &str, ty: &'static str, kind: Kind, args: Vec<Expr>) -> Expr {
    Expr {
        id: TagId(0),
        line: 0,
        opcode: 0,
        ty,
        name: Some(name.into()),
        kind,
        args,
    }
}

fn body() -> Vec<Expr> {
    let place = |name: &str, index: u32| {
        let arg = expr(name, "ai", Kind::Literal(0x2000_0000 | index), vec![]);
        expr("ai_place", "void", Kind::Builtin, vec![arg])
    };
    let coop = expr("game_is_cooperative", "boolean", Kind::Builtin, vec![]);
    let solo = expr("not", "boolean", Kind::Builtin, vec![coop]);
    let players = expr("game_coop_player_count", "long", Kind::Builtin, vec![]);
    let two = expr("", "long", Kind::Literal(2), vec![]);
    let small = expr("<=", "boolean", Kind::Builtin, vec![players, two]);
    vec![
        place("sq_johnson_marines", 1),
        expr(
            "if",
            "void",
            Kind::Builtin,
            vec![solo, place("sq_arbiter", 0)],
        ),
        expr(
            "if",
            "void",
            Kind::Builtin,
            vec![small, place("sq_marines", 2)],
        ),
    ]
}

#[test]
fn placement_conditions_belong_to_their_calls() {
    assert_eq!(
        placements(&body()).unwrap(),
        [
            (1, Condition::Always, TagId(0)),
            (0, Condition::Solo, TagId(0)),
            (2, Condition::AtMostPlayers(2), TagId(0)),
        ]
    );
    let mut changed = body();
    changed[2].args[0].args[1].kind = Kind::Literal(3);
    assert!(placements(&changed).is_err());
    let mut changed = body();
    changed[1].args[0].args[0].kind = Kind::Call(1);
    assert!(placements(&changed).is_err());
    let mut changed = body();
    changed[1].args.push(body().remove(0));
    assert!(placements(&changed).is_err());
    let mut changed = body();
    changed[0].args[0].kind = Kind::Literal(0x4000_0001);
    assert!(placements(&changed).is_err());
    let mut changed = body();
    changed.swap(1, 2);
    assert!(placements(&changed).is_err());
    assert!(placements(&body()[..2]).is_err());
}

fn jungle_body() -> Vec<Expr> {
    let place = |name: &str, index: u32| {
        let arg = expr(name, "ai", Kind::Literal(0x2000_0000 | index), vec![]);
        expr("ai_place", "void", Kind::Builtin, vec![arg])
    };
    let difficulty = expr(
        "game_difficulty_get",
        "game_difficulty",
        Kind::Builtin,
        vec![],
    );
    let heroic = expr(
        "heroic",
        "game_difficulty",
        Kind::Literal(0x0002_ffff),
        vec![],
    );
    let test = expr(">=", "boolean", Kind::Builtin, vec![difficulty, heroic]);
    let debug = expr("debug", "boolean", Kind::Global(106), vec![]);
    let message = expr("placing upper covenant", "string", Kind::Literal(1), vec![]);
    let print = expr("print", "void", Kind::Builtin, vec![message]);
    let tick = expr("", "short", Kind::Literal(0x0001_ffff), vec![]);
    let mut gate = expr("sleep_until", "void", Kind::Builtin, vec![]);
    gate.id = TagId(17691);
    vec![
        gate,
        expr("if", "void", Kind::Builtin, vec![]),
        expr("set", "void", Kind::Builtin, vec![]),
        place("sq_jw_phantom_01", 8),
        place("sq_jw_phantom_05", 12),
        expr("if", "void", Kind::Builtin, vec![debug, print]),
        place("sq_jw_u_cov_01", 13),
        expr(
            "if",
            "void",
            Kind::Builtin,
            vec![test, place("sq_jw_u_grunts_01", 14)],
        ),
        expr("sleep", "void", Kind::Builtin, vec![tick]),
    ]
}

#[test]
fn jungle_walk_placements_check_gate_order_predicate_and_squad_operands() {
    let read = |body: &[Expr]| jungle_placements(body, TagId(17691));
    assert_eq!(
        read(&jungle_body()).unwrap(),
        [
            (8, Condition::Always, TagId(0)),
            (12, Condition::Always, TagId(0)),
            (13, Condition::Always, TagId(0)),
            (14, Condition::HeroicOrHigher, TagId(0)),
        ]
    );
    let mut changed = jungle_body();
    changed[7].args[0].args[1].kind = Kind::Literal(0x0001_ffff);
    assert!(read(&changed).is_err(), "heroic label over normal operand");
    let mut changed = jungle_body();
    changed[7].args[0].args[0].kind = Kind::Call(689);
    assert!(read(&changed).is_err());
    let mut changed = jungle_body();
    changed[7].args[0].name = Some(">".into());
    assert!(read(&changed).is_err());
    let mut changed = jungle_body();
    changed[3].args[0].kind = Kind::Literal(0x4000_0008);
    assert!(read(&changed).is_err(), "group operand");
    let mut changed = jungle_body();
    changed.swap(3, 4);
    assert!(read(&changed).is_err());
    assert!(read(&jungle_body()[1..]).is_err());
    assert!(read(&jungle_body()[..8]).is_err());
}

#[test]
fn sparse_parents_are_deduplicated_and_bounded() {
    let mut groups: Vec<_> = [-1, 0, -1, 1, 1]
        .into_iter()
        .enumerate()
        .map(|(index, parent)| Group {
            index,
            name: format!("gr_{index}"),
            parent,
            objective: -1,
        })
        .collect();
    let selected = ancestors(&groups, [4, 3, -1, 3]).unwrap();
    assert_eq!(
        selected.iter().map(|g| g.index).collect::<Vec<_>>(),
        [0, 1, 3, 4]
    );
    assert!(ancestors(&groups, [5]).is_err());
    groups[1].parent = 4;
    assert!(ancestors(&groups, [3]).is_err());
    assert_eq!(checked(-1, 0, "palette").unwrap(), None);
    assert_eq!(checked(0, 1, "palette").unwrap(), Some(0));
    assert!(checked(-2, 1, "palette").is_err());
    assert!(checked(1, 1, "palette").is_err());
}

#[test]
#[ignore = "reads Sierra 117 on the Halo 3 disc ($H3_ISO)"]
fn disc_sierra_jungle_walk_squads() {
    let image = || crate::tests::image().expect("set H3_ISO to the Halo 3 Xbox 360 disc");
    let entry = crate::campaign::inventory(image())
        .unwrap()
        .into_iter()
        .find(|e| e.info.map_id == 3010)
        .unwrap();
    let mut set = crate::disc::open_set(|| Ok(image()), &entry.info.scenario).unwrap();
    let mission = crate::campaign::read_mission(&mut set.main, &entry).unwrap();
    let path_b = read_path_b(&set.main, &mission).unwrap();
    assert!(path_b.squads.iter().map(|s| s.index).eq(94..=108));
    assert!(path_b.squads.iter().filter(|s| s.condition == Condition::HeroicOrHigher)
        .map(|s| s.index).eq([94, 95, 96]));
    assert!(path_b.squads.iter().filter(|s| s.fireteams[0].starts.len() == 2)
        .map(|s| s.index).eq([98, 99, 105]));
    let single = &path_b.squads[12];
    assert_eq!(single.name, "sq_pb_jackal_14");
    assert_eq!(single.condition, Condition::Always);
    assert_eq!(single.fireteams[0].starts[0].place_on, 12);
    assert_eq!(single.fireteams[0].starts[0].loadout.primary.as_ref().unwrap().index, 8);
    let station = read_substation(&set.main, &mission).unwrap();
    assert!(station.squads.iter().map(|s| s.index)
        .eq([55,70,71,72,63,64,65,66,67,68,73,74,93]));
    assert!(station.squads.iter().filter(|s| s.condition == Condition::HeroicOrHigher)
        .map(|s| s.index).eq([63,64,65,66,67,93]));
    let dock = &station.squads[0].fireteams[2];
    assert_eq!(dock.count, 2);
    assert_eq!(dock.starts[0].loadout.vehicle.as_ref().unwrap().index, 3);
    assert!(station.squads[9].fireteams[0].starts.iter().all(|s| s.bsp == -1));
    let mut ss = crate::campaign::scripts::Program::read(&mission.scenario.root).unwrap();
    let wave = read_ambush(&set.main, &mission).unwrap();
    assert!(wave.squads.iter().map(|s| s.index)
        .eq([117, 119, 120, 121, 122, 128, 124, 125, 126, 127, 129, 130, 131, 132]));
    assert_eq!(wave.squads[4].condition, Condition::NormalOrLower);
    assert_eq!(wave.squads[5].condition, Condition::Always);
    assert_eq!(wave.squads[5].fireteams[0].starts[0].place_on, 12);
    let spawn = ss.script("ai_ba_jackal_spawn", "dormant").unwrap();
    ss.scripts[spawn].root.args[3].args.swap(0, 2);
    assert!(ambush::calls(&ss).is_err());
    ss.scripts[spawn].root.args[3].args.swap(0, 2);
    assert!(ambush::calls(&ss).is_ok());
    let draws = ss.script("ai_pb_jackal_spawn", "dormant").unwrap();
    // Reject an altered second shuffle, a stale counter or a changed limit.
    ss.scripts[draws].root.args[8].args.swap(1, 2);
    assert!(path_b::calls(&ss).is_err());
    ss.scripts[draws].root.args[8].args.swap(1, 2);
    ss.scripts[draws].root.args[5].args[1].kind = Kind::Literal(0x1_ffff);
    assert!(path_b::calls(&ss).is_err());
    ss.scripts[draws].root.args[5].args[1].kind = Kind::Literal(0xffff);
    let limit = &mut ss.scripts[draws].root.args[0].args[1].args[0].args[1].kind;
    let prior = std::mem::replace(limit, Kind::Literal(0x2_ffff));
    assert!(path_b::calls(&ss).is_err());
    ss.scripts[draws].root.args[0].args[1].args[0].args[1].kind = prior;
    assert!(path_b::calls(&ss).is_ok());
    let helper = ss.script("ai_pb_jackal", "static").unwrap();
    ss.scripts[helper].root.args[1].args[1].args[1].kind = Kind::Literal(2.0f32.to_bits());
    assert!(path_b::calls(&ss).is_err());
    let slot = ss.script("ai_ss_cov_reins", "dormant").unwrap();
    ss.scripts[slot].root.args[1].args[0].args[1].args[0].args[0].kind = Kind::Literal(0xa000_000c);
    assert!(substation::calls(&ss).is_err());
    ss.scripts[slot].root.args[1].args[0].args[1].args[0].args[0].kind = Kind::Literal(0xa01b_000c);
    assert!(substation::calls(&ss).is_ok());
    let slot = ss.script("ai_ss_initial_cov", "dormant").unwrap();
    ss.scripts[slot].root.args[4].args[1].kind = Kind::Literal(0x00ff_ffff);
    assert!(substation::calls(&ss).is_err());
    let path = read_path_a(&set.main, &mission).unwrap();
    assert!(path.squads.iter().map(|s| s.index).eq([45, 47, 49, 50, 44, 46, 51, 48]));
    assert!(path.squads.iter().filter(|s| s.condition == Condition::HeroicOrHigher)
        .map(|s| s.index).eq([47, 49, 50, 48]));
    let teams = path.squads.iter().flat_map(|s| &s.fireteams);
    assert!(teams.map(|t| (t.count, t.starts.len())).eq([
        (1,2), (3,3), (3,4), (1,2), (1,2), (1,1), (1,2), (3,4), (2,2), (3,4),
    ]));
    let marine = &path.squads[4].fireteams[0];
    assert_eq!(marine.activity_name, "kneel");
    assert_eq!(marine.starts[0].name, "slam");
    assert!(marine.loadout.primary.is_none());
    let mut pa = crate::campaign::scripts::Program::read(&mission.scenario.root).unwrap();
    let slot = pa.script("enc_path_a", "dormant").unwrap();
    pa.scripts[slot].root.args[31].args[0].kind = Kind::Global(113);
    assert!(path_a::calls(&pa).is_err());
    pa.scripts[slot].root.args[31].args[0].kind = Kind::Global(114);
    assert!(path_a::calls(&pa).is_ok());
    pa.scripts[slot].root.args[16].args[0].args[1].kind = Kind::Literal(0x0001_ffff);
    assert!(path_a::calls(&pa).is_err());
    let camp = read_grunt_camp(&set.main, &mission).unwrap();
    assert!(camp.squads.iter().map(|s| s.index)
        .eq([25,30,31,32,27,35,28,33,40,36,37,38,39]));
    assert!(camp.squads.iter().all(|s|s.objective==8));
    assert!(camp.groups.iter().map(|g| (g.index, g.parent))
        .eq([(0,-1),(6,0),(17,6),(18,17),(19,17),(20,19)]));
    let captain=&camp.squads[6].fireteams[0];
    assert_eq!(captain.count,1);
    assert!(captain.starts.iter().map(|s|s.place_on).eq([15,12]));
    let mut program=crate::campaign::scripts::Program::read(&mission.scenario.root).unwrap();
    let slot=program.script("ai_gc_cov_reinforcements","dormant").unwrap();
    program.scripts[slot].root.args[2].args[0].args[0].args[0].kind=Kind::Literal(0x4000_0013);
    assert!(grunt::calls(&program).is_err());
    let source = read_jungle_walk(&set.main, &mission).unwrap();
    assert_eq!(
        source
            .groups
            .iter()
            .map(|g| (g.index, g.parent))
            .collect::<Vec<_>>(),
        [(0, -1), (6, 0), (7, 0), (9, 6), (10, 9)]
    );
    assert_eq!(
        source
            .squads
            .iter()
            .map(|s| (s.index, s.expression.index(), s.condition, s.parent))
            .collect::<Vec<_>>(),
        [
            (8, 17707, Condition::Always, 7),
            (12, 17710, Condition::Always, 7),
            (13, 17719, Condition::Always, 10),
            (14, 17729, Condition::HeroicOrHigher, 10),
        ]
    );
    let teams: Vec<_> = source.squads.iter().flat_map(|s| &s.fireteams).collect();
    assert_eq!(
        teams
            .iter()
            .map(|t| (
                t.count,
                t.loadout.character.as_ref().unwrap().index,
                t.loadout.vehicle.as_ref().map(|p| p.index)
            ))
            .collect::<Vec<_>>(),
        [
            (1, 4, Some(0)),
            (1, 4, Some(0)),
            (1, 11, None),
            (4, 3, None),
            (3, 3, None)
        ]
    );
    let starts: Vec<_> = teams.iter().flat_map(|t| &t.starts).collect();
    assert!(starts.iter().all(|s| s.bsp == 1));
    assert_eq!(
        starts.iter().map(|s| s.script).collect::<Vec<_>>(),
        [378, 382, -1, -1, -1, 126, 127, -1, 121, 122, 125]
    );
    assert_eq!(teams[2].loadout.primary.as_ref().unwrap().index, 4);
    assert_eq!(
        teams[2]
            .starts
            .iter()
            .map(|s| (s.place_on, s.loadout.primary.as_ref().map(|p| p.index)))
            .collect::<Vec<_>>(),
        [(0b0011, None), (0b1100, Some(5))]
    );
}

#[test]
#[ignore = "reads Sierra 117 on the Halo 3 disc ($H3_ISO)"]
fn disc_sierra_opening_allies() {
    let image = || crate::tests::image().expect("set H3_ISO to the Halo 3 Xbox 360 disc");
    let entry = crate::campaign::inventory(image())
        .unwrap()
        .into_iter()
        .find(|e| e.info.map_id == 3010)
        .unwrap();
    let mut set = crate::disc::open_set(|| Ok(image()), &entry.info.scenario).unwrap();
    let mission = crate::campaign::read_mission(&mut set.main, &entry).unwrap();
    let allies = read(&set.main, &mission).unwrap();
    assert_eq!(
        allies
            .groups
            .iter()
            .map(|g| (g.index, g.parent))
            .collect::<Vec<_>>(),
        [(0, -1), (1, 0), (3, 1), (4, 1), (5, 1)]
    );
    assert_eq!(
        allies
            .squads
            .iter()
            .map(|s| (s.index, s.expression.index(), s.condition, s.parent))
            .collect::<Vec<_>>(),
        [
            (1, 17232, Condition::Always, 4),
            (0, 17241, Condition::Solo, 3),
            (2, 17251, Condition::AtMostPlayers(2), 5)
        ]
    );
    assert!(allies.squads.iter().all(|s| (
        s.team,
        s.flags,
        s.zone,
        s.trigger,
        s.objective,
        s.task
    ) == (0, 0, 0, 0, 0, -1)));
    let teams: Vec<_> = allies.squads.iter().flat_map(|s| &s.fireteams).collect();
    assert_eq!(
        teams
            .iter()
            .map(|f| (
                f.count,
                f.loadout.character.as_ref().unwrap().index,
                f.loadout.primary.as_ref().unwrap().index,
                f.loadout.secondary.as_ref().map(|p| p.index)
            ))
            .collect::<Vec<_>>(),
        [
            (1, 8, 10, None),
            (3, 0, 10, None),
            (1, 13, 6, Some(11)),
            (1, 7, 3, None),
            (1, 1, 10, None),
            (2, 0, 10, None)
        ]
    );
    assert!(teams.iter().all(|f| f.count as usize == f.starts.len()
        && f.place_on == 0
        && f.script == -1
        && f.loadout.vehicle.is_none()
        && f.loadout.equipment.is_none()));
    let johnson = teams[0].loadout.character.as_ref().unwrap();
    assert_eq!(johnson.id, TagId(0x8c4b_2ab9));
    assert_eq!(johnson.path, r"objects\characters\marine\ai\marine_johnson");
    let starts: Vec<_> = teams.iter().flat_map(|f| &f.starts).collect();
    assert_eq!(
        starts
            .iter()
            .map(|s| (s.name.as_str(), s.flags))
            .collect::<Vec<_>>(),
        [
            ("johnson", 4),
            ("mar_01", 0),
            ("mar_02", 0),
            ("mar_03", 0),
            ("arbiter", 0),
            ("sarge", 4),
            ("mar_fem", 4),
            ("mar_01", 0),
            ("mar_02", 4)
        ]
    );
    assert!(starts.iter().all(|s| s.bsp == 0
        && s.reference_frame == -1
        && s.place_on == 0
        && s.script == -1
        && s.loadout.character.is_none()
        && s.loadout.primary.is_none()));
    assert_eq!(starts[0].position, [-9.75375, 175.37779, 4.7586226]);
    assert_eq!(starts[0].facing, [0.73539746, -0.050917346]);
    assert_eq!(starts[0].roll, 0.073633745);
    assert_eq!(starts[4].loadout.vehicle_variant, "default");
    assert_eq!(starts[5].actor_variant, "sg1");

    let opening = crate::campaign::sierra_117_opening(&set.main, &mission).unwrap();
    let reader = Reader {
        map: &set.main,
        scenario: &mission.scenario.root,
        members: &opening.members,
        allow_world_starts: false,
    };
    let mut row = reader.scenario.block("squads").unwrap()[1]
        .block("fire_teams")
        .unwrap()[0]
        .clone();
    let character = row.def.index("character_type_index").unwrap();
    row.values[character] = crate::tag::Value::Int(17);
    assert!(reader.fireteam(0, &row, false).is_err());
    let mut start = row.block("starting_locations").unwrap()[0].clone();
    let bsp = start.def.index("bsp_index").unwrap();
    start.values[bsp] = crate::tag::Value::Int(2);
    assert!(reader.start(0, &start).is_err());
}

#[test]
#[ignore = "reads Floodgate from the Halo 3 disc ($H3_ISO)"]
fn disc_warehouse_room_a() {
    use crate::campaign::{scripts::Program, transition::workertown_to_warehouse};

    let image = || crate::tests::image().expect("set H3_ISO to the Halo 3 Xbox 360 disc");
    let entry = crate::campaign::inventory(image())
        .unwrap()
        .into_iter()
        .find(|e| e.info.map_id == 3050)
        .unwrap();
    let mut set = crate::disc::open_set(|| Ok(image()), &entry.info.scenario).unwrap();
    let mission = crate::campaign::read_mission(&mut set.main, &entry).unwrap();
    let mut program = Program::read(&mission.scenario.root).unwrap();
    let plan = workertown_to_warehouse(&set.main, &mission, &program).unwrap();
    let distance = |p: &Program| workertown::distance::read(&set.main, &mission.scenario.root, p);
    let branch = distance(&program).unwrap();
    assert_eq!((branch.delay, branch.period, branch.limit, branch.count), (10, 1, 2, 4));
    let i = program.script("sc_wt_distance", "dormant").unwrap();
    // A matching name with the main-gate index must not address the distance squad.
    let old = program.scripts[i].root.args[6].args[0].args[0].args[0].kind;
    program.scripts[i].root.args[6].args[0].args[0].args[0].kind = Kind::Literal(0xa003_0000);
    assert!(distance(&program).is_err());
    program.scripts[i].root.args[6].args[0].args[0].args[0].kind = old;
    let old = program.scripts[i].root.args[7].args[1].args[0].kind;
    program.scripts[i].root.args[7].args[1].args[0].kind = Kind::Literal(0x2000_0035);
    assert!(distance(&program).is_err());
    program.scripts[i].root.args[7].args[1].args[0].kind = old;
    let read = |p: &Program, last| disposal::read(&mission, p, &plan, last);
    let (groups, steps) = read(&program, 6).unwrap();
    assert!(groups.squads.is_empty());
    assert!(steps.iter().map(|s| s.control).eq([
        "g_wh_obj_control", "g_lb_obj_control", "g_fb_obj_control", "g_la_obj_control",
        "g_fs_obj_control",
    ]));
    assert!(steps.iter().flat_map(|s| s.groups.iter().map(|g| g.0)).eq([14, 10, 19, 25, 28, 32]));
    // The initial Lakebed group (26) is a sibling of the target.
    assert!(groups.groups.iter().any(|g| g.index == 25 && g.parent == 7));
    assert!(!groups.groups.iter().any(|g| g.index == 26));
    let (partial, prefix) = read(&program, 1).unwrap();
    assert_eq!(prefix.len(), 1);
    assert_eq!(prefix[0].groups.len(), 2);
    assert!(partial.groups.iter().all(|g| g.index <= 14));
    let at = program.script(disposal::SCRIPT, "dormant").unwrap();
    let old = program.scripts[at].root.args[6].args[0].kind;
    program.scripts[at].root.args[6].args[0].kind = Kind::Literal(0x4000_001a);
    assert!(read(&program, 6).is_err());
    program.scripts[at].root.args[6].args[0].kind = old;
    program.scripts[at].root.args.swap(0, 3);
    assert!(read(&program, 6).is_err());
    program.scripts[at].root.args.swap(0, 3);
    let room = read_warehouse_room(&set.main, &mission, &program, &plan).unwrap();
    assert_eq!(room.pauses, [1, 1, 1]);
    assert_eq!(room.actors.squads.len(), 9);
    for (i, s) in room.actors.squads.iter().enumerate() {
        assert_eq!(s.index, [9, 10, 15, 11, 19, 18, 32, 16, 17][i]);
        assert_eq!(s.team, [0, 0, 4, 0, 4, 4, 4, 4, 4][i]);
        assert_eq!(
            s.condition,
            if matches!(i, 5 | 6) {
                Condition::HeroicOrHigher
            } else {
                Condition::Always
            }
        );
        assert_eq!(
            s.fireteams.iter().map(|ft| ft.count).sum::<i16>(),
            [2, 2, 8, 1, 3, 2, 2, 8, 8][i]
        );
        assert_eq!(
            s.fireteams.iter().map(|ft| ft.starts.len()).sum::<usize>(),
            [7, 4, 8, 1, 3, 4, 5, 8, 8][i]
        );
    }

    use FloodWave::*;
    for (wave, ids, desired, starts) in [
        (RoomB, &[62, 63, 67][..], 4, 7),
        (Transition, &[87, 88][..], 8, 12),
        (LakeB, &[23, 90, 91, 29][..], 14, 58),
        (Factory, &[73, 74, 81, 75, 82][..], 15, 28),
        (LakeA, &[89, 39, 40, 41, 42, 49, 50, 51][..], 25, 61),
    ] {
        let actors = read_floodgate_wave(&set.main, &mission, &program, &plan, wave).unwrap();
        assert!(actors.squads.iter().map(|s|s.index).eq(ids.iter().copied()));
        let teams = actors.squads.iter().flat_map(|s|&s.fireteams);
        assert_eq!(teams.clone().map(|t|t.count).sum::<i16>(),desired);
        assert_eq!(teams.map(|t|t.starts.len()).sum::<usize>(),starts);
    }
    let combat = read_floodgate_combat(&set.main, &mission, &program, &plan, &room.actors).unwrap();
    assert!(combat.actors.squads.iter().map(|s| s.index)
        .eq([76,77,78,79,80,70,71,72]));
    assert!(combat.transfer.iter().copied().eq([15,16,17,76,77,78,79,80]));
    let teams = combat.actors.squads.iter().flat_map(|s| &s.fireteams);
    assert_eq!(teams.clone().map(|t| t.count).sum::<i16>(), 27);
    assert_eq!(teams.map(|t| t.starts.len()).sum::<usize>(), 53);
    let mut repeat = room.actors.clone();
    repeat.squads.push(room.actors.squads[2].clone());
    assert!(read_floodgate_combat(&set.main, &mission, &program, &plan, &repeat).is_err());
    let at = program.script("sc_la_combat_spawn", "dormant").unwrap();
    program.scripts[at].root.args[1].args[0].args[0].args[0].kind = Kind::Literal(0xa000_000a);
    assert!(read_floodgate_combat(&set.main, &mission, &program, &plan, &room.actors).is_err());
    program.scripts[at].root.args[1].args[0].args[0].args[0].kind = Kind::Literal(0xa001_000a);
    let at = plan.lake_a.encounter;
    program.scripts[at].root.args.swap(1, 6);
    assert!(read_floodgate_combat(&set.main, &mission, &program, &plan, &room.actors).is_err());
    program.scripts[at].root.args.swap(1, 6);
    let mut mission = mission;
    let opening = crate::campaign::mission_opening(&set.main, &mission).unwrap();
    let mut wt = read_workertown_waves(&set.main, &mission, &opening, WorkertownWaves::Infection).unwrap();
    let exit = |wt: &Workertown| read_workertown_exit(&set.main, &mission, wt, &plan);
    let gate = exit(&wt).unwrap();
    assert_eq!((gate.group, gate.flag, gate.period, gate.limit, gate.timeout), (14,35,5,5,600));
    let scatter = wt.program.script("sc_wt_disperse","dormant").unwrap();
    wt.program.scripts[scatter].root.args[2].args[1].kind = Kind::Literal(0xbfff_0006);
    assert!(exit(&wt).is_err());
    wt.program.scripts[scatter].root.args[2].args[1].kind = Kind::Literal(0xbfff_0002);
    let marker = wt.program.script("cs_wt_navpoint_end","dormant").unwrap();
    wt.program.scripts[marker].root.args[0].args[2].kind = Kind::Literal(0);
    assert!(exit(&wt).is_err());
    drop(wt);
    for (block, index, field, replacement) in [
        ("squad_groups", 15, "parent_index", crate::tag::Value::Int(2)),
        ("tasks", 4, "capacity", crate::tag::Value::Ints(vec![0, 1])),
    ] {
        let edit = |root: &mut Struct, value| {
            let r = if block == "tasks" { row(root, "ai_objectives", 0) } else { root };
            let target = row(r, block, index);
            let at = target.def.index(field).unwrap();
            std::mem::replace(&mut target.values[at], value)
        };
        let original = edit(&mut mission.scenario.root, replacement);
        assert!(workertown::distance::read(&set.main, &mission.scenario.root, &program).is_err());
        edit(&mut mission.scenario.root, original);
    }

    let pure = read_lakebed_pure(&set.main, &mission, &program, &plan).unwrap();
    assert_eq!(pure.group, 34);
    assert!(pure.actors.squads.iter().map(|s| s.index).eq([43,45,46,47,48]));
    assert!(pure.steps.iter().map(|s| (s.control,s.period,s.limit,s.rows.len()))
        .eq([(2,1,6,1),(4,1,6,1),(5,1,6,3)]));
    // Refuse both a capacity cap and a changed filter, even when all
    // script operands and group names still match.
    fn row<'a>(r: &'a mut Struct, field: &str, i: usize) -> &'a mut Struct {
        let slot = r.def.index(field).unwrap();
        let crate::tag::Value::Block(b) = &mut r.values[slot] else { panic!("expected {field}") };
        &mut b.elements[i]
    }
    for (task, field, change) in [
        (0, "filter", crate::tag::Value::Enum(25)),
        (31, "capacity", crate::tag::Value::Ints(vec![0, 1])),
    ] {
        let edit = |mission: &mut crate::campaign::Mission, value| {
            let objective = row(&mut mission.scenario.root, "ai_objectives", 10);
            let t = row(objective, "tasks", task);
            let slot = t.def.index(field).unwrap();
            std::mem::replace(&mut t.values[slot], value)
        };
        let original = edit(&mut mission, change);
        assert!(read_lakebed_pure(&set.main, &mission, &program, &plan).is_err());
        edit(&mut mission, original);
    }
    let at = program.script("sc_la_flood_spawn","dormant").unwrap();
    // A changed task operand cannot be repaired from its unchanged token.
    let operand = &mut program.scripts[at].root.args[15].args[0].args[0].args[0];
    operand.kind = Kind::Literal(0xa001_000a);
    assert!(read_lakebed_pure(&set.main, &mission, &program, &plan).is_err());
    program.scripts[at].root.args[15].args[0].args[0].args[0].kind = Kind::Literal(0xa000_000a);
    let transfer = &mut program.scripts[plan.lake_a.encounter].root.args[1].args[1];
    transfer.kind = Kind::Literal(0x794);
    assert!(read_lakebed_pure(&set.main, &mission, &program, &plan).is_err());
    program.scripts[plan.lake_a.encounter].root.args[1].args[1].kind = Kind::Literal(0x7b8);

    // Reject a different control operand, a moved sleep, and a changed
    // task datum even if the script and task names still match.
    let room_b = program.script(RoomB.script().unwrap(), "dormant").unwrap();
    program.scripts[room_b].root.args[0].args[0].args[0].kind = Kind::Global(plan.transition_global);
    assert!(read_floodgate_wave(&set.main, &mission, &program, &plan, RoomB).is_err());
    let lake_b = program.script(LakeB.script().unwrap(), "dormant").unwrap();
    program.scripts[lake_b].root.args.swap(1, 2);
    assert!(read_floodgate_wave(&set.main, &mission, &program, &plan, LakeB).is_err());
    let factory = program.script(Factory.script().unwrap(), "dormant").unwrap();
    program.scripts[factory].root.args[7].args[0].args[1].args[0].args[0].kind = Kind::Literal(0xa000_0006);
    assert!(read_floodgate_wave(&set.main, &mission, &program, &plan, Factory).is_err());
    program.scripts[plan.factory.encounter].root.args.pop();
    assert!(read_floodgate_wave(&set.main, &mission, &program, &plan, LakeA).is_err());

    // A matching token with a different enum payload is not Heroic.
    let idx = program
        .script("sc_wh_ai_placement_room_a", "dormant")
        .unwrap();
    program.scripts[idx].root.args[9].args[0].args[1].kind = Kind::Literal(0x0001_ffff);
    assert!(read_warehouse_room(&set.main, &mission, &program, &plan).is_err());
    program.scripts[idx].root.args[9].args[0].args[1].kind = Kind::Literal(0x0002_ffff);
    program.scripts[plan.encounter].root.args.remove(5);
    assert!(read_warehouse_room(&set.main, &mission, &program, &plan).is_err());
}
