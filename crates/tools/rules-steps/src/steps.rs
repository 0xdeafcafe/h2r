//! A handler's or a function's body as steps, and the edits a step makes.

use std::ops::Range;

use crate::says::{self, NewKind};
use crate::tokens::{Kind, Tokens};

/// How much deeper a block's lines stand than its first.
const INDENT: &str = "    ";
/// The names a step that goes over the players gives one of them.
const MEMBERS: [&str; 6] = ["p", "q", "who", "one", "player_a", "player_b"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    /// What starts it.
    When,
    If,
    Else,
    /// The steps under it run once for each.
    Each,
    Set,
    Do,
}

impl Verb {
    pub fn title(self) -> &'static str {
        match self {
            Self::When => "When",
            Self::If => "If",
            Self::Else => "Else",
            Self::Each => "For each",
            Self::Set => "Set",
            Self::Do => "Do",
        }
    }
}

/// What goes in a place of a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlotKind {
    /// A name of the script, the language or the level.
    Name,
    Number,
    /// `5s`, `30t`.
    Time,
    /// Words in quotes. The place is what is between them.
    Words,
    /// A tag's path in quotes. The place is what is between them.
    Tag,
    /// A sum or a call of its own, changed in the text.
    Code,
}

/// A place of a step that can be picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    /// Its bytes in the script's text.
    pub range: Range<usize>,
    pub text: String,
    pub kind: SlotKind,
    /// What it asks for, while nothing has been picked for it.
    pub asks: Option<&'static str>,
}

impl Slot {
    pub fn empty(&self) -> bool {
        self.asks.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Words(String),
    Slot(Slot),
    /// The rest goes on a line of its own.
    Break,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub verb: Verb,
    pub pieces: Vec<Piece>,
    /// How many blocks it is in, in the handler.
    pub depth: usize,
    /// Its own line: all of a step that holds none, else up to its bracket.
    pub range: Range<usize>,
    /// It with every step it holds. An **If** has its **Else** too.
    pub whole: Range<usize>,
    /// Where the steps it holds start, when it can hold any.
    pub inside: Option<usize>,
}

impl Step {
    pub fn slots(&self) -> impl Iterator<Item = &Slot> {
        self.pieces.iter().filter_map(|p| if let Piece::Slot(s) = p { Some(s) } else { None })
    }
}

/// A handler or a function that has steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    /// `on tick`, `home`.
    pub name: String,
    pub handler: bool,
    /// Its bytes, from its first word to its last bracket.
    pub range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub head: Head,
    /// The first is what starts it.
    pub steps: Vec<Step>,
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

/// Where a declaration of `t` starts and its brackets are, in tokens.
struct Found {
    at: usize,
    /// None for a function that is one expression.
    open: Option<usize>,
    /// None while its bracket is not closed.
    close: Option<usize>,
}

fn found(t: &Tokens<'_>) -> Vec<Found> {
    let mut out = Vec::new();
    let mut n = 0;
    while n < t.all.len() {
        if !(t.is(n, "on") || t.is(n, "fn")) || !t.all[n].first || t.kind(n + 1) != Some(Kind::Word) {
            n = if t.is(n, "{") { t.close(n).unwrap_or(t.all.len()) + 1 } else { n + 1 };
            continue;
        }
        // The next declaration's first word ends one with no bracket.
        let next = (n + 1..t.all.len()).find(|&m| t.all[m].first && (t.is(m, "on") || t.is(m, "fn"))).unwrap_or(t.all.len());
        let open = t.outside(n + 1..next, |m| t.is(m, "{") || t.is(m, "=")).filter(|&m| t.is(m, "{"));
        let close = open.and_then(|m| t.close(m));
        out.push(Found { at: n, open, close });
        n = match (open, close) {
            (_, Some(close)) => close + 1,
            _ => next,
        };
    }
    out
}

fn head(t: &Tokens<'_>, f: &Found) -> Head {
    let handler = t.is(f.at, "on");
    let name = t.of(f.at + 1);
    let start = t.all[f.at].start;
    let end = f.close.map_or(t.text.len(), |n| t.all[n].end);
    Head { name: if handler { format!("on {name}") } else { name.to_owned() }, handler, range: start..end }
}

/// The handlers and the functions of `text` that have steps, in order.
pub fn heads(text: &str) -> Vec<Head> {
    let t = Tokens::new(text);
    found(&t).iter().filter(|f| f.close.is_some()).map(|f| head(&t, f)).collect()
}

/// The handler or the function `byte` of `text` is in, as steps.
pub fn read(text: &str, byte: usize) -> Result<Block, String> {
    let t = Tokens::new(text);
    let found = found(&t);
    let of = |f: &&Found| t.all[f.at].start <= byte;
    let f = found.iter().rfind(of).ok_or("Put the cursor in a handler or a function, or pick one above")?;
    let head = head(&t, f);
    let Some(open) = f.open else {
        let line = text[byte.min(text.len())..].find('\n').map_or(text.len(), |n| byte + n);
        let past = text[head.range.start..line].contains('\n');
        return Err(if past { "Put the cursor in a handler or a function, or pick one above".into() } else { format!("{} works out one value and has no steps", head.name) });
    };
    let close = f.close.ok_or_else(|| format!("{} has a bracket that is not closed", head.name))?;
    if byte > head.range.end {
        return Err("Put the cursor in a handler or a function, or pick one above".into());
    }
    let mut r = Reader { t: &t, steps: Vec::new() };
    r.when(f.at, open, head.handler, head.range.clone());
    r.body(open + 1..close, 1);
    Ok(Block { head, steps: r.steps })
}

struct Reader<'a> {
    t: &'a Tokens<'a>,
    steps: Vec<Step>,
}

/// The words and places of one step.
struct Phrase<'a> {
    t: &'a Tokens<'a>,
    pieces: Vec<Piece>,
}

impl Phrase<'_> {
    fn words(&mut self, words: &str) {
        let words = words.trim();
        if words.is_empty() {
            return;
        }
        if let Some(Piece::Words(before)) = self.pieces.last_mut() {
            before.push(' ');
            before.push_str(words);
        } else {
            self.pieces.push(Piece::Words(words.to_owned()));
        }
    }

    fn line(&mut self) {
        self.pieces.push(Piece::Break);
    }

    fn slot(&mut self, range: Range<usize>, kind: SlotKind, asks: Option<&'static str>) {
        let text = self.t.text[range.clone()].split_whitespace().collect::<Vec<_>>().join(" ");
        self.pieces.push(Piece::Slot(Slot { range, text, kind, asks }));
    }

    /// The value of the tokens `at`, as one place.
    fn value(&mut self, at: Range<usize>) {
        let t = self.t;
        let bytes = t.bytes(&at);
        if at.is_empty() {
            return;
        }
        if at.len() == 3 && t.hole(at.start) {
            let asks = says::asks(&t.text[bytes.clone()]);
            return self.slot(bytes, SlotKind::Name, Some(asks));
        }
        let kinds = || at.clone().map(|n| t.kind(n));
        let kind = match t.kind(at.start) {
            Some(Kind::Text) if at.len() == 1 => return self.quoted(at.start),
            Some(Kind::Word) if at.len() == 2 && t.is(at.start, "text") && t.kind(at.start + 1) == Some(Kind::Text) => return self.quoted(at.start + 1),
            Some(Kind::Number) if at.len() == 1 => SlotKind::Number,
            Some(Kind::Time) if at.len() == 1 => SlotKind::Time,
            Some(Kind::Mark) if at.len() == 2 && t.is(at.start, "-") => match t.kind(at.start + 1) {
                Some(Kind::Number) => SlotKind::Number,
                Some(Kind::Time) => SlotKind::Time,
                _ => SlotKind::Code,
            },
            Some(Kind::Word) if at.len() == 2 && t.is(at.start, "team") => SlotKind::Name,
            // `o.team`, `flag_spawn[mine]`.
            Some(Kind::Word) if kinds().enumerate().all(|(n, k)| k == Some(Kind::Word) || matches!(t.of(at.start + n), "." | "[" | "]")) => SlotKind::Name,
            _ => SlotKind::Code,
        };
        self.slot(bytes, kind, None);
    }

    /// What is between the quotes of a text.
    fn quoted(&mut self, n: usize) {
        let at = &self.t.all[n];
        let closed = at.end > at.start + 1 && self.t.text[..at.end].ends_with('"');
        let inner = at.start + 1..if closed { at.end - 1 } else { at.end };
        let kind = if self.t.text[inner.clone()].contains('/') { SlotKind::Tag } else { SlotKind::Words };
        self.slot(inner, kind, None);
    }

    /// A question, in words where it has them.
    fn condition(&mut self, at: Range<usize>) {
        for (word, parts) in [("or", self.t.split(at.clone(), "or")), ("and", self.t.split(at.clone(), "and"))] {
            if parts.len() > 1 {
                for (n, part) in parts.into_iter().enumerate() {
                    if n > 0 {
                        self.line();
                        self.words(word);
                    }
                    self.condition(part);
                }
                return;
            }
        }
        let t = self.t;
        if t.is(at.start, "not") {
            let inner = at.start + 1..at.end;
            if self.plain(&inner) {
                self.value(inner);
                return self.words("is false");
            }
            self.words("not");
            return self.condition(inner);
        }
        if t.hole(at.start) && at.len() == 3 {
            return self.value(at);
        }
        let by = t.outside(at.clone(), |n| matches!(t.of(n), "==" | "!=" | "<" | "<=" | ">" | ">=" | "is") && !t.hole(n) && !(n >= 2 && t.hole(n - 2)));
        if let Some(by) = by {
            self.value(at.start..by);
            self.words(match t.of(by) {
                "==" => "is",
                "!=" => "is not",
                "<" => "is under",
                "<=" => "is at most",
                ">" => "is over",
                ">=" => "is at least",
                _ => "is one of",
            });
            return self.value(by + 1..at.end);
        }
        if at.len() == 1 && matches!(t.of(at.start), "true" | "false") {
            return self.value(at);
        }
        if self.said(&at, &says::ASKS) {
            return;
        }
        let plain = self.plain(&at);
        self.value(at);
        if plain {
            self.words("is true");
        }
    }

    /// A name, with its fields and its places.
    fn plain(&self, at: &Range<usize>) -> bool {
        !at.is_empty() && !matches!(self.t.of(at.start), "true" | "false" | "none")
            && at.clone().all(|n| self.t.kind(n) == Some(Kind::Word) || matches!(self.t.of(n), "." | "[" | "]"))
    }

    /// The arguments of the call `at` is, when it is one call and no more.
    fn arguments(&self, at: &Range<usize>) -> Option<Vec<Range<usize>>> {
        let t = self.t;
        let open = at.start + 1;
        if t.kind(at.start) != Some(Kind::Word) || !t.is(open, "(") || t.close(open)? + 1 != at.end {
            return None;
        }
        let inner = open + 1..at.end - 1;
        Some(if inner.is_empty() { Vec::new() } else { t.split(inner, ",") })
    }

    /// The call `at` as one of the sentences `all`. Whether there was one.
    fn said(&mut self, at: &Range<usize>, all: &[(&str, usize, &str)]) -> bool {
        let Some(args) = self.arguments(at) else { return false };
        let Some((.., says)) = all.iter().find(|(name, many, _)| self.t.is(at.start, name) && args.len() == *many) else { return false };
        for (n, part) in says.split('{').enumerate() {
            let words = if n == 0 {
                part
            } else {
                let (place, words) = part.split_once('}').unwrap_or((part, ""));
                if let Some(arg) = place.parse::<usize>().ok().and_then(|n| args.get(n)) {
                    self.value(arg.clone());
                }
                words
            };
            self.words(words);
        }
        true
    }

    /// A call, by its sentence or by its name and what it is given.
    fn call(&mut self, at: Range<usize>) {
        if self.said(&at, &says::CALLS) {
            return;
        }
        let Some(args) = self.arguments(&at) else { return self.value(at) };
        self.words(&self.t.of(at.start).replace('_', " "));
        for (n, arg) in args.into_iter().enumerate() {
            if n > 0 {
                self.words(",");
            }
            self.value(arg);
        }
    }

    /// What a name is set to: a question as one, anything else as a value.
    fn set_to(&mut self, at: Range<usize>) {
        let t = self.t;
        let asks = t.outside(at.clone(), |n| matches!(t.of(n), "==" | "!=" | "<" | "<=" | ">" | ">=" | "is" | "and" | "or" | "not") && !t.hole(n) && !(n >= 2 && t.hole(n - 2)));
        if asks.is_some() {
            self.words("whether");
            self.condition(at);
        } else {
            self.value(at);
        }
    }
}

impl<'a> Reader<'a> {
    fn phrase(&self) -> Phrase<'a> {
        Phrase { t: self.t, pieces: Vec::new() }
    }

    fn when(&mut self, at: usize, open: usize, handler: bool, whole: Range<usize>) {
        let t = self.t;
        let mut p = self.phrase();
        let args: Vec<&str> = if t.is(at + 2, "(") {
            let close = t.close(at + 2).unwrap_or(at + 2);
            t.split(at + 3..close, ",").into_iter()
                // `capture z` names its member last, `o: object` first.
                .map(|a| t.of(if handler { a.end.saturating_sub(1) } else { a.start })).filter(|a| !a.is_empty()).collect()
        } else {
            Vec::new()
        };
        if handler {
            let event = says::EVENTS.iter().find(|(name, ..)| t.is(at + 1, name));
            match event {
                Some((_, says, _)) => p.words(says),
                None => p.words(&t.of(at + 1).replace('_', " ")),
            }
            let what = event.map_or(&[][..], |(.., what)| *what);
            let named: Vec<String> = args.iter().zip(what).map(|(name, what)| format!("{name} is {what}")).collect();
            if !named.is_empty() {
                p.line();
                p.words(&named.join(", "));
            }
        } else {
            p.words("another part of the script calls it");
            if !args.is_empty() {
                p.words(&format!("with {}", args.join(", ")));
            }
        }
        let start = t.all[at].start;
        self.steps.push(Step { verb: Verb::When, pieces: p.pieces, depth: 0, range: start..t.all[open].end, whole, inside: Some(t.all[open].end) });
    }

    fn body(&mut self, at: Range<usize>, depth: usize) {
        let mut n = at.start;
        while n < at.end {
            n = if self.t.is(n, ";") { n + 1 } else { self.statement(n, at.end, depth).max(n + 1) };
        }
    }

    /// The step that starts at `n`, and the token after it.
    fn statement(&mut self, n: usize, end: usize, depth: usize) -> usize {
        let t = self.t;
        let open = |from: usize| t.outside(from..end, |m| t.is(m, "{")).and_then(|o| Some((o, t.close(o).filter(|c| *c < end)?)));
        match t.of(n) {
            "if" => {
                if let Some((open, close)) = open(n + 1) {
                    return self.branch(n, n, (open, close), end, depth);
                }
            }
            "for" if t.is(n + 1, "each") => {
                if let Some((open, close)) = open(n + 2) {
                    let mut p = self.phrase();
                    let filter = t.outside(n + 2..open, |m| t.is(m, "where"));
                    let named = filter.unwrap_or(open).saturating_sub(1);
                    p.value(n + 2..named);
                    p.words(&format!("called {}", t.of(named)));
                    if let Some(filter) = filter {
                        p.line();
                        p.words("where");
                        p.condition(filter + 1..open);
                    }
                    self.holder(Verb::Each, p, n, (open, close), depth);
                    return close + 1;
                }
            }
            "match" => {
                if let Some((open, close)) = open(n + 1) {
                    let mut p = self.phrase();
                    p.words("it goes by what");
                    p.value(n + 1..open);
                    p.words("is");
                    self.holder(Verb::If, p, n, (open, close), depth);
                    // Its arms are no place for a step.
                    if let Some(step) = self.steps.iter_mut().rev().find(|s| s.range.start == t.all[n].start) {
                        step.inside = None;
                    }
                    return close + 1;
                }
            }
            _ => {}
        }
        let after = self.line_end(n, end);
        let mut p = self.phrase();
        let equals = t.outside(n..after, |m| t.is(m, "="));
        let verb = match equals {
            Some(equals) if t.is(n, "let") => {
                p.words(&format!("{} to", t.of(n + 1)));
                p.set_to(equals + 1..after);
                Verb::Set
            }
            Some(equals) => {
                p.value(n..equals);
                p.words("to");
                p.set_to(equals + 1..after);
                Verb::Set
            }
            None => {
                p.call(n..after);
                Verb::Do
            }
        };
        let range = t.bytes(&(n..after));
        self.steps.push(Step { verb, pieces: p.pieces, depth, whole: range.clone(), range, inside: None });
        after
    }

    /// The token after a statement that holds none: at a semicolon, or at the
    /// first of a line that does not go on with it.
    fn line_end(&self, from: usize, end: usize) -> usize {
        let t = self.t;
        let joins = |n: usize| matches!(t.of(n), "or" | "and" | "is" | "+" | "-" | "*" | "/" | "%" | "=" | "==" | "!=" | "<" | "<=" | ">" | ">=" | "." | "not" | ",");
        let goes_on = |n: usize| !t.all[n].first || (joins(n) && !t.hole(n) && !t.is(n, "not")) || (joins(n - 1) && !(n >= 3 && t.hole(n - 3)));
        t.outside(from + 1..end, |n| t.is(n, ";") || !goes_on(n)).unwrap_or(end)
    }

    fn holder(&mut self, verb: Verb, p: Phrase<'_>, start: usize, (open, close): (usize, usize), depth: usize) -> usize {
        let t = self.t;
        let from = t.all[start].start;
        let at = self.steps.len();
        self.steps.push(Step {
            verb,
            pieces: p.pieces,
            depth,
            range: from..t.all[open].end,
            whole: from..t.all[close].end,
            inside: Some(t.all[open].end),
        });
        if t.is(start, "match") {
            self.arms(open + 1..close, depth + 1);
        } else {
            self.body(open + 1..close, depth + 1);
        }
        at
    }

    /// The arms of a `match`: each is what the value is, and its steps.
    fn arms(&mut self, at: Range<usize>, depth: usize) {
        let t = self.t;
        let mut n = at.start;
        while let Some(open) = t.outside(n..at.end, |m| t.is(m, "{")) {
            let Some(close) = t.close(open).filter(|c| *c < at.end) else { return };
            let mut p = self.phrase();
            let other = t.is(n, "else");
            if !other {
                for (m, what) in t.split(n..open, ",").into_iter().enumerate() {
                    p.words(if m == 0 { "it is" } else { "or" });
                    p.value(what);
                }
            }
            self.holder(if other { Verb::Else } else { Verb::If }, p, n, (open, close), depth);
            n = close + 1;
        }
    }

    /// An `if`, whose first word is at `word`, with what goes on from it. Its
    /// step starts at `start`, which is its `else` where it has one before.
    fn branch(&mut self, start: usize, word: usize, (open, close): (usize, usize), end: usize, depth: usize) -> usize {
        let t = self.t;
        let mut p = self.phrase();
        let chained = start != word;
        if chained {
            p.words("if");
        }
        let equals = t.outside(word + 1..open, |m| t.is(m, "="));
        if let (true, Some(equals)) = (t.is(word + 1, "let"), equals) {
            // The value stops before the first `and`.
            let more = t.outside(equals + 1..open, |m| t.is(m, "and"));
            p.words("there is");
            p.value(equals + 1..more.unwrap_or(open));
            p.words(&format!(", called {}", t.of(word + 2)));
            if let Some(more) = more {
                p.line();
                p.words("and");
                p.condition(more + 1..open);
            }
        } else {
            p.condition(word + 1..open);
        }
        let at = self.holder(if chained { Verb::Else } else { Verb::If }, p, start, (open, close), depth);
        let mut after = close + 1;
        if after < end && t.is(after, "else") {
            let next = t.outside(after + 1..end, |m| t.is(m, "{")).and_then(|o| Some((o, t.close(o).filter(|c| *c < end)?)));
            let Some(next) = next else { return after + 1 };
            if t.is(after + 1, "if") {
                after = self.branch(after, after + 1, next, end, depth);
            } else {
                let p = self.phrase();
                self.holder(Verb::Else, p, after, next, depth);
                after = next.1 + 1;
            }
        }
        // It ends where the last of them does.
        self.steps[at].whole.end = t.all[after - 1].end;
        after
    }
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |n| n + 1)
}

/// The indent of the line `at` is on.
fn indent(text: &str, at: usize) -> &str {
    let line = &text[line_start(text, at)..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

impl Block {
    /// The step in the block's list that `byte` is in: the one that starts
    /// last before it.
    pub fn at(&self, byte: usize) -> usize {
        self.steps.iter().rposition(|s| s.range.start <= byte && byte <= s.whole.end).unwrap_or(0)
    }

    /// Adds `new` to `text` first inside step `n`, or after it with all it
    /// holds. A step that holds none has it after, and **When** has it inside.
    pub fn add(&self, text: &str, n: usize, inside: bool, new: NewKind) -> Edit {
        let n = n.min(self.steps.len().saturating_sub(1));
        let step = &self.steps[n];
        let own = |indent: &str| {
            let taken = |name: &str| Tokens::new(&text[self.head.range.clone()]).all.iter().any(|t| &text[self.head.range.start..][t.start..t.end] == name);
            let member = MEMBERS.into_iter().find(|m| !taken(m)).unwrap_or(MEMBERS[0]);
            new.text().replace('~', indent).replace('@', member)
        };
        if let Some(at) = step.inside.filter(|_| inside || n == 0) {
            let deep = format!("{}{INDENT}", indent(text, step.range.start));
            let rest = text[at..].split('\n').next().unwrap_or_default().trim();
            // `{ a }` on one line goes onto the lines under the new step.
            let more = match rest {
                _ if rest.is_empty() || rest.starts_with("//") => String::new(),
                _ if rest.starts_with('}') => format!("\n{}", indent(text, step.range.start)),
                _ => format!("\n{deep}"),
            };
            let at = if more.is_empty() { at + text[at..].find('\n').unwrap_or(text.len() - at) } else { at };
            let skip = if more.is_empty() { 0 } else { text[at..].len() - text[at..].trim_start_matches(' ').len() };
            return Edit { range: at..at + skip, text: format!("\n{deep}{}{more}", own(&deep)) };
        }
        let end = step.whole.end;
        let line = &text[end..end + text[end..].find('\n').unwrap_or(text.len() - end)];
        // What is said of the step's line stays on it.
        let at = if line.trim_start().starts_with("//") { end + line.len() } else { end };
        let deep = indent(text, step.range.start).to_owned();
        Edit { range: at..at, text: format!("\n{deep}{}", own(&deep)) }
    }

    /// Takes the step out with all it holds, and the line it leaves empty.
    pub fn remove(&self, text: &str, n: usize) -> Option<Edit> {
        let step = self.steps.get(n).filter(|s| s.verb != Verb::When)?;
        let before = text[..step.whole.start].trim_end_matches([' ', '\t']).len();
        let alone = text[step.whole.end..].split('\n').next().unwrap_or_default().trim().is_empty();
        let start = if before > 0 && text.as_bytes()[before - 1] == b'\n' && alone { before - 1 } else { step.whole.start };
        Some(Edit { range: start..step.whole.end, text: String::new() })
    }
}

/// Puts `value` in a place of a step.
pub fn put(slot: &Slot, value: &str) -> Edit {
    let text = match slot.kind {
        SlotKind::Words | SlotKind::Tag => value.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"),
        _ => value.trim().to_owned(),
    };
    Edit { range: slot.range.clone(), text }
}

/// The places of `text` with nothing picked yet.
pub fn gaps(text: &str) -> Vec<Range<usize>> {
    let t = Tokens::new(text);
    (0..t.all.len()).filter(|&n| t.hole(n)).map(|n| t.bytes(&(n..n + 3))).collect()
}

#[cfg(test)]
#[path = "steps_tests.rs"]
mod tests;
