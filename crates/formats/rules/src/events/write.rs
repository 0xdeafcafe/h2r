//! The list as rules source: one block at the end of the script.

use std::collections::BTreeSet;

use super::names::{CLOCK, DONE, LOCKED, Named, Names, SET, START, THEN, UP, WAIT, WHO, Words, otherwise, used};
use super::read::{BLOCK_END, BLOCK_START, EVENT, SCRIPT, SCRIPT_END, read_action, split};
use super::{
    ACTORS, Action, Audience, Condition, Decimal, Door, Event, EventList, Finding, Kind, MAX_NAME, Part, Placing,
    Problem, Repeat, Resolver, Ticks, Trigger, Who,
};
use crate::caps::{self, TICKS_PER_SECOND};
use crate::ide::scan::words;
use crate::ir;
use crate::lang::ast::Item;
use crate::lang::{Diagnostic, lex, parse};
use crate::sun::{DAY, MAX_SPEED};
use crate::ty::fixed;

/// A script with its events written in.
#[derive(Clone, Debug)]
pub struct Written {
    pub source: String,
    /// Where each line of the block came from, by line.
    places: Vec<(u32, usize, Part)>,
    names: Vec<String>,
}

impl Written {
    /// The event and the part line `line` of the source, from 1, was written
    /// for.
    pub fn place(&self, line: u32) -> Option<(usize, Part)> {
        self.places.iter().find(|(l, ..)| *l == line).map(|&(_, event, part)| (event, part))
    }

    /// A compiler's finding, at the event its line came from.
    pub fn finding(&self, d: &Diagnostic) -> Finding {
        let line = d.pos.line;
        let place = if d.file.is_none() { self.place(line) } else { None };
        Finding {
            event: place.map(|(event, _)| event),
            name: place.and_then(|(event, _)| self.names.get(event).cloned()).unwrap_or_default(),
            part: place.map_or(Part::Event, |(_, part)| part),
            problem: Problem::Script { line, message: d.to_error().message },
        }
    }
}

/// A line of an event's code and the part it is for.
pub(super) struct Line {
    pub part: Part,
    pub text: String,
}

/// Writes `list` into the script `base` as its one events block, in place
/// of the one it has. The block names the level's things by the labels
/// `level` gives them. An error is something the list itself has wrong.
pub fn write(base: &str, list: &EventList, level: &dyn Resolver) -> Result<Written, Vec<Finding>> {
    let (mut base, old) = split(base);
    // Without its end line there is no telling the block from the script
    // under it.
    if old.is_some_and(|b| !b.ended) {
        return Err(vec![Finding { event: None, name: String::new(), part: Part::Event, problem: Problem::NoEnd }]);
    }
    if list.events.is_empty() {
        return Ok(Written { source: base, places: Vec::new(), names: Vec::new() });
    }
    base.truncate(base.trim_end().len());
    let mut book = Book { base: Base::of(&base), words: Words::new(&base), names: Names::default(), decls: Vec::new() };
    let mut findings = Vec::new();
    for (i, e) in list.events.iter().enumerate() {
        let mut found = Vec::new();
        check_event(e, list, i, &mut found);
        book.collect(e, level, &mut found);
        findings.extend(found.into_iter().map(|(part, problem)| Finding {
            event: Some(i),
            name: e.name.clone(),
            part,
            problem,
        }));
    }
    // Then what only their lines of script name.
    for (i, e) in list.events.iter().enumerate() {
        let mut found = Vec::new();
        book.collect_scripts(e, level, &mut found);
        findings.extend(found.into_iter().map(|(part, problem)| Finding {
            event: Some(i),
            name: e.name.clone(),
            part,
            problem,
        }));
    }
    if !findings.is_empty() {
        return Err(findings);
    }
    for e in &list.events {
        let word = book.words.take(&e.name, "event");
        book.names.events.push((e.name.clone(), word));
    }

    let mut events = Vec::with_capacity(list.events.len());
    for (e, (_, word)) in list.events.iter().zip(&book.names.events) {
        events.push(render(e, word, &book.names));
    }
    let code: String = events.iter().flatten().map(|l| format!("{}\n", l.text)).collect();

    let mut out = Out { text: base, line: 0, places: Vec::new() };
    if !out.text.is_empty() && !out.text.ends_with('\n') {
        out.text.push('\n');
    }
    out.line = out.text.lines().count() as u32;
    out.push("");
    out.push(BLOCK_START);
    let needs = requires(&code, &book.base.requires);
    if !needs.is_empty() {
        out.push(&format!("requires {}", needs.join(", ")));
    }
    for d in &book.decls {
        out.push(d);
    }
    for (text, word) in &book.names.objectives {
        out.push(&format!("global var {word}{SET}: timer // objective {word} {}", quote(text)));
    }
    for word in &book.names.locked {
        out.push(&format!("global var {word}{LOCKED}: bool = false"));
        out.push(&format!("on round_start {{ {word}{LOCKED} = false }}"));
    }
    // Over every event: one that starts another as a round starts does it
    // after the new round has forgotten what waited.
    for (e, (_, word)) in list.events.iter().zip(&book.names.events) {
        if e.when == Trigger::Started {
            out.push(&format!("global var {word}{START}: timer"));
            out.push(&format!("on round_start {{ {word}{START} = 0s }}"));
        }
    }
    for (i, (lines, (name, word))) in events.iter().zip(&book.names.events).enumerate() {
        out.push("");
        out.places.push((out.line + 1, i, Part::Event));
        out.push(&format!("{EVENT}{word} {}", quote(name)));
        for l in lines {
            out.places.push((out.line + 1, i, l.part));
            out.push(&l.text);
        }
    }
    out.push("");
    out.push(BLOCK_END);
    Ok(Written {
        source: out.text,
        places: out.places,
        names: list.events.iter().map(|e| e.name.clone()).collect(),
    })
}

struct Out {
    text: String,
    /// The lines written so far.
    line: u32,
    places: Vec<(u32, usize, Part)>,
}

impl Out {
    fn push(&mut self, line: &str) {
        self.text.push_str(line);
        self.text.push('\n');
        self.line += 1;
    }
}

/// What the script round the block already has.
pub(super) struct Base {
    requires: BTreeSet<String>,
    /// Its one-object and one-zone labels: the map's text, the word and the
    /// kind.
    pub labels: Vec<(String, String, Kind)>,
}

impl Base {
    pub fn of(src: &str) -> Base {
        let (tokens, _) = lex::lex_tolerant(src);
        let (script, _) = parse::parse_recovering(&tokens);
        let labels = script.items.iter().filter_map(|item| {
            let Item::Label(l) = item else { return None };
            let kind = match (l.kind.name.as_str(), l.kind.optional) {
                ("object", false) => Kind::Object,
                ("zone", false) => Kind::Area,
                ("objects", _) => Kind::SquadPlace,
                _ => return None,
            };
            Some((l.text.clone().unwrap_or_else(|| l.name.clone()), l.name.clone(), kind))
        });
        Base { requires: script.requires.iter().map(|(cap, _)| cap.clone()).collect(), labels: labels.collect() }
    }
}

/// The capabilities `code` calls for that the script does not ask for yet.
fn requires(code: &str, has: &BTreeSet<String>) -> Vec<&'static str> {
    let caps: BTreeSet<&'static str> =
        words(code).into_iter().filter_map(|w| caps::entry_named(w).and_then(|e| e.cap)).collect();
    caps.into_iter().filter(|c| !has.contains(*c)).collect()
}

type Found = Vec<(Part, Problem)>;

/// The words and declarations of the block as its events are read through.
struct Book {
    base: Base,
    words: Words,
    names: Names,
    decls: Vec<String>,
}

/// What a place in an event takes.
#[derive(Clone, Copy)]
enum Wants {
    /// An object, a machine among them.
    Object,
    /// An object to move: no machine.
    Movable,
    Machine,
    Area,
    /// An object or an area: somewhere to be.
    Spot,
    /// Where a squad stands: a spot, or many things of one label.
    SquadPlace,
    Squad,
    /// A squad of the kit, which a class and a count are placed in.
    Slot,
    /// A squad of the level's own.
    LevelSquad,
    /// Something to take off the map.
    Removable,
    /// Whatever a line of script does with it.
    Any,
}

impl Wants {
    fn takes(self, k: Kind) -> bool {
        match self {
            Wants::Object => matches!(k, Kind::Object | Kind::Machine),
            Wants::Movable => k == Kind::Object,
            Wants::Machine => k == Kind::Machine,
            Wants::Area => k == Kind::Area,
            Wants::Spot => matches!(k, Kind::Object | Kind::Machine | Kind::Area),
            Wants::SquadPlace => !k.is_squad(),
            Wants::Squad => k.is_squad(),
            Wants::Slot => matches!(k, Kind::Squad(_)),
            Wants::LevelSquad => k == Kind::LevelSquad,
            Wants::Removable => matches!(k, Kind::Object | Kind::Machine) || k.is_squad(),
            Wants::Any => true,
        }
    }

    fn words(self) -> &'static str {
        match self {
            Wants::Object | Wants::Movable => Kind::Object.words(),
            Wants::Machine => Kind::Machine.words(),
            Wants::Area => Kind::Area.words(),
            Wants::Spot => "an object or an area",
            Wants::SquadPlace => "an object, an area or a squad place",
            Wants::Squad => Kind::Squad(0).words(),
            Wants::Slot => "a squad of the Firefight kit",
            Wants::LevelSquad => Kind::LevelSquad.words(),
            Wants::Removable => "an object or a squad",
            Wants::Any => "a thing of the level",
        }
    }
}

impl Book {
    /// Finds everything event `e` names, and declares it the first time.
    fn collect(&mut self, e: &Event, level: &dyn Resolver, found: &mut Found) {
        let mut wanted: Vec<(Part, &str, Wants)> = Vec::new();
        match &e.when {
            Trigger::Enters { area, who } | Trigger::Leaves { area, who } => {
                wanted.push((Part::Trigger, area, Wants::Area));
                if let Who::Object(o) = who {
                    wanted.push((Part::Trigger, o, Wants::Object));
                }
            }
            Trigger::SquadDown { squad } | Trigger::SquadBelow { squad, .. } => {
                wanted.push((Part::Trigger, squad, Wants::Squad));
            }
            Trigger::Pressed { switch, .. } => wanted.push((Part::Trigger, switch, Wants::Object)),
            Trigger::Destroyed { object } => wanted.push((Part::Trigger, object, Wants::Object)),
            Trigger::ObjectiveSet { text } => {
                if self.names.objective(text).is_none() {
                    let word = self.words.take(text, "objective");
                    self.names.objectives.push((text.clone(), word));
                }
            }
            Trigger::Timer { .. } | Trigger::RoundStart | Trigger::Started => {}
        }
        for (i, c) in e.conditions.iter().enumerate() {
            let part = Part::Condition(i);
            match c {
                Condition::SquadBelow { squad, .. } | Condition::SquadAtLeast { squad, .. } => {
                    wanted.push((part, squad, Wants::Squad));
                }
                Condition::PlayersIn { area, .. } => wanted.push((part, area, Wants::Area)),
                Condition::Standing { object } => wanted.push((part, object, Wants::Object)),
                Condition::Happened { event } | Condition::NotHappened { event } => {
                    self.names.asked.insert(event.clone());
                }
                Condition::Chance { .. } | Condition::Script { .. } => {}
            }
        }
        let mut locks: Vec<&str> = Vec::new();
        let mut orders: Vec<(Part, &String)> = Vec::new();
        for (i, a) in e.actions.iter().enumerate() {
            let part = Part::Action(i);
            match a {
                Action::Door { door, to } => {
                    wanted.push((part, door, Wants::Object));
                    if matches!(to, Door::Lock | Door::Unlock) {
                        locks.push(door);
                    }
                }
                Action::GoTo { machine, .. } => wanted.push((part, machine, Wants::Machine)),
                Action::Move { object, to, .. } => {
                    wanted.push((part, object, Wants::Movable));
                    wanted.push((part, to, Wants::Spot));
                }
                Action::Spawn { squads } => {
                    for s in squads {
                        wanted.push((part, &s.squad, Wants::Slot));
                        wanted.push((part, &s.at, Wants::SquadPlace));
                    }
                }
                Action::DropShip { squad: s } => {
                    wanted.push((part, &s.squad, Wants::Slot));
                    wanted.push((part, &s.at, Wants::SquadPlace));
                }
                Action::SpawnSquad { squad, order } => {
                    wanted.push((part, squad, Wants::LevelSquad));
                    orders.extend(order.as_ref().map(|o| (part, o)));
                }
                Action::Order { squad, order } => {
                    wanted.push((part, squad, Wants::Squad));
                    orders.push((part, order));
                }
                Action::PlaySound { at: Some(at), .. } => wanted.push((part, at, Wants::Spot)),
                Action::Remove { what } => wanted.push((part, what, Wants::Removable)),
                Action::Damage { object, .. } => wanted.push((part, object, Wants::Object)),
                _ => {}
            }
        }
        for (part, name, wants) in wanted {
            if let Err(problem) = self.thing(name, wants, level) {
                found.push((part, problem));
            }
        }
        // One that is no name at all is said with the list's own.
        let lost = |o: &&String| caps::ai_name_fault(o).is_none() && !level.has_order(o);
        found.extend(orders.into_iter().filter(|(_, o)| lost(o)).map(|(part, o)| (part, Problem::NoOrder(o.clone()))));
        for door in locks {
            if let Some(t) = self.names.thing(door) {
                self.names.locked.insert(t.word.clone());
            }
        }
    }

    /// Declares the things of the level that only `e`'s lines of script use,
    /// by the words the block gives their names. A row that a person turned
    /// into script, with a remark or a change of its own, keeps the thing it
    /// was about.
    fn collect_scripts(&mut self, e: &Event, level: &dyn Resolver, found: &mut Found) {
        let conditions = e.conditions.iter().enumerate().filter_map(|(i, c)| match c {
            Condition::Script { test } => Some((Part::Condition(i), test)),
            _ => None,
        });
        let actions = e.actions.iter().enumerate().filter_map(|(i, a)| match a {
            Action::Script { lines } => Some((Part::Action(i), lines)),
            _ => None,
        });
        for (part, lines) in conditions.chain(actions) {
            let used = used(lines);
            for name in level.names() {
                if self.names.thing(&name).is_some() {
                    continue;
                }
                // A line finds a squad of the level's own by itself.
                let Some(thing) = level.find(&name).filter(|t| t.kind != Kind::LevelSquad) else { continue };
                let own = self.base.labels.iter().find(|(text, ..)| *text == thing.label).map(|(_, w, _)| w.clone());
                let word = own.unwrap_or_else(|| self.words.word(&name, otherwise(thing.kind)));
                if used.contains(word.as_str())
                    && let Err(problem) = self.thing(&name, Wants::Any, level)
                {
                    found.push((part, problem));
                }
            }
            for word in words(lines).into_iter().filter_map(|w| w.strip_suffix(LOCKED)) {
                if self.names.thing_at(word).is_some() {
                    self.names.locked.insert(word.to_string());
                }
            }
        }
    }

    fn thing(&mut self, name: &str, wants: Wants, level: &dyn Resolver) -> Result<(), Problem> {
        let fits = |kind: Kind| {
            if wants.takes(kind) {
                Ok(())
            } else if matches!((wants, kind), (Wants::Movable, Kind::Machine)) {
                Err(Problem::GoTo { name: name.into() })
            } else {
                Err(Problem::WrongKind { name: name.into(), is: kind.words(), wants: wants.words() })
            }
        };
        if let Some(t) = self.names.thing(name) {
            return fits(t.kind);
        }
        let Some(thing) = level.find(name) else {
            if let Some(why) = level.why_not(name) {
                return Err(Problem::OutOfReach { name: name.into(), why });
            }
            let near = level.names().into_iter().find(|n| n.trim().eq_ignore_ascii_case(name.trim()));
            return Err(Problem::Unknown { name: name.into(), near });
        };
        fits(thing.kind)?;
        one_line(name)?;
        let shown = |word: &str| format!("// {} {word} {}", thing.kind.word(), quote(name));
        let (word, decl) = if let Kind::Squad(slot) = thing.kind {
            if slot > 15 {
                return Err(Problem::Slot { name: name.into(), slot });
            }
            let word = self.words.take(name, otherwise(thing.kind));
            let decl = format!("const {word} = {slot} {}", shown(&word));
            (word, decl)
        } else if thing.kind == Kind::LevelSquad {
            ai_name(name)?;
            let word = self.words.take(name, otherwise(thing.kind));
            let decl = shown(&word);
            (word, decl)
        } else {
            let label = &thing.label;
            if label.is_empty() || label.len() > ir::MAX_LABEL_BYTES || !label.chars().all(ir::label_char) {
                return Err(Problem::BadLabel { name: name.into(), label: label.clone() });
            }
            // The script may have a label of its own for the thing.
            let base = self.base.labels.iter().find(|(text, ..)| text == label);
            if let Some((_, word, kind)) = base.cloned() {
                // The language has one word for an object and a machine.
                let same = kind == thing.kind || (kind, thing.kind) == (Kind::Object, Kind::Machine);
                if !same {
                    return Err(Problem::Text("the script has a label of this text for another kind of thing"));
                }
                if let Some(other) = self.names.thing_at(&word) {
                    return Err(Problem::SameLabel { name: name.into(), other: other.name.clone() });
                }
                let decl = shown(&word);
                (word, decl)
            } else {
                let text = format!("= {} //", quote(label));
                if let Some(at) = self.decls.iter().position(|d| d.contains(&text)) {
                    let other = self.names.things.get(at).map(|t| t.name.clone()).unwrap_or_default();
                    return Err(Problem::SameLabel { name: name.into(), other });
                }
                let word = self.words.take(name, otherwise(thing.kind));
                let kind = match thing.kind {
                    Kind::Area => "zone",
                    Kind::SquadPlace => "objects",
                    Kind::Object | Kind::Machine | Kind::Squad(_) | Kind::LevelSquad => "object",
                };
                let decl = format!("label {word}: {kind} = {} {}", quote(label), shown(&word));
                (word, decl)
            }
        };
        self.decls.push(decl);
        self.names.things.push(Named { name: name.into(), word, kind: thing.kind, label: thing.label });
        Ok(())
    }
}

// ---- what a list may hold ----

fn check_event(e: &Event, list: &EventList, at: usize, found: &mut Found) {
    let units = e.name.chars().count();
    if e.name.trim().is_empty() || units > MAX_NAME {
        found.push((Part::Event, Problem::Name));
    } else if let Err(p) = one_line(&e.name) {
        found.push((Part::Event, p));
    }
    if list.events[..at].iter().any(|o| o.name == e.name) {
        found.push((Part::Event, Problem::NameTwice));
    }
    if e.actions.is_empty() {
        found.push((Part::Event, Problem::NoActions));
    }
    if let Err(p) = check_trigger(&e.when, list) {
        found.push((Part::Trigger, p));
    }
    for (i, c) in e.conditions.iter().enumerate() {
        if let Err(p) = check_condition(c, e, list) {
            found.push((Part::Condition(i), p));
        }
    }
    for (i, a) in e.actions.iter().enumerate() {
        if let Err(p) = check_action(a, e, list) {
            found.push((Part::Action(i), p));
        }
    }
}

fn range(what: &'static str, value: impl Into<i64>, lo: i64, hi: i64) -> Result<(), Problem> {
    let value = value.into();
    if (lo..=hi).contains(&value) { Ok(()) } else { Err(Problem::Range { what, value, lo, hi }) }
}

fn team(t: u8) -> Result<(), Problem> {
    range("the team", t, 0, 7)
}

/// Text that fits on one line of the source.
fn one_line(s: &str) -> Result<(), Problem> {
    if s.chars().any(char::is_control) {
        return Err(Problem::Text("a name or a text is one line, with no control characters"));
    }
    Ok(())
}

/// The name of one of the level's squads or orders, as `level_squad` and
/// `order_squad` take it.
fn ai_name(s: &str) -> Result<(), Problem> {
    match caps::ai_name_fault(s) {
        None => Ok(()),
        Some(_) => Err(Problem::Text("the name of a squad or an order is 1 to 31 characters")),
    }
}

/// Text a player reads.
fn text(s: &str) -> Result<(), Problem> {
    one_line(s)?;
    if s.trim().is_empty() {
        return Err(Problem::Text("the text is empty"));
    }
    if s.len() > ir::MAX_TEXT_BYTES {
        return Err(Problem::Text("the text is longer than 128 bytes"));
    }
    Ok(())
}

/// A tag path or a kit class.
fn path(s: &str) -> Result<(), Problem> {
    one_line(s)?;
    if s.is_empty() || s.len() > ir::MAX_TAG_BYTES {
        return Err(Problem::Text("the path is empty or longer than 256 bytes"));
    }
    Ok(())
}

fn check_trigger(t: &Trigger, list: &EventList) -> Result<(), Problem> {
    match t {
        Trigger::Enters { who: Who::Team(t), .. }
        | Trigger::Leaves { who: Who::Team(t), .. }
        | Trigger::Pressed { team: Some(t), .. } => team(*t),
        Trigger::SquadBelow { count, .. } => range("the count", *count, 1, ACTORS),
        Trigger::Timer { after } => range("the time", after.0, 1, i64::from(i32::MAX)),
        Trigger::ObjectiveSet { text: objective } => {
            text(objective)?;
            // A line of script may be what sets it: the row, with a remark.
            let sets = |a: &Action| match a {
                Action::Objective { text, .. } => text == objective,
                Action::Script { lines } => {
                    lines.contains(&quote(objective)) && words(lines).iter().any(|w| w.ends_with(SET))
                }
                _ => false,
            };
            if list.events.iter().flat_map(|e| &e.actions).any(sets) {
                Ok(())
            } else {
                Err(Problem::NeverSet(objective.clone()))
            }
        }
        _ => Ok(()),
    }
}

fn check_condition(c: &Condition, e: &Event, list: &EventList) -> Result<(), Problem> {
    match c {
        Condition::SquadBelow { count, .. } | Condition::SquadAtLeast { count, .. } => {
            range("the count", *count, 1, ACTORS)
        }
        Condition::PlayersIn { at_least, .. } => range("the count", *at_least, 1, 16),
        Condition::Chance { percent } => range("the chance", *percent, 1, 99),
        Condition::Happened { event } | Condition::NotHappened { event } => {
            if *event == e.name {
                Err(Problem::Itself)
            } else if list.events.iter().any(|o| o.name == *event) {
                Ok(())
            } else {
                Err(Problem::UnknownEvent(event.clone()))
            }
        }
        Condition::Script { test } => {
            let one = !test.trim().is_empty() && !test.chars().any(char::is_control) && !test.contains("//");
            if one && balanced(test) {
                Ok(())
            } else {
                Err(Problem::Text("a test is one line of rules source with no comment, its brackets paired"))
            }
        }
        Condition::Standing { .. } => Ok(()),
    }
}

fn check_action(a: &Action, e: &Event, list: &EventList) -> Result<(), Problem> {
    match a {
        Action::Start { event, after } => {
            range("the time", after.0, 0, i64::from(i32::MAX))?;
            match list.events.iter().find(|o| o.name == *event) {
                None => Err(Problem::UnknownEvent(event.clone())),
                Some(o) if o.when != Trigger::Started => Err(Problem::NotStarted(event.clone())),
                Some(_) if *event == e.name && after.is_zero() => {
                    Err(Problem::Text("an event that starts itself again needs a time to wait"))
                }
                Some(_) => Ok(()),
            }
        }
        Action::Wait { time } => range("the time", time.0, 1, i64::from(i32::MAX)),
        Action::Move { over, .. } => range("the time", over.0, 0, i64::from(i32::MAX)),
        Action::GoTo { percent, .. } => range("the way along", *percent, 0, 100),
        Action::Spawn { squads } => {
            if squads.is_empty() {
                return Err(Problem::Text("a wave needs a squad"));
            }
            squads.iter().try_for_each(placing)?;
            range("the wave's count", squads.iter().map(|p| i64::from(p.count)).sum::<i64>(), 1, ACTORS)
        }
        Action::DropShip { squad } => placing(squad),
        Action::SpawnSquad { order, .. } => order.as_deref().map_or(Ok(()), ai_name),
        Action::Order { order, .. } => ai_name(order),
        Action::PlayMusic { track } => path(track),
        Action::PlaySound { sound, .. } => path(sound),
        Action::Message { to, text: t } => {
            text(t)?;
            match to {
                Audience::Team(t) => team(*t),
                Audience::Player | Audience::TheirTeam if !e.when.gives_player() => Err(Problem::NoPlayer),
                _ => Ok(()),
            }
        }
        Action::Title { text: t } => {
            text(t)?;
            if t.encode_utf16().count() > crate::show::TITLE_UNITS {
                return Err(Problem::Text("a title is at most 62 characters"));
            }
            Ok(())
        }
        Action::Objective { team: to, text: t } => {
            text(t)?;
            to.map_or(Ok(()), team)
        }
        Action::Damage { percent, .. } => range("the damage", *percent, 1, 100),
        Action::Cinematic { name } => match crate::show::cinematic_fault(name) {
            None => Ok(()),
            Some(_) => Err(Problem::Text(
                "a cinematic's name is 1 to 31 letters, digits, _ and -, and starts with a letter",
            )),
        },
        Action::TimeOfDay { hour, pace } => {
            range("the hour", hour.0 / fixed::ONE, 0, 24)?;
            if hour.0 < 0 || hour.0 > DAY {
                return Err(Problem::Range { what: "the hour", value: i64::from(hour.0 / fixed::ONE), lo: 0, hi: 24 });
            }
            if pace.0.abs() > MAX_SPEED {
                let value = i64::from(pace.0 / fixed::ONE);
                return Err(Problem::Range { what: "the pace", value, lo: -60, hi: 60 });
            }
            Ok(())
        }
        Action::Script { lines } => script(lines),
        Action::Door { .. }
        | Action::StopMusic
        | Action::Checkpoint
        | Action::Remove { .. }
        | Action::ResetTimeOfDay => Ok(()),
    }
}

fn placing(p: &Placing) -> Result<(), Problem> {
    path(&p.class)?;
    range("the count", p.count, 1, ACTORS)
}

fn script(lines: &str) -> Result<(), Problem> {
    if lines.trim().is_empty() {
        return Err(Problem::Text("the script is empty"));
    }
    if lines.chars().any(|c| c.is_control() && c != '\n') {
        return Err(Problem::Text("the script has a control character"));
    }
    if !balanced(lines) {
        return Err(Problem::Text("the script's braces do not pair up"));
    }
    let ours = |l: &str| l.starts_with(EVENT) || [SCRIPT, SCRIPT_END, BLOCK_START, BLOCK_END].contains(&l);
    if lines.lines().any(|l| ours(l.trim())) {
        return Err(Problem::Text("the script has a comment the events block keeps for itself"));
    }
    Ok(())
}

/// Whether every bracket of `src` closes, and none closes before it opens.
pub(super) fn balanced(src: &str) -> bool {
    let mut depth = 0i32;
    for l in src.lines() {
        let (low, after) = braces(l);
        if depth + low < 0 {
            return false;
        }
        depth += after;
    }
    depth == 0
}

/// How far a line's brackets go down from where it starts, at the lowest,
/// and where they end.
pub(super) fn braces(line: &str) -> (i32, i32) {
    let (mut low, mut depth) = (0, 0);
    for t in crate::ide::scan::scan(line) {
        match &line[t.s..t.e] {
            "{" | "(" | "[" => depth += 1,
            "}" | ")" | "]" => depth -= 1,
            _ => {}
        }
        low = low.min(depth);
    }
    (low, depth)
}

// ---- the code ----

/// A string literal of `s`.
pub(super) fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// A time literal: `5s`, `1.5s`, or `7t` where seconds do not come out even.
fn time(t: Ticks) -> String {
    let second = TICKS_PER_SECOND as u32;
    let tenth = second / 10;
    if t.0.is_multiple_of(second) {
        format!("{}s", t.0 / second)
    } else if t.0.is_multiple_of(tenth) {
        format!("{}.{}s", t.0 / second, t.0 % second / tenth)
    } else {
        format!("{}t", t.0)
    }
}

/// The shortest decimal the language reads back as `v`.
pub(super) fn decimal(v: Decimal) -> String {
    let raw = i64::from(v.0);
    let (sign, raw) = if raw < 0 { ("-", -raw) } else { ("", raw) };
    let one = i64::from(fixed::ONE);
    let (whole, part) = (raw / one, raw % one);
    for digits in 1..=5u32 {
        let scale = 10i64.pow(digits);
        let near = (part * scale + one / 2) / one;
        // As the lexer rounds a literal's fraction.
        if near < scale && (near * one + scale / 2) / scale == part {
            return format!("{sign}{whole}.{near:0width$}", width = digits as usize);
        }
    }
    // Five digits tell every 16.16 fraction from the next.
    format!("{sign}{whole}.{:05}", part * 100_000 / one)
}

/// Whether one of `actions` uses the player who set the event off.
fn needs_player(actions: &[Action]) -> bool {
    actions.iter().any(|a| match a {
        Action::Message { to, .. } => matches!(to, Audience::Player | Audience::TheirTeam),
        Action::Script { lines } => words(lines).contains(&"p"),
        _ => false,
    })
}

struct Code {
    lines: Vec<Line>,
    depth: usize,
}

impl Code {
    fn push(&mut self, part: Part, text: impl AsRef<str>) {
        let text = text.as_ref();
        let indent = if text.is_empty() { 0 } else { self.depth * 4 };
        self.lines.push(Line { part, text: format!("{:indent$}{text}", "") });
    }

    fn open(&mut self, part: Part, text: impl AsRef<str>) {
        self.push(part, text);
        self.depth += 1;
    }

    fn close(&mut self, part: Part) {
        self.depth -= 1;
        self.push(part, "}");
    }
}

/// The code of event `e`, whose word is `x`. Every name of the event is in
/// `names`.
pub(super) fn render(e: &Event, x: &str, names: &Names) -> Vec<Line> {
    let mut c = Code { lines: Vec::new(), depth: 0 };
    let word = |name: &str| names.thing(name).map_or("none", |t| t.word.as_str());
    let once = e.repeat != Repeat::Always;
    let tracked = once || names.asked.contains(&e.name);
    let waits = !e.delay.is_zero();
    let pauses: Vec<usize> = (0..e.actions.len()).filter(|&i| matches!(e.actions[i], Action::Wait { .. })).collect();
    // What happens in a handler of its own, where the player is only known
    // by what the event kept.
    let later = if waits { 0 } else { pauses.first().copied().unwrap_or(e.actions.len()) };
    let who = e.when.gives_player() && needs_player(&e.actions[later..]);
    let clock = match &e.when {
        Trigger::Timer { after } => Some(*after),
        _ => None,
    };
    // The test a poll makes each tick, for a trigger the game tells no
    // script of.
    let poll = match &e.when {
        Trigger::SquadBelow { squad, count } => Some(format!("squad_alive({}) >= {count}", squad_of(squad, names))),
        Trigger::Destroyed { object } => Some(format!("object_health({}) > 0.0", word(object))),
        _ => None,
    };

    if tracked {
        c.push(Part::Event, format!("global var {x}{DONE}: bool = false"));
    }
    if waits {
        c.push(Part::Event, format!("global var {x}{WAIT}: timer"));
    }
    for (n, i) in pauses.iter().enumerate() {
        c.push(Part::Action(*i), format!("global var {x}{THEN}{}: timer", n + 1));
    }
    if who {
        c.push(Part::Event, format!("global var {x}{WHO}: player? = none"));
    }
    if poll.is_some() {
        c.push(Part::Event, format!("global var {x}{UP}: bool = false"));
    }
    if clock.is_some() {
        c.push(Part::Event, format!("global var {x}{CLOCK}: timer"));
    }
    let mut round = Vec::new();
    if e.repeat == Repeat::OnceARound {
        round.push(format!("{x}{DONE} = false"));
    }
    if waits {
        round.push(format!("{x}{WAIT} = 0s"));
    }
    round.extend((1..=pauses.len()).map(|n| format!("{x}{THEN}{n} = 0s")));
    if let Some(after) = clock {
        round.push(format!("{x}{CLOCK} = {}", time(after)));
    }
    if !round.is_empty() {
        c.push(Part::Event, format!("on round_start {{ {} }}", round.join("; ")));
    }

    let mut lead = None;
    let mut terms: Vec<(Part, String)> = Vec::new();
    match &e.when {
        Trigger::Enters { area, who } | Trigger::Leaves { area, who } => {
            let event = if matches!(e.when, Trigger::Enters { .. }) { "enter" } else { "leave" };
            c.open(Part::Trigger, format!("on {event}({}, o) {{", word(area)));
            match who {
                Who::Players => lead = Some("let p = player_of(o)".to_string()),
                Who::Team(t) => {
                    lead = Some("let p = player_of(o)".to_string());
                    terms.push((Part::Trigger, format!("p.team == team {t}")));
                }
                Who::Anything => {}
                Who::Object(o) => terms.push((Part::Trigger, format!("o is {}", word(o)))),
            }
        }
        Trigger::SquadDown { squad } => {
            c.open(Part::Trigger, "on squad_dead(s) {");
            terms.push((Part::Trigger, format!("s == {}", squad_of(squad, names))));
        }
        Trigger::Pressed { switch, team } => {
            c.open(Part::Trigger, format!("on press(p, {}) {{", word(switch)));
            if let Some(t) = team {
                terms.push((Part::Trigger, format!("p.team == team {t}")));
            }
        }
        Trigger::Timer { after } => {
            c.open(Part::Trigger, format!("on timer({x}{CLOCK}) {{"));
            if !once {
                c.push(Part::Trigger, format!("{x}{CLOCK} = {}", time(*after)));
            }
        }
        Trigger::ObjectiveSet { text } => {
            c.open(Part::Trigger, format!("on timer({}{SET}) {{", names.objective(text).unwrap_or("none")));
        }
        Trigger::RoundStart => c.open(Part::Trigger, "on round_start {"),
        Trigger::Started => c.open(Part::Trigger, format!("on timer({x}{START}) {{")),
        Trigger::SquadBelow { .. } | Trigger::Destroyed { .. } => {
            c.open(Part::Trigger, "on tick {");
            c.open(Part::Trigger, format!("if {} {{", poll.as_deref().unwrap_or("false")));
            c.push(Part::Trigger, format!("{x}{UP} = true"));
            c.depth -= 1;
            c.open(Part::Trigger, format!("}} else if {x}{UP} {{"));
            c.push(Part::Trigger, format!("{x}{UP} = false"));
        }
    }
    if once {
        terms.push((Part::Event, format!("not {x}{DONE}")));
    }
    if waits {
        terms.push((Part::Event, format!("{x}{WAIT} == 0s")));
    }
    terms.extend((1..=pauses.len()).map(|n| (Part::Event, format!("{x}{THEN}{n} == 0s"))));
    for (i, condition) in e.conditions.iter().enumerate() {
        terms.push((Part::Condition(i), test(condition, names)));
    }

    // One test, a line for each condition past the first so that an error
    // in one is an error at that one.
    let tested = lead.is_some() || !terms.is_empty();
    if tested {
        let mut parts = Vec::new();
        parts.extend(lead.map(|l| (Part::Trigger, l)));
        parts.extend(terms);
        let last = parts.len() - 1;
        let mut held = String::from("if ");
        for (i, (part, text)) in parts.iter().enumerate() {
            held.push_str(text);
            let own_line = matches!(parts.get(i + 1), Some((Part::Condition(_), _)));
            if i == last {
                held.push_str(" {");
                c.push(*part, std::mem::take(&mut held));
            } else if own_line {
                held.push_str(" and");
                c.push(*part, std::mem::replace(&mut held, "    ".into()));
            } else {
                held.push_str(" and ");
            }
        }
        c.depth += 1;
    }

    if who {
        c.push(Part::Event, format!("{x}{WHO} = p"));
    }
    if waits {
        c.push(Part::Event, format!("{x}{WAIT} = {}", time(e.delay)));
        on_wait(&mut c, Part::Event, x, WAIT, who);
    }
    actions(&mut c, e, x, tracked, who, names);
    while c.depth > 0 {
        c.close(Part::Event);
    }
    c.lines
}

/// Ends the handler, and opens the one that goes on when `x`'s timer
/// `timer` has run out.
fn on_wait(c: &mut Code, part: Part, x: &str, timer: &str, who: bool) {
    while c.depth > 0 {
        c.close(part);
    }
    c.open(part, format!("on timer({x}{timer}) {{"));
    if who {
        c.open(part, format!("if let p = {x}{WHO} {{"));
    }
}

fn actions(c: &mut Code, e: &Event, x: &str, tracked: bool, who: bool, names: &Names) {
    if tracked {
        c.push(Part::Event, format!("{x}{DONE} = true"));
    }
    let mut pauses = 0;
    for (i, a) in e.actions.iter().enumerate() {
        let part = Part::Action(i);
        if let Action::Wait { time: t } = a {
            pauses += 1;
            let timer = format!("{THEN}{pauses}");
            c.push(part, format!("{x}{timer} = {}", time(*t)));
            on_wait(c, part, x, &timer, who);
            continue;
        }
        let Action::Script { lines } = a else {
            c.push(part, action(a, names));
            continue;
        };
        let lines: Vec<&str> = lines.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        // A line that would read back as something else says what it is.
        let plain = match lines[..] {
            [one] => {
                words(one).first() != Some(&"if") && matches!(read_action(one, names), Action::Script { .. })
            }
            _ => false,
        };
        if !plain {
            c.push(part, SCRIPT);
        }
        let depth = c.depth;
        for l in &lines {
            let (low, after) = braces(l);
            c.depth = c.depth.saturating_add_signed(low as isize);
            c.push(part, l);
            c.depth = c.depth.saturating_add_signed((after - low) as isize);
        }
        c.depth = depth;
        if !plain {
            c.push(part, SCRIPT_END);
        }
    }
}

fn test(c: &Condition, names: &Names) -> String {
    let word = |name: &str| names.thing(name).map_or("none", |t| t.word.as_str());
    let event = |name: &str| names.event(name).unwrap_or("none").to_string();
    match c {
        Condition::SquadBelow { squad, count } => format!("squad_alive({}) < {count}", squad_of(squad, names)),
        Condition::SquadAtLeast { squad, count } => format!("squad_alive({}) >= {count}", squad_of(squad, names)),
        Condition::PlayersIn { area, at_least } => {
            format!("count(players one where inside(one, {})) >= {at_least}", word(area))
        }
        Condition::Standing { object } => format!("object_health({}) > 0.0", word(object)),
        Condition::Happened { event: e } => format!("{}{DONE}", event(e)),
        Condition::NotHappened { event: e } => format!("not {}{DONE}", event(e)),
        Condition::Chance { percent } => format!("random(100) < {percent}"),
        Condition::Script { test } => format!("({})", test.trim()),
    }
}

/// A squad as the language says it: one of the kit's by its slot's word, one
/// of the level's own by its name.
fn squad_of(name: &str, names: &Names) -> String {
    match names.thing(name) {
        Some(Named { kind: Kind::LevelSquad, .. }) => format!("level_squad({})", quote(name)),
        t => format!("squad({})", t.map_or("none", |t| t.word.as_str())),
    }
}

/// A squad placed by `call`, `place_squad` or `drop_squad`.
fn placed(call: &str, p: &Placing, names: &Names) -> String {
    let word = |name: &str| names.thing(name).map_or("none", |t| t.word.as_str());
    format!("{call}(squad({}), {}, {}, {})", word(&p.squad), quote(&p.class), p.count, word(&p.at))
}

/// So many in a hundred, as the language's part of one.
fn part_of(percent: u8) -> String {
    decimal(Decimal::from(f64::from(percent) / 100.0))
}

/// The one line of an action that is not a script.
pub(super) fn action(a: &Action, names: &Names) -> String {
    let word = |name: &str| names.thing(name).map_or("none", |t| t.word.as_str());
    match a {
        Action::Door { door, to } => {
            let d = word(door);
            match to {
                Door::Open if names.locked.contains(d) => format!("if not {d}{LOCKED} {{ set_open({d}, true) }}"),
                Door::Open => format!("set_open({d}, true)"),
                Door::Close => format!("set_open({d}, false)"),
                Door::Lock => format!("set_open({d}, false); set_locked({d}, true); {d}{LOCKED} = true"),
                Door::Unlock => format!("set_locked({d}, false); {d}{LOCKED} = false"),
            }
        }
        Action::GoTo { machine, percent } => format!("set_position({}, {})", word(machine), part_of(*percent)),
        Action::Move { object, to, over } => format!("move_to({}, {}, {})", word(object), word(to), time(*over)),
        Action::Spawn { squads } => {
            squads.iter().map(|p| placed("place_squad", p, names)).collect::<Vec<_>>().join("; ")
        }
        Action::DropShip { squad } => placed("drop_squad", squad, names),
        Action::PlayMusic { track } => format!("music({})", quote(track)),
        Action::StopMusic => "music_stop()".into(),
        Action::PlaySound { sound, at: None } => format!("sound_to_all({})", quote(sound)),
        Action::PlaySound { sound, at: Some(at) } => format!("sound_at({}, {})", quote(sound), word(at)),
        Action::Message { to, text } => {
            let to = match to {
                Audience::All => "all".to_string(),
                Audience::Team(t) => format!("team {t}"),
                Audience::Player => "p".into(),
                Audience::TheirTeam => "p.team".into(),
            };
            format!("message({to}, {})", quote(text))
        }
        Action::Title { text } => format!("title({})", quote(text)),
        Action::Objective { team, text } => {
            let q = quote(text);
            let say = match team {
                Some(t) => format!("objective(team {t}, {q})"),
                None => format!("for each teams t {{ objective(t, {q}) }}"),
            };
            match names.objective(text) {
                Some(w) => format!("{say}; {w}{SET} = 1t"),
                None => say,
            }
        }
        Action::Checkpoint => "set_checkpoint()".into(),
        Action::Damage { object, percent } => {
            format!("damage({}, {})", word(object), part_of(*percent))
        }
        Action::Remove { what } => match names.thing(what) {
            Some(t) if t.kind.is_squad() => format!("erase_squad({})", squad_of(what, names)),
            _ => format!("delete({})", word(what)),
        },
        Action::SpawnSquad { squad, order } => {
            let squad = squad_of(squad, names);
            match order {
                Some(o) => format!("spawn_squad({squad}); order_squad({squad}, {})", quote(o)),
                None => format!("spawn_squad({squad})"),
            }
        }
        Action::Order { squad, order } => format!("order_squad({}, {})", squad_of(squad, names), quote(order)),
        Action::Cinematic { name } => format!("play_cinematic({})", quote(name)),
        Action::TimeOfDay { hour, pace } => format!("set_time_of_day({}, {})", decimal(*hour), decimal(*pace)),
        Action::ResetTimeOfDay => "reset_time_of_day()".into(),
        Action::Start { event, after } => {
            let after = if after.is_zero() { Ticks(1) } else { *after };
            format!("{}{START} = {}", names.event(event).unwrap_or("none"), time(after))
        }
        // `actions` writes it: a wait is where a handler ends.
        Action::Wait { .. } => String::new(),
        Action::Script { lines } => lines.clone(),
    }
}
