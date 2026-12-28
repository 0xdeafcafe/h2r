//! What a running script last did, line by line, for whoever watches it
//! (docs/formats/rules/rules-engine-host.md, "Watching a script"): the tick each
//! op last ran at, the value of a `let` and the turns of a `for each`, and
//! the last thing each line did in the game.
//!
//! None of it is state. A match runs the same with nobody watching, and the
//! VM then only asks whether somebody does.

use std::collections::BTreeMap;

use crate::caps;
use crate::ir::{Ir, Op, Reg};
use crate::ty::Ty;

/// A place in a handler whose value a reader of the source wants to see.
/// [`crate::lang::traced`] has them for a source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub handler: u16,
    /// The line of the source, from 1.
    pub line: u32,
    /// The first op of what makes the value; for a loop, its `ForEach`.
    pub from: u16,
    /// The op after it, where the value stands; for a loop, the first op of
    /// its body.
    pub at: u16,
    pub reg: Reg,
    /// What a loop goes over, one of them: its turns are counted.
    pub counts: Option<String>,
}

/// What a mark's place last held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub tick: u32,
    /// The register, or how many turns the loop took.
    pub value: i32,
}

/// The last call an op made that does something in the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Act {
    pub tick: u32,
    pub entry: u16,
    /// As the registers held them. [`says`] puts them in words.
    pub args: Vec<i32>,
}

/// Where a mark's value is read: [`Mark`] without what only the source has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub handler: u16,
    pub from: u16,
    pub at: u16,
    pub reg: Reg,
    pub counts: bool,
}

impl From<&Mark> for Spot {
    fn from(m: &Mark) -> Self {
        Self { handler: m.handler, from: m.from, at: m.at, reg: m.reg, counts: m.counts.is_some() }
    }
}

/// One handler's part of a trace.
#[derive(Clone, Debug)]
struct Handler {
    /// The tick each op last ran at, and one; 0 for never.
    ran: Vec<u32>,
    /// `spots[first[op]..first[op + 1]]` stand at `op`.
    first: Vec<u16>,
    spots: Vec<(usize, Spot)>,
    acts: BTreeMap<u16, Act>,
}

/// The most places a watcher can ask for.
pub const MAX_SPOTS: usize = 4096;

/// What the VM keeps while somebody watches.
#[derive(Clone, Debug)]
pub struct Trace {
    handlers: Vec<Handler>,
    seen: Vec<Option<Seen>>,
    spots: Vec<Spot>,
}

impl Trace {
    /// A trace of `ir` reading `spots`. One that is no place in `ir` stays
    /// without a value.
    pub fn new(ir: &Ir, spots: Vec<Spot>) -> Self {
        let handlers = ir.handlers.iter().enumerate().map(|(n, h)| {
            let ops = h.code.len();
            let mut own: Vec<(usize, Spot)> = spots.iter().copied().enumerate().take(MAX_SPOTS)
                .filter(|(_, s)| usize::from(s.handler) == n && usize::from(s.at) <= ops && usize::from(s.reg) < h.regs.len())
                .collect();
            own.sort_by_key(|(_, s)| s.at);
            let first = (0..=ops + 1).map(|op| own.partition_point(|(_, s)| usize::from(s.at) < op) as u16).collect();
            Handler { ran: vec![0; ops], first, spots: own, acts: BTreeMap::new() }
        }).collect();
        Self { handlers, seen: vec![None; spots.len()], spots }
    }

    pub fn spots(&self) -> &[Spot] {
        &self.spots
    }

    /// What each spot last held, in the order they were asked for.
    pub fn seen(&self) -> &[Option<Seen>] {
        &self.seen
    }

    /// The stretches of ops that last ran at one tick, no earlier than
    /// `since`: the handler, the first op, the one after the last, the tick.
    pub fn ran(&self, since: u32) -> Vec<(u16, u16, u16, u32)> {
        let mut out: Vec<(u16, u16, u16, u32)> = Vec::new();
        for (n, h) in self.handlers.iter().enumerate() {
            for (op, ran) in h.ran.iter().enumerate() {
                let Some(tick) = ran.checked_sub(1).filter(|tick| *tick >= since) else { continue };
                let (n, op) = (n as u16, op as u16);
                match out.last_mut() {
                    Some((of, _, end, at)) if (*of, *end, *at) == (n, op, tick) => *end += 1,
                    _ => out.push((n, op, op + 1, tick)),
                }
            }
        }
        out
    }

    /// The last call of each op that does something in the game, by handler
    /// and op.
    pub fn acts(&self) -> impl Iterator<Item = (u16, u16, &Act)> {
        self.handlers.iter().enumerate().flat_map(|(n, h)| h.acts.iter().map(move |(op, act)| (n as u16, *op, act)))
    }

    /// The handler is at `pc`, after the op `before` of the same run.
    pub(crate) fn arrive(&mut self, handler: u16, before: Option<u16>, pc: usize, regs: &[i32], tick: u32) {
        let h = &self.handlers[usize::from(handler)];
        for (n, s) in &h.spots[usize::from(h.first[pc])..usize::from(h.first[pc + 1])] {
            if s.counts {
                if let Some(seen) = &mut self.seen[*n] {
                    seen.value += 1;
                }
            } else if before.is_some_and(|b| (s.from..s.at).contains(&b)) {
                self.seen[*n] = Some(Seen { tick, value: regs[usize::from(s.reg)] });
            }
        }
    }

    pub(crate) fn op(&mut self, handler: u16, op: u16, tick: u32) {
        self.handlers[usize::from(handler)].ran[usize::from(op)] = tick.saturating_add(1);
    }

    /// A loop starts at `op`.
    pub(crate) fn begins(&mut self, handler: u16, op: u16, tick: u32) {
        for (n, s) in &self.handlers[usize::from(handler)].spots {
            if s.counts && s.from == op {
                self.seen[*n] = Some(Seen { tick, value: 0 });
            }
        }
    }

    pub(crate) fn acts_now(&mut self, handler: u16, op: u16, act: Act) {
        self.handlers[usize::from(handler)].acts.insert(op, act);
    }
}

/// What the players and the teams of a match are called.
pub trait Names {
    fn player(&self, slot: u8) -> String;
    fn team(&self, team: u8) -> String;
    /// The team a player is on, in a game with teams.
    fn side(&self, slot: u8) -> Option<u8>;
}

/// A register's value as a reader is shown it: `true`, `3`, `Blue`,
/// `nobody`.
pub fn value(ir: &Ir, ty: Ty, v: i32, names: &dyn Names) -> String {
    let slot = u8::try_from(v).ok();
    let nth = |list: &[String]| usize::try_from(v).ok().and_then(|n| list.get(n).cloned());
    let named = |s: u16| ir.strings.get(usize::from(s)).cloned();
    match ty {
        Ty::Int => v.to_string(),
        Ty::Timer => seconds(v),
        Ty::Fixed => fixed(v),
        Ty::Bool => (v != 0).to_string(),
        Ty::Player => slot.map_or_else(|| "nobody".to_owned(), |p| names.player(p)),
        Ty::Team => slot.map_or_else(|| "no team".to_owned(), |t| names.team(t)),
        Ty::Object if v < 0 => "nothing".to_owned(),
        Ty::Object => "an object".to_owned(),
        Ty::Squad => format!("squad {}", v.saturating_add(1)),
        Ty::Class => nth(&ir.strings).unwrap_or_else(|| "another class".to_owned()),
        Ty::Text => nth(&ir.strings).map_or_else(|| "no text".to_owned(), |t| format!("\"{t}\"")),
        Ty::Tag => usize::try_from(v).ok().and_then(|n| ir.tags.get(n))
            .map_or_else(|| "nothing".to_owned(), |t| t.path.rsplit(['\\', '/']).next().unwrap_or(&t.path).to_owned()),
        Ty::Label => usize::try_from(v).ok().and_then(|n| ir.labels.get(n)).map_or_else(|| "nothing".to_owned(), |l| l.text.clone()),
        Ty::Enum(e) => ir.enums.get(usize::from(e)).zip(usize::try_from(v).ok())
            .and_then(|(e, n)| named(*e.variants.get(n)?)).unwrap_or_else(|| v.to_string()),
    }
}

/// How many turns a loop over `of` took: `2 flags`, `1 player`.
pub fn turns(n: i32, of: &str) -> String {
    let plural = if n == 1 || of.ends_with('s') { "" } else { "s" };
    format!("{n} {of}{plural}")
}

/// What an [`Act`] did: "Blue got 3", or the call with what it was given.
pub fn says(ir: &Ir, entry: u16, args: &[i32], names: &dyn Names) -> String {
    let Some(e) = caps::ENTRIES.get(usize::from(entry)) else { return String::new() };
    if let (caps::id::SCORE, [player, points]) = (entry, args) {
        let who = u8::try_from(*player).ok().map_or_else(|| "Nobody".to_owned(), |p| match names.side(p) {
            Some(team) => names.team(team),
            None => names.player(p),
        });
        let did = if *points < 0 { "lost" } else { "got" };
        return format!("{who} {did} {}", points.unsigned_abs());
    }
    let given: Vec<String> = e.args.iter().zip(args).map(|(ty, v)| match (entry, *ty) {
        // The widget goes by its place in the script.
        (caps::id::HUD_TEXT, Ty::Int) => usize::try_from(*v).ok().and_then(|n| ir.widgets.get(n))
            .and_then(|w| ir.strings.get(usize::from(w.name)).cloned()).unwrap_or_else(|| v.to_string()),
        (_, ty) => value(ir, ty, *v, names),
    }).collect();
    format!("{}({})", e.name, given.join(", "))
}

/// Whether `op` is a call that does something in the game.
pub(crate) fn does(op: &Op) -> Option<(u16, &[Reg])> {
    match op {
        Op::Call { entry, args, .. } if caps::ENTRIES[usize::from(*entry)].kind == caps::Kind::Action => Some((*entry, args)),
        _ => None,
    }
}

fn seconds(ticks: i32) -> String {
    let tenths = i64::from(ticks) * 10 / i64::from(caps::TICKS_PER_SECOND);
    if tenths % 10 == 0 { format!("{} s", tenths / 10) } else { format!("{}.{} s", tenths / 10, (tenths % 10).abs()) }
}

fn fixed(v: i32) -> String {
    let text = format!("{:.2}", f64::from(v) / f64::from(crate::ty::fixed::ONE));
    let text = text.trim_end_matches('0');
    if text.ends_with('.') { format!("{text}0") } else { text.to_owned() }
}

#[cfg(test)]
#[path = "trace_tests.rs"]
mod tests;
