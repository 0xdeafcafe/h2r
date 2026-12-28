//! A script or a global under another name, with everything that names it.
//!
//! A definition is found by its place in its table, so only words change: the
//! definition's own name, the head of each call to a static script, the
//! literals that hold a script and the reads of a global. No node is added or
//! moved, and each keeps its value.
use std::collections::BTreeSet;

use crate::expression::global_word;
use crate::interface::names::SCRIPT;
use crate::scenario::MAX_STRING_BYTES;
use crate::{Error, Item, Result, Scenario, invalid};

/// `ai_command_script`: a literal that holds a script by its place.
const COMMAND_SCRIPT: u16 = 21;
/// The most letters of a definition's name, which a zero ends.
pub const MAX_NAME: usize = 31;

impl Scenario {
    /// Why no script or global can be called `name`, or none when one can.
    /// `global` says which table it is to stand in.
    pub fn name_refusal(&self, global: bool, name: &str) -> Option<String> {
        let taken = if global {
            self.globals().iter().any(|g| g.name().ok() == Some(name))
        } else {
            self.scripts().iter().any(|s| s.name().ok() == Some(name))
        };
        if name.is_empty() {
            Some("Give it a name first".into())
        } else if name.len() > MAX_NAME {
            Some(format!("A name is at most {MAX_NAME} letters"))
        } else if name.bytes().any(|b| !b.is_ascii_graphic() || matches!(b, b'(' | b')' | b'"' | b';')) {
            Some("A name has no spaces, brackets, quotes or semicolons".into())
        } else if name.starts_with(|c: char| c.is_ascii_digit()) || matches!(name, "true" | "false" | "none") {
            Some(format!("{name} is a value, so nothing can be called that"))
        } else if taken {
            Some(format!("The level has a {} called {name}", if global { "global" } else { "script" }))
        } else {
            None
        }
    }

    /// The slots of the atoms that name `item`: the head of a call to it, a
    /// literal that holds it, or a read of it.
    fn naming(&self, item: Item) -> Result<BTreeSet<usize>> {
        let mut slots = BTreeSet::new();
        for (slot, node) in self.nodes.iter().enumerate().filter(|(_, n)| n.live()) {
            match item {
                Item::Script(i) if node.script_call() && usize::from(node.opcode) == i => {
                    slots.insert(crate::Datum(node.data).slot());
                }
                Item::Script(i) if node.atom() && !node.global() && node.value_type != 2
                    && matches!(node.opcode, SCRIPT | COMMAND_SCRIPT)
                    && node.data != u32::MAX && (node.data & 0xffff) as usize == i => { slots.insert(slot); }
                Item::Global(i) if node.global() && usize::from(global_word(node.data)?) == i => { slots.insert(slot); }
                _ => {}
            }
        }
        Ok(slots)
    }

    /// How often each of `sources` names `item`, its own definition's name
    /// not counted.
    pub fn uses_in(&self, item: Item, sources: &[&crate::ItemSource]) -> Result<Vec<usize>> {
        let slots = self.naming(item)?;
        let named = |t: &&crate::Token| {
            let head = self.node(t.datum).is_ok_and(|n| n.script_call() && slots.contains(&crate::Datum(n.data).slot()));
            head || slots.contains(&t.datum.slot())
        };
        Ok(sources.iter().map(|s| s.tokens.iter().filter(named).count()).collect())
    }

    /// The tables with `item` called `name`, and how many places in the
    /// scripts were changed with it.
    pub fn with_definition_named(&self, item: Item, name: &str) -> Result<(Scenario, usize)> {
        let global = matches!(item, Item::Global(_));
        if let Some(why) = self.name_refusal(global, name) {
            return Err(Error::Invalid(why));
        }
        let mut out = self.clone();
        let mut bytes = [0; 32];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        let gone = || invalid("the level has no such script or global");
        match item {
            Item::Script(i) => out.scripts.get_mut(i).ok_or_else(gone)?.name_bytes = bytes,
            Item::Global(i) => out.globals.get_mut(i).ok_or_else(gone)?.name_bytes = bytes,
        }
        let slots = self.naming(item)?;
        if !slots.is_empty() {
            if out.strings.len() + name.len() + 1 > MAX_STRING_BYTES {
                return Err(invalid("the script string table is full"));
            }
            let word = out.strings.len() as u32;
            out.strings.extend_from_slice(name.as_bytes());
            out.strings.push(0);
            for &slot in &slots {
                out.nodes[slot].string_offset = word;
            }
        }
        Ok((out, slots.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, Options, compile};

    fn text(s: &Scenario) -> String {
        let text = s.decompile(&Catalog::of_map(s).unwrap(), None).unwrap().source;
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn level() -> Scenario {
        let empty = Scenario::from_tables(&[], Vec::new(), &[], &[], &[]).unwrap();
        let source = "(global boolean g_seen false)
            (script static void place (sleep 30))
            (script dormant wave (begin (place) (set g_seen true) (sleep_until g_seen)))
            (script startup main (begin (wake wave) (place) (print \"place\")))";
        compile(&empty, &Catalog::of_map(&empty).unwrap(), source, &Options::default()).unwrap().scenario
    }

    #[test]
    fn a_script_takes_its_calls_with_it_and_a_string_of_the_same_word_stays() {
        let was = level();
        let at = was.scripts().iter().position(|s| s.name().unwrap() == "place").unwrap();
        let (now, uses) = was.with_definition_named(Item::Script(at), "put_them").unwrap();
        assert_eq!(uses, 2);
        now.verify_written().unwrap();
        now.validate(&Catalog::of_map(&now).unwrap()).unwrap();
        assert_eq!(text(&now), text(&was).replace("(place)", "(put_them)").replace("void place", "void put_them"));
        assert!(text(&now).contains("\"place\""), "a line of text is no use of the script");
        assert_eq!(now.nodes().len(), was.nodes().len());
        let each = was.decompile_each(&Catalog::of_map(&was).unwrap()).unwrap();
        let uses = was.uses_in(Item::Script(at), &each.iter().collect::<Vec<_>>()).unwrap();
        assert_eq!(uses.iter().sum::<usize>(), 2, "one in each of the two that call it: {uses:?}");
        // And back again.
        let (back, _) = now.with_definition_named(Item::Script(at), "place").unwrap();
        assert_eq!(text(&back), text(&was));
    }

    #[test]
    fn a_dormant_script_and_a_global_take_what_names_them() {
        let was = level();
        let at = was.scripts().iter().position(|s| s.name().unwrap() == "wave").unwrap();
        let (now, uses) = was.with_definition_named(Item::Script(at), "second_wave").unwrap();
        assert_eq!(uses, 1);
        assert!(text(&now).contains("(wake second_wave)"), "{}", text(&now));
        let (now, uses) = now.with_definition_named(Item::Global(0), "g_met").unwrap();
        assert_eq!(uses, 2);
        assert!(text(&now).contains("(set g_met true)") && !text(&now).contains("g_seen"), "{}", text(&now));
        now.validate(&Catalog::of_map(&now).unwrap()).unwrap();
    }

    #[test]
    fn a_name_that_can_not_be_had_says_why() {
        let was = level();
        let no = |name: &str| was.with_definition_named(Item::Script(0), name).unwrap_err().to_string();
        assert!(no("main").contains("The level has a script called main"));
        assert!(no("two words").contains("no spaces"));
        assert!(no(&"a".repeat(32)).contains("at most 31"));
        assert!(no("9th").contains("is a value"));
        // A script and a global may share a name.
        assert_eq!(was.name_refusal(false, "g_seen"), None);
    }
}
