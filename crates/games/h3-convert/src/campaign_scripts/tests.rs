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
    ] {
        names.call(exe.builtins.len() as u16, name, returns, &[]);
        exe.builtins.push(Builtin {
            returns,
            flags,
            parameters: args,
            usage: None,
        });
    }
    let mut catalog = exe.catalog();
    catalog.observe(&names.scenario()).unwrap();
    let resolve = |_: u16, ty: &str, name: &[u8]| {
        if ty != "trigger_volume" {
            return None;
        }
        volumes
            .get(std::str::from_utf8(name).ok()?)
            .copied()
            .map(u32::from)
    };
    let src = format!(
        "(global boolean debug false) (global short control 0) (script dormant test {body})"
    );
    let result = hs::compile(
        &Tables::new().scenario(),
        &catalog,
        &src,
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
#[ignore = "reads disc/halo3.iso (H3_ISO)"]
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
    assert_eq!(out.globals[&trace.insertion_global].op, Op::Short(0));
    assert_eq!(out.scripts[&5].args[0].op, Op::SaveImmediate);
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
