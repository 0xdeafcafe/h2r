//! A scenario's scripts for a game that has only retail's builtins
//! (docs/formats/hs/haloscript.md, "Host builtins"): each call of a host
//! builtin becomes a value of its type, so nothing of the script around it
//! changes and no table grows.
//!
//! | The call | Becomes |
//! |---|---|
//! | one that returns nothing | `none`, a void literal, which does nothing |
//! | `time_of_day_get` | `-1`, what it returns where no time of day is set |
//!
//! Retail reads its builtin table by a call's index without looking whether
//! there is one, so a map with such a call left in it runs whatever lies
//! past the table's end.
use std::collections::{BTreeMap, BTreeSet};

use crate::{Datum, HOST_BUILTINS, HostBuiltin, Node, RETAIL_BUILTINS, Scenario};

/// The type of a call that returns nothing.
const VOID: u16 = 4;
/// Atom, retained: how the compiler flags a literal.
const LITERAL: u16 = 9;

/// A call of a host builtin that was taken out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostCall {
    /// The script or the global it is in; empty for one nothing reaches.
    pub from: String,
    /// The builtin; empty for an index no builtin has.
    pub builtin: &'static str,
}

/// The nodes to write over the scenario's own, by slot, and what they say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WithoutHost {
    pub nodes: Vec<(usize, Node)>,
    pub calls: Vec<HostCall>,
}

/// The builtin a call's index names past retail's.
fn host(node: &Node) -> Option<Option<&'static HostBuiltin>> {
    let past = usize::from(node.opcode).checked_sub(RETAIL_BUILTINS)?;
    (node.live() && !node.atom() && !node.script_call()).then(|| HOST_BUILTINS.get(past))
}

impl Scenario {
    /// What to change so that no script calls a host builtin.
    pub fn without_host_builtins(&self) -> WithoutHost {
        let mut out = WithoutHost::default();
        if !self.nodes.iter().any(|n| host(n).is_some()) {
            return out;
        }
        let owners = self.owners();
        for (slot, node) in self.nodes.iter().enumerate() {
            let Some(builtin) = host(node) else { continue };
            // What `time_of_day_get` says where there is no time of day.
            // No other builtin of ours returns a value.
            let data = if node.value_type == VOID { 0 } else { (-1.0f32).to_bits() };
            let opcode = builtin.map_or(node.value_type, |b| b.return_type);
            out.nodes.push((slot, Node { opcode, flags: LITERAL, string_offset: u32::MAX, data, ..*node }));
            // The name of the builtin goes; its arguments stay where they
            // are, with nothing leading to them.
            let head = Datum(node.data).slot();
            if let Some(name) = self.nodes.get(head) {
                out.nodes.push((head, Node { salt: 0, ..*name }));
            }
            out.calls.push(HostCall {
                from: owners.get(&slot).cloned().unwrap_or_default(),
                builtin: builtin.map_or("", |b| b.name),
            });
        }
        out
    }

    /// The script or the global each node is written in, by slot.
    fn owners(&self) -> BTreeMap<usize, String> {
        let scripts = self.scripts.iter().map(|s| (s.name(), s.root));
        let globals = self.globals.iter().map(|g| (g.name(), g.root));
        let mut out = BTreeMap::new();
        for (name, root) in scripts.chain(globals) {
            let Ok(name) = name else { continue };
            let mut todo = vec![root];
            let mut seen = BTreeSet::new();
            while let Some(at) = todo.pop() {
                let Ok(node) = self.node(at) else { continue };
                if !seen.insert(at.slot()) {
                    continue;
                }
                out.entry(at.slot()).or_insert_with(|| name.to_owned());
                todo.push(node.next);
                if !node.atom() {
                    todo.push(Datum(node.data));
                }
            }
        }
        out
    }
}
