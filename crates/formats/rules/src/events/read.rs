//! The events block of a script, read back as the list.
//!
//! The reader knows the shapes [`super::write`] writes. It then writes each
//! event again from what it read and holds that to the source token by
//! token, so a change it did not understand is a finding and never a loss.

use std::collections::BTreeMap;

use super::names::{CLOCK, DONE, LOCKED, Named, Names, SET, START, THEN, WAIT, WHO, Words, otherwise};
use super::write::{Base, Line, action, braces, render};
use super::{
    Action, Audience, Condition, Decimal, Door, Event, EventList, Finding, Kind, Part, Placing, Problem, Repeat,
    Thing, Ticks, Trigger, Who,
};
use crate::ide::scan::{K, scan, words};
use crate::lang::lex::{self, Tok};
use crate::ty::fixed;

/// The first and last lines of the block.
pub(super) const BLOCK_START: &str = "// ---- events ----";
pub(super) const BLOCK_END: &str = "// ---- end of events ----";
/// Round the lines of a script action that would read as something else.
pub(super) const SCRIPT: &str = "// script";
pub(super) const SCRIPT_END: &str = "// script end";
/// Before the name of an event.
pub(super) const EVENT: &str = "// event ";

/// A script taken apart: its events, and everything round them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    /// The script without its events block, which [`super::write`] takes.
    pub base: String,
    pub list: EventList,
    /// What each name of the list was when the block was written, for
    /// [`super::Known`].
    pub things: BTreeMap<String, Thing>,
}

/// The lines of the block, without its first and last.
pub(super) struct Block<'a> {
    /// The source line, from 1, of the first of them.
    first: u32,
    lines: Vec<&'a str>,
    /// Whether the end line is there.
    pub ended: bool,
}

/// The script round the block, and the block when there is one.
pub(super) fn split(source: &str) -> (String, Option<Block<'_>>) {
    let lines: Vec<&str> = source.lines().collect();
    let Some(start) = lines.iter().position(|l| l.trim() == BLOCK_START) else {
        return (source.to_string(), None);
    };
    let end = lines.iter().position(|l| l.trim() == BLOCK_END).filter(|e| *e > start);
    let mut base = lines[..start].join("\n").trim_end().to_string();
    if !base.is_empty() {
        base.push('\n');
    }
    let after = end.map(|e| lines[e + 1..].join("\n")).unwrap_or_default();
    if !after.trim().is_empty() {
        if !base.is_empty() {
            base.push('\n');
        }
        base.push_str(after.trim_matches('\n').trim_end());
        base.push('\n');
    }
    let block = Block {
        first: start as u32 + 2,
        lines: lines[start + 1..end.unwrap_or(lines.len())].to_vec(),
        ended: end.is_some(),
    };
    (base, Some(block))
}

/// A line of the block, trimmed, and its number in the source.
type Src<'a> = (u32, &'a str);

fn at_line(event: Option<(usize, &str)>, part: Part, problem: Problem) -> Finding {
    Finding {
        event: event.map(|(i, _)| i),
        name: event.map(|(_, name)| name.to_string()).unwrap_or_default(),
        part,
        problem,
    }
}

/// The lines a script's events are written in, marks and all, as they
/// stand. Two scripts with the same block have the same events, whatever
/// else they hold.
pub fn block(source: &str) -> Option<&str> {
    let mut at = 0;
    let mut start = None;
    for line in source.split_inclusive('\n') {
        let from = at;
        at += line.len();
        match (start, line.trim()) {
            (None, BLOCK_START) => start = Some(from),
            (Some(from), BLOCK_END) => return Some(&source[from..at]),
            _ => {}
        }
    }
    start.map(|from| &source[from..])
}

/// Reads the events of a script. A script with no block has none; a block
/// the list cannot show in full is refused, with a finding at each event
/// that is in the way.
pub fn read(source: &str) -> Result<Script, Vec<Finding>> {
    let (base, block) = split(source);
    let Some(block) = block else {
        return Ok(Script { base, list: EventList::default(), things: BTreeMap::new() });
    };
    if !block.ended {
        return Err(vec![at_line(None, Part::Event, Problem::NoEnd)]);
    }
    let lines: Vec<Src> = (block.first..)
        .zip(block.lines.iter().map(|l| l.trim()))
        .filter(|(_, l)| !l.is_empty())
        .collect();
    let heads: Vec<usize> = lines.iter().enumerate().filter(|(_, (_, l))| l.starts_with(EVENT)).map(|(i, _)| i).collect();
    let mut findings = Vec::new();
    let mut names = Names::default();
    let mut declared = Vec::new();
    for &(line, text) in &lines[..heads.first().copied().unwrap_or(lines.len())] {
        match declaration(text, &mut names) {
            Ok(Some(word)) => declared.push((line, word)),
            Ok(None) => {}
            Err(true) => findings.push(at_line(None, Part::Event, Problem::Changed { line })),
            Err(false) => findings.push(at_line(None, Part::Event, Problem::Stray { line })),
        }
    }

    // Every event's word first: one may ask about a later one.
    let mut bodies: Vec<(u32, &[Src])> = Vec::new();
    for (i, &head) in heads.iter().enumerate() {
        let (line, text) = lines[head];
        let Some((_, word, name)) = mark(text).filter(|(kind, ..)| kind == "event") else {
            findings.push(at_line(None, Part::Event, Problem::Changed { line }));
            continue;
        };
        let body = &lines[head + 1..heads.get(i + 1).copied().unwrap_or(lines.len())];
        // Written for an event that happens each time only when another
        // asks about it.
        if body.iter().any(|(_, l)| is_done(l, &word)) {
            names.asked.insert(name.clone());
        }
        names.events.push((name, word));
        bodies.push((line, body));
    }

    let mut list = EventList::default();
    for (i, (head, body)) in bodies.iter().enumerate() {
        let (name, word) = (names.events[i].0.as_str(), names.events[i].1.as_str());
        let mut reader = Reader { lines: body, at: 0, head: *head, word, names: &names, loose: false };
        match reader.event(name) {
            Ok(event) => {
                let code = render(&event, word, &names);
                match differs(body, &code, reader.loose) {
                    None => list.events.push(event),
                    Some((line, part)) => {
                        let line = line.unwrap_or(*head);
                        findings.push(at_line(Some((i, name)), part, Problem::Changed { line }));
                    }
                }
            }
            Err(line) => findings.push(at_line(Some((i, name)), Part::Event, Problem::Changed { line })),
        }
    }
    if findings.is_empty() {
        // An event happens each time and still keeps whether it has: only a
        // condition brings that back.
        for (e, ((head, _), (_, word))) in list.events.iter().zip(bodies.iter().zip(&names.events)) {
            let about = |c: &Condition| {
                matches!(c, Condition::Happened { event } | Condition::NotHappened { event } if *event == e.name)
            };
            let kept = e.repeat != Repeat::Always || list.events.iter().flat_map(|e| &e.conditions).any(about);
            if !kept {
                declared.push((*head, format!("{word}{DONE}")));
            }
        }
        findings.extend(dropped(&base, &list, &names, &declared));
    }
    if !findings.is_empty() {
        return Err(findings);
    }
    let things = things(&base, names.things);
    Ok(Script { base, list, things })
}

/// Each name with the label the source has for it. One whose label the
/// script round the block declares has only its word in the block.
fn things(base: &str, named: Vec<Named>) -> BTreeMap<String, Thing> {
    let own = Base::of(base).labels;
    let of_word = |word: &str| own.iter().find(|(_, w, _)| w == word).map(|(text, ..)| text.clone());
    named
        .into_iter()
        .map(|t| {
            let label = if t.label.is_empty() { of_word(&t.word).unwrap_or_default() } else { t.label };
            (t.name, Thing { kind: t.kind, label })
        })
        .collect()
}

/// Whether `line` declares the word an event remembers having happened by.
fn is_done(line: &str, word: &str) -> bool {
    matches!(tokens(line)[..], ["global", "var", w, ..] if w.strip_suffix(DONE) == Some(word))
}

/// A word the block declares that no row of the list needs, while a line of
/// script uses it, and that writing the list again would take away. The
/// writer finds a thing of the level by the word its name makes, so only a
/// word its name does not make is gone.
fn dropped(base: &str, list: &EventList, names: &Names, declared: &[(u32, String)]) -> Vec<Finding> {
    let mut used: Vec<&str> = Vec::new();
    for e in &list.events {
        for a in &e.actions {
            if let Action::Script { lines } = a {
                used.extend(words(lines));
            }
        }
        for c in &e.conditions {
            if let Condition::Script { test } = c {
                used.extend(words(test));
            }
        }
    }
    let needed = needed(list, names);
    // The words the writer will give: the rows' things first, then the ones
    // the lines of script use.
    let own = words(base);
    let mut give = Words::new(base);
    let (rows, scripts): (Vec<&Named>, Vec<&Named>) = names.things.iter().partition(|t| needed.contains(&t.word));
    let mut kept: Vec<&str> = Vec::new();
    for (t, row) in rows.into_iter().map(|t| (t, true)).chain(scripts.into_iter().map(|t| (t, false))) {
        // A label of the script's own keeps its word.
        if own.contains(&t.word.as_str()) || give.take(&t.name, otherwise(t.kind)) == t.word || row {
            kept.push(&t.word);
        }
    }
    let stays = |w: &String| needed.contains(w) || kept.contains(&w.strip_suffix(LOCKED).unwrap_or(w));
    let gone = declared.iter().filter(|(_, w)| used.contains(&w.as_str()) && !stays(w));
    gone.map(|(line, _)| at_line(None, Part::Event, Problem::Changed { line: *line })).collect()
}

/// The words the rows of `list` make the block declare.
fn needed(list: &EventList, names: &Names) -> Vec<String> {
    let mut out = Vec::new();
    let mut thing = |name: &str| {
        if let Some(t) = names.thing(name) {
            out.push(t.word.clone());
        }
    };
    for e in &list.events {
        match &e.when {
            Trigger::Enters { area, who } | Trigger::Leaves { area, who } => {
                thing(area);
                if let Who::Object(o) = who {
                    thing(o);
                }
            }
            Trigger::SquadDown { squad } | Trigger::SquadBelow { squad, .. } => thing(squad),
            Trigger::Pressed { switch, .. } => thing(switch),
            Trigger::Destroyed { object } => thing(object),
            Trigger::Timer { .. } | Trigger::ObjectiveSet { .. } | Trigger::RoundStart | Trigger::Started => {}
        }
        for c in &e.conditions {
            match c {
                Condition::SquadBelow { squad: n, .. }
                | Condition::SquadAtLeast { squad: n, .. }
                | Condition::PlayersIn { area: n, .. }
                | Condition::Standing { object: n } => thing(n),
                _ => {}
            }
        }
        for a in &e.actions {
            match a {
                Action::Door { door: n, .. }
                | Action::GoTo { machine: n, .. }
                | Action::Remove { what: n }
                | Action::Damage { object: n, .. }
                | Action::PlaySound { at: Some(n), .. } => thing(n),
                Action::Move { object, to, .. } => {
                    thing(object);
                    thing(to);
                }
                Action::Spawn { squads } => {
                    for s in squads {
                        thing(&s.squad);
                        thing(&s.at);
                    }
                }
                Action::DropShip { squad } => {
                    thing(&squad.squad);
                    thing(&squad.at);
                }
                Action::SpawnSquad { squad, .. } | Action::Order { squad, .. } => thing(squad),
                _ => {}
            }
        }
    }
    for e in &list.events {
        if e.when == Trigger::Started {
            out.extend(names.event(&e.name).map(|w| format!("{w}{START}")));
        }
        if let Trigger::ObjectiveSet { text } = &e.when {
            out.extend(names.objective(text).map(|w| format!("{w}{SET}")));
        }
        for a in &e.actions {
            if let Action::Door { door, to: Door::Lock | Door::Unlock } = a {
                out.extend(names.thing(door).map(|t| format!("{}{LOCKED}", t.word)));
            }
        }
    }
    out
}

// ---- the declarations ----

/// The kind, word and name of a `// object gate "Main gate"` comment.
fn mark(comment: &str) -> Option<(String, String, String)> {
    let (tokens, errors) = lex::lex_tolerant(comment.strip_prefix("//")?);
    if !errors.is_empty() {
        return None;
    }
    let mut toks = tokens.into_iter().map(|t| t.tok);
    match (toks.next(), toks.next(), toks.next(), toks.next()) {
        (Some(Tok::Ident(kind)), Some(Tok::Ident(word)), Some(Tok::Str(name)), Some(Tok::Eof)) => {
            Some((kind, word, name))
        }
        _ => None,
    }
}

/// Takes in one line before the first event, and answers the word it
/// declares. An error is true for a line of the block that was changed and
/// false for one that is not the block's.
fn declaration(text: &str, names: &mut Names) -> Result<Option<String>, bool> {
    let code = tokens(text);
    match code[..] {
        ["requires", ..] => return Ok(None),
        ["global", "var", w, ":", "bool", "=", "false"] => {
            let Some(word) = w.strip_suffix(LOCKED) else { return Err(false) };
            names.locked.insert(word.to_string());
            return Ok(Some(w.to_string()));
        }
        ["on", "round_start", "{", w, "=", "false", "}"] => {
            let known = w.strip_suffix(LOCKED).is_some_and(|word| names.locked.contains(word));
            return if known { Ok(None) } else { Err(false) };
        }
        ["global", "var", w, ":", "timer"] if w.ends_with(START) => {
            names.started.insert(w.to_string());
            return Ok(Some(w.to_string()));
        }
        ["on", "round_start", "{", w, "=", "0s", "}"] if names.started.contains(w) => return Ok(None),
        _ => {}
    }
    let comment = scan(text).last().filter(|t| t.k == K::Comment).map(|t| &text[t.s..t.e]);
    let Some((kind, word, name)) = comment.and_then(mark) else { return Err(false) };
    if kind == "objective" {
        let set = format!("{word}{SET}");
        if code != ["global", "var", set.as_str(), ":", "timer"] {
            return Err(true);
        }
        names.objectives.push((name, word));
        return Ok(Some(set));
    }
    let Some(kind) = Kind::of_word(&kind) else { return Err(false) };
    let mut label = String::new();
    let kind = match (kind, &code[..]) {
        // The slot is a `u8` in the list; the writer holds it to 15.
        (Kind::Squad(_), ["const", w, "=", slot]) if *w == word => Kind::Squad(slot.parse().map_err(|_| true)?),
        (Kind::Squad(_), _) | (Kind::LevelSquad, [_, ..]) => return Err(true),
        // A label of the script's own.
        (kind, []) => kind,
        (kind, ["label", w, ":", .., text]) if *w == word => {
            label = text.trim_matches('"').to_owned();
            kind
        }
        _ => return Err(true),
    };
    names.things.push(Named { name, word: word.clone(), kind, label });
    Ok(Some(word))
}

// ---- one event ----

/// Reads the lines of one event. An error is the line it stopped at.
struct Reader<'a> {
    lines: &'a [Src<'a>],
    at: usize,
    /// The line of the event's name.
    head: u32,
    word: &'a str,
    names: &'a Names,
    /// Whether a condition was written with no brackets round it, which the
    /// writer gives it and which mean the same.
    loose: bool,
}

/// What the `if` of an event says.
#[derive(Default)]
struct Test {
    who: Option<Who>,
    squad: Option<String>,
    team: Option<u8>,
    once: bool,
    conditions: Vec<Condition>,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<&'a str> {
        self.lines.get(self.at).map(|(_, l)| *l)
    }

    fn next(&mut self) -> Result<&'a str, u32> {
        let line = self.peek().ok_or(self.line())?;
        self.at += 1;
        Ok(line)
    }

    /// The source line reading stands at, or the last one.
    fn line(&self) -> u32 {
        self.lines.get(self.at).or(self.lines.last()).map_or(self.head, |(n, _)| *n)
    }

    /// The word with one of the block's endings.
    fn own(&self, suffix: &str) -> String {
        format!("{}{suffix}", self.word)
    }

    /// Takes the next line when it sets `name`, and answers to what.
    fn sets(&mut self, name: &str) -> Option<&'a str> {
        let line = self.peek()?;
        match tokens(line)[..] {
            [w, "=", value] if w == name => {
                self.at += 1;
                Some(value)
            }
            _ => None,
        }
    }

    fn thing(&self, word: &str) -> Option<String> {
        self.names.thing_at(word).map(|t| t.name.clone())
    }

    fn event(&mut self, name: &str) -> Result<Event, u32> {
        while self.peek().is_some_and(|l| tokens(l).starts_with(&["global", "var"])) {
            self.at += 1;
        }
        let (mut a_round, mut clock) = (false, None);
        if let Some(line) = self.peek()
            && let ["on", "round_start", "{", inner @ .., "}"] = &tokens(line)[..]
        {
            for set in inner.split(|t| *t == ";") {
                match set {
                    [w, "=", "false"] if *w == self.own(DONE) => a_round = true,
                    [w, "=", t] if *w == self.own(CLOCK) => clock = ticks(t),
                    _ => {}
                }
            }
            self.at += 1;
        }

        let from = self.line();
        let (mut when, mut again) = self.trigger(clock).ok_or(from)?;
        let test = self.test(&when)?;
        match &mut when {
            Trigger::Enters { who, .. } | Trigger::Leaves { who, .. } => {
                *who = match (test.who, test.team) {
                    (Some(Who::Players), Some(t)) => Who::Team(t),
                    (Some(who), None) => who,
                    (None, None) => Who::Anything,
                    _ => return Err(from),
                };
            }
            Trigger::Pressed { team, .. } => *team = test.team,
            Trigger::SquadDown { squad } => *squad = test.squad.ok_or(from)?,
            _ => {}
        }
        if test.once {
            again = if a_round { Repeat::OnceARound } else { Repeat::Once };
        }

        let mut delay = Ticks(0);
        let (who, wait) = (self.own(WHO), self.own(WAIT));
        self.sets(&who);
        if let Some(after) = self.sets(&wait) {
            delay = ticks(after).ok_or(from)?;
            self.goes_on(&wait)?;
        }
        let done = self.own(DONE);
        self.sets(&done);
        let mut actions = Vec::new();
        let mut pauses = 0;
        while let Some(line) = self.peek()
            && !line.starts_with('}')
        {
            let timer = format!("{}{}", self.own(THEN), pauses + 1);
            let from = self.line();
            if let Some(time) = self.sets(&timer) {
                pauses += 1;
                actions.push(Action::Wait { time: ticks(time).ok_or(from)? });
                self.goes_on(&timer)?;
            } else {
                actions.push(self.action()?);
            }
        }
        while self.peek() == Some("}") {
            self.at += 1;
        }
        if self.at < self.lines.len() {
            return Err(self.line());
        }
        Ok(Event { name: name.into(), when, conditions: test.conditions, delay, repeat: again, actions })
    }

    /// The end of a handler that started `timer`, and the first lines of the
    /// one that hears it.
    fn goes_on(&mut self, timer: &str) -> Result<(), u32> {
        while self.peek() == Some("}") {
            self.at += 1;
        }
        let line = self.line();
        match tokens(self.next()?)[..] {
            ["on", "timer", "(", w, ")", "{"] if w == timer => {}
            _ => return Err(line),
        }
        if let Some(line) = self.peek()
            && let ["if", "let", "p", "=", w, "{"] = tokens(line)[..]
            && w == self.own(WHO)
        {
            self.at += 1;
        }
        Ok(())
    }

    /// The handler's first line, and a poll's four after it. What the test
    /// says about who and which squad comes later.
    fn trigger(&mut self, clock: Option<Ticks>) -> Option<(Trigger, Repeat)> {
        let line = self.next().ok()?;
        let when = match tokens(line)[..] {
            ["on", "enter", "(", area, ",", "o", ")", "{"] => {
                Trigger::Enters { area: self.thing(area)?, who: Who::Anything }
            }
            ["on", "leave", "(", area, ",", "o", ")", "{"] => {
                Trigger::Leaves { area: self.thing(area)?, who: Who::Anything }
            }
            ["on", "squad_dead", "(", "s", ")", "{"] => Trigger::SquadDown { squad: String::new() },
            ["on", "press", "(", "p", ",", switch, ")", "{"] => {
                Trigger::Pressed { switch: self.thing(switch)?, team: None }
            }
            ["on", "timer", "(", w, ")", "{"] if w == self.own(CLOCK) => {
                let after = clock?;
                let own = self.own(CLOCK);
                self.sets(&own);
                Trigger::Timer { after }
            }
            ["on", "timer", "(", w, ")", "{"] if w == self.own(START) => Trigger::Started,
            ["on", "timer", "(", w, ")", "{"] => {
                let text = self.names.objective_at(w.strip_suffix(SET)?)?;
                Trigger::ObjectiveSet { text: text.into() }
            }
            ["on", "round_start", "{"] => Trigger::RoundStart,
            ["on", "tick", "{"] => {
                let poll = match tokens(self.next().ok()?)[..] {
                    ["if", "squad_alive", "(", by, "(", w, ")", ")", ">=", n, "{"] => {
                        Trigger::SquadBelow { squad: squad_at(by, w, self.names)?, count: n.parse().ok()? }
                    }
                    ["if", "object_health", "(", w, ")", ">", _, "{"] => Trigger::Destroyed { object: self.thing(w)? },
                    _ => return None,
                };
                // It is up, else it was up, and now it is not.
                for _ in 0..3 {
                    self.next().ok()?;
                }
                poll
            }
            _ => return None,
        };
        Some((when, Repeat::Always))
    }

    /// The one `if` round the event, when it has one.
    fn test(&mut self, when: &Trigger) -> Result<Test, u32> {
        let mut out = Test::default();
        let opens = |l: &str| l.starts_with("if ") && (l.ends_with('{') || l.ends_with(" and"));
        if !self.peek().is_some_and(opens) {
            return Ok(out);
        }
        let from = self.line();
        let mut text = String::new();
        loop {
            text.push_str(self.next()?);
            if text.ends_with('{') {
                break;
            }
            text.push(' ');
        }
        for term in terms(&text).ok_or(from)? {
            self.term(term, when, &mut out).ok_or(from)?;
        }
        Ok(out)
    }

    fn term(&mut self, term: &str, when: &Trigger, out: &mut Test) -> Option<()> {
        let area = matches!(when, Trigger::Enters { .. } | Trigger::Leaves { .. });
        let own = out.conditions.is_empty();
        let toks = tokens(term);
        let condition = match toks[..] {
            ["let", "p", "=", "player_of", "(", "o", ")"] if area && out.who.is_none() => {
                out.who = Some(Who::Players);
                return Some(());
            }
            ["p", ".", "team", "==", "team", n] if own && out.team.is_none() => {
                out.team = Some(n.parse().ok()?);
                return Some(());
            }
            ["o", "is", w] if area && own && out.who.is_none() => {
                out.who = Some(Who::Object(self.thing(w)?));
                return Some(());
            }
            ["s", "==", by, "(", w, ")"] if own && *when == (Trigger::SquadDown { squad: String::new() }) => {
                out.squad = Some(squad_at(by, w, self.names)?);
                return Some(());
            }
            ["not", w] if w == self.own(DONE) => {
                out.once = true;
                return Some(());
            }
            [w, "==", "0s"] if w == self.own(WAIT) || w.starts_with(&self.own(THEN)) => return Some(()),
            ["squad_alive", "(", by, "(", w, ")", ")", "<", n] => {
                Condition::SquadBelow { squad: squad_at(by, w, self.names)?, count: n.parse().ok()? }
            }
            ["squad_alive", "(", by, "(", w, ")", ")", ">=", n] => {
                Condition::SquadAtLeast { squad: squad_at(by, w, self.names)?, count: n.parse().ok()? }
            }
            ["count", "(", "players", "one", "where", "inside", "(", "one", ",", w, ")", ")", ">=", n] => {
                Condition::PlayersIn { area: self.thing(w)?, at_least: n.parse().ok()? }
            }
            ["object_health", "(", w, ")", ">", "0.0"] => Condition::Standing { object: self.thing(w)? },
            ["not", w] if self.happened(w).is_some() => Condition::NotHappened { event: self.happened(w)? },
            [w] if self.happened(w).is_some() => Condition::Happened { event: self.happened(w)? },
            ["random", "(", "100", ")", "<", n] if n.parse::<u8>().is_ok() => {
                Condition::Chance { percent: n.parse().ok()? }
            }
            _ => {
                let test = match bracketed(term) {
                    Some(inside) => inside,
                    None => {
                        self.loose = true;
                        term
                    }
                };
                Condition::Script { test: test.trim().into() }
            }
        };
        out.conditions.push(condition);
        Some(())
    }

    fn happened(&self, word: &str) -> Option<String> {
        self.names.event_at(word.strip_suffix(DONE)?).map(str::to_string)
    }

    /// The next action: a line, or the lines of a statement of several.
    fn action(&mut self) -> Result<Action, u32> {
        let line = self.next()?;
        if line == SCRIPT {
            let mut held = Vec::new();
            loop {
                match self.next()? {
                    SCRIPT_END => break,
                    l => held.push(l),
                }
            }
            return Ok(Action::Script { lines: held.join("\n") });
        }
        let mut depth = braces(line).1;
        if depth <= 0 {
            return Ok(read_action(line, self.names));
        }
        let mut held = vec![line];
        while depth > 0 {
            let l = self.next()?;
            depth += braces(l).1;
            held.push(l);
        }
        Ok(Action::Script { lines: held.join("\n") })
    }
}

/// The terms of `if a and b and c {`; none for a test the list cannot take
/// apart.
fn terms(text: &str) -> Option<Vec<&str>> {
    let toks = scan(text);
    let (first, last) = (toks.first()?, toks.last()?);
    let mut out = Vec::new();
    let (mut from, mut depth) = (first.e, 0);
    for t in &toks {
        match (t.k, &text[t.s..t.e]) {
            (K::Comment | K::Bad, _) => return None,
            (_, "(" | "[") => depth += 1,
            (_, ")" | "]") => depth -= 1,
            // `and` binds tighter, so its sides are not terms.
            (_, "or") if depth == 0 => return None,
            (_, "and") if depth == 0 => {
                out.push(text[from..t.s].trim());
                from = t.e;
            }
            _ => {}
        }
    }
    out.push(text.get(from..last.s)?.trim());
    out.iter().all(|t| !t.is_empty()).then_some(out)
}

/// What is inside the one pair of brackets round `term`.
fn bracketed(term: &str) -> Option<&str> {
    let inside = term.strip_prefix('(')?.strip_suffix(')')?;
    super::write::balanced(inside).then_some(inside)
}

// ---- one line ----

/// The code of a line, a string a token, without its comment.
fn tokens(line: &str) -> Vec<&str> {
    scan(line).into_iter().filter(|t| t.k != K::Comment).map(|t| &line[t.s..t.e]).collect()
}

/// The one token `s` lexes to.
fn token(s: &str) -> Option<Tok> {
    let (tokens, errors) = lex::lex_tolerant(s);
    match &tokens[..] {
        [one, _end] if errors.is_empty() => Some(one.tok.clone()),
        _ => None,
    }
}

fn string(s: &str) -> Option<String> {
    match token(s)? {
        Tok::Str(s) => Some(s),
        _ => None,
    }
}

fn ticks(s: &str) -> Option<Ticks> {
    match token(s)? {
        Tok::Time(Some(t), _) => u32::try_from(t).ok().map(Ticks),
        _ => None,
    }
}

fn number(toks: &[&str]) -> Option<Decimal> {
    let (sign, digits) = match toks {
        ["-", n] => (-1, n),
        [n] => (1, n),
        _ => return None,
    };
    let raw = match token(digits)? {
        Tok::Fixed(v) => v,
        Tok::Int(n) => i32::try_from(n).ok()?.checked_mul(fixed::ONE)?,
        _ => return None,
    };
    Some(Decimal(sign * raw))
}

/// The action a line of code is: a row of the list where one writes just
/// this, else the line as a script.
pub(super) fn read_action(line: &str, names: &Names) -> Action {
    let line = line.trim();
    row(line, names)
        .filter(|a| same(line, &action(a, names)))
        .unwrap_or_else(|| Action::Script { lines: line.into() })
}

/// Whether two lines are the same code and the same comment.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (bits(a, false), bits(b, false));
    a.iter().map(|(_, bit)| bit).eq(b.iter().map(|(_, bit)| bit))
}

/// The row a line looks like. [`read_action`] holds it to the line.
fn row(line: &str, names: &Names) -> Option<Action> {
    let thing = |word: &str| names.thing_at(word).map(|t| t.name.clone());
    let door = |word: &str, to: Door| Some(Action::Door { door: thing(word)?, to });
    let say = |to: Audience, text: &str| Some(Action::Message { to, text: string(text)? });
    let toks = tokens(line);
    match toks[..] {
        ["set_open", "(", d, ",", "true", ")"] => door(d, Door::Open),
        ["if", "not", _, "{", "set_open", "(", d, ",", "true", ")", "}"] => door(d, Door::Open),
        ["set_open", "(", d, ",", "false", ")"] => door(d, Door::Close),
        ["set_open", "(", d, ",", "false", ")", ";", "set_locked", ..] => door(d, Door::Lock),
        ["set_locked", "(", d, ",", "false", ")", ";", ..] => door(d, Door::Unlock),
        ["set_position", "(", machine, ",", part, ")"] => {
            Some(Action::GoTo { machine: thing(machine)?, percent: percent_of(part)? })
        }
        ["move_to", "(", object, ",", to, ",", over, ")"] => {
            Some(Action::Move { object: thing(object)?, to: thing(to)?, over: ticks(over)? })
        }
        ["place_squad", ..] => {
            let one = |toks: &[&str]| placed("place_squad", toks, names);
            let squads = toks.split(|t| *t == ";").map(one).collect::<Option<Vec<_>>>()?;
            Some(Action::Spawn { squads })
        }
        ["drop_squad", ..] => Some(Action::DropShip { squad: placed("drop_squad", &toks, names)? }),
        ["music", "(", track, ")"] => Some(Action::PlayMusic { track: string(track)? }),
        ["music_stop", "(", ")"] => Some(Action::StopMusic),
        ["sound_to_all", "(", sound, ")"] => Some(Action::PlaySound { sound: string(sound)?, at: None }),
        ["sound_at", "(", sound, ",", at, ")"] => {
            Some(Action::PlaySound { sound: string(sound)?, at: Some(thing(at)?) })
        }
        ["message", "(", "all", ",", text, ")"] => say(Audience::All, text),
        ["message", "(", "team", n, ",", text, ")"] => say(Audience::Team(n.parse().ok()?), text),
        ["message", "(", "p", ",", text, ")"] => say(Audience::Player, text),
        ["message", "(", "p", ".", "team", ",", text, ")"] => say(Audience::TheirTeam, text),
        ["objective", "(", "team", n, ",", text, ")", ..] => {
            Some(Action::Objective { team: Some(n.parse().ok()?), text: string(text)? })
        }
        ["for", "each", "teams", "t", "{", "objective", "(", "t", ",", text, ")", "}", ..] => {
            Some(Action::Objective { team: None, text: string(text)? })
        }
        ["spawn_squad", "(", by, "(", w, ")", ")"] => {
            Some(Action::SpawnSquad { squad: squad_at(by, w, names)?, order: None })
        }
        ["spawn_squad", "(", by, "(", w, ")", ")", ";", "order_squad", .., ",", order, ")"] => {
            Some(Action::SpawnSquad { squad: squad_at(by, w, names)?, order: Some(string(order)?) })
        }
        ["order_squad", "(", by, "(", w, ")", ",", order, ")"] => {
            Some(Action::Order { squad: squad_at(by, w, names)?, order: string(order)? })
        }
        ["erase_squad", "(", by, "(", w, ")", ")"] => Some(Action::Remove { what: squad_at(by, w, names)? }),
        ["delete", "(", w, ")"] => Some(Action::Remove { what: thing(w)? }),
        ["title", "(", text, ")"] => Some(Action::Title { text: string(text)? }),
        ["play_cinematic", "(", name, ")"] => Some(Action::Cinematic { name: string(name)? }),
        ["set_checkpoint", "(", ")"] => Some(Action::Checkpoint),
        ["damage", "(", object, ",", part, ")"] => {
            Some(Action::Damage { object: thing(object)?, percent: percent_of(part)? })
        }
        ["set_time_of_day", "(", ref clock @ .., ")"] => {
            let comma = clock.iter().position(|t| *t == ",")?;
            Some(Action::TimeOfDay { hour: number(&clock[..comma])?, pace: number(&clock[comma + 1..])? })
        }
        ["reset_time_of_day", "(", ")"] => Some(Action::ResetTimeOfDay),
        [w, "=", time] => {
            // The next tick is what a script has for at once.
            let after = ticks(time)?;
            let after = if after == Ticks(1) { Ticks(0) } else { after };
            Some(Action::Start { event: names.event_at(w.strip_suffix(START)?)?.to_owned(), after })
        }
        _ => None,
    }
}

/// The squad `by(what)` is: `squad` has a slot's word and `level_squad` a
/// name.
fn squad_at(by: &str, what: &str, names: &Names) -> Option<String> {
    let squad = match by {
        "squad" => names.thing_at(what).filter(|t| matches!(t.kind, Kind::Squad(_)))?,
        "level_squad" => names.thing(&string(what)?).filter(|t| t.kind == Kind::LevelSquad)?,
        _ => return None,
    };
    Some(squad.name.clone())
}

/// The nearest whole percent: a part between two stays a script, as the line
/// it is written as is another.
fn percent_of(part: &str) -> Option<u8> {
    let raw = i64::from(number(&[part])?.0);
    let one = i64::from(fixed::ONE);
    u8::try_from((raw * 100 + one / 2) / one).ok()
}

/// The squad a `call` places, `place_squad` or `drop_squad`.
fn placed(call: &str, toks: &[&str], names: &Names) -> Option<Placing> {
    let [made, "(", "squad", "(", squad, ")", ",", class, ",", count, ",", at, ")"] = toks else {
        return None;
    };
    if *made != call {
        return None;
    }
    Some(Placing {
        squad: names.thing_at(squad)?.name.clone(),
        class: string(class)?,
        count: count.parse().ok()?,
        at: names.thing_at(at)?.name.clone(),
    })
}

// ---- the source against what was read ----

/// A token as it counts: numbers and times by their value.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Bit {
    Text(String),
    /// 16.16, for a whole number too.
    Number(i64),
    Time(i64),
}

/// The bits of `src` and the line, from 0, each is on. The marks round a
/// script action are left out, and with `loose` the brackets.
fn bits(src: &str, loose: bool) -> Vec<(usize, Bit)> {
    let mut out = Vec::new();
    for (n, line) in src.lines().enumerate() {
        if matches!(line.trim(), SCRIPT | SCRIPT_END) {
            continue;
        }
        for t in scan(line) {
            let text = &line[t.s..t.e];
            if loose && matches!(text, "(" | ")") {
                continue;
            }
            let bit = match (t.k, token(text)) {
                (K::Num, Some(Tok::Int(v))) => Bit::Number(v * i64::from(fixed::ONE)),
                (K::Num, Some(Tok::Fixed(v))) => Bit::Number(i64::from(v)),
                (K::Num, Some(Tok::Time(Some(v), _))) => Bit::Time(v),
                _ => Bit::Text(text.trim_end().to_string()),
            };
            out.push((n, bit));
        }
    }
    out
}

/// Where the event's lines first say something `code` does not, or stop
/// short of it: the source line, and the part that is at that place.
fn differs(source: &[Src], code: &[Line], loose: bool) -> Option<(Option<u32>, Part)> {
    let text = source.iter().map(|(_, l)| *l).collect::<Vec<_>>().join("\n");
    let made = code.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
    let (has, made) = (bits(&text, loose), bits(&made, loose));
    let at = has.iter().zip(&made).take_while(|((_, a), (_, b))| a == b).count();
    if at == has.len() && at == made.len() {
        return None;
    }
    let line = has.get(at).or(has.last()).and_then(|(n, _)| source.get(*n)).map(|(line, _)| *line);
    let part = made.get(at).or(made.last()).and_then(|(n, _)| code.get(*n)).map_or(Part::Event, |l| l.part);
    Some((line, part))
}
