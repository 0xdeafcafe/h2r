//! A script's body as steps, and the edits a step makes to the text.

use std::ops::Range;

use hs::ide::syntax::{self, List, Node};

use crate::phrase::{self, Piece, Reader, SlotKind, args, head};
use crate::seconds;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    When,
    Wait,
    Do,
    Then,
}

impl Verb {
    pub fn title(self) -> &'static str {
        match self {
            Self::When => "When",
            Self::Wait => "Wait",
            Self::Do => "Do",
            Self::Then => "Then",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub verb: Verb,
    pub pieces: Vec<Piece>,
    /// The statements it stands for, in the text: more than one for a run of
    /// the same call.
    pub statements: Vec<Range<usize>>,
}

impl Step {
    /// All of its text. Empty for **When**, which is the script's header.
    pub fn range(&self) -> Range<usize> {
        match (self.statements.first(), self.statements.last()) {
            (Some(a), Some(b)) => a.start..b.end,
            _ => 0..0,
        }
    }

    pub fn slots(&self) -> impl Iterator<Item = &crate::Slot> {
        self.pieces.iter().filter_map(|p| if let Piece::Slot(s) = p { Some(s) } else { None })
    }

    /// Where something of `kind` dropped on the step goes: its first empty
    /// place of that kind, else its first place of that kind.
    pub fn takes(&self, kind: SlotKind) -> Option<&crate::Slot> {
        self.slots().find(|s| s.kind == kind && s.empty()).or_else(|| self.slots().find(|s| s.kind == kind))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Step(Step),
    /// Steps that load things ahead of time, folded under one line.
    Early(Vec<Step>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    pub name: String,
    pub kind: String,
    pub rows: Vec<Row>,
    /// Where a step after the last goes, and its indent.
    end: usize,
    indent: String,
}

/// A change to the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

impl Edit {
    pub fn apply(&self, text: &str) -> String {
        format!("{}{}{}", &text[..self.range.start], self.text, &text[self.range.end..])
    }
}

/// A step to add. With no name it has a gap to fill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum New {
    /// Put a squad in the level.
    Place(Option<String>),
    /// Wait until a player is in a volume.
    Enter(Option<String>),
    /// Wait until few of a squad are left.
    Few(Option<String>),
    /// Wait for a length of time, in ticks.
    Sleep(u32),
    /// Start another script.
    Start(Option<String>),
}

impl New {
    fn text(&self) -> String {
        let or = |name: &Option<String>, kind: SlotKind| name.clone().unwrap_or_else(|| kind.hole().to_owned());
        match self {
            Self::Place(squad) => format!("(ai_place {})", or(squad, SlotKind::Squad)),
            Self::Enter(volume) => format!("(sleep_until (volume_test_objects {} (players)))", or(volume, SlotKind::Volume)),
            Self::Few(squad) => format!("(sleep_until (<= (ai_living_count {}) 0))", or(squad, SlotKind::Squad)),
            Self::Sleep(ticks) => format!("(sleep {ticks})"),
            Self::Start(script) => format!("(wake {})", or(script, SlotKind::Script)),
        }
    }
}

const EARLY: [&str; 6] = [
    "object_type_predict",
    "object_type_predict_low",
    "object_type_predict_high",
    "camera_predict_resources_at_point",
    "camera_predict_resources_at_frame",
    "predict_model_section",
];

fn definition<'a>(text: &str, tree: &'a syntax::Tree) -> Result<(&'a List, usize, String, String), String> {
    let list = tree.items.iter().find_map(Node::list).ok_or("There is no script in the text")?;
    if list.close.is_none() {
        return Err("The script has a bracket that is not closed".into());
    }
    if head(text, list) != Some("script") {
        return Err("A global has a value and no steps".into());
    }
    let atom = |n: usize| list.items.get(n).and_then(|i| i.atom(text)).map(str::to_owned);
    let kind = atom(1).ok_or("The script has no kind")?;
    // `(script static void name` names what it gives back; the rest do not.
    let typed = matches!(kind.as_str(), "static" | "stub");
    let at = if typed { 3 } else { 2 };
    let name = atom(at).ok_or("The script has no name")?;
    Ok((list, at + 1, kind, name))
}

/// The body's statements, with a `begin` around all of them taken off.
fn body<'a>(text: &str, list: &'a List, from: usize) -> (&'a List, &'a [Node]) {
    let items = list.items.get(from..).unwrap_or_default();
    if let [Node::List(only)] = items
        && head(text, only) == Some("begin")
    {
        return (only, args(only));
    }
    (list, items)
}

/// `text`, one script, as steps. `starters` are the scripts that start it.
pub fn read(text: &str, starters: &[String]) -> Result<Script, String> {
    let tree = syntax::parse(text);
    let (list, from, kind, name) = definition(text, &tree)?;
    let (around, statements) = body(text, list, from);
    let mut rows = vec![Row::Step(when(&kind, starters))];
    let last_but_wakes = statements.iter().rposition(|n| !calls(text, n, "wake")).map_or(0, |n| n + 1);
    let mut n = 0;
    while n < statements.len() {
        let node = &statements[n];
        let run = |names: &[&str]| statements[n..].iter().take_while(|s| names.iter().any(|name| calls(text, s, name))).count();
        let early = run(&EARLY);
        if early > 0 {
            rows.push(Row::Early(statements[n..n + early].iter().map(|s| step(text, Verb::Do, s)).collect()));
            n += early;
            continue;
        }
        let placed = if single(node) { statements[n..].iter().take_while(|s| calls(text, s, "ai_place") && single(s)).count() } else { 0 };
        let started = run(&["wake"]);
        let (many, verb, says, kind) = match (placed, started) {
            (0, 0) => {
                rows.push(Row::Step(step(text, Verb::Do, node)));
                n += 1;
                continue;
            }
            (0, many) => (many, if n >= last_but_wakes { Verb::Then } else { Verb::Do }, "start", SlotKind::Script),
            (many, _) => (many, Verb::Do, "place", SlotKind::Squad),
        };
        let mut r = Reader::new(text);
        r.words(says);
        for (i, s) in statements[n..n + many].iter().enumerate() {
            if i > 0 {
                r.words("and");
            }
            if let Some(what) = s.list().and_then(|l| args(l).first()) {
                r.slot(what, kind);
            }
        }
        rows.push(Row::Step(Step { verb, pieces: r.pieces, statements: spans(&statements[n..n + many]) }));
        n += many;
    }
    let end = statements.last().map_or(around.close.unwrap_or(around.end), |s| s.span().1);
    let indent = statements.last().map_or_else(|| "  ".to_owned(), |s| indent(text, s.span().0));
    Ok(Script { name, kind, rows, end, indent })
}

fn spans(nodes: &[Node]) -> Vec<Range<usize>> {
    nodes.iter().map(|n| n.span().0..n.span().1).collect()
}

fn indent(text: &str, at: usize) -> String {
    let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let width = text[line..at].chars().count();
    " ".repeat(width)
}

fn calls(text: &str, node: &Node, name: &str) -> bool {
    node.list().and_then(|l| head(text, l)) == Some(name)
}

/// A call with one argument that is a name.
fn single(node: &Node) -> bool {
    node.list().is_some_and(|l| matches!(args(l), [Node::Atom { .. }]))
}

fn when(kind: &str, starters: &[String]) -> Step {
    let words = |w: &str| Piece::Words(w.to_owned());
    let pieces = match (kind, starters) {
        ("startup", _) => vec![words("the level starts")],
        ("continuous", _) => vec![words("the level starts, over and over")],
        ("command_script", _) => vec![words("a character is told to run it")],
        ("static" | "stub", []) => vec![words("another script calls it")],
        ("dormant", []) => vec![words("nothing starts this yet")],
        (_, names) => {
            let says = if kind == "dormant" { "starts this, once" } else { "calls this" };
            let names = match names {
                [one] => one.clone(),
                [one, two] => format!("{one} or {two}"),
                [one, more @ ..] => format!("{one} or {} others", more.len()),
                [] => String::new(),
            };
            vec![words(&format!("{names} {says}"))]
        }
    };
    Step { verb: Verb::When, pieces, statements: Vec::new() }
}

fn step(text: &str, verb: Verb, node: &Node) -> Step {
    let mut r = Reader::new(text);
    let mut verb = verb;
    match node.list().map(|l| (head(text, l), args(l))) {
        Some((Some("sleep_until"), [condition, rest @ ..])) => {
            verb = Verb::Wait;
            r.words("until");
            r.condition(condition);
            // The second argument is how often it looks. The third gives up.
            if let Some(limit) = rest.get(1) {
                r.pieces.push(Piece::Break);
                r.words("or after");
                ticks(&mut r, limit);
            }
        }
        Some((Some("sleep"), [length])) => {
            verb = Verb::Wait;
            r.words("for");
            ticks(&mut r, length);
        }
        Some((Some("sleep_forever"), [])) => {
            verb = Verb::Wait;
            r.words("for good");
        }
        Some((Some("if"), [condition, rest @ ..])) => {
            r.words("if");
            r.condition(condition);
            for (what, says) in rest.iter().zip(["then", "else"]) {
                r.pieces.push(Piece::Break);
                r.words(says);
                r.slot(what, SlotKind::Code);
            }
        }
        Some((Some("ai_place"), [squad, many])) => {
            r.words("place");
            r.slot(many, SlotKind::Number);
            r.words("of");
            r.slot(squad, SlotKind::Squad);
        }
        Some((Some("set"), [global, value])) => {
            r.words("set");
            r.slot(global, SlotKind::Global);
            r.words("to");
            r.slot(value, SlotKind::Name);
        }
        Some((Some(name), rest)) => {
            r.words(&name.replace('_', " "));
            for a in rest {
                let kind = if a.atom(text).is_some_and(|a| a.parse::<f32>().is_ok()) { SlotKind::Number } else { SlotKind::Name };
                r.slot(a, kind);
            }
        }
        _ => r.slot(node, SlotKind::Code),
    }
    Step { verb, pieces: r.pieces, statements: spans(std::slice::from_ref(node)) }
}

fn ticks(r: &mut Reader<'_>, node: &Node) {
    r.slot(node, SlotKind::Ticks);
    match node.atom(r.text).and_then(|a| a.parse::<u32>().ok()) {
        Some(n) => r.words(&format!("ticks, {}", seconds(n))),
        None => r.words("ticks"),
    }
}

impl Script {
    pub fn steps(&self) -> impl Iterator<Item = &Step> {
        self.rows.iter().flat_map(|r| match r {
            Row::Step(s) => std::slice::from_ref(s),
            Row::Early(all) => all.as_slice(),
        })
    }

    /// Adds `new` under row `after`, or at the end.
    pub fn add(&self, after: Option<usize>, new: &New) -> Edit {
        let row = after.and_then(|n| self.rows.get(n));
        let at = match row {
            Some(Row::Step(s)) if !s.statements.is_empty() => s.range().end,
            Some(Row::Early(all)) => all.last().map_or(self.end, |s| s.range().end),
            Some(Row::Step(_)) => return self.first(new),
            None => self.end,
        };
        Edit { range: at..at, text: format!("\n{}{}", self.indent, new.text()) }
    }

    /// Before the first statement, under **When**.
    fn first(&self, new: &New) -> Edit {
        match self.steps().find(|s| !s.statements.is_empty()) {
            Some(s) => {
                let at = s.range().start;
                Edit { range: at..at, text: format!("{}\n{}", new.text(), self.indent) }
            }
            None => Edit { range: self.end..self.end, text: format!("\n{}{}", self.indent, new.text()) },
        }
    }

    /// Takes the step out, with the line it leaves empty.
    pub fn remove(&self, text: &str, step: &Step) -> Edit {
        let range = step.range();
        let start = text[..range.start].trim_end_matches([' ', '\t']).len();
        let start = if start > 0 && text.as_bytes()[start - 1] == b'\n' { start - 1 } else { range.start };
        Edit { range: start..range.end, text: String::new() }
    }
}

/// Puts `value` in a place of a step.
pub fn put(slot: &crate::Slot, value: &str) -> Edit {
    let spelled = if value.is_empty() || value.contains(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ';')) {
        format!("\"{}\"", value.replace('"', ""))
    } else {
        value.to_owned()
    };
    Edit { range: slot.range.clone(), text: spelled }
}

/// The places of `text` with nothing picked yet.
pub fn gaps(text: &str) -> Vec<Range<usize>> {
    let (lexemes, _) = syntax::lex(text);
    lexemes
        .iter()
        .filter(|l| l.kind == syntax::Tok::Atom && phrase::is_hole(&text[l.start..l.end]))
        .map(|l| l.start..l.end)
        .collect()
}

#[cfg(test)]
#[path = "steps_tests.rs"]
mod tests;
