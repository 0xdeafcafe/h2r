//! The objectives' scripts, on an invented yard with two squads.

use super::*;
use crate::orders::{Filter, Latch, Link, Objectives, Task};

fn task(name: &str) -> Task {
    Task { name: name.into(), ..Task::default() }
}

/// A gate the first script opens over `front` and `back`, and `last`.
/// `sq_lone` starts in it.
fn yard(change: impl Fn(&mut [Task])) -> Names {
    let mut tasks = vec![
        Task { condition: Some(0), ..task("gate") },
        Task { most: 3, ..task("front") },
        task("back"),
        task("last"),
    ];
    change(&mut tasks);
    let link = |child, next| Link { child, next, priority: 0 };
    let links = [link(Some(1), Some(3)), link(None, Some(2)), link(None, None), link(None, None)];
    let mut names = names();
    names.objectives = Objectives::default();
    names.objectives.add("obj_yard".into(), tasks, &links, Some(0));
    names
}

/// A condition, and what else the mission says.
fn program(more: Vec<Expr>) -> Program {
    let open = script("static", "gate_open", call("begin", "boolean", vec![in_volume("tv_gate")]));
    Program { scripts: vec![open, script("dormant", "main", begin(more))], globals: vec![] }
}

fn all(names: &Names, more: Vec<Expr>) -> BTreeMap<String, String> {
    let (definitions, _) = translated(&program(more), names);
    let mut losses = Losses::default();
    let halo2 = halo2();
    let mut names = Names { objectives: names.objectives.clone(), ..super::names() };
    let commands = definitions.iter().filter(|d| d.kind.is_some()).enumerate();
    let commands = commands.filter(|(_, d)| d.kind == Some("command_script"));
    names.command_scripts = commands.map(|(i, d)| (d.name.clone(), i as u32)).collect();
    compile(&definitions, &names, &halo2, &mut losses).unwrap();
    assert!(losses.is_empty(), "{:?}", losses.lines());
    definitions.into_iter().map(|d| (d.name, d.text.trim_end().to_owned())).collect()
}

fn count(task: &str) -> Expr {
    call("ai_task_count", "short", vec![named("ai", task)])
}

#[test]
fn an_objective_offers_its_tasks_in_order() {
    let out = all(&yard(|_| {}), vec![void("game_save", vec![])]);
    let text = &out["h3_objective_0"];
    let places: Vec<_> = ["(gate_open)", "#0", "#1", "#2"].iter().map(|p| text.find(p).unwrap()).collect();
    assert!(places.is_sorted(), "{text}");
    assert!(text.contains("(set h3_gate_0_0 (gate_open))"), "{text}");
    assert!(text.contains("(set h3_open h3_gate_0_0) (set h3_task 1) (set h3_order \"#0\") (set h3_most 3)"), "{text}");
    assert!(text.contains("(set h3_open true) (set h3_task 3)"), "the last is under no gate: {text}");
    // One squad can be in it, and starts there.
    assert_eq!(out["h3_goal_0"], "(global \"short\" h3_goal_0 0)");
    assert!(!out.contains_key("h3_goal_1"));
    assert_eq!(out["h3_list_0"], "(script static \"void\" h3_list_0 (h3_squad_0))");
    assert!(out["h3_objectives"].contains("(h3_objective_0)"));
}

#[test]
fn joining_an_objective_takes_the_squads_whole_and_wakes_it() {
    let join = void("ai_set_objective", vec![named("ai", "sq_pair"), named("string_id", "obj_yard")]);
    let place = void("ai_place", vec![named("ai", "sq_lone")]);
    let out = all(&yard(|_| {}), vec![join, place]);
    let main = &out["main"];
    assert!(main.contains("(set h3_objective 0) (set h3_pass 0) (h3_list_"), "{main}");
    assert!(main.contains("(set h3_new_0 1)"), "{main}");
    assert!(main.ends_with("(ai_place \"sq_lone\") (if (= h3_goal_0 0) (set h3_new_0 1))))"), "{main}");
    assert_eq!(out["h3_goal_1"], "(global \"short\" h3_goal_1 -1)");
    assert!(out["h3_squad_1"].contains("(set h3_who \"sq_pair\")"), "both fireteams at once");
}

#[test]
fn a_script_asks_who_is_at_a_task() {
    let gone = call("<=", "boolean", vec![count("obj_yard/gate"), short(0)]);
    let given_up = call("ai_task_status", "short", vec![named("ai", "obj_yard/front")]);
    let exhausted = expr(Kind::External(0), "ai_task_status_exhausted", "short", vec![]);
    let given_up = call("=", "boolean", vec![given_up, exhausted]);
    let out = all(&yard(|_| {}), vec![void("sleep_until", vec![gone]), void("sleep_until", vec![given_up])]);
    let main = &out["main"];
    assert!(main.contains("(<= (+ h3_count_0_0 (if (= h3_new_0 1) 1 0)) 0)"), "{main}");
    assert!(main.contains("(sleep_until (= h3_status_0_1 4))"), "{main}");
    let text = &out["h3_objective_0"];
    assert!(text.contains("(set h3_count_0_0 (+ h3_count_0_1 h3_count_0_2))"), "{text}");
    assert!(text.contains("(h3_task_mark) (set h3_status_0_1 h3_status)"), "{text}");
}

#[test]
fn a_task_is_given_up_latched_and_ruled() {
    let names = yard(|tasks| {
        tasks[1].deaths = 4;
        tasks[2].latch = Latch::Off;
        tasks[2].least = 2;
        tasks[3].filter = Filter::InVehicle;
    });
    let shut = void("ai_set_task_condition", vec![named("ai", "obj_yard"), boolean(false)]);
    let out = all(&names, vec![shut]);
    let main = &out["main"];
    // Only the tasks under no other: the rest go with them.
    assert!(main.contains("(set h3_rule_0_0 2) (set h3_rule_0_3 2)"), "{main}");
    let text = &out["h3_objective_0"];
    assert!(text.contains("(or (= h3_rule_0_0 1) (and (= h3_rule_0_0 0) (gate_open)))"), "{text}");
    assert!(text.contains("(if (and (< h3_status_0_1 4) (>= (- h3_spawned h3_alive) 4)) (set h3_status_0_1 4))"), "{text}");
    assert!(text.contains("(set h3_open (and h3_gate_0_0 (< h3_status_0_1 4)))"), "{text}");
    assert!(text.contains("(if h3_open (set h3_latch_0_2 1) (if (= h3_latch_0_2 1) (set h3_latch_0_2 2)))"), "{text}");
    assert!(text.contains("(or (> h3_count_0_2 0) (>= h3_alive 2))"), "{text}");
    assert!(!text.contains("#2"), "nobody has a vehicle for the last: {text}");
}

#[test]
fn a_task_runs_its_scripts_when_squads_come() {
    let mut names = yard(|tasks| {
        tasks[3].entry = Some(1);
        tasks[3].command = Some(2);
    });
    names.objectives.all[0].tasks[0].condition = None;
    let scripts = vec![
        script("static", "gate_open", call("begin", "boolean", vec![boolean(true)])),
        script("static", "arrived", begin(vec![void("game_save", vec![])])),
        script("command_script", "cs_guard", begin(vec![void("cs_go_to", vec![named("point_reference", "ps_ledge/p0")])])),
    ];
    let (definitions, _) = translated(&Program { scripts, globals: vec![] }, &names);
    let text = &definitions.iter().find(|d| d.name == "h3_objective_0").unwrap().text;
    assert!(text.contains("(set h3_command \"cs_guard\") (set h3_commands true) (h3_fill_0) (set h3_commands false)"), "{text}");
    assert!(text.contains("(if h3_moved (begin (arrived) (set h3_objective 0)))"), "{text}");
}

#[test]
fn a_call_on_an_objective_is_one_on_each_squad_in_it() {
    let run = void(
        "cs_run_command_script",
        vec![named("ai", "obj_yard/gate"), expr(Kind::Script(2), "cs_guard", "ai_command_script", vec![])],
    );
    let mut source = program(vec![run]);
    let go = void("cs_go_to", vec![named("point_reference", "ps_ledge/p0")]);
    source.scripts.push(script("command_script", "cs_guard", begin(vec![go])));
    let (definitions, _) = translated(&source, &yard(|_| {}));
    let main = &definitions.iter().find(|d| d.name == "main").unwrap().text;
    assert_eq!(
        main.trim_end(),
        "(script dormant main (if (and (= h3_goal_0 0) (or (= h3_at_0 1) (= h3_at_0 2))) \
         (cs_run_command_script \"sq_lone\" \"cs_guard\")))"
    );
}
