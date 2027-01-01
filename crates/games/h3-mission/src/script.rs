//! A mission's scripts as Halo 2's source: each expression by its kind,
//! each call by the rules of [`crate::calls`].
//!
//! What has nothing left to do is taken out: a call Halo 2 has no
//! counterpart for is a stub that answers nothing, a statement of stubs is
//! no statement, and a script of no statements is not written, nor called.
//! What a stub answers is marked, so that a wait on it alone passes
//! instead of holding the mission for ever.

use std::collections::{BTreeMap, BTreeSet};

use h3_convert::scenario::folder_mark;
use h3_map::campaign::scripts::{Expr, Kind, Program};
use hs::castable;
use hs::casts::types;

use crate::calls;
use crate::counts::Counts;
use crate::films;
use crate::halo2::{Halo2, is_number, is_object, is_object_name, ty};
use crate::names::{Names, enum_name};
use crate::orders::Named;
use crate::screens::Screens;
use crate::tasks::{Goals, NEEDS, STATUS, Said};
use crate::text::Node;
use crate::vignettes::Vignettes;
use crate::zones::Zones;

/// Halo 2 keeps a name in 32 bytes with its closing zero.
const NAME: usize = 31;
/// How deep scripts that take arguments are written into each other.
const NESTED: usize = 8;

/// One expression, translated.
#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    pub node: Node,
    /// The type it has by itself, before what holds it casts it.
    pub ty: u16,
    /// Its number, when it is always the same.
    pub known: Option<f32>,
    /// It is what a stub answers, not what the mission would say.
    pub unknown: bool,
    /// It names something the level does not have.
    pub missing: bool,
}

impl Value {
    pub fn of(node: Node, ty: u16) -> Self {
        Self { node, ty, known: None, unknown: false, missing: false }
    }

    pub fn unknown(node: Node, ty: u16) -> Self {
        Self { unknown: true, ..Self::of(node, ty) }
    }

    pub fn truth(on: bool) -> Self {
        let node = Node::atom(if on { "true" } else { "false" });
        Self { known: Some(f32::from(u8::from(on))), ..Self::of(node, types::BOOLEAN) }
    }

    /// A number, written as `ty` has it.
    pub fn number(n: f32, ty: u16) -> Self {
        if ty == types::REAL {
            let n = if n.is_finite() { n } else { 0.0 };
            return Self { known: Some(n), ..Self::of(Node::atom(format!("{n:?}")), ty) };
        }
        let whole = n as i32;
        let ty = if i16::try_from(whole).is_ok() { types::SHORT } else { types::LONG };
        Self { known: Some(whole as f32), ..Self::of(Node::atom(whole.to_string()), ty) }
    }
}

/// The arguments a script that takes some was called with, and where the
/// call itself stands: Halo 2's scripts take none, so such a script is
/// written where it is called.
pub struct Frame<'a, 'f> {
    args: &'a [Expr],
    outer: Option<&'f Frame<'a, 'f>>,
}

/// One `(global ...)` or `(script ...)` of the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    pub name: String,
    /// The script's kind, `None` for a global.
    pub kind: Option<&'static str>,
    pub text: String,
    /// The same with nothing in it, for one the compiler refuses.
    pub without: String,
}

/// What the scripts asked to be written beside them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Asked {
    /// Scripts that do nothing here.
    empty: BTreeSet<usize>,
    /// Scripts whose start or end another asks about.
    followed: BTreeSet<usize>,
    /// Editor folders, and whether to make or to remove.
    folders: BTreeSet<(usize, bool)>,
    /// Scripts that always answer the same: the bits of the number, if it is
    /// one, and whether only a stub says so.
    settled: BTreeMap<usize, (Option<u32>, bool)>,
}

pub struct Translator<'a> {
    pub program: &'a Program,
    pub halo2: &'a Halo2,
    pub names: &'a Names,
    pub zones: Zones,
    pub counts: Counts,
    pub goals: Goals,
    pub vignettes: Vignettes,
    pub screens: Screens,
    asked: Asked,
    /// The scripts that say whether a task is open.
    conditions: BTreeSet<usize>,
    /// Inside one of them.
    pub deciding: bool,
    /// Halo 2 has what the objectives are run by.
    has_orders: bool,
    /// Each global that nothing sets, by its number.
    constants: Vec<Option<f32>>,
    /// What each global is ever set to, or else what it starts as.
    held: Vec<Vec<&'a Expr>>,
    /// Inside a script of a film that is not played.
    pub in_film: bool,
    /// The films are played.
    pub films: bool,
    /// The film and scene of the script this is inside, if it has one.
    pub scene: Option<(usize, usize)>,
    /// Scripts that nothing runs, left out when all do not fit.
    pub spare: BTreeSet<usize>,
    /// Inside what a wait waits for.
    pub waiting: bool,
    nested: usize,
}

impl<'a> Translator<'a> {
    pub fn new(program: &'a Program, halo2: &'a Halo2, names: &'a Names, zones: Zones) -> Self {
        Self {
            program,
            halo2,
            names,
            zones,
            counts: Counts::default(),
            goals: Goals::new(&names.cast, &names.objectives),
            vignettes: Vignettes::new(program, halo2),
            screens: Screens::default(),
            asked: Asked::default(),
            conditions: names.objectives.all.iter().flat_map(|o| &o.tasks).filter_map(|t| t.condition).collect(),
            deciding: false,
            has_orders: NEEDS.iter().all(|&(name, n)| halo2.taking(name, n).is_some()),
            constants: constants(program),
            held: held(program),
            in_film: false,
            films: films::can_play(halo2),
            scene: None,
            spare: BTreeSet::new(),
            waiting: false,
            nested: 0,
        }
    }

    /// The whole source. The scripts are gone over until none more turns
    /// out to do nothing, since that empties the ones that only call it.
    pub fn translate(&mut self) -> Vec<Definition> {
        loop {
            let before = (self.asked.clone(), self.zones.clone(), self.goals.clone());
            self.counts = Counts::default();
            self.goals.again();
            self.names.lines.again();
            self.vignettes.again();
            self.screens.again();
            let definitions = self.pass();
            if before == (self.asked.clone(), self.zones.clone(), self.goals.clone()) {
                return definitions;
            }
        }
    }

    fn pass(&mut self) -> Vec<Definition> {
        let program = self.program;
        let mut out: Vec<_> = program.globals.iter().filter_map(|g| self.global(&g.name, g.root.ty, &g.root)).collect();
        let scripts: Vec<_> = (0..program.scripts.len()).filter_map(|i| self.script(i)).collect();
        // The generated ones last: what they are is known only now.
        for (ty, name, value) in self.zones.globals() {
            out.push(global_text(ty, &name, &value, &value));
        }
        for &i in &self.asked.followed {
            for name in [started(i), finished(i)] {
                out.push(global_text("boolean", &name, "false", "false"));
            }
        }
        let (globals, tasks) = self.tasks();
        out.extend(globals);
        out.extend(scripts);
        out.extend(tasks);
        let (globals, scenes) = self.vignettes.definitions(self.halo2);
        out.extend(globals);
        out.extend(scenes);
        out.extend(self.screens.definitions());
        for (head, name, body) in self.zones.scripts() {
            let kind = if head == "continuous" { "continuous" } else { "static" };
            let returns = head.strip_prefix("static ");
            let zero = if returns == Some("short") { Node::atom("0") } else { Node::Nothing };
            out.push(script_text(kind, returns, &name, &body, &zero));
        }
        for &(folder, make) in &self.asked.folders {
            let body = self.folder_body(folder, make);
            out.push(script_text("static", Some("void"), &folder_name(folder, make), &body, &Node::Nothing));
        }
        let at_start = self.names.cast.at_start.iter().flat_map(|name| self.names.cast.placed_by(name));
        let at_start = at_start.map(|s| {
            calls::on_difficulties(s.place_on, Node::call("ai_place", [Node::name(&s.name)]))
        });
        let units: Vec<_> = self.names.cast.at_start.iter().flat_map(|name| self.names.cast.units_of(name)).collect();
        let at_start = Node::begin(at_start.chain([self.placed(&units)]).collect::<Vec<_>>());
        if !at_start.is_nothing() {
            out.push(script_text("startup", None, "h3_first_squads", &Node::begin([player_is_there(), at_start]), &Node::Nothing));
        }
        self.counts.scripts = out.iter().filter(|d| d.kind.is_some()).count();
        self.counts.idle = self.asked.empty.len();
        out
    }

    /// The globals and scripts that run the objectives.
    fn tasks(&mut self) -> (Vec<Definition>, Vec<Definition>) {
        let mut goals = std::mem::take(&mut self.goals);
        let said = Said {
            objectives: &self.names.objectives,
            cast: &self.names.cast,
            answer: &|i| self.answer(i),
            run: &|i| self.at_once(i),
            command: &|i| self.command(i),
        };
        let out = if self.has_orders { goals.definitions(&said) } else { Default::default() };
        (self.counts.objectives, self.counts.tasks) = goals.sizes(&self.names.objectives);
        self.goals = goals;
        out
    }

    /// The call of a script that is over in the tick it is called.
    fn at_once(&self, i: usize) -> Option<Node> {
        let def = &self.program.scripts[i];
        if def.schedule != Some("static") || self.asked.empty.contains(&i) || self.waits(i, 0) {
            return None;
        }
        Some(self.answer(i).node).filter(|node| matches!(node, Node::Call(..)))
    }

    /// Whether a script, or one it calls, can stop on the way.
    fn waits(&self, i: usize, depth: usize) -> bool {
        depth > NESTED
            || self.program.scripts[i].root.walk().any(|e| match e.kind {
                Kind::Builtin => {
                    e.name.as_deref().is_some_and(|n| ["sleep", "cs_", "vs_"].iter().any(|p| n.starts_with(p)))
                }
                Kind::Call(i) => self.waits(i, depth + 1),
                _ => false,
            })
    }

    fn command(&self, i: usize) -> Option<String> {
        let def = &self.program.scripts[i];
        (def.schedule == Some("command_script") && def.name.len() <= NAME).then(|| def.name.clone())
    }

    /// The objective or task an expression names, when no squad has the
    /// name.
    pub fn goal(&self, e: &'a Expr, frame: Option<&Frame<'a, '_>>) -> Option<Named> {
        let name = self.token(e, frame)?;
        if !self.has_orders || self.names.cast.value(name).is_some() {
            return None;
        }
        self.names.objectives.named(name)
    }

    /// What follows placing squads of Halo 3's.
    pub fn placed(&self, units: &[usize]) -> Node {
        if self.has_orders { self.goals.placed(units) } else { Node::Nothing }
    }

    fn global(&mut self, name: &str, halo3: &str, root: &'a Expr) -> Option<Definition> {
        let Some(t) = self.halo2.type_of(halo3) else {
            self.counts.stub(&format!("a global of type {halo3}"));
            return None;
        };
        let value = self.value(root, t, None);
        let value = if value.node.is_nothing() { self.zero(t).node } else { value.node };
        let zero = self.zero(t).node.to_string();
        Some(global_text(self.halo2.type_name(t), name, &value.to_string(), &zero))
    }

    fn script(&mut self, i: usize) -> Option<Definition> {
        let program = self.program;
        let def = &program.scripts[i];
        if self.spare.contains(&i) {
            self.asked.empty.insert(i);
            return None;
        }
        // One with arguments is written where it is called.
        if !def.parameters.is_empty() || def.name.len() > NAME {
            return None;
        }
        let kind = def.schedule?;
        let returns = if kind == "static" { self.halo2.type_of(def.root.ty).unwrap_or(types::VOID) } else { types::VOID };
        self.in_film = films::skipped(self, &def.root);
        self.scene = films::scene(&def.root);
        self.deciding = self.conditions.contains(&i);
        self.vignettes.open(i);
        let value = self.value(&def.root, returns, None);
        self.in_film = false;
        self.deciding = false;
        if returns != types::VOID && matches!(value.node, Node::Atom(_)) && (value.known.is_some() || value.unknown) {
            self.asked.settled.insert(i, (value.known.map(f32::to_bits), value.unknown));
        }
        let mut body = self.vignettes.close(value.node, returns != types::VOID);
        if self.asked.followed.contains(&i) {
            let set = |name: String| Node::call("set", [Node::atom(name), Node::atom("true")]);
            body = Node::begin([set(started(i)), body, set(finished(i))]);
        }
        if body.is_nothing() {
            if kind != "command_script" && returns == types::VOID {
                self.asked.empty.insert(i);
                return None;
            }
            // Running it still takes the actor off what it was doing.
            body = if returns == types::VOID { Node::call("sleep", [Node::atom("1")]) } else { self.zero(returns).node };
        }
        if kind == "startup" {
            body = Node::begin([player_is_there(), body]);
        }
        let zero = self.zero(returns).node;
        let returns = (kind == "static").then(|| self.halo2.type_name(returns));
        Some(script_text(kind, returns, &def.name, &body, &zero))
    }

    /// What holds the place of a value there is none of.
    pub fn zero(&self, t: u16) -> Value {
        let value = match t {
            types::VOID | types::PASSTHROUGH => Value::of(Node::Nothing, types::VOID),
            types::BOOLEAN => Value::truth(false),
            t if is_number(t) => Value::number(0.0, t),
            types::STRING => Value::of(Node::name(""), types::STRING),
            t => Value::of(Node::name("none"), t),
        };
        Value { unknown: true, ..value }
    }

    /// An expression where a value of Halo 2's type `want` is wanted.
    pub fn value<'f>(&mut self, e: &'a Expr, want: u16, frame: Option<&'f Frame<'a, 'f>>) -> Value {
        let value = self.by_itself(e, want, frame);
        self.fit(value, want)
    }

    fn by_itself<'f>(&mut self, e: &'a Expr, want: u16, frame: Option<&'f Frame<'a, 'f>>) -> Value {
        match e.kind {
            Kind::Literal(word) => self.literal(e, word, want),
            Kind::Parameter(i) => match frame {
                Some(f) if i < f.args.len() => self.by_itself(&f.args[i], want, f.outer),
                _ => self.zero(want),
            },
            Kind::Global(i) => self.global_value(i, e),
            Kind::External(_) => self.engine_global(e, want),
            Kind::Script(i) if self.asked.empty.contains(&i) => Value { missing: true, ..self.zero(ty::SCRIPT) },
            Kind::Script(i) => {
                let script = &self.program.scripts[i];
                let command = script.schedule == Some("command_script");
                Value::of(Node::name(&script.name), if command { ty::COMMAND_SCRIPT } else { ty::SCRIPT })
            }
            Kind::Call(i) => self.script_call(i, e, want, frame),
            Kind::Builtin => self.builtin(e, want, frame),
        }
    }

    fn global_value(&mut self, i: usize, e: &Expr) -> Value {
        let def = &self.program.globals[i];
        let Some(t) = self.halo2.type_of(def.root.ty) else {
            return self.zero(self.halo2.type_of(e.ty).unwrap_or(types::VOID));
        };
        match self.constants[i] {
            Some(n) if t == types::BOOLEAN => Value::truth(n != 0.0),
            Some(n) if is_number(t) => Value::number(n, t),
            _ => Value::of(Node::atom(def.name.clone()), t),
        }
    }

    fn engine_global(&mut self, e: &Expr, want: u16) -> Value {
        let name = e.name.as_deref().unwrap_or_default();
        if let Some(&(_, t)) = self.halo2.externals.get(name) {
            return Value::of(Node::atom(name), t);
        }
        if let Some(&(_, status)) = STATUS.iter().find(|s| s.0 == name) {
            return Value::number(status, types::SHORT);
        }
        self.counts.stub(name);
        self.zero(self.wanted(e, want))
    }

    /// The type to answer in: what is asked for, else what the source has.
    fn wanted(&self, e: &Expr, want: u16) -> u16 {
        if want == types::VOID || want == types::PASSTHROUGH {
            return self.halo2.type_of(e.ty).unwrap_or(types::VOID);
        }
        want
    }

    fn script_call<'f>(&mut self, i: usize, e: &'a Expr, want: u16, frame: Option<&'f Frame<'a, 'f>>) -> Value {
        let program = self.program;
        let def = &program.scripts[i];
        if def.parameters.is_empty() {
            return self.answer(i);
        }
        if self.nested >= NESTED {
            self.counts.stub(&def.name);
            return self.zero(self.wanted(e, want));
        }
        self.nested += 1;
        let inner = Frame { args: &e.args, outer: frame };
        let value = self.value(&def.root, want, Some(&inner));
        self.nested -= 1;
        value
    }

    /// The call of a script that takes nothing, or what it always answers.
    fn answer(&self, i: usize) -> Value {
        if self.asked.empty.contains(&i) {
            return Value::of(Node::Nothing, types::VOID);
        }
        let def = &self.program.scripts[i];
        let returns = self.halo2.type_of(def.root.ty).unwrap_or(types::VOID);
        let Some(&(bits, unknown)) = self.asked.settled.get(&i) else {
            return Value::of(Node::Call(def.name.clone(), Vec::new()), returns);
        };
        let value = match bits.map(f32::from_bits) {
            Some(n) if returns == types::BOOLEAN => Value::truth(n != 0.0),
            Some(n) => Value::number(n, returns),
            None => self.zero(returns),
        };
        Value { unknown, ..value }
    }

    /// The words of a literal, through the arguments of the scripts it was
    /// handed down by.
    pub fn token(&self, e: &'a Expr, frame: Option<&Frame<'a, '_>>) -> Option<&'a str> {
        let (e, _) = self.source(e, frame);
        matches!(e.kind, Kind::Literal(_)).then_some(e.name.as_deref()?)
    }

    /// The row a literal of an indexed type names.
    pub fn literal_index(&self, e: &'a Expr, frame: Option<&Frame<'a, '_>>) -> Option<usize> {
        match self.source(e, frame).0.kind {
            Kind::Literal(word) if word != u32::MAX => Some((word >> 16) as usize),
            _ => None,
        }
    }

    /// The empty vehicles of the squad an argument names.
    pub fn ridden(&self, e: &'a Expr, frame: Option<&Frame<'a, '_>>) -> Vec<&crate::names::Ridden> {
        self.token(e, frame).map(|name| self.names.ridden(name)).unwrap_or_default()
    }

    /// What an argument was called with, and where that stands.
    fn source<'r, 's>(
        &self,
        mut e: &'a Expr,
        mut frame: Option<&'r Frame<'a, 's>>,
    ) -> (&'a Expr, Option<&'r Frame<'a, 's>>) {
        while let (Kind::Parameter(i), Some(f)) = (e.kind, frame) {
            let Some(arg) = f.args.get(i) else { break };
            e = arg;
            frame = f.outer;
        }
        (e, frame)
    }

    /// The script points an expression can answer with.
    pub fn points(&self, e: &'a Expr, frame: Option<&Frame<'a, '_>>) -> Vec<(usize, usize)> {
        self.points_past(e, frame, &mut BTreeSet::new())
    }

    /// [`Self::points`]. A global holds any it is ever set to; `seen` are
    /// the globals gone through on the way.
    fn points_past(
        &self,
        e: &'a Expr,
        frame: Option<&Frame<'a, '_>>,
        seen: &mut BTreeSet<usize>,
    ) -> Vec<(usize, usize)> {
        let (e, frame) = self.source(e, frame);
        if let Kind::Global(i) = e.kind {
            if !seen.insert(i) {
                return Vec::new();
            }
            let all: BTreeSet<_> = self.held[i].iter().flat_map(|&e| self.points_past(e, None, seen)).collect();
            return all.into_iter().collect();
        }
        if let Some(name) = self.token(e, None) {
            return self.names.points.named(name);
        }
        if e.kind != Kind::Builtin {
            return Vec::new();
        }
        let set = match e.name.as_deref() {
            Some("ai_random_smart_point" | "ai_point_set_get_point") => e.args.first(),
            Some("ai_nearest_point") => e.args.get(1),
            _ => None,
        };
        set.map(|set| self.points_past(set, frame, seen)).unwrap_or_default()
    }

    /// The editor folder a literal names.
    pub fn folder_of(&self, e: &'a Expr, frame: Option<&Frame<'a, '_>>) -> Option<usize> {
        let folders = &self.names.folders;
        let named = |name: &str| folders.iter().position(|(n, ..)| n.eq_ignore_ascii_case(name));
        self.token(e, frame).and_then(named).or_else(|| self.literal_index(e, frame))
    }

    pub fn type_index(&self, name: &str) -> u16 {
        self.halo2.type_of(name).unwrap_or(types::VOID)
    }

    fn literal(&mut self, e: &'a Expr, word: u32, want: u16) -> Value {
        match e.ty {
            "boolean" => Value::truth(word >> 24 != 0),
            "real" => Value::number(f32::from_bits(word), types::REAL),
            "short" => Value::number(f32::from((word >> 16) as i16), types::SHORT),
            "long" => {
                let ty = if i16::try_from(word as i32).is_ok() { types::SHORT } else { types::LONG };
                Value { known: Some(word as i32 as f32), ..Value::of(Node::atom((word as i32).to_string()), ty) }
            }
            "void" => Value::of(Node::Nothing, types::VOID),
            "string" => Value::of(Node::name(e.name.as_deref().unwrap_or_default()), types::STRING),
            named => {
                let name = enum_name(named, (word >> 16) as usize).or(e.name.as_deref()).unwrap_or_default();
                self.named(name, e, want)
            }
        }
    }

    /// Something of the level by its name, where `want` is wanted.
    fn named(&mut self, name: &str, e: &Expr, want: u16) -> Value {
        let want = self.wanted(e, want);
        let halo2 = self.halo2;
        let has = |t: u16| self.names.value(halo2.type_name(t), name).is_some();
        if name.is_empty() || name == "none" {
            let none = if want == ty::STRING_ID { "" } else { "none" };
            return Value::of(Node::name(none), want);
        }
        if e.ty == "ai_line" && let Some(line) = self.names.lines.kept(name) {
            return Value::of(Node::name(&line), ty::STRING_ID);
        }
        if is_object(want) || want == types::OBJECT_LIST {
            let (object, actors) = (has(types::OBJECT_NAME), has(types::AI));
            // Where a list is wanted the compiler takes neither of two things
            // of one name.
            if want == types::OBJECT_LIST && object && actors {
                return Value::of(Node::call("ai_actors", [Node::name(name)]), types::OBJECT_LIST);
            }
            if object && e.ty != "ai" {
                return Value::of(Node::name(name), types::OBJECT_NAME);
            }
            if actors {
                return Value::of(Node::name(name), types::AI);
            }
            if let Some(vehicle) = self.names.ridden(name).first() {
                return Value::of(Node::name(&vehicle.object), types::OBJECT_NAME);
            }
        } else if has(want) {
            return Value::of(Node::name(name), want);
        }
        self.counts.unplaced(&format!("{} `{name}`, which the level does not have", e.ty));
        Value { missing: true, ..self.zero(want) }
    }

    /// Makes a value one Halo 2 can turn into `want`.
    fn fit(&mut self, value: Value, want: u16) -> Value {
        if want == types::VOID || want == types::PASSTHROUGH || value.ty == want || value.node.is_nothing() {
            return value;
        }
        // Halo 3 takes an actor for its body. Halo 2 has to be asked.
        if value.ty == types::AI && is_object(want) {
            let start = matches!(&value.node, Node::Atom(name) if name.contains('/'));
            let (ask, t) = match want {
                ty::UNIT => ("ai_get_unit", ty::UNIT),
                ty::VEHICLE if start => ("ai_vehicle_get_from_starting_location", ty::VEHICLE),
                ty::VEHICLE => ("ai_vehicle_get", ty::VEHICLE),
                _ => ("ai_get_object", types::OBJECT),
            };
            return Value { node: Node::call(ask, [value.node]), ty: t, known: None, ..value };
        }
        if want == types::AI && is_object(value.ty) {
            return Value { node: Node::call("object_get_ai", [value.node]), ty: types::AI, known: None, ..value };
        }
        // Halo 2 calls a number true when it is zero.
        if want == types::BOOLEAN && is_number(value.ty) {
            let zero = Node::call("=", [value.node, Node::atom("0")]);
            return Value { node: Node::call("not", [zero]), ty: want, known: value.known, ..value };
        }
        let object = is_object(want) && !is_object(value.ty) && !is_object_name(value.ty) && value.ty != types::PASSTHROUGH;
        if !object && castable(want, value.ty) {
            return value;
        }
        let (from, to) = (self.halo2.type_name(value.ty), self.halo2.type_name(want));
        self.counts.unplaced(&format!("a {from} where Halo 2 wants a {to}"));
        self.zero(want)
    }

    fn builtin<'f>(&mut self, e: &'a Expr, want: u16, frame: Option<&'f Frame<'a, 'f>>) -> Value {
        let name = e.name.as_deref().unwrap_or_default();
        if let Some(value) = self.special(name, e, want, frame) {
            return value;
        }
        if self.in_film && (name.starts_with("cinematic_") || name.starts_with("camera_") || name.starts_with("fade_")) {
            self.counts.stub(name);
            return self.zero(self.wanted(e, want));
        }
        if let Some(&(_, answer, _)) = calls::ANSWERED.iter().find(|r| r.0 == name) {
            self.counts.rewrite(name);
            return match self.halo2.type_of(e.ty) {
                Some(types::BOOLEAN) => Value::truth(answer != 0.0),
                _ => Value::number(answer, types::SHORT),
            };
        }
        if let Some(value) = calls::rewrite(self, name, e, frame) {
            if !value.unknown {
                self.counts.rewrite(name);
            }
            return value;
        }
        if calls::dropped(name) {
            self.counts.stub(name);
            return self.zero(self.wanted(e, want));
        }
        let all = &e.args[..];
        if let Some(halo2) = calls::renamed(name) {
            return self.pass_on(name, halo2, all, e, want, frame);
        }
        if self.halo2.taking(name, all.len()).is_some() {
            return self.pass_on(name, name, all, e, want, frame);
        }
        if let Some(&(_, halo2, n, _)) = calls::SHORTER.iter().find(|r| r.0 == name && r.2 <= all.len()) {
            return self.pass_on(name, halo2, &all[..n], e, want, frame);
        }
        self.counts.stub(name);
        self.zero(self.wanted(e, want))
    }

    /// A command of a command script, by Halo 3's name for it. `None` when
    /// Halo 2 has none like it, or it names what the level does not have.
    pub fn cs_command<'f>(&mut self, name: &str, args: &'a [Expr], frame: Option<&'f Frame<'a, 'f>>) -> Option<Node> {
        let halo2 = self.halo2;
        let name = calls::renamed(name).unwrap_or(name);
        let (name, args) = match halo2.taking(name, args.len()) {
            Some(_) => (name, args),
            None => {
                let row = calls::SHORTER.iter().find(|r| r.0 == name && r.2 <= args.len())?;
                (row.1, &args[..row.2])
            }
        };
        let builtin = halo2.taking(name, args.len())?;
        let mut given = Vec::with_capacity(args.len());
        for (a, &p) in args.iter().zip(builtin.parameters) {
            let value = self.value(a, p, frame);
            if value.missing || (value.unknown && !is_number(p) && p != types::BOOLEAN) {
                return None;
            }
            given.push(value.node);
        }
        Some(Node::Call(halo2.head(name, builtin), given))
    }

    /// The call as Halo 2's builtin `halo2`, each argument in the type it
    /// takes.
    fn pass_on<'f>(
        &mut self,
        name: &str,
        halo2: &str,
        args: &'a [Expr],
        e: &'a Expr,
        want: u16,
        frame: Option<&'f Frame<'a, 'f>>,
    ) -> Value {
        let Some(builtin) = self.halo2.taking(halo2, args.len()) else {
            self.counts.stub(name);
            return self.zero(self.wanted(e, want));
        };
        // An objective, or a task, is each squad that is in it.
        let whole = args.first().and_then(|a| self.goal(a, frame));
        let whole = whole.filter(|_| builtin.returns == types::VOID && builtin.parameters.first() == Some(&types::AI));
        let mut given = Vec::with_capacity(args.len());
        for (i, (a, &p)) in args.iter().zip(builtin.parameters).enumerate() {
            if whole.is_some() && i == 0 {
                continue;
            }
            let value = self.value(a, p, frame);
            // Nobody to do it, or nothing to do it to.
            if value.missing || (value.unknown && !is_number(p) && p != types::BOOLEAN) {
                self.counts.stub(name);
                return self.zero(self.wanted(e, want));
            }
            given.push(value.node);
        }
        if let Some(whole) = whole {
            self.counts.rewrite(name);
            let head = self.halo2.head(halo2, builtin);
            let call = |who: Node| Node::Call(head.clone(), std::iter::once(who).chain(given.iter().cloned()).collect());
            return Value::of(self.each(whole, call), types::VOID);
        }
        if name == halo2 && given.len() == e.args.len() {
            self.counts.passed += 1;
        } else {
            self.counts.rewrite(name);
        }
        Value::of(Node::Call(self.halo2.head(halo2, builtin), given), builtin.returns)
    }

    /// `call` for each squad of an objective, or at a task.
    fn each(&self, whole: Named, call: impl Fn(Node) -> Node) -> Node {
        let (o, tasks) = match whole {
            Named::Objective(o) => (o, None),
            Named::Task(o, t) => (o, Some(self.names.objectives.all[o].leaves(t))),
        };
        self.goals.each(&self.names.cast, o, tasks.as_deref(), call)
    }

    /// A rewritten call that names what the level does not have.
    pub fn nowhere(&mut self, e: &Expr) -> Value {
        self.counts.stub(e.name.as_deref().unwrap_or_default());
        self.zero(self.wanted(e, types::VOID))
    }

    /// The statement that makes or removes what is in an editor folder.
    pub fn folder(&mut self, folder: usize, make: bool) -> Node {
        let Some((_, held, unnamed)) = self.names.folders.get(folder) else { return Node::Nothing };
        if make {
            self.counts.in_folders += unnamed;
        }
        if held.is_empty() && !self.names.marked.contains(&folder) {
            return Node::Nothing;
        }
        self.asked.folders.insert((folder, make));
        Node::call(&folder_name(folder, make), [])
    }

    fn folder_body(&self, folder: usize, make: bool) -> Node {
        let call = if make { "object_create" } else { "object_destroy" };
        let marked = self.names.marked.contains(&folder).then(|| {
            Node::call(&format!("{call}_containing"), [Node::name(&folder_mark(folder))])
        });
        let held = self.names.folders[folder].1.iter().map(|name| Node::call(call, [Node::name(name)]));
        Node::begin(held.chain(marked))
    }

    /// Whether the script called `name` has begun, or has ended.
    pub fn followed(&mut self, name: &str, ended: bool) -> Option<Value> {
        let i = self.program.scripts.iter().position(|s| s.name.eq_ignore_ascii_case(name))?;
        self.asked.followed.insert(i);
        self.asked.empty.remove(&i);
        Some(Value::of(Node::atom(if ended { finished(i) } else { started(i) }), types::BOOLEAN))
    }

    fn special<'f>(&mut self, name: &str, e: &'a Expr, want: u16, frame: Option<&'f Frame<'a, 'f>>) -> Option<Value> {
        let args = &e.args[..];
        Some(match (name, args) {
            ("begin", [before @ .., last]) => {
                let waiting = std::mem::take(&mut self.waiting);
                let mut steps: Vec<_> = before.iter().map(|s| self.statement(s, frame)).collect();
                self.waiting = waiting;
                if want == types::VOID {
                    steps.push(self.statement(last, frame));
                    return Some(Value::of(Node::begin(steps), types::VOID));
                }
                let mut last = self.value(last, want, frame);
                if last.node.is_nothing() {
                    last = self.zero(self.wanted(e, want));
                }
                if steps.iter().all(Node::is_nothing) {
                    return Some(last);
                }
                steps.push(last.node);
                Value { known: None, node: Node::begin(steps), ..last }
            }
            ("begin_random", _) => {
                let steps = args.iter().map(|s| self.statement(s, frame)).filter(|s| !s.is_nothing());
                let steps: Vec<_> = steps.collect();
                // The engine marks which it has run in one word.
                let node = match steps.len() {
                    0 | 1 => Node::begin(steps),
                    _ => Node::begin(steps.chunks(32).map(|some| Node::Call(name.into(), some.to_vec()))),
                };
                Value::of(node, types::PASSTHROUGH)
            }
            ("if", [test, yes, rest @ ..]) => self.branch(test, yes, rest.first(), e, want, frame),
            ("set", [target, value]) => self.set(target, value, frame),
            ("and" | "or", _) => self.all_or_any(name == "and", args, frame),
            ("not", [arg]) => {
                let v = self.value(arg, types::BOOLEAN, frame);
                match v.known {
                    Some(n) => Value { unknown: v.unknown, ..Value::truth(n == 0.0) },
                    None => Value { node: Node::call("not", [v.node]), ty: types::BOOLEAN, ..v },
                }
            }
            ("=" | "!=" | "<" | ">" | "<=" | ">=", [left, right]) => self.compare(name, left, right, frame),
            ("+" | "-" | "*" | "/" | "min" | "max", [_, ..]) => self.arithmetic(name, e, want, frame),
            ("sleep", [ticks]) => self.sleep(ticks, frame),
            ("sleep_until", [test, rest @ ..]) => self.wait(test, rest, frame),
            ("sleep_forever", []) => Value::of(Node::call(name, []), types::VOID),
            ("sleep_forever" | "wake", [script]) => {
                let scene = match self.source(script, frame).0.kind {
                    Kind::Script(i) if name == "sleep_forever" => self.vignettes.cut_short(i),
                    _ => Node::Nothing,
                };
                let script = self.value(script, ty::SCRIPT, frame);
                if script.missing {
                    return Some(Value::of(Node::Nothing, types::VOID));
                }
                Value::of(Node::begin([scene, Node::call(name, [script.node])]), types::VOID)
            }
            ("unit", [object]) => {
                let v = self.value(object, types::OBJECT, frame);
                Value { node: Node::call(name, [v.node]), ty: ty::UNIT, ..v }
            }
            _ => return None,
        })
    }

    pub fn statement<'f>(&mut self, e: &'a Expr, frame: Option<&'f Frame<'a, 'f>>) -> Node {
        let value = self.value(e, types::VOID, frame);
        // A value nobody reads: only a call still has something to do.
        if matches!(value.node, Node::Atom(_)) || (value.ty != types::VOID && value.node.only_reads()) {
            return Node::Nothing;
        }
        value.node
    }

    fn branch<'f>(
        &mut self,
        test: &'a Expr,
        yes: &'a Expr,
        no: Option<&'a Expr>,
        e: &'a Expr,
        want: u16,
        frame: Option<&'f Frame<'a, 'f>>,
    ) -> Value {
        let test = self.value(test, types::BOOLEAN, frame);
        if let Some(known) = test.known {
            let taken = if known != 0.0 { Some(yes) } else { no };
            let Some(taken) = taken else { return Value { unknown: test.unknown, ..self.zero(self.none_of(e, want)) } };
            if want == types::VOID {
                return Value::of(self.statement(taken, frame), types::VOID);
            }
            let value = self.value(taken, want, frame);
            return Value { unknown: value.unknown || test.unknown, ..value };
        }
        if want == types::VOID {
            let (yes, no) = (self.statement(yes, frame), no.map_or(Node::Nothing, |no| self.statement(no, frame)));
            let node = match (yes.is_nothing(), no.is_nothing()) {
                (true, true) if test.node.only_reads() => Node::Nothing,
                (true, true) => test.node,
                (true, false) => Node::when(Node::call("not", [test.node]), no),
                (false, true) => Node::when(test.node, yes),
                (false, false) => Node::call("if", [test.node, yes, no]),
            };
            return Value::of(node, types::VOID);
        }
        let yes = self.value(yes, want, frame);
        let no = match no {
            Some(no) => self.value(no, want, frame),
            None => {
                let none = self.none_of(e, want);
                self.zero(none)
            }
        };
        let (t, unknown) = (yes.ty, yes.unknown && no.unknown);
        Value { unknown, ..Value::of(Node::call("if", [test.node, yes.node, no.node]), t) }
    }

    fn none_of(&self, e: &Expr, want: u16) -> u16 {
        if want == types::VOID { want } else { self.wanted(e, want) }
    }

    fn set<'f>(&mut self, target: &'a Expr, value: &'a Expr, frame: Option<&'f Frame<'a, 'f>>) -> Value {
        let name = target.name.as_deref().unwrap_or_default();
        let t = match target.kind {
            Kind::Global(i) => self.halo2.type_of(self.program.globals[i].root.ty),
            Kind::External(_) => self.halo2.externals.get(name).map(|&(_, t)| t),
            _ => None,
        };
        let Some(t) = t else {
            // The value can still be a call that does something.
            self.counts.stub(&format!("set {name}"));
            return Value::of(self.statement(value, frame), types::VOID);
        };
        let waiting = std::mem::take(&mut self.waiting);
        let value = self.value(value, t, frame);
        self.waiting = waiting;
        let value = if value.node.is_nothing() { self.zero(t).node } else { value.node };
        self.vignettes.assigned(name, &value);
        Value::of(Node::call("set", [Node::atom(name), value]), types::VOID)
    }

    /// `and`, or `or`. In a wait a stub's answer is left out, so that the
    /// rest of the test still decides.
    fn all_or_any<'f>(&mut self, all: bool, args: &'a [Expr], frame: Option<&'f Frame<'a, 'f>>) -> Value {
        let mut left = Vec::new();
        let mut stubs = 0;
        for a in args {
            let v = self.value(a, types::BOOLEAN, frame);
            stubs += usize::from(v.unknown);
            if v.unknown && self.waiting {
                continue;
            }
            match v.known {
                // One `false` settles an `and`, one `true` an `or`.
                Some(n) if (n != 0.0) != all => return Value { unknown: v.unknown, ..Value::truth(!all) },
                Some(_) => {}
                None => left.push(v),
            }
        }
        match left.len() {
            0 => Value { unknown: stubs > 0, ..Value::truth(all) },
            1 => left.remove(0),
            _ => {
                let name = if all { "and" } else { "or" };
                Value::of(Node::call(name, left.into_iter().map(|v| v.node)), types::BOOLEAN)
            }
        }
    }

    fn compare<'f>(&mut self, name: &str, left: &'a Expr, right: &'a Expr, frame: Option<&'f Frame<'a, 'f>>) -> Value {
        let side = |e: &'a Expr| self.halo2.type_of(self.source_type(e, frame)).unwrap_or(types::PASSTHROUGH);
        let (lt, rt) = (side(left), side(right));
        let (a, b) = (self.value(left, lt, frame), self.value(right, rt, frame));
        let unknown = a.unknown || b.unknown;
        if unknown && self.waiting {
            return Value { unknown, ..Value::truth(false) };
        }
        if let (Some(x), Some(y)) = (a.known, b.known) {
            let holds = match name {
                "=" => x == y,
                "!=" => x != y,
                "<" => x < y,
                ">" => x > y,
                "<=" => x <= y,
                _ => x >= y,
            };
            return Value { unknown, ..Value::truth(holds) };
        }
        // Two names, or a word a script was called with and another.
        if let (Node::Atom(x), Node::Atom(y)) = (&a.node, &b.node)
            && x.starts_with('"')
            && y.starts_with('"')
        {
            return Value { unknown, ..Value::truth((x == y) == (name == "=")) };
        }
        // Retail has `!=` and none of its scripts use it.
        let equal = if name == "!=" { "=" } else { name };
        // The compiler reads a name by what is before it.
        let first = |v: &Value| !matches!(&v.node, Node::Atom(text) if text.starts_with('"'));
        let (a, b) = if equal == "=" && !first(&a) && first(&b) { (b, a) } else { (a, b) };
        let node = Node::call(equal, [a.node, b.node]);
        let node = if name == "!=" { Node::call("not", [node]) } else { node };
        Value { unknown, ..Value::of(node, types::BOOLEAN) }
    }

    /// The type of an expression's value: an argument has its caller's.
    fn source_type(&self, e: &'a Expr, frame: Option<&Frame<'a, '_>>) -> &'static str {
        self.source(e, frame).0.ty
    }

    fn arithmetic<'f>(&mut self, name: &str, e: &'a Expr, want: u16, frame: Option<&'f Frame<'a, 'f>>) -> Value {
        let values: Vec<_> = e.args.iter().map(|a| self.value(a, types::REAL, frame)).collect();
        let unknown = values.iter().any(|v| v.unknown);
        let known: Option<Vec<f32>> = values.iter().map(|v| v.known).collect();
        if let Some(n) = known.and_then(|k| k.into_iter().reduce(|x, y| match name {
            "+" => x + y,
            "-" => x - y,
            "*" => x * y,
            "/" => x / y,
            "min" => x.min(y),
            _ => x.max(y),
        })) {
            let t = self.wanted(e, want);
            return Value { unknown, ..Value::number(n, if is_number(t) { t } else { types::REAL }) };
        }
        Value { unknown, ..Value::of(Node::call(name, values.into_iter().map(|v| v.node)), types::REAL) }
    }

    fn sleep<'f>(&mut self, ticks: &'a Expr, frame: Option<&'f Frame<'a, 'f>>) -> Value {
        let ticks = self.value(ticks, types::SHORT, frame);
        let statement = |node| Value::of(node, types::VOID);
        // A film's own length is not waited out.
        if self.in_film {
            return statement(Node::Nothing);
        }
        match ticks.known {
            // Halo 2 takes a pause below nothing for no pause.
            Some(n) if n < 0.0 => {
                self.counts.forever += 1;
                statement(Node::call("sleep_forever", []))
            }
            Some(0.0) => statement(Node::Nothing),
            _ if ticks.unknown => statement(Node::Nothing),
            _ => statement(Node::call("sleep", [ticks.node])),
        }
    }

    fn wait<'f>(&mut self, test: &'a Expr, rest: &'a [Expr], frame: Option<&'f Frame<'a, 'f>>) -> Value {
        let statement = |node| Value::of(node, types::VOID);
        let waiting = std::mem::replace(&mut self.waiting, true);
        let test = self.value(test, types::BOOLEAN, frame);
        self.waiting = waiting;
        if self.in_film {
            return statement(Node::Nothing);
        }
        let period = rest.first().map(|p| self.value(p, types::SHORT, frame).node);
        let timeout = rest.get(1).map(|t| self.value(t, types::LONG, frame));
        if test.unknown {
            // Only a stub could have ended it. What it does on the way it
            // does once.
            self.counts.waits += 1;
            let once = if test.node.only_reads() { Node::Nothing } else { test.node };
            let pause = timeout.filter(|t| t.known.is_none_or(|n| n > 0.0));
            let pause = pause.map_or(Node::Nothing, |t| Node::call("sleep", [t.node]));
            return statement(Node::begin([once, pause]));
        }
        match test.known {
            Some(n) if n != 0.0 => return statement(Node::Nothing),
            Some(_) => {
                let pause = timeout.map_or_else(|| Node::call("sleep_forever", []), |t| Node::call("sleep", [t.node]));
                return statement(pause);
            }
            None => {}
        }
        let args = std::iter::once(test.node).chain(period).chain(timeout.map(|t| t.node));
        statement(Node::call("sleep_until", args))
    }
}

/// The number each global always has: one with a plain first value that no
/// script sets. The developers' own switches are all of them.
fn constants(program: &Program) -> Vec<Option<f32>> {
    let mut set = BTreeSet::new();
    for e in program.scripts.iter().flat_map(|s| s.root.walk()) {
        if e.kind == Kind::Builtin
            && e.name.as_deref() == Some("set")
            && let Some(Kind::Global(i)) = e.args.first().map(|a| a.kind)
        {
            set.insert(i);
        }
    }
    let number = |e: &Expr| match (e.kind, e.ty) {
        (Kind::Literal(word), "boolean") => Some(f32::from(u8::from(word >> 24 != 0))),
        (Kind::Literal(word), "short") => Some(f32::from((word >> 16) as i16)),
        (Kind::Literal(word), "real") => Some(f32::from_bits(word)).filter(|n| n.is_finite()),
        _ => None,
    };
    program.globals.iter().enumerate().map(|(i, g)| number(&g.root).filter(|_| !set.contains(&i))).collect()
}

/// What each global is ever set to, or what it starts as when nothing sets it.
fn held(program: &Program) -> Vec<Vec<&Expr>> {
    let mut held = vec![Vec::new(); program.globals.len()];
    for e in program.scripts.iter().flat_map(|s| s.root.walk()) {
        if e.kind == Kind::Builtin
            && e.name.as_deref() == Some("set")
            && let [Expr { kind: Kind::Global(i), .. }, value] = e.args.as_slice()
            && let Some(held) = held.get_mut(*i)
        {
            held.push(value);
        }
    }
    for (held, g) in held.iter_mut().zip(&program.globals) {
        if held.is_empty() {
            held.push(&g.root);
        }
    }
    held
}

/// A mission's first script runs before the player is in the level, and
/// asks at once how many there are.
fn player_is_there() -> Node {
    let count = Node::call("list_count", [Node::call("players", [])]);
    Node::call("sleep_until", [Node::call(">", [count, Node::atom("0")]), Node::atom("1")])
}

fn started(i: usize) -> String {
    format!("h3_script_{i}_started")
}

fn finished(i: usize) -> String {
    format!("h3_script_{i}_finished")
}

fn folder_name(folder: usize, make: bool) -> String {
    format!("h3_folder_{folder}_{}", if make { "create" } else { "destroy" })
}

pub fn global_text(ty: &str, name: &str, value: &str, zero: &str) -> Definition {
    let text = |value| format!("(global {} {name} {value})\n", crate::text::quoted(ty));
    Definition { name: name.to_owned(), kind: None, text: text(value), without: text(zero) }
}

pub fn script_text(kind: &'static str, returns: Option<&str>, name: &str, body: &Node, zero: &Node) -> Definition {
    let returns = returns.map(|t| format!("{} ", crate::text::quoted(t))).unwrap_or_default();
    let text = |body: &Node| format!("(script {kind} {returns}{name} {body})\n");
    Definition { name: name.to_owned(), kind: Some(kind), text: text(body), without: text(zero) }
}
