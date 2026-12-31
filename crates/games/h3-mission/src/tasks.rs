//! The scripts that move squads among the tasks of their objectives.
//!
//! Halo 2's scripts take no arguments and have no lists, and a mission has
//! hundreds of squads and tasks. So the work is done by a few shared
//! scripts on globals that stand for registers, and each squad has one
//! short script that loads its own state, calls them, and stores it.
//!
//! | Generated | What it does |
//! |---|---|
//! | `h3_objectives` | continuous: runs an objective every [`PERIOD`] ticks, or the next one when squads join it |
//! | `h3_objective_O` | goes over the tasks in order, and offers each its squads |
//! | `h3_fill_L` | gives the open task squads of list `L`: first who holds it, then who is free |
//! | `h3_list_L`, `h3_squad_U` | every squad of a list, and one squad's turn |
//! | `h3_goal_U`, `h3_at_U` | the squad's objective, and its task there |
//!
//! `h3_at_U` is the task's number, -1 for none, and `-2 - task` while the
//! objective is gone over and the squad is not yet placed again.
//!
//! An objective is gone over within one tick, so nothing else sees the
//! registers half set. It nests no deeper for a deeper tree, since a thread
//! has little stack: a gate's answer is a global its children read.

use std::collections::{BTreeMap, BTreeSet};

use crate::cast::Cast;
use crate::orders::{Latch, Objective, Objectives, Task};
use crate::script::{Definition, Value, global_text, script_text};
use crate::text::Node;

/// Ticks between two goes over an objective.
const PERIOD: usize = 15;
/// More bodies than any task has: it takes all.
const ANY: u16 = 1000;

/// What a squad's turn is for (`h3_pass`).
mod pass {
    /// It joins the objective.
    pub const JOIN: u16 = 0;
    /// It lets go of its task, and is counted if anyone lives.
    pub const LOOSEN: u16 = 1;
    /// It is counted, living and spawned, if the task was its own.
    pub const TALLY: u16 = 2;
    /// It is counted if it is not placed yet.
    pub const FREE: u16 = 3;
    /// It is counted.
    pub const ALIVE: u16 = 4;
    /// It takes the task if it held it. The next takes anyone.
    pub const KEEP: u16 = 5;
    pub const TAKE: u16 = 6;
}

/// The answers of `ai_task_status`, which Halo 3's scripts also compare
/// with by number.
pub const STATUS: &[(&str, f32)] = &[
    ("ai_task_status_never", 0.0),
    ("ai_task_status_occupied", 1.0),
    ("ai_task_status_empty", 2.0),
    ("ai_task_status_inactive", 3.0),
    ("ai_task_status_exhausted", 4.0),
];

/// The registers: type, name, first value.
const REGISTERS: &[(&str, &str, &str)] = &[
    ("ai", "h3_who", "\"none\""),
    ("ai_orders", "h3_order", "\"none\""),
    ("ai_command_script", "h3_command", "\"none\""),
    ("boolean", "h3_commands", "false"),
    ("boolean", "h3_fresh", "false"),
    ("boolean", "h3_moved", "false"),
    ("boolean", "h3_open", "false"),
    ("short", "h3_alive", "0"),
    ("short", "h3_at", "-1"),
    ("short", "h3_free", "0"),
    ("short", "h3_goal", "-1"),
    ("short", "h3_here", "0"),
    ("short", "h3_kept", "0"),
    ("short", "h3_left", "0"),
    ("short", "h3_most", "0"),
    ("short", "h3_n", "0"),
    ("short", "h3_objective", "-1"),
    ("short", "h3_pass", "0"),
    ("short", "h3_spawned", "0"),
    ("short", "h3_status", "0"),
    ("short", "h3_task", "0"),
    ("short", "h3_turn", "0"),
    ("short", "h3_was", "0"),
];

/// The shared scripts, each after those it calls.
const SHARED: &[(&str, &str)] = &[
    // The squad gets the order again when the objective is fresh: one placed
    // anew has lost it.
    (
        "h3_squad_take",
        "(begin \
           (if (or h3_fresh (not (= h3_at h3_was))) (ai_set_orders h3_who h3_order)) \
           (if (not (= h3_at h3_was)) (begin \
             (set h3_moved true) \
             (if h3_commands (cs_run_command_script h3_who h3_command)))) \
           (set h3_n (+ h3_n h3_here)) \
           (set h3_free (- h3_free 1)) \
           (set h3_at h3_task))",
    ),
    // A squad is never split, so the first in may be more than the task has
    // room for.
    (
        "h3_squad_turn",
        "(begin \
           (set h3_here (ai_living_count h3_who)) \
           (if (= h3_pass 1) (begin \
             (if (>= h3_at 0) (set h3_at (- -2 h3_at))) \
             (if (> h3_here 0) (set h3_free (+ h3_free 1))))) \
           (if (and (= h3_pass 2) (or (= h3_at h3_task) (= h3_at h3_was))) (begin \
             (set h3_spawned (+ h3_spawned (ai_spawn_count h3_who))) \
             (set h3_alive (+ h3_alive h3_here)))) \
           (if (or (= h3_pass 4) (and (= h3_pass 3) (< h3_at 0))) (set h3_alive (+ h3_alive h3_here))) \
           (if (and (>= h3_pass 5) (< h3_at 0) (> h3_here 0) \
                    (or (= h3_pass 6) (= h3_at h3_was)) \
                    (or (= h3_n 0) (>= h3_most (+ h3_n h3_here)))) \
             (h3_squad_take)))",
    ),
    (
        "h3_squad_step",
        "(if (= h3_pass 0) \
           (if (not (= h3_goal h3_objective)) (begin (set h3_goal h3_objective) (set h3_at -1))) \
           (if (= h3_goal h3_objective) (h3_squad_turn)))",
    ),
    // The status goes on from having been occupied. One nobody of the
    // objective is left to hold is as good as given up.
    (
        "h3_task_mark",
        "(if (> h3_n 0) (set h3_status 1) \
           (if (and (>= h3_status 1) (< h3_status 4)) \
             (if (= h3_left 0) (set h3_status 4) \
               (if h3_open (set h3_status 2) (set h3_status 3)))))",
    ),
];

/// The builtins the scripts above need of Halo 2, with their arguments.
pub const NEEDS: [(&str, usize); 4] =
    [("ai_set_orders", 2), ("ai_living_count", 1), ("ai_spawn_count", 1), ("cs_run_command_script", 2)];

/// What the mission's scripts ask of its objectives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Goals {
    /// The squads each objective can have, by index in [`Cast::units`].
    members: BTreeMap<usize, BTreeSet<usize>>,
    /// The tasks whose bodies, and whose status, a script asks for.
    counted: BTreeSet<(usize, usize)>,
    marked: BTreeSet<(usize, usize)>,
    /// The tasks a script opens or shuts.
    ruled: BTreeSet<(usize, usize)>,
    /// The objectives whose living, and whose combat status, one asks for.
    living: BTreeSet<usize>,
    alert: BTreeSet<usize>,
    /// The lists of squads named so far, and those that are offered a task.
    lists: Vec<Vec<usize>>,
    filled: BTreeSet<usize>,
}

/// What the mission's own scripts say, as they were translated.
pub struct Said<'a> {
    pub objectives: &'a Objectives,
    pub cast: &'a Cast,
    /// What a condition script answers.
    pub answer: &'a dyn Fn(usize) -> Value,
    /// The call of a script a task runs, if it still does something and
    /// does it at once.
    pub run: &'a dyn Fn(usize) -> Option<Node>,
    /// The name of a command script that was written.
    pub command: &'a dyn Fn(usize) -> Option<String>,
}

fn number(n: impl std::fmt::Display) -> Node {
    Node::atom(n.to_string())
}

fn set(name: impl Into<String>, value: Node) -> Node {
    Node::call("set", [Node::atom(name), value])
}

fn is(test: &str, name: impl Into<String>, n: impl std::fmt::Display) -> Node {
    Node::call(test, [Node::atom(name), number(n)])
}

fn all(mut tests: Vec<Node>) -> Node {
    match tests.len() {
        0 => Node::atom("true"),
        1 => tests.remove(0),
        _ => Node::call("and", tests),
    }
}

fn goal(unit: usize) -> String {
    format!("h3_goal_{unit}")
}

fn at(unit: usize) -> String {
    format!("h3_at_{unit}")
}

/// 0 until a squad is in the objective, 1 when one has just come, then 2.
fn news(o: usize) -> String {
    format!("h3_new_{o}")
}

fn of(what: &str, (o, t): (usize, usize)) -> String {
    format!("h3_{what}_{o}_{t}")
}

fn list_name(list: usize) -> String {
    format!("h3_list_{list}")
}

impl Goals {
    pub fn new(cast: &Cast, objectives: &Objectives) -> Self {
        let mut goals = Self::default();
        for (u, unit) in cast.units.iter().enumerate() {
            if let Some(o) = unit.objective.filter(|&o| o < objectives.all.len()) {
                goals.add(cast, u, o);
            }
        }
        goals
    }

    /// Forgets the lists before the scripts are gone over again, so that
    /// none stays that only an earlier, smaller cast asked for.
    pub fn again(&mut self) {
        self.lists.clear();
        self.filled.clear();
    }

    fn add(&mut self, cast: &Cast, unit: usize, objective: usize) {
        if !cast.units[unit].squads.is_empty() {
            self.members.entry(objective).or_default().insert(unit);
        }
    }

    fn list(&mut self, units: Vec<usize>) -> usize {
        self.lists.iter().position(|l| *l == units).unwrap_or_else(|| {
            self.lists.push(units);
            self.lists.len() - 1
        })
    }

    /// `(ai_set_objective who objective)`.
    pub fn join(&mut self, cast: &Cast, who: &str, o: usize) -> Option<Node> {
        let units: Vec<_> = cast.units_of(who).into_iter().filter(|&u| !cast.units[u].squads.is_empty()).collect();
        if units.is_empty() {
            return None;
        }
        for &unit in &units {
            self.add(cast, unit, o);
        }
        let list = list_name(self.list(units));
        Some(Node::begin([
            set("h3_objective", number(o)),
            set("h3_pass", number(pass::JOIN)),
            Node::call(&list, []),
            set(news(o), number(1)),
        ]))
    }

    /// What follows placing `units`: their objective looks at them on the
    /// next tick.
    pub fn placed(&self, units: &[usize]) -> Node {
        let steps = self.members.iter().filter_map(|(&o, members)| {
            let unit = *units.iter().find(|u| members.contains(u))?;
            Some(Node::when(is("=", goal(unit), o), set(news(o), number(1))))
        });
        Node::begin(steps.collect::<Vec<_>>())
    }

    /// How many bodies hold a task. Squads that have just come and are not
    /// placed among the tasks yet count as one in each: a script that waits
    /// for a task to be empty must not find it so before it was filled.
    /// `deciding` is inside a task's condition, asked while they are placed.
    pub fn count(&mut self, task: (usize, usize), deciding: bool) -> Node {
        self.counted.insert(task);
        let held = Node::atom(of("count", task));
        if deciding {
            return held;
        }
        let coming = Node::call("if", [is("=", news(task.0), 1), number(1), number(0)]);
        Node::call("+", [held, coming])
    }

    pub fn status(&mut self, task: (usize, usize)) -> Node {
        self.marked.insert(task);
        Node::atom(of("status", task))
    }

    /// `(ai_set_task_condition task on)`: over what its condition says.
    pub fn rule(&mut self, tasks: &[(usize, usize)], on: &Node) -> Node {
        self.ruled.extend(tasks);
        let steps = tasks.iter().map(|&task| {
            let to = |n: u8| set(of("rule", task), number(n));
            match on {
                Node::Atom(text) if text == "true" => to(1),
                Node::Atom(text) if text == "false" => to(2),
                on => Node::call("if", [on.clone(), to(1), to(2)]),
            }
        });
        Node::begin(steps.collect::<Vec<_>>())
    }

    /// How many live of an objective's squads.
    pub fn living(&mut self, o: usize) -> Node {
        self.living.insert(o);
        Node::call(&format!("h3_living_{o}"), [])
    }

    /// The highest combat status of an objective's squads.
    pub fn alert(&mut self, o: usize) -> Node {
        self.alert.insert(o);
        Node::call(&format!("h3_alert_{o}"), [])
    }

    /// `call` for each squad that is in the objective, or at the task.
    pub fn each(&self, cast: &Cast, o: usize, task: Option<&[usize]>, call: impl Fn(Node) -> Node) -> Node {
        let steps = self.members.get(&o).into_iter().flatten().map(|&u| {
            let mut tests = vec![is("=", goal(u), o)];
            if let Some(tasks) = task {
                let mut there: Vec<_> = tasks.iter().map(|t| is("=", at(u), t)).collect();
                tests.push(if there.len() == 1 { there.remove(0) } else { Node::call("or", there) });
            }
            Node::when(all(tests), call(Node::name(&cast.units[u].name)))
        });
        Node::begin(steps.collect::<Vec<_>>())
    }

    /// How many objectives have squads, and how many tasks those have.
    pub fn sizes(&self, objectives: &Objectives) -> (usize, usize) {
        let tasks = |o: &usize| objectives.all[*o].tasks.iter().filter(|t| t.order.is_some()).count();
        (self.members.len(), self.members.keys().map(tasks).sum())
    }

    fn counts(&self, objective: &Objective, o: usize, t: usize) -> bool {
        // A gate's bodies and status are its leaves', and a task that wants
        // some number to start goes on with fewer.
        let mut over = Some(t);
        let mut asked = objective.tasks[t].least > 1;
        while let Some(task) = over {
            asked |= self.counted.contains(&(o, task));
            asked |= task != t && self.marks(objective, o, task);
            over = objective.tasks[task].parent;
        }
        asked || (!objective.tasks[t].children.is_empty() && self.marks(objective, o, t))
    }

    fn marks(&self, objective: &Objective, o: usize, t: usize) -> bool {
        self.marked.contains(&(o, t)) || objective.tasks[t].limited()
    }

    /// Every global and script the objectives in use need. After the
    /// mission's own are translated, which say what is asked of them.
    pub fn definitions(&mut self, said: &Said) -> (Vec<Definition>, Vec<Definition>) {
        if self.members.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let used: Vec<(usize, Vec<usize>)> = self.members.iter().map(|(&o, units)| (o, units.iter().copied().collect())).collect();
        let mut globals: Vec<_> = REGISTERS.iter().map(|&(ty, name, value)| global_text(ty, name, value, value)).collect();
        let short = |name: String, value: i32| global_text("short", &name, &value.to_string(), &value.to_string());
        let units: BTreeSet<_> = self.members.values().flatten().copied().collect();
        for &u in &units {
            globals.push(short(goal(u), said.cast.units[u].objective.map_or(-1, |o| o as i32)));
            globals.push(short(at(u), -1));
        }
        let mut objectives = Vec::new();
        for (o, units) in &used {
            globals.push(short(news(*o), 0));
            let mut writer = Writer { said, goals: self, o: *o, units, steps: Vec::new(), globals: &mut globals };
            writer.objective();
            let body = Node::begin(writer.steps);
            objectives.push(void(&format!("h3_objective_{o}"), &body));
            objectives.extend(self.answers(said.cast, *o, units));
        }
        let mut scripts: Vec<_> = SHARED.iter().map(|&(name, body)| void(name, &Node::atom(body))).collect();
        scripts.extend(units.iter().map(|&u| void(&format!("h3_squad_{u}"), &squad(&said.cast.units[u].name, u))));
        for (i, units) in self.lists.iter().enumerate() {
            let turns = units.iter().map(|u| Node::call(&format!("h3_squad_{u}"), []));
            scripts.push(void(&list_name(i), &Node::begin(turns)));
            if self.filled.contains(&i) {
                scripts.push(void(&format!("h3_fill_{i}"), &fill(i)));
            }
        }
        scripts.extend(objectives);
        scripts.push(runner(used.iter().map(|(o, _)| *o)));
        (globals, scripts)
    }

    /// The scripts that answer for a whole objective.
    fn answers(&mut self, cast: &Cast, o: usize, units: &[usize]) -> Vec<Definition> {
        let mut out = Vec::new();
        if self.living.contains(&o) {
            let list = list_name(self.list(units.to_vec()));
            // A condition can ask while another objective is gone over.
            let body = Node::begin([
                set("h3_kept", Node::atom("h3_objective")),
                set("h3_objective", number(o)),
                set("h3_alive", number(0)),
                set("h3_pass", number(pass::ALIVE)),
                Node::call(&list, []),
                set("h3_objective", Node::atom("h3_kept")),
                Node::atom("h3_alive"),
            ]);
            out.push(script_text("static", Some("short"), &format!("h3_living_{o}"), &body, &number(0)));
        }
        if self.alert.contains(&o) {
            let highest = units.iter().map(|&u| {
                let own = || Node::call("ai_combat_status", [Node::name(&cast.units[u].name)]);
                let more = Node::call(">", [own(), Node::atom("h3_alive")]);
                Node::when(all(vec![is("=", goal(u), o), more]), set("h3_alive", own()))
            });
            let steps = std::iter::once(set("h3_alive", number(0))).chain(highest);
            let body = Node::begin(steps.chain([Node::atom("h3_alive")]).collect::<Vec<_>>());
            out.push(script_text("static", Some("short"), &format!("h3_alert_{o}"), &body, &number(0)));
        }
        out
    }
}

fn void(name: &str, body: &Node) -> Definition {
    script_text("static", Some("void"), name, body, &Node::Nothing)
}

/// One squad's turn: its state into the registers, and back.
fn squad(name: &str, unit: usize) -> Node {
    Node::begin([
        set("h3_who", Node::name(name)),
        set("h3_goal", Node::atom(goal(unit))),
        set("h3_at", Node::atom(at(unit))),
        Node::call("h3_squad_step", []),
        set(goal(unit), Node::atom("h3_goal")),
        set(at(unit), Node::atom("h3_at")),
    ])
}

fn fill(list: usize) -> Node {
    let offer = |to: u16| Node::begin([set("h3_pass", number(to)), Node::call(&list_name(list), [])]);
    let test = all(vec![Node::atom("h3_open"), is(">", "h3_free", 0), is(">", "h3_most", 0)]);
    let was = Node::call("-", [number(-2), Node::atom("h3_task")]);
    Node::begin([
        set("h3_n", number(0)),
        set("h3_moved", Node::atom("false")),
        Node::when(test, Node::begin([set("h3_was", was), offer(pass::KEEP), offer(pass::TAKE)])),
    ])
}

/// The script that goes over the objectives, each on a tick of its own.
fn runner(objectives: impl Iterator<Item = usize>) -> Definition {
    let mut steps = vec![
        Node::call("sleep", [number(1)]),
        set("h3_turn", Node::call("+", [Node::atom("h3_turn"), number(1)])),
        Node::when(is(">=", "h3_turn", PERIOD), set("h3_turn", number(0))),
    ];
    for (i, o) in objectives.enumerate() {
        let due = all(vec![is("=", news(o), 2), is("=", "h3_turn", i % PERIOD)]);
        let test = Node::call("or", [is("=", news(o), 1), due]);
        steps.push(Node::when(test, Node::call(&format!("h3_objective_{o}"), [])));
    }
    script_text("continuous", None, "h3_objectives", &Node::begin(steps), &Node::Nothing)
}

/// Whether a task is open, before it is asked.
enum Open {
    Always,
    Never,
    When(Node),
}

/// One objective's script.
struct Writer<'a, 'b> {
    said: &'a Said<'a>,
    goals: &'b mut Goals,
    o: usize,
    units: &'b Vec<usize>,
    steps: Vec<Node>,
    globals: &'b mut Vec<Definition>,
}

impl<'a> Writer<'a, '_> {
    fn global(&mut self, what: &str, t: usize, value: &str) -> String {
        let name = of(what, (self.o, t));
        let ty = if matches!(value, "true" | "false") { "boolean" } else { "short" };
        self.globals.push(global_text(ty, &name, value, value));
        name
    }

    fn objective(&mut self) {
        let objective = &self.said.objectives.all[self.o];
        let everyone = self.goals.list(self.units.clone());
        let new = news(self.o);
        self.steps.extend([
            set("h3_fresh", is("=", new.clone(), 1)),
            set(new, number(2)),
            set("h3_objective", number(self.o)),
            set("h3_free", number(0)),
            set("h3_pass", number(pass::LOOSEN)),
            Node::call(&list_name(everyone), []),
            set("h3_left", Node::atom("h3_free")),
        ]);
        // What another script reads is there, task open or not.
        for t in 0..objective.tasks.len() {
            if self.goals.counts(objective, self.o, t) {
                self.global("count", t, "0");
            }
            if self.goals.marks(objective, self.o, t) {
                self.global("status", t, "0");
            }
            if self.goals.ruled.contains(&(self.o, t)) {
                self.global("rule", t, "0");
            }
        }
        for &t in &objective.roots {
            self.task(objective, t, None, &[]);
        }
    }

    fn open(&self, task: &Task, t: usize) -> Open {
        let answer = task.condition.map(self.said.answer);
        let open = match answer {
            _ if task.disabled => Open::Never,
            // What only a stub answers holds nobody back.
            None => Open::Always,
            Some(v) if v.unknown => Open::Always,
            Some(Value { known: Some(n), .. }) => if n == 0.0 { Open::Never } else { Open::Always },
            Some(v) => Open::When(v.node),
        };
        if !self.goals.ruled.contains(&(self.o, t)) {
            return open;
        }
        let rule = || of("rule", (self.o, t));
        match open {
            Open::Always => Open::When(is("<", rule(), 2)),
            Open::Never => Open::When(is("=", rule(), 1)),
            Open::When(test) => {
                let own = all(vec![is("=", rule(), 0), test]);
                Open::When(Node::call("or", [is("=", rule(), 1), own]))
            }
        }
    }

    /// `parent` is the global of the nearest gate that can be shut, `rooms`
    /// those of the gates that have room for only so many.
    fn task(&mut self, objective: &Objective, t: usize, parent: Option<&str>, rooms: &[String]) {
        let task = &objective.tasks[t];
        let own = match self.open(task, t) {
            Open::Never => return,
            Open::Always => None,
            Open::When(test) => Some(test),
        };
        let latch = (task.latch != Latch::None).then(|| self.global("latch", t, "0"));
        let own = match (&latch, task.latch) {
            (Some(latch), Latch::On) => own.map(|test| Node::call("or", [is("=", latch, 1), test])),
            (Some(latch), _) => Some(all(own.into_iter().chain([is("<", latch, 2)]).collect())),
            (None, _) => own,
        };
        if task.limited() {
            self.give_up(objective, t);
        }
        let status = of("status", (self.o, t));
        let mut tests: Vec<_> = parent.map(Node::atom).into_iter().collect();
        if task.limited() {
            tests.push(is("<", &status, 4));
        }
        tests.extend(own);
        if !task.children.is_empty() {
            return self.gate(objective, t, tests, latch, parent, rooms);
        }
        self.leaf(objective, t, tests, latch, rooms);
    }

    fn gate(
        &mut self,
        objective: &Objective,
        t: usize,
        tests: Vec<Node>,
        latch: Option<String>,
        parent: Option<&str>,
        rooms: &[String],
    ) {
        let task = &objective.tasks[t];
        // One that only its parent can shut has nothing of its own to say.
        let shut = usize::from(parent.is_some()) < tests.len();
        let gate = shut.then(|| self.global("gate", t, "false"));
        if let Some(gate) = &gate {
            self.steps.push(set(gate, all(tests)));
        }
        let open = gate.as_deref().or(parent);
        self.latch(task, latch, open.unwrap_or("true"));
        let mut rooms = rooms.to_vec();
        if task.most > 0 {
            let room = self.global("room", t, "0");
            self.steps.push(set(&room, number(task.most)));
            rooms.push(room);
        }
        for &child in &task.children {
            self.task(objective, child, open, &rooms);
        }
        if !self.goals.counts(objective, self.o, t) {
            return;
        }
        let mut held: Vec<_> = objective.leaves(t).into_iter().map(|l| Node::atom(of("count", (self.o, l)))).collect();
        let held = if held.len() == 1 { held.remove(0) } else { Node::call("+", held) };
        self.steps.push(set(of("count", (self.o, t)), held));
        if self.goals.marks(objective, self.o, t) {
            self.steps.push(set("h3_n", Node::atom(of("count", (self.o, t)))));
            self.steps.push(set("h3_open", Node::atom(open.unwrap_or("true"))));
            self.mark(t);
        }
    }

    fn leaf(&mut self, objective: &Objective, t: usize, tests: Vec<Node>, latch: Option<String>, rooms: &[String]) {
        let task = &objective.tasks[t];
        let Some((list, order)) = self.takers(task).zip(task.order) else { return };
        self.goals.filled.insert(list);
        self.steps.push(set("h3_open", all(tests)));
        let count = self.goals.counts(objective, self.o, t).then(|| of("count", (self.o, t)));
        if let Some(count) = count.as_ref().filter(|_| task.least > 1) {
            let enough = Node::call("or", [is(">", count, 0), is(">=", "h3_alive", task.least)]);
            self.steps.push(Node::when(Node::atom("h3_open"), Node::begin([
                set("h3_alive", number(0)),
                set("h3_pass", number(pass::FREE)),
                Node::call(&list_name(list), []),
                set("h3_open", enough),
            ])));
        }
        let most = number(if task.most > 0 { task.most } else { ANY });
        let most = match rooms {
            [] => most,
            rooms => Node::call("min", std::iter::once(most).chain(rooms.iter().map(Node::atom))),
        };
        self.steps.extend([
            set("h3_task", number(t)),
            set("h3_order", Node::name(&format!("#{order}"))),
            set("h3_most", most),
        ]);
        let command = task.command.and_then(self.said.command);
        if let Some(command) = &command {
            self.steps.push(set("h3_command", Node::name(command)));
            self.steps.push(set("h3_commands", Node::atom("true")));
        }
        self.steps.push(Node::call(&format!("h3_fill_{list}"), []));
        if command.is_some() {
            self.steps.push(set("h3_commands", Node::atom("false")));
        }
        for room in rooms {
            self.steps.push(set(room, Node::call("-", [Node::atom(room), Node::atom("h3_n")])));
        }
        if let Some(count) = count {
            self.steps.push(set(count, Node::atom("h3_n")));
        }
        self.latch(task, latch, "h3_open");
        if self.goals.marks(objective, self.o, t) {
            self.mark(t);
        }
        // Last, since it can use the registers itself.
        if let Some(entry) = task.entry.and_then(self.said.run) {
            self.steps.push(Node::when(Node::atom("h3_moved"), self.then_back(entry)));
        }
    }

    /// The list of squads a task can take, none when no squad fits it.
    fn takers(&mut self, task: &Task) -> Option<usize> {
        let cast = self.said.cast;
        let fit: Vec<_> = self.units.iter().copied().filter(|&u| task.takes(&cast.units[u], cast)).collect();
        (!fit.is_empty()).then(|| self.goals.list(fit))
    }

    /// A script of the mission's can join squads to an objective.
    fn then_back(&self, script: Node) -> Node {
        Node::begin([script, set("h3_objective", number(self.o))])
    }

    fn latch(&mut self, task: &Task, latch: Option<String>, open: &str) {
        let Some(latch) = latch else { return };
        let on = set(&latch, number(1));
        self.steps.push(match task.latch {
            Latch::Off => {
                let shut = Node::when(is("=", &latch, 1), set(&latch, number(2)));
                Node::call("if", [Node::atom(open), on, shut])
            }
            _ => Node::when(Node::atom(open), on),
        });
    }

    fn mark(&mut self, t: usize) {
        let status = of("status", (self.o, t));
        self.steps.extend([
            set("h3_status", Node::atom(&status)),
            Node::call("h3_task_mark", []),
            set(&status, Node::atom("h3_status")),
        ]);
    }

    /// Marks a task given up once it has used up what it may.
    fn give_up(&mut self, objective: &Objective, t: usize) {
        let task = &objective.tasks[t];
        self.steps.push(set("h3_spawned", number(0)));
        self.steps.push(set("h3_alive", number(0)));
        for leaf in objective.leaves(t) {
            let Some(list) = self.takers(&objective.tasks[leaf]) else { continue };
            self.steps.extend([
                set("h3_pass", number(pass::TALLY)),
                set("h3_task", number(leaf)),
                set("h3_was", number(-2 - leaf as i32)),
                Node::call(&list_name(list), []),
            ]);
        }
        let mut spent = Vec::new();
        if task.deaths > 0 {
            let dead = Node::call("-", [Node::atom("h3_spawned"), Node::atom("h3_alive")]);
            spent.push(Node::call(">=", [dead, number(task.deaths)]));
        }
        if task.strength > 0.0 {
            let least = Node::call("*", [Node::atom("h3_spawned"), Node::atom(format!("{:?}", task.strength))]);
            spent.push(Node::call(">", [least, Node::atom("h3_alive")]));
        }
        let spent = if spent.len() == 1 { spent.remove(0) } else { Node::call("or", spent) };
        let status = of("status", (self.o, t));
        let run = task.exhaustion.and_then(self.said.run).map_or(Node::Nothing, |script| self.then_back(script));
        let give_up = Node::begin([set(&status, number(4)), run]);
        self.steps.push(Node::when(all(vec![is("<", &status, 4), spent]), give_up));
    }
}
