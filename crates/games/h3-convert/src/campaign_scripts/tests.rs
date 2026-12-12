use super::*;
use hs::casts::types::*;
use hs::fixture::{Builtin, Exe, Tables};

fn id(i: u16) -> TagId {
    TagId::new(i, 0xa012)
}

fn expr(i: u16, kind: Kind, name: &str, ty: &'static str, args: Vec<Expr>) -> Expr {
    Expr {
        id: id(i),
        line: 12,
        opcode: 0,
        ty,
        name: (!name.is_empty()).then(|| name.into()),
        kind,
        args,
    }
}

fn wait(i: u16, name: &str, period: u16) -> Expr {
    let v = expr(
        i + 2,
        Kind::Literal(0x17ffff),
        name,
        "trigger_volume",
        vec![],
    );
    let condition = expr(
        i + 1,
        Kind::Builtin,
        "volume_test_players",
        "boolean",
        vec![v],
    );
    let interval = expr(
        i + 3,
        Kind::Literal(u32::from(period) << 16 | 0xffff),
        "",
        "short",
        vec![],
    );
    expr(
        i,
        Kind::Builtin,
        "sleep_until",
        "void",
        vec![condition, interval],
    )
}

fn fixture() -> Expr {
    let flag = expr(11, Kind::Global(5), "debug", "boolean", vec![]);
    let text = expr(13, Kind::Literal(123), "line \"one\"", "string", vec![]);
    let print = expr(12, Kind::Builtin, "print", "void", vec![text]);
    let condition = expr(10, Kind::Builtin, "if", "void", vec![flag, print]);
    let control = expr(16, Kind::Global(9), "control", "short", vec![]);
    let one = expr(17, Kind::Literal(0x1ffff), "", "short", vec![]);
    let set = expr(15, Kind::Builtin, "set", "void", vec![control, one]);
    let save = expr(18, Kind::Builtin, "game_save", "void", vec![]);
    expr(
        0,
        Kind::Builtin,
        "begin",
        "void",
        vec![
            wait(1, "entry", 7),
            condition,
            set,
            save,
            wait(20, "exit", 3),
        ],
    )
}

fn all(root: &Expr) -> Dependencies {
    Dependencies {
        expressions: root.walk().map(|e| e.id).collect(),
        ..Default::default()
    }
}

// Type-check the generated body using the real H2 compiler. Only this
// test wraps it in a standalone definition. No map supplies script tables.
fn compile(body: &str, volumes: &BTreeMap<&str, u16>) -> hs::Scenario {
    let src = format!(
        "(global boolean debug false) (global short control 0) (script dormant test {body})"
    );
    compile_source(&src, volumes)
}

// Catalog::observe validates each fixed-arity call, including the
// spelling of symbol operands, before it accepts the builtin name.
fn observe_call(names: &mut Tables, index: u16, name: &str, returns: u16, parameters: &[u16]) {
    let args: Vec<_> = parameters
        .iter()
        .map(|&ty| names.literal(ty, "operand", 0))
        .collect();
    names.call(index, name, returns, &args);
}

fn compile_source(src: &str, volumes: &BTreeMap<&str, u16>) -> hs::Scenario {
    let mut exe = Exe::default();
    exe.types = (0..hs::fixture::TYPES)
        .map(|i| format!("type_{i}"))
        .collect();
    for (i, name) in [
        (2, "function_name"),
        (3, "passthrough"),
        (4, "void"),
        (5, "boolean"),
        (7, "short"),
        (9, "string"),
        (13, "trigger_volume"),
        (31, "object_list"),
        (44, "game_difficulty"),
    ] {
        exe.types[i] = name.into();
    }
    let mut names = Tables::new();
    for (name, returns, flags, args) in [
        ("begin", PASSTHROUGH, 2, vec![]),
        ("sleep_until", VOID, 2, vec![]),
        ("volume_test_objects", BOOLEAN, 0, vec![13, OBJECT_LIST]),
        ("players", OBJECT_LIST, 0, vec![]),
        ("if", PASSTHROUGH, 2, vec![]),
        ("print", VOID, 0, vec![STRING]),
        ("set", PASSTHROUGH, 2, vec![]),
        ("game_save", VOID, 0, vec![]),
        ("game_save_immediate", VOID, 0, vec![]),
        ("game_difficulty_get_real", GAME_DIFFICULTY, 0, vec![]),
        ("game_difficulty_get", GAME_DIFFICULTY, 0, vec![]),
        ("=", BOOLEAN, 2, vec![]),
        ("<=", BOOLEAN, 2, vec![]),
    ] {
        observe_call(&mut names, exe.builtins.len() as u16, name, returns, &args);
        exe.builtins.push(Builtin {
            returns,
            flags,
            parameters: args,
            usage: None,
        });
    }
    let mut catalog = exe.catalog();
    catalog.observe(&names.scenario()).unwrap();
    let resolve = |_: u16, ty: &str, name: &[u8]| resolve_symbol(volumes, ty, name);
    let result = hs::compile(
        &Tables::new().scenario(),
        &catalog,
        src,
        &hs::Options {
            resolve: Some(&resolve),
            ..Default::default()
        },
    )
    .unwrap_or_else(|e| panic!("{src}\n{e:?}"));
    result.scenario.validate(&catalog).unwrap();
    result.scenario
}

#[test]
fn h2_compiler_receives_remapped_volume_rows_and_exact_intervals() {
    let root = fixture();
    let mut volumes = BTreeMap::new();
    let lowered = node(
        &root,
        &all(&root),
        &["exit", "unused", "entry"],
        &mut volumes,
    );
    let body = checkpoint(&lowered.args, id(1), id(18), id(20)).unwrap();
    assert_eq!(
        body,
        r#"(sleep_until (volume_test_objects "entry" (players)) 7)
(if debug (print "line \"one\""))
(set control 1)
(game_save)
(sleep_until (volume_test_objects "exit" (players)) 3)"#
    );
    let scenario = compile(&body, &volumes);
    let mut rows = scenario
        .nodes()
        .iter()
        .filter(|n| n.atom() && n.opcode() == 13 && n.value_type() == 13)
        .map(|n| n.data())
        .collect::<Vec<_>>();
    rows.sort_unstable();
    assert_eq!(rows, [0, 2]);
}

#[test]
fn difficulty_comparisons_rebind_the_enum_and_keep_the_two_queries_distinct() {
    let volumes = BTreeMap::new();
    for (op, query) in [
        ("=", "game_difficulty_get_real"),
        ("<=", "game_difficulty_get"),
    ] {
        let get = expr(1, Kind::Builtin, query, "game_difficulty", vec![]);
        let value = expr(
            2,
            Kind::Literal(0x0002_ffff),
            "heroic",
            "game_difficulty",
            vec![],
        );
        let mut root = expr(0, Kind::Builtin, op, "boolean", vec![get, value]);
        let text = node(&root, &all(&root), &[], &mut BTreeMap::new())
            .expression()
            .unwrap();
        assert_eq!(text, format!("({op} ({query}) heroic)"));
        let src = format!("(script static boolean test {text})");
        let scenario = compile_source(&src, &volumes);
        let rhs = scenario
            .nodes()
            .iter()
            .find(|n| n.atom() && n.opcode() == GAME_DIFFICULTY)
            .unwrap();
        assert_eq!(
            (rhs.value_type(), rhs.data()),
            (GAME_DIFFICULTY, 0xffff_0002)
        );

        // Never use an untrusted token as the literal or guess an index.
        for raw in [0x0001_ffff, 0x0004_ffff] {
            root.args[1].kind = Kind::Literal(raw);
            assert!(
                node(&root, &all(&root), &[], &mut BTreeMap::new())
                    .expression()
                    .is_err()
            );
        }
    }
    assert_eq!(
        resolve_symbol(&volumes, "game_difficulty", b"unknown"),
        None
    );
    assert_eq!(resolve_symbol(&volumes, "trigger_volume", b"heroic"), None);
}

#[test]
fn neither_unbound_volumes_nor_missing_statements_emit_a_save_sequence() {
    let mut root = fixture();
    for target in [&["entry"][..], &["entry", "exit", "exit"][..]] {
        let lowered = node(&root, &all(&root), target, &mut BTreeMap::new());
        assert!(checkpoint(&lowered.args, id(1), id(18), id(20)).is_err());
    }
    let mut selected = all(&root);
    selected.expressions.remove(&id(10));
    let lower = |root: &Expr, deps: &Dependencies| {
        let n = node(root, deps, &["entry", "exit"], &mut BTreeMap::new());
        assert!(checkpoint(&n.args, id(1), id(18), id(20)).is_err());
        assert!(n.expression().is_err());
    };
    lower(&root, &selected);
    root.args[1].args[1].name = Some("unknown_effect".into());
    lower(&root, &all(&root));
    root.args[3].name = Some("game_save_immediate".into());
    assert_eq!(builtin(&root.args[3]), Op::SaveImmediate);
}

#[test]
#[ignore = "reads the Halo 3 and Halo 2 discs (H3_ISO and H2_DISC)"]
fn disc_sierra_startup_and_save_are_separate_threads() {
    use h3_map::campaign;
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
    let entry = campaign::inventory(open().unwrap())
        .unwrap()
        .into_iter()
        .find(|m| m.info.map_id == 3010)
        .unwrap();
    let mut set = h3_map::disc::open_set(open, &entry.info.scenario).unwrap();
    let mission = campaign::read_mission(&mut set.main, &entry).unwrap();
    let trace = campaign::scripts::sierra_117_scripts(&set.main, &mission).unwrap();
    let out = lower(&trace, &["tv_cc_02", "tv_enc_jungle_walk", "tv_cc_01"]);
    assert_eq!(out.resolve("trigger_volume", b"tv_cc_01"), Some(2));
    assert_eq!(out.resolve("trigger_volume", b"tv_cc_02"), Some(0));
    let body = out.checkpoint_body().unwrap();
    assert_eq!(
        body,
        r#"(sleep_until (volume_test_objects "tv_cc_01" (players)) 1)
(if debug (print "set objective control 1"))
(set g_cc_obj_control 1)
(game_save)
(sleep_until (volume_test_objects "tv_cc_02" (players)) 1)"#
    );
    assert_eq!(out.globals[&trace.control_global].op, Op::Short(0));
    check_saved_wait(&out, &body);
    assert_eq!(out.globals[&trace.insertion_global].op, Op::Short(0));
    // The immediate request is part of a synchronous static call in
    // mission_jungle, before the fade and insertion. It is separate from
    // the encounter's later regular request and never a new startup.
    let startup = &out.scripts[&372];
    let Op::Call(index) = startup.args[1].op else {
        panic!("expected difficulty call")
    };
    assert_eq!(startup.args[1].expression().unwrap(), "(print_difficulty)");
    assert_eq!(startup.args[2].op, Op::FadeOut);
    assert_eq!(out.scripts[&index].args[0].op, Op::SaveImmediate);
    let definition = out.static_definition(index).unwrap();
    assert!(
        definition
            .starts_with("(script static void print_difficulty (begin (game_save_immediate) (if ")
    );
    assert_eq!(definition.matches("(game_save_immediate)").count(), 1);
    for name in DIFFICULTIES {
        assert!(definition.contains(&format!(
            r#"(if (= (game_difficulty_get_real) {name}) (begin (print "{name}"))"#
        )));
    }
    assert!(definition.ends_with(" none))))))"));
    let scenario = compile_source(&definition, &out.volumes);
    assert_eq!(scenario.scripts().len(), 1);
    assert_eq!(scenario.script("print_difficulty").unwrap().kind(), 3);
    let mut values: Vec<_> = scenario
        .nodes()
        .iter()
        .filter(|n| n.atom() && n.opcode() == GAME_DIFFICULTY)
        .map(|n| n.data())
        .collect();
    values.sort_unstable();
    assert_eq!(values, [0xffff_0000, 0xffff_0001, 0xffff_0002, 0xffff_0003]);
    assert!(out.static_definition(372).is_err());
    assert!(out.static_definition(trace.encounter).is_err());
    assert!(
        out.scripts[&trace.insertion]
            .args
            .iter()
            .any(|n| n.expression().as_deref().ok() == Some("(set g_insertion_index 1)"))
    );
    let mission = &out.scripts[&372];
    assert_eq!(mission.op, Op::Boundary);
    assert_eq!(
        out.scripts[&4].expression().unwrap(),
        "(begin (list_count (players)))"
    );
    let launch = &mission.args[mission.args.len() - 4];
    assert_eq!(
        launch.expression().unwrap(),
        "(if (and (not editor) (> (player_count) 0)) (start) (begin (fade_in #real-bits:00000000 #real-bits:00000000 #real-bits:00000000 0)))"
    );
    let statements = mission
        .args
        .iter()
        .rev()
        .take(3)
        .map(Node::expression)
        .collect::<Result<Vec<_>>>()
        .unwrap();
    assert_eq!(statements[2], "(sleep_until (>= g_insertion_index 1) 1)");
    assert_eq!(
        statements[1],
        "(if (<= g_insertion_index 1) (wake enc_chief_crater))"
    );
    assert_eq!(
        statements[0],
        r#"(sleep_until (or (volume_test_objects "tv_enc_jungle_walk" (players)) (>= g_insertion_index 2)) 1)"#
    );
    assert!(mission.expression().is_err());
}

// Drive just the source interval between the two volume waits. A real
// encounter must still reach this interval through the placement branch.
fn check_saved_wait(out: &Lowered<'_>, body: &str) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    let mut names = Tables::new();
    for (index, name, evaluate) in [
        (0, "begin", 0x207c20),
        (2, "if", 0x207ef0),
        (4, "set", 0x208070),
        (21, "sleep_until", 0x2089b0),
        (27, "print", 0x2ab6c0),
        (28, "players", 0x2a0d10),
        (33, "volume_test_objects", 0x2a0ec0),
        (588, "game_save", 0x2a9c30),
    ] {
        let function = catalog.function(index).unwrap();
        assert_eq!(function.evaluate(), evaluate);
        observe_call(
            &mut names,
            index,
            name,
            function.return_type(),
            function.parameters(),
        );
    }
    catalog.observe(&names.scenario()).unwrap();
    let src = format!(
        "(global boolean debug false) (global short g_cc_obj_control 0) (script startup gate {body})"
    );
    let resolve = |_: u16, ty: &str, name: &[u8]| out.resolve(ty, name);
    let scenario = hs::compile(
        &Tables::new().scenario(),
        &catalog,
        &src,
        &hs::Options {
            resolve: Some(&resolve),
            ..Default::default()
        },
    )
    .unwrap()
    .scenario;
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut vm = Vm::new(&scenario, &catalog, &image);
    let mut host = RecordingEngine::new(Policy::Truthy);
    // The first gate opens at tick 3. The second remains shut at save.
    vm.bindings.bind(
        33,
        Box::new(|engine, call| {
            let row = call.arguments[0].short();
            assert!(matches!(row, 2 | 0));
            Ok(Cell::from_bool(row == 2 && engine.game_time() >= 3))
        }),
    );
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    for tick in 0..6 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert_eq!(vm.global(1).unwrap().short(), i16::from(tick >= 3));
    }
    assert!(vm.faults().is_empty(), "{:?}", vm.faults());
    assert_eq!(host.counts.get(&588), Some(&1));
    let saved = vm.export_state().encode();
    let mut restored = Vm::new(&scenario, &catalog, &image);
    restored
        .import_state(VmState::decode(&saved).unwrap())
        .unwrap();
    // A restart would visit row 2 again or issue a second save.
    restored.bindings.bind(
        33,
        Box::new(|engine, call| {
            assert_eq!(call.arguments[0].short(), 0);
            Ok(Cell::from_bool(engine.game_time() >= 8))
        }),
    );
    let players = host.counts[&28];
    for tick in 6..12 {
        host.time = tick;
        assert_eq!(restored.update(&mut host), Pass::Done);
    }
    assert!(restored.faults().is_empty(), "{:?}", restored.faults());
    assert_eq!(restored.global(1).unwrap().short(), 1);
    assert_eq!(host.counts[&28] - players, 3);
    assert_eq!(host.counts[&588], 1);
}
