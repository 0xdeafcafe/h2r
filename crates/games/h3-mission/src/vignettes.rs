//! Vignettes: the scenes a script plays with actors it takes off the
//! mission's squads (`vs_*`), as Halo 2's command scripts.
//!
//! Halo 3 casts an actor into a role and steers him from the scene's own
//! script. Halo 2 steers an actor only from a command script that runs on
//! him (`cs_*`). So each thing a scene tells an actor is a small command
//! script of its own, and the scene runs it on him:
//!
//! | On an actor | What it does |
//! |---|---|
//! | `h3_vs_do_N`, an order | his settings, then one command, and it is over |
//! | `h3_vs_do_N`, a pose | his settings, a looping animation if he has one, and it lasts |
//! | `h3_vignette_S`, the tether | never reached while he is in scene `S`; it lets him go |
//!
//! They queue on him in that order. The tether is how a scene knows an actor
//! is still its own: one who died, was cut short, or was given something
//! else to do by another script has it no longer, and the scene goes on
//! without him. An order that is still queued is not done yet, which is what
//! a command that blocks waits for.
//!
//! A command script starts with nothing set, so what a scene has set for an
//! actor so far (whom he looks at, whether he may move) is said again in
//! each. It is followed through the script as it is written, not as it runs.
//!
//! A cast is done by shared scripts on globals, as [`crate::tasks`] does.
//! Each actor held takes one of [`SEATS`] seats with the scene that has him,
//! so that all of a scene's are let go when it ends or is put to sleep.

use std::collections::{BTreeMap, BTreeSet};

use h3_map::campaign::scripts::{Expr, Kind, Program};
use hs::casts::types;

use crate::calls;
use crate::cast::Cast;
use crate::halo2::Halo2;
use crate::script::{Definition, Frame, Translator, Value, global_text, script_text};
use crate::text::Node;

/// The most actors all scenes hold at once.
const SEATS: usize = 12;
/// The most roles one cast has.
const ROLES: usize = 8;
/// How many of a group's actors are looked at for a role.
const CANDIDATES: usize = 16;
/// Ticks a scene waits for a cast it can not fill, and for a command to end:
/// it goes on after that whatever became of the actor.
const PATIENCE: u16 = 90;
const LONGEST: u16 = 1800;

/// The builtins a scene needs of Halo 2, with their arguments. Without one
/// of them every call is a stub.
pub const NEEDS: [(&str, usize); 10] = [
    ("cs_run_command_script", 2),
    ("cs_queue_command_script", 2),
    ("cs_command_script_queued", 2),
    ("ai_actors", 1),
    ("ai_get_object", 1),
    ("object_get_ai", 1),
    ("objects_distance_to_object", 2),
    ("players", 0),
    ("list_count", 1),
    ("list_get", 2),
];
/// How many ticks a sound that is heard has left.
const LEFT: &str = "sound_impulse_language_time";
/// The actor a command script runs on.
const SELF: &str = "ai_current_actor";

/// Marks for what a scene tells an actor, until [`Vignettes::settle`] writes
/// it: `(@pose who mode pose)` and `(@order who mode order pose replaced)`.
const POSE: &str = "@pose";
const ORDER: &str = "@order";
/// The mode of an actor the scene cast itself. Another's is the rank to take
/// him with.
const MINE: &str = "mine";

const PREFIX: &str = "h3_vs_";
const DO: &str = "h3_vs_do_";
const CAST: &str = "h3_vs_cast_";
const ROLE: &str = "h3_vs_role_";
const TETHER: &str = "h3_vignette_";
/// The pose of an actor with nothing set.
const STAND: &str = "h3_vs_stand";
/// Takes an actor out of a scene.
const GO: &str = "h3_vs_go";

/// A setting's family: a later one of the same family replaces it. They are
/// said in this order, since targeting sets looking too.
const FAILSAFE: u8 = 3;
const MOVING: &str = "vs_enable_moving";

/// The settings: Halo 3's name, the family, and whether its first argument
/// turns it on or off. Halo 2's is the `cs_` of the same name.
const SETTINGS: &[(&str, u8, bool)] = &[
    ("vs_abort_on_damage", 0, true),
    ("vs_abort_on_alert", 1, true),
    ("vs_abort_on_combat_status", 2, false),
    ("vs_enable_pathfinding_failsafe", FAILSAFE, true),
    ("vs_enable_targeting", 4, true),
    ("vs_enable_looking", 5, true),
    (MOVING, 6, true),
    ("vs_enable_dialogue", 7, true),
    ("vs_force_combat_status", 8, false),
    ("vs_movement_mode", 9, false),
    ("vs_vehicle_speed", 10, false),
    ("vs_crouch", 11, true),
    ("vs_look", 12, true),
    ("vs_look_object", 12, true),
    ("vs_look_player", 12, true),
    ("vs_aim", 13, true),
    ("vs_aim_object", 13, true),
    ("vs_aim_player", 13, true),
    ("vs_face", 14, true),
    ("vs_face_object", 14, true),
    ("vs_face_player", 14, true),
    ("vs_shoot", 15, true),
    ("vs_shoot_point", 15, true),
];

/// The commands that take an actor somewhere. One that does not block goes
/// on under the settings that follow it.
const GOING: &[&str] = &[
    "vs_go_to", "vs_go_to_and_face", "vs_go_to_and_posture", "vs_go_to_nearest", "vs_go_by", "vs_fly_to",
    "vs_fly_to_and_face", "vs_fly_by", "vs_swarm_to", "vs_approach", "vs_approach_player", "vs_move_in_direction",
];
/// The commands he does once.
const ONCE: &[&str] = &[
    "vs_go_to_vehicle", "vs_grenade", "vs_jump", "vs_jump_to_point", "vs_deploy_turret", "vs_custom_animation",
    "vs_custom_animation_death",
];

/// The `cs_` of the same name.
fn ordinary(name: &str) -> String {
    format!("cs_{}", name.trim_start_matches("vs_"))
}

fn number(n: impl std::fmt::Display) -> Node {
    Node::atom(n.to_string())
}

fn set(name: impl Into<String>, value: Node) -> Node {
    Node::call("set", [Node::atom(name), value])
}

fn not(test: Node) -> Node {
    Node::call("not", [test])
}

fn both(a: Node, b: Node) -> Node {
    Node::call("and", [a, b])
}

fn same(a: Node, b: Node) -> Node {
    Node::call("=", [a, b])
}

fn none() -> Node {
    Node::name("none")
}

/// Whether a command script is still on an actor: it runs, or is to run.
fn queued(who: Node, script: Node) -> Node {
    Node::call("cs_command_script_queued", [who, script])
}

fn role(n: usize) -> String {
    format!("{ROLE}{n}")
}

fn tether(script: usize) -> Node {
    Node::name(&format!("{TETHER}{script}"))
}

fn statement(node: Node) -> Value {
    Value::of(node, types::VOID)
}

/// What an actor does until he is told otherwise.
#[derive(Clone, Debug, Default, PartialEq)]
enum Doing {
    #[default]
    Nothing,
    /// On his way, by the command that sent him.
    Going(Node),
    /// Something that is not to be begun again.
    Once,
    Looping(Node),
}

/// One actor as the script has him at this point.
#[derive(Clone, Debug, Default, PartialEq)]
struct Actor {
    /// The squad or group this scene cast him from.
    from: Option<String>,
    settings: BTreeMap<u8, Node>,
    doing: Doing,
    /// The last order he was given.
    last: Option<String>,
    /// The sound of the last line he was given to say.
    said: Option<String>,
}

/// The scene the script being translated plays.
#[derive(Clone, Debug, Default)]
struct Scene {
    script: usize,
    /// The settings of every actor in it.
    everyone: BTreeMap<u8, Node>,
    /// The actors, by how the script says them.
    actors: BTreeMap<String, Actor>,
    /// It takes an actor somewhere, and has to let go of him.
    holds: bool,
}

/// Whom a call is for.
struct Target {
    who: String,
    /// This scene cast him.
    mine: bool,
}

impl Target {
    fn node(&self) -> Node {
        Node::atom(&*self.who)
    }

    fn mode(&self) -> Node {
        Node::atom(if self.mine { MINE } else { "0" })
    }
}

pub struct Vignettes {
    /// Halo 2 has what they need.
    pub on: bool,
    /// The scripts that steer actors.
    stages: BTreeSet<usize>,
    scene: Scene,
    /// The orders and poses, and the casts, each written once.
    orders: Vec<Node>,
    casts: Vec<Node>,
    /// The generated scripts that something runs.
    used: BTreeSet<String>,
}

impl Vignettes {
    pub fn new(program: &Program, halo2: &Halo2) -> Self {
        let steers = |e: &Expr| e.kind == Kind::Builtin && e.name.as_deref().is_some_and(|n| n.starts_with("vs_"));
        let scripts = program.scripts.iter().enumerate();
        Self {
            on: NEEDS.iter().all(|&(name, n)| halo2.taking(name, n).is_some()) && halo2.externals.contains_key(SELF),
            stages: scripts.filter(|(_, s)| s.root.walk().any(steers)).map(|(i, _)| i).collect(),
            scene: Scene::default(),
            orders: Vec::new(),
            casts: Vec::new(),
            used: BTreeSet::new(),
        }
    }

    /// The script whose scene is open.
    pub fn script(&self) -> usize {
        self.scene.script
    }

    /// Notes the sound of a line an actor is given to say.
    pub fn speaks(&mut self, who: &Node, sound: &str) {
        self.scene.actors.entry(who.to_string()).or_default().said = Some(sound.to_owned());
    }

    /// Forgets what was written, before the scripts are gone over again.
    pub fn again(&mut self) {
        self.orders.clear();
        self.casts.clear();
        self.used.clear();
    }

    /// The scene of script `script` begins.
    pub fn open(&mut self, script: usize) {
        self.scene = Scene { script, ..Scene::default() };
    }

    /// A script's body as it is written, and the end of its scene.
    pub fn close(&mut self, body: Node, returns: bool) -> Node {
        let mut body = self.settle(body);
        // One that answers has its answer last.
        if self.scene.holds && !returns && !body.is_nothing() {
            body = Node::begin([body, leave(self.scene.script)]);
        }
        self.note(&body);
        body
    }

    /// What lets go of the actors of a scene whose script is put to sleep.
    pub fn cut_short(&self, script: usize) -> Node {
        if self.on && self.stages.contains(&script) { leave(script) } else { Node::Nothing }
    }

    /// `(set variable (vs_role n))`, or something else: who the variable is
    /// from here on.
    pub fn assigned(&mut self, variable: &str, value: &Node) {
        self.scene.actors.remove(variable);
        let Node::Atom(name) = value else { return };
        let Some(from) = self.scene.actors.get(name).map(|a| a.from.clone()) else { return };
        // A role is only the way to the variable.
        if name.starts_with(ROLE) {
            self.scene.actors.remove(name);
        }
        self.scene.actors.insert(variable.to_owned(), Actor { from, ..Actor::default() });
    }

    /// The name of the command script with this body.
    fn order(&mut self, body: Node) -> String {
        if body == stand() {
            return STAND.to_owned();
        }
        format!("{DO}{}", place_of(&mut self.orders, body))
    }

    fn actor(&mut self, target: &Target) -> &mut Actor {
        self.scene.actors.entry(target.who.clone()).or_default()
    }

    /// Everything set for an actor so far.
    fn settings(&mut self, target: &Target) -> Vec<Node> {
        let mut all = self.scene.everyone.clone();
        all.extend(self.actor(target).settings.clone());
        all.into_values().collect()
    }

    fn pose(&mut self, target: &Target) -> Node {
        let mut steps = self.settings(target);
        if let Doing::Looping(animation) = &self.actor(target).doing {
            steps.push(animation.clone());
        }
        steps.push(stand());
        Node::name(&self.order(Node::begin(steps)))
    }

    /// Tells an actor to do `command` and then to stay as he is set.
    fn tell(&mut self, target: &Target, command: Node, replaced: bool) -> Node {
        let steps = self.settings(target).into_iter().chain([command]).collect::<Vec<_>>();
        let order = self.order(Node::begin(steps));
        let pose = self.pose(target);
        self.actor(target).last = Some(order.clone());
        self.scene.holds = true;
        let replaced = Node::atom(if replaced { "true" } else { "false" });
        Node::call(ORDER, [target.node(), target.mode(), Node::name(&order), pose, replaced])
    }

    /// Gives an actor his settings anew, whatever he is on the way to.
    fn set_again(&mut self, target: &Target) -> Node {
        match self.actor(target).doing.clone() {
            // They would cut it short. The next command brings them.
            Doing::Once => Node::Nothing,
            Doing::Going(command) => self.tell(target, command, true),
            Doing::Nothing | Doing::Looping(_) => {
                let pose = self.pose(target);
                self.scene.holds = true;
                Node::call(POSE, [target.node(), target.mode(), pose])
            }
        }
    }

    /// The wait for the end of the last order each was given.
    fn done(&mut self, targets: &[Target]) -> Node {
        let waits = targets.iter().filter_map(|target| {
            let order = self.actor(target).last.clone()?;
            let over = not(queued(target.node(), Node::name(&order)));
            Some(Node::call("sleep_until", [over, number(1), number(LONGEST)]))
        });
        Node::begin(waits.collect::<Vec<_>>())
    }

    /// Writes the marks out. Of several things an actor is told in one tick
    /// only the last is run, and it says all that is set.
    fn settle(&self, node: Node) -> Node {
        let Node::Call(name, args) = node else { return node };
        if name == POSE || name == ORDER {
            return self.send(&args, name == ORDER);
        }
        let kept: Vec<_> = if name == "begin" {
            (0..args.len()).filter(|&i| !superseded(&args[i..])).map(|i| args[i].clone()).collect()
        } else {
            args
        };
        let kept: Vec<_> = kept.into_iter().map(|a| self.settle(a)).collect();
        if name == "begin" { Node::begin(kept) } else { Node::Call(name, kept) }
    }

    fn send(&self, args: &[Node], order: bool) -> Node {
        let (who, mode) = (&args[0], &args[1]);
        let end = if order { 4 } else { 3 };
        let scripts = &args[2..end];
        let mine = *mode == Node::atom(MINE);
        let own = tether(self.scene.script);
        let last = if mine { own.clone() } else { Node::atom("h3_vs_scene") };
        let run = Node::call("cs_run_command_script", [who.clone(), scripts[0].clone()]);
        let then = scripts[1..].iter().chain([&last]);
        let then = then.map(|s| Node::call("cs_queue_command_script", [who.clone(), s.clone()]));
        let told = Node::begin(std::iter::once(run).chain(then).collect::<Vec<_>>());
        if mine {
            return Node::when(queued(who.clone(), own), told);
        }
        // He may be in another scene: he stays in it. Else he is in this one.
        let steps = [set("h3_vs_scene", own), set("h3_vs_rank", mode.clone()), Node::call("h3_vs_find", []), told];
        let told = Node::begin(steps);
        // A variable can hold the number of an actor who is gone.
        let named = matches!(who, Node::Atom(text) if text.starts_with('"'));
        let told = if named { told } else { Node::when(Node::call("h3_vs_alive", []), told) };
        Node::begin([set("h3_vs_one", who.clone()), told])
    }

    /// Notes the generated scripts that a body runs.
    fn note(&mut self, node: &Node) {
        let name = match node {
            Node::Nothing => return,
            Node::Atom(text) => text.trim_matches('"'),
            Node::Call(name, args) => {
                args.iter().for_each(|a| self.note(a));
                name.as_str()
            }
        };
        if !(name.starts_with(PREFIX) || name.starts_with(TETHER)) || !self.used.insert(name.to_owned()) {
            return;
        }
        let cast = name.strip_prefix(CAST).and_then(|i| self.casts.get(i.parse::<usize>().ok()?)).cloned();
        if let Some(cast) = cast {
            self.note(&cast);
        }
    }

    /// The globals and scripts the scenes need, none when there are none.
    pub fn definitions(&self, halo2: &Halo2) -> (Vec<Definition>, Vec<Definition>) {
        if self.used.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let global = |ty: &str, name: &str, value: &str| global_text(ty, name, value, value);
        let mut globals: Vec<_> = REGISTERS.iter().map(|&(ty, name, value)| global(ty, name, value)).collect();
        globals.extend((1..=ROLES).map(|n| global("ai", &role(n), "\"none\"")));
        for k in 0..SEATS {
            globals.push(global("ai", &seat("who", k), "\"none\""));
            globals.push(global("ai_command_script", &seat("on", k), "\"none\""));
            globals.push(global("short", &seat("rank", k), "0"));
        }

        // The animation is the actor's, and would go on without the scene.
        let let_go = match halo2.taking("cs_stop_custom_animation", 0) {
            Some(_) => Node::call("cs_stop_custom_animation", []),
            None => Node::call("sleep", [number(1)]),
        };
        let command = |name: &str, body: &Node| script_text("command_script", None, name, body, &Node::Nothing);
        let mut scripts = vec![command(STAND, &stand()), command(GO, &let_go)];
        scripts.extend(self.used.iter().filter(|n| n.starts_with(TETHER)).map(|name| command(name, &let_go)));
        for (i, body) in self.orders.iter().enumerate() {
            let name = format!("{DO}{i}");
            if self.used.contains(&name) {
                scripts.push(command(&name, body));
            }
        }
        scripts.extend(shared());
        for n in 1..=ROLES {
            let name = format!("{PREFIX}roles_{n}");
            if self.used.contains(&name) {
                scripts.push(answers(&name, &roles(n)));
            }
        }
        for (i, body) in self.casts.iter().enumerate() {
            let name = format!("{CAST}{i}");
            if self.used.contains(&name) {
                scripts.push(answers(&name, body));
            }
        }
        (globals, scripts)
    }
}

/// Where a body is among those written, at the end if it is new.
fn place_of(all: &mut Vec<Node>, body: Node) -> usize {
    all.iter().position(|b| *b == body).unwrap_or_else(|| {
        all.push(body);
        all.len() - 1
    })
}

fn stand() -> Node {
    Node::call("sleep_forever", [])
}

/// Lets go of everyone a scene still has.
fn leave(script: usize) -> Node {
    Node::begin([set("h3_vs_scene", tether(script)), Node::call("h3_vs_leave", [])])
}

/// Whether the first of some statements tells an actor what a later one
/// tells him again before any time passes.
fn superseded(statements: &[Node]) -> bool {
    let told = |node: &Node| match node {
        Node::Call(name, args) if name == POSE || name == ORDER => Some((args[0].clone(), args[1].clone())),
        _ => None,
    };
    let Some((first, after)) = statements.split_first() else { return false };
    let Some((who, mode)) = told(first) else { return false };
    if matches!(first, Node::Call(name, args) if name == ORDER && args[4] != Node::atom("true")) {
        return false;
    }
    for next in after {
        match told(next) {
            Some(other) if other.0 == who => return other.1 == mode,
            Some(_) => {}
            None if at_once(next, &who) => {}
            None => return false,
        }
    }
    false
}

/// Whether a statement takes no time and has nothing to do with what `who`
/// is told.
fn at_once(node: &Node, who: &Node) -> bool {
    let Node::Call(name, args) = node else { return false };
    let plain = ["ai_", "object_", "unit_"].iter().any(|p| name.starts_with(p)) || (name == "set" && args[0] != *who);
    plain && args.iter().all(Node::only_reads)
}

/// The registers: type, name, first value.
const REGISTERS: &[(&str, &str, &str)] = &[
    ("object_list", "h3_vs_from", "\"none\""),
    ("object", "h3_vs_body", "\"none\""),
    ("ai", "h3_vs_one", "\"none\""),
    ("ai", "h3_vs_best", "\"none\""),
    ("ai_command_script", "h3_vs_scene", "\"none\""),
    ("boolean", "h3_vs_again", "false"),
    ("boolean", "h3_vs_left", "false"),
    ("real", "h3_vs_near", "0.0"),
    ("real", "h3_vs_far", "0.0"),
    ("short", "h3_vs_i", "0"),
    ("short", "h3_vs_rank", "0"),
];

fn seat(what: &str, k: usize) -> String {
    format!("{PREFIX}{what}_{k}")
}

fn answers(name: &str, body: &Node) -> Definition {
    script_text("static", Some("boolean"), name, body, &Node::atom("false"))
}

/// The scripts every scene shares, each after those it calls.
fn shared() -> Vec<Definition> {
    let the = |name: &str| Node::atom(format!("{PREFIX}{name}"));
    let run = |name: &str| Node::call(&format!("{PREFIX}{name}"), []);
    let who = |k| Node::atom(seat("who", k));
    let on = |k| Node::atom(seat("on", k));
    // A seat is taken for as long as its actor is in its scene.
    let taken = move |k| queued(who(k), on(k));
    let script = |name: &str, body: Vec<Node>| {
        script_text("static", Some("void"), &format!("{PREFIX}{name}"), &Node::begin(body), &Node::Nothing)
    };
    let own = |object: Node| Node::call("ai_get_object", [Node::call("object_get_ai", [object])]);

    let alive = Node::begin([
        set("h3_vs_body", Node::call("ai_get_object", [the("one")])),
        both(not(same(the("body"), none())), same(own(the("body")), the("body"))),
    ]);
    // Not in this cast already, and in no scene, or one of a lower rank. The
    // only actor of his squad can be cast again by the scene that has him.
    let other = (1..=ROLES).map(|n| not(same(the("one"), Node::atom(role(n)))));
    let free = (0..SEATS).map(|k| {
        let lower = Node::call("<", [Node::atom(seat("rank", k)), the("rank")]);
        let again = both(the("again"), same(on(k), the("scene")));
        Node::call("or", [not(same(the("one"), who(k))), not(taken(k)), lower, again])
    });
    let free = Node::call("and", other.chain(free));
    let nearer = Node::call("<", [the("near"), the("far")]);
    let fits = Node::call("and", [nearer, same(Node::call("ai_get_object", [the("one")]), the("body")), run("free")]);
    let look = Node::begin([
        set("h3_vs_body", Node::call("list_get", [the("from"), the("i")])),
        set("h3_vs_i", Node::call("+", [the("i"), number(1)])),
        set("h3_vs_one", Node::call("object_get_ai", [the("body")])),
        set("h3_vs_near", Node::call("objects_distance_to_object", [Node::call("players", []), the("body")])),
        Node::when(fits, Node::begin([set("h3_vs_far", the("near")), set("h3_vs_best", the("one"))])),
    ]);
    let more = Node::call("<", [the("i"), Node::call("list_count", [the("from")])]);
    let first = [set("h3_vs_best", none()), set("h3_vs_far", Node::atom("100000.0")), set("h3_vs_i", number(0))];
    let sit = (0..SEATS).map(|k| {
        let take = Node::begin([
            set(seat("who", k), the("one")),
            set(seat("on", k), the("scene")),
            set(seat("rank", k), the("rank")),
            set("h3_vs_left", Node::atom("false")),
        ]);
        Node::when(both(the("left"), not(taken(k))), take)
    });
    let hold = Node::begin([
        Node::call("cs_run_command_script", [the("one"), Node::name(STAND)]),
        Node::call("cs_queue_command_script", [the("one"), the("scene")]),
    ]);
    let join = Node::begin([set("h3_vs_left", Node::atom("true")), run("sit"), Node::when(not(the("left")), hold)]);
    let every = (1..=ROLES).flat_map(|n| [set("h3_vs_one", Node::atom(role(n))), run("join")]);
    let his = |k| both(same(who(k), the("one")), taken(k));
    let find = (0..SEATS).map(|k| {
        Node::when(his(k), Node::begin([set("h3_vs_scene", on(k)), set("h3_vs_left", Node::atom("false"))]))
    });
    let dismiss = |k| Node::call("cs_run_command_script", [who(k), Node::name(GO)]);

    vec![
        answers("h3_vs_alive", &alive),
        answers("h3_vs_free", &free),
        script("look", vec![Node::when(more, look)]),
        script("pick", first.into_iter().chain((0..CANDIDATES).map(|_| run("look"))).collect()),
        script("clear", (1..=ROLES).map(|n| set(role(n), none())).collect()),
        script("sit", sit.collect()),
        script("join", vec![Node::when(not(same(the("one"), none())), join)]),
        script("take", every.collect()),
        script(
            "find",
            std::iter::once(set("h3_vs_left", Node::atom("true"))).chain(find).chain([run("sit")]).collect(),
        ),
        script("let", (0..SEATS).map(|k| Node::when(his(k), dismiss(k))).collect()),
        script(
            "leave",
            (0..SEATS).map(|k| Node::when(both(same(on(k), the("scene")), taken(k)), dismiss(k))).collect(),
        ),
    ]
}

/// Picks an actor for each of the first `n` roles, and answers whether all
/// were found: a role that is not leaves the ones after it empty.
fn roles(n: usize) -> Node {
    let picks = (1..=n).flat_map(|n| [Node::call("h3_vs_pick", []), set(role(n), Node::atom("h3_vs_best"))]);
    let found = not(same(Node::atom(role(n)), none()));
    Node::begin(std::iter::once(Node::call("h3_vs_clear", [])).chain(picks).chain([found]).collect::<Vec<_>>())
}

/// Whether a name the script gives reaches an actor cast from `from`.
fn reaches(cast: &Cast, name: &str, from: &str) -> bool {
    if name.eq_ignore_ascii_case(from) {
        return true;
    }
    if name.contains('/') {
        return false;
    }
    let units = cast.units_of(name);
    cast.units_of(from).iter().any(|u| units.contains(u))
}

/// Whom a call is for: an actor, or all of a squad's that the scene cast.
fn targets<'a>(t: &mut Translator<'a>, who: &'a Expr, frame: Option<&Frame<'a, '_>>) -> Option<Vec<Target>> {
    let value = t.value(who, types::AI, frame);
    if value.missing || value.unknown || value.node.is_nothing() || value.node == none() {
        return None;
    }
    let key = value.node.to_string();
    let actors = &t.vignettes.scene.actors;
    if actors.get(&key).is_some_and(|a| a.from.is_some()) {
        return Some(vec![Target { who: key, mine: true }]);
    }
    if let Some(name) = t.token(who, frame) {
        let cast = |a: &Actor| a.from.as_deref().is_some_and(|from| reaches(&t.names.cast, name, from));
        let reached = actors.iter().filter(|(_, a)| cast(a));
        let reached: Vec<_> = reached.map(|(who, _)| Target { who: who.clone(), mine: true }).collect();
        if !reached.is_empty() {
            return Some(reached);
        }
    }
    Some(vec![Target { who: key, mine: false }])
}

/// The actor a line is given to, as the scene has him, and the squad or group
/// he is from, when the script says.
pub fn speaker<'a>(
    t: &mut Translator<'a>,
    who: &'a Expr,
    frame: Option<&Frame<'a, '_>>,
) -> Option<(Node, Option<String>)> {
    let target = targets(t, who, frame)?.into_iter().next()?;
    let from = t.vignettes.scene.actors.get(&target.who).and_then(|a| a.from.clone());
    Some((target.node(), from.or_else(|| t.token(who, frame).map(str::to_owned))))
}

/// A vignette's call in Halo 2's words. `None` leaves it a stub.
pub fn rewrite<'a>(
    t: &mut Translator<'a>,
    name: &str,
    e: &'a Expr,
    frame: Option<&Frame<'a, '_>>,
) -> Option<Value> {
    if !t.vignettes.on || t.in_film {
        return None;
    }
    let args = e.args.as_slice();
    if let Some(&(_, family, switch)) = SETTINGS.iter().find(|s| s.0 == name) {
        return Some(setting(t, name, (family, switch), e, frame));
    }
    Some(match (name, args) {
        ("vs_cast", [who, _, rank, lines @ ..]) => cast(t, who, rank, lines.len(), e, frame),
        ("vs_role", [n]) => match t.value(n, types::SHORT, frame).known {
            Some(n) if (1.0..=ROLES as f32).contains(&n) => Value::of(Node::atom(role(n as usize)), types::AI),
            _ => t.nowhere(e),
        },
        ("vs_reserve", [who, .., rank]) => {
            let rank = t.value(rank, types::SHORT, frame).node;
            let Some(targets) = targets(t, who, frame) else { return Some(t.nowhere(e)) };
            let steps = targets.iter().filter(|target| !target.mine).map(|target| {
                let pose = t.vignettes.pose(target);
                t.vignettes.scene.holds = true;
                Node::call(POSE, [target.node(), rank.clone(), pose])
            });
            statement(Node::begin(steps.collect::<Vec<_>>()))
        }
        ("vs_release", [who]) => {
            let Some(targets) = targets(t, who, frame) else { return Some(t.nowhere(e)) };
            let own = tether(t.vignettes.scene.script);
            let steps = targets.iter().map(|target| {
                let actor = t.vignettes.actor(target);
                *actor = Actor { from: actor.from.take(), ..Actor::default() };
                if target.mine {
                    let dismiss = Node::call("cs_run_command_script", [target.node(), Node::name(GO)]);
                    return Node::when(queued(target.node(), own.clone()), dismiss);
                }
                Node::begin([set("h3_vs_one", target.node()), Node::call("h3_vs_let", [])])
            });
            statement(Node::begin(steps.collect::<Vec<_>>()))
        }
        ("vs_release_all", []) => {
            let scene = &mut t.vignettes.scene;
            scene.everyone.clear();
            for actor in scene.actors.values_mut() {
                *actor = Actor { from: actor.from.take(), ..Actor::default() };
            }
            statement(if scene.holds { leave(scene.script) } else { Node::Nothing })
        }
        ("vs_running_atom" | "vs_running_atom_movement" | "vs_running_atom_dialogue", [who]) => {
            let Some(targets) = targets(t, who, frame) else { return Some(t.nowhere(e)) };
            running(t, &targets, name)
        }
        ("vs_custom_animation_loop", [who, said @ ..]) => {
            let animation = looping(t, said, frame);
            let Some((animation, targets)) = animation.zip(targets(t, who, frame)) else { return Some(t.nowhere(e)) };
            settle_all(t, &targets, &Doing::Looping(animation))
        }
        ("vs_approach_stop", [who]) => {
            let Some(targets) = targets(t, who, frame) else { return Some(t.nowhere(e)) };
            settle_all(t, &targets, &Doing::Nothing)
        }
        // These take no time, and what follows in the same tick would
        // replace them: the scene waits until they were done.
        ("vs_teleport" | "vs_stop_custom_animation", [who, said @ ..]) => {
            let command = t.cs_command(&ordinary(name), said, frame);
            tell(t, who, command, &Doing::Nothing, true, e, frame)
        }
        (_, [who, blocks, said @ ..]) if GOING.contains(&name) || ONCE.contains(&name) => {
            let command = match name {
                "vs_custom_animation" => calls::custom_animation(t, said, frame),
                "vs_custom_animation_death" => calls::custom_animation(t, said, frame).map(|played| {
                    let dies = t.halo2.taking("ai_kill_silent", 1);
                    let dies = dies.map_or(Node::Nothing, |_| Node::call("ai_kill_silent", [Node::atom(SELF)]));
                    Node::begin([played, dies])
                }),
                _ => t.cs_command(&ordinary(name), said, frame),
            };
            let blocks = t.value(blocks, types::BOOLEAN, frame).known != Some(0.0);
            let doing = match &command {
                Some(command) if !blocks && GOING.contains(&name) => Doing::Going(command.clone()),
                _ if blocks => Doing::Nothing,
                _ => Doing::Once,
            };
            tell(t, who, command, &doing, blocks, e, frame)
        }
        _ => return None,
    })
}

/// Tells each actor a command, and waits for its end if it blocks.
fn tell<'a>(
    t: &mut Translator<'a>,
    who: &'a Expr,
    command: Option<Node>,
    doing: &Doing,
    blocks: bool,
    e: &'a Expr,
    frame: Option<&Frame<'a, '_>>,
) -> Value {
    let Some((command, targets)) = command.zip(targets(t, who, frame)) else { return t.nowhere(e) };
    let vignettes = &mut t.vignettes;
    let mut steps = Vec::new();
    for target in &targets {
        vignettes.actor(target).doing = doing.clone();
        steps.push(vignettes.tell(target, command.clone(), matches!(doing, Doing::Going(_))));
    }
    if blocks {
        steps.push(vignettes.done(&targets));
    }
    statement(Node::begin(steps))
}

/// Gives each actor something to do that lasts.
fn settle_all(t: &mut Translator<'_>, targets: &[Target], doing: &Doing) -> Value {
    let steps = targets.iter().map(|target| {
        t.vignettes.actor(target).doing = doing.clone();
        t.vignettes.set_again(target)
    });
    statement(Node::begin(steps.collect::<Vec<_>>()))
}

fn setting<'a>(
    t: &mut Translator<'a>,
    name: &str,
    (family, switch): (u8, bool),
    e: &'a Expr,
    frame: Option<&Frame<'a, '_>>,
) -> Value {
    // An abort without an actor is for all of the scene's.
    let (who, said) = match e.args.as_slice() {
        [on] => (None, std::slice::from_ref(on)),
        [who, said @ ..] => (Some(who), said),
        [] => return t.nowhere(e),
    };
    let on = said.first().filter(|_| switch).and_then(|on| t.value(on, types::BOOLEAN, frame).known);
    // A command script begins with all of them off but one. It has to be said
    // to an actor for whom the scene has it on.
    let on_for_all = who.is_some() && t.vignettes.scene.everyone.contains_key(&family);
    let off = on == Some(0.0) && family != FAILSAFE && !on_for_all;
    let said = if off { None } else { t.cs_command(&ordinary(name), said, frame) };
    if said.is_none() && !off {
        return t.nowhere(e);
    }
    let put = |settings: &mut BTreeMap<u8, Node>| match &said {
        Some(said) => settings.insert(family, said.clone()),
        None => settings.remove(&family),
    };
    let Some(who) = who else {
        put(&mut t.vignettes.scene.everyone);
        return statement(Node::Nothing);
    };
    let Some(targets) = targets(t, who, frame) else { return t.nowhere(e) };
    let steps = targets.iter().map(|target| {
        let actor = t.vignettes.actor(target);
        put(&mut actor.settings);
        // One who may move goes where he likes, not back to where he was sent.
        if name == MOVING && !off && matches!(actor.doing, Doing::Going(_)) {
            actor.doing = Doing::Nothing;
        }
        t.vignettes.set_again(target)
    });
    statement(Node::begin(steps.collect::<Vec<_>>()))
}

/// Whether any of them is still at the last thing the scene told him, or at
/// the last line it gave him, as `name` asks.
fn running(t: &mut Translator<'_>, targets: &[Target], name: &str) -> Value {
    let (moves, speaks) = (name != "vs_running_atom_dialogue", name != "vs_running_atom_movement");
    let speaks = speaks && t.halo2.taking(LEFT, 1).is_some();
    let mut tests = Vec::new();
    let waiting = t.waiting;
    for target in targets {
        let actor = t.vignettes.actor(target);
        if let Some(sound) = actor.said.as_ref().filter(|_| speaks) {
            tests.push(Node::call(">", [Node::call(LEFT, [Node::name(sound)]), number(0)]));
        }
        if !moves {
            continue;
        }
        // Past a wait for it, it is over.
        if waiting && !matches!(actor.doing, Doing::Looping(_)) {
            actor.doing = Doing::Nothing;
        }
        if let Some(order) = &actor.last {
            tests.push(queued(target.node(), Node::name(order)));
        }
    }
    match tests.len() {
        0 => Value::truth(false),
        1 => Value::of(tests.remove(0), types::BOOLEAN),
        _ => Value::of(Node::call("or", tests), types::BOOLEAN),
    }
}

/// Halo 2's command scripts have no looping animation, so the actor's unit
/// is given one.
fn looping<'a>(t: &mut Translator<'a>, said: &'a [Expr], frame: Option<&Frame<'a, '_>>) -> Option<Node> {
    let [graph, animation, hold, ..] = said else { return None };
    t.halo2.taking("custom_animation_loop", 4)?;
    let unit = t.halo2.taking("ai_get_unit", 1).map(|_| Node::call("ai_get_unit", [Node::atom(SELF)]))?;
    let [graph, animation, hold] = calls::animation(t, graph, animation, hold, frame)?;
    Some(Node::call("custom_animation_loop", [unit, graph, animation, hold]))
}

/// `(vs_cast who _ rank line ...)`: a role for each line, the nearest actor
/// first.
fn cast<'a>(
    t: &mut Translator<'a>,
    who: &'a Expr,
    rank: &'a Expr,
    lines: usize,
    e: &'a Expr,
    frame: Option<&Frame<'a, '_>>,
) -> Value {
    let group = t.value(who, types::AI, frame);
    let rank = t.value(rank, types::SHORT, frame).node;
    let from = t.token(who, frame).map_or_else(|| group.node.to_string(), str::to_owned);
    let bodies: usize = t.names.cast.placed_by(&from).iter().map(|s| usize::from(s.count)).sum();
    let filled = lines.clamp(1, ROLES);
    let scene = &mut t.vignettes.scene;
    for n in 1..=ROLES {
        scene.actors.remove(&role(n));
    }
    for n in 1..=filled {
        scene.actors.insert(role(n), Actor { from: Some(from.clone()), ..Actor::default() });
    }
    if group.missing || group.unknown {
        t.counts.stub("vs_cast");
        return Value::unknown(Node::call("h3_vs_clear", []), types::VOID);
    }
    scene.holds = true;
    let alone = from.contains('/') || bodies <= 1;
    let body = Node::begin([
        set("h3_vs_from", Node::call("ai_actors", [group.node])),
        set("h3_vs_scene", tether(scene.script)),
        set("h3_vs_rank", rank),
        set("h3_vs_again", Node::atom(if alone { "true" } else { "false" })),
        Node::call(&format!("{PREFIX}roles_{filled}"), []),
    ]);
    let filled = Node::call(&format!("{CAST}{}", place_of(&mut t.vignettes.casts, body)), []);
    // The last look at them is in the tick the wait ends in.
    let wait = Node::call("sleep_until", [filled, number(1), number(PATIENCE)]);
    statement(Node::begin([wait, Node::call("h3_vs_take", [])]))
}
