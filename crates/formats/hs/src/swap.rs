//! Changed scripts for a level that is running
//! (docs/formats/hs/script-swap.md): the tables a running game holds, with
//! the source's definitions in them, laid so that what already runs is
//! undisturbed.
//!
//! [`plan`] compiles as [`crate::compile`] does, with three differences:
//!
//! - the replaced definitions' nodes stay, so a thread inside the old text
//!   can finish it, and so can one a checkpoint brings back;
//! - a definition that is as the level has it is left out;
//! - new string data goes in the blob's unused end where it fits. A table
//!   that has to grow gets room to spare, so that the next swap fits.
//!
//! What a running level cannot take is a [`Refusal::Cannot`], with why.
//! The threads are [`crate::vm::VmState`]'s ([`crate::vm::Threads`]).

use std::collections::BTreeSet;

use crate::cast::types::STRING;
use crate::compiler::{compile, first_difference, structural};
use crate::ide::syntax;
use crate::{Catalog, Item, Message, Node, Options, RETAIL_NODES, Scenario};

/// Free slots a node table that has to grow gets besides.
pub const NODE_ROOM: usize = 2048;
/// Unused bytes string data that has to grow gets besides.
pub const STRING_ROOM: usize = 8192;

/// The compiler's codes for tables that cannot hold the source.
const LIMITS: [&str; 2] = ["nodes.limit", "strings.limit"];

/// Why nothing is swapped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The source does not compile.
    Problems(Vec<Message>),
    /// It compiles, and the running level cannot take it.
    Cannot(String),
}

/// A script the source changed or added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub name: String,
    /// Its place in the script table.
    pub index: u16,
    /// Its kind (0 startup, 1 dormant, 2 continuous, 3 static).
    pub kind: u16,
    /// The level had no script of the name.
    pub added: bool,
    /// The node slots of its text as the level had it.
    pub was: BTreeSet<usize>,
}

/// The tables to put in the running level, and what differs.
#[derive(Debug, Clone)]
pub struct Plan {
    pub scenario: Scenario,
    pub scripts: Vec<Change>,
    /// Globals whose first value changed. A running level read it as it
    /// loaded: the global keeps the value it has.
    pub globals: Vec<String>,
    /// Definitions of the source that are as the level has them.
    pub unchanged: Vec<String>,
    /// The slots the new text took.
    pub new_nodes: Vec<usize>,
    /// Free slots left after it.
    pub free_nodes: usize,
}

impl Plan {
    /// Nothing differs from what runs.
    pub fn is_empty(&self) -> bool {
        self.scripts.is_empty() && self.globals.is_empty()
    }

    /// Write the string literals' data words as the level's load does
    /// (`0x002a0a28`): the string's address, for string data at `strings`.
    /// The new text's, or every one when the string data itself moved.
    pub fn place_strings(&mut self, strings: u32, moved: bool) {
        let nodes = &mut self.scenario.nodes;
        let all = 0..nodes.len();
        let slots: Vec<usize> = if moved { all.collect() } else { self.new_nodes.clone() };
        for slot in slots {
            let n = &mut nodes[slot];
            if n.live() && n.value_type == STRING {
                n.data = strings.wrapping_add(n.string_offset);
            }
        }
    }
}

/// `source`'s definitions for the level whose tables are `running`.
pub fn plan(running: &Scenario, catalog: &Catalog, source: &str, options: &Options<'_>) -> Result<Plan, Refusal> {
    let options = Options { keep_replaced: true, ..*options };
    let build = |text: &str| {
        compile(running, catalog, text, &options).map_err(|messages| {
            match messages.iter().find(|m| LIMITS.contains(&m.code)) {
                Some(m) => Refusal::Cannot(m.text.clone()),
                None => Refusal::Problems(messages),
            }
        })
    };
    let first = build(source)?;
    let same: Vec<bool> = first.items.iter().map(|&i| unchanged(running, &first.scenario, i)).collect::<Result<_, _>>()?;
    let unchanged = names(&first.scenario, first.items.iter().zip(&same).filter(|(_, same)| **same).map(|(i, _)| *i));
    if same.iter().all(|&s| s) {
        let free_nodes = free(running);
        return Ok(Plan { scenario: running.clone(), scripts: vec![], globals: vec![], unchanged, new_nodes: vec![], free_nodes });
    }
    let compiled = if unchanged.is_empty() { first } else { build(&without(source, &same))? };

    let (mut scripts, mut globals) = (Vec::new(), Vec::new());
    for &item in &compiled.items {
        let name = names(&compiled.scenario, [item]).remove(0);
        match item {
            Item::Global(i) => {
                let Some(was) = running.globals.get(i) else {
                    return Err(Refusal::Cannot(format!(
                        "{name} is a new global, and the running level has no place for its value"
                    )));
                };
                if was.value_type != compiled.scenario.globals[i].value_type {
                    return Err(Refusal::Cannot(format!("the type of the global {name} changed, and the running level holds a value of the old one")));
                }
                globals.push(name);
            }
            Item::Script(i) => {
                let now = &compiled.scenario.scripts[i];
                let was = running.scripts.get(i);
                if let Some(was) = was {
                    if was.kind != now.kind {
                        return Err(Refusal::Cannot(format!("{name} is another kind of script now, and the level chose how it runs as it loaded")));
                    }
                    if was.return_type != now.return_type {
                        return Err(Refusal::Cannot(format!("{name} returns another type now, and the scripts that call it were built for the old one")));
                    }
                }
                scripts.push(Change {
                    name,
                    index: i as u16,
                    kind: now.kind,
                    added: was.is_none(),
                    was: was.map(|s| structural(running, &[s.root])).unwrap_or_default(),
                });
            }
        }
    }

    let mut scenario = compiled.scenario;
    let new_nodes: Vec<usize> = (0..scenario.nodes.len())
        .filter(|&i| scenario.nodes[i].live() && running.nodes.get(i) != Some(&scenario.nodes[i]))
        .collect();
    settle_strings(running, &mut scenario, &new_nodes);
    let had = running.nodes.len();
    if scenario.nodes.len() > had {
        let room = (scenario.nodes.len() + NODE_ROOM).min(RETAIL_NODES).max(scenario.nodes.len());
        scenario.nodes.resize(room, EMPTY);
    }
    let free_nodes = free(&scenario);
    Ok(Plan { scenario, scripts, globals, unchanged, new_nodes, free_nodes })
}

/// An unused slot.
const EMPTY: Node = Node {
    salt: 0,
    opcode: 0,
    value_type: 0,
    flags: 0,
    next: crate::Datum::NULL,
    string_offset: 0,
    data: 0,
};

fn free(s: &Scenario) -> usize {
    s.nodes.iter().filter(|n| !n.live()).count()
}

fn names(s: &Scenario, items: impl IntoIterator<Item = Item>) -> Vec<String> {
    items
        .into_iter()
        .map(|item| match item {
            Item::Script(i) => s.scripts[i].name(),
            Item::Global(i) => s.globals[i].name(),
        })
        .map(|name| name.unwrap_or_default().to_owned())
        .collect()
}

/// Whether the definition reads as the level already has it.
fn unchanged(running: &Scenario, now: &Scenario, item: Item) -> Result<bool, Refusal> {
    let (was, new) = match item {
        Item::Script(i) => match running.scripts.get(i) {
            Some(was) if (was.kind, was.return_type) == (now.scripts[i].kind, now.scripts[i].return_type) => {
                (was.root, now.scripts[i].root)
            }
            _ => return Ok(false),
        },
        Item::Global(i) => match running.globals.get(i) {
            Some(was) if was.value_type == now.globals[i].value_type => (was.root, now.globals[i].root),
            _ => return Ok(false),
        },
    };
    first_difference(running, was, now, new)
        .map(|difference| difference.is_none())
        .map_err(|e| Refusal::Cannot(e.to_string()))
}

/// `source` with the definitions `gone` marks blanked, every other byte
/// and line where it was.
fn without(source: &str, gone: &[bool]) -> String {
    let mut bytes = source.as_bytes().to_vec();
    for (item, _) in syntax::parse(source).items.iter().zip(gone).filter(|(_, gone)| **gone) {
        let (start, end) = item.span();
        for b in &mut bytes[start..end] {
            if !matches!(*b, b'\n' | b'\r') {
                *b = b' ';
            }
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| source.to_owned())
}

/// Whether a node's string offset is its token's place. On any other it
/// is what the game's own compiler left.
fn names_a_token(n: &Node) -> bool {
    n.live() && n.atom() && n.string_offset != u32::MAX && (n.value_type == 2 || n.global() || n.opcode >= STRING)
}

/// Bytes of the level's string data in use: past its last text and the
/// text of every node of `now` that names one there.
fn used_strings(running: &Scenario, now: &Scenario) -> usize {
    let held = running.strings.len();
    let text = running.strings.iter().rposition(|&b| b != 0).map_or(0, |at| at + 2);
    now.nodes
        .iter()
        .filter(|n| names_a_token(n) && (n.string_offset as usize) < held)
        .filter_map(|n| Some(n.string_offset as usize + now.string_bytes(n.string_offset).ok()?.len() + 1))
        .fold(text, usize::max)
        .min(held)
}

/// The compiler appends new tokens. Move them into the blob's unused end
/// when they fit, else give the grown blob room to spare.
fn settle_strings(running: &Scenario, now: &mut Scenario, new_nodes: &[usize]) {
    let held = running.strings.len();
    let added = now.strings.len() - held;
    if added == 0 {
        return;
    }
    let used = used_strings(running, now);
    if used + added > held {
        now.strings.resize(held + added + STRING_ROOM, 0);
        return;
    }
    let tail = now.strings.split_off(held);
    now.strings[used..used + added].copy_from_slice(&tail);
    for &slot in new_nodes {
        let n = &mut now.nodes[slot];
        if names_a_token(n) && n.string_offset as usize >= held {
            n.string_offset -= (held - used) as u32;
        }
    }
}

#[cfg(test)]
#[path = "swap_tests.rs"]
mod tests;
