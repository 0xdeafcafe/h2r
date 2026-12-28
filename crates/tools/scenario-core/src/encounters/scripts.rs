//! Which encounters name one of the level's scripts, and another name for it
//! in all of them (docs/tools/scenario-edit/encounters.md, "The scripts they name").
//!
//! A squad and each of its starting locations name the script run as they
//! are placed, an order the one run as it is taken, and a condition of an AI
//! trigger the one it asks. Each keeps the script's name and its place in
//! the level's list. Another name leaves the place as it is.
use super::{Encounters, name32, put_name32};
use crate::Result;

/// Where the 32 bytes of a script's name are.
const SQUAD: usize = 0x50;
const START: usize = 0x40;
const ORDER: usize = 0x2c;
const CONDITION: usize = 0x10;

/// How many squads, orders and AI triggers name a script. A squad counts
/// once, however many of its starting locations name it, and so does a
/// trigger.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScriptUses {
    pub squads: usize,
    pub orders: usize,
    pub triggers: usize,
}

impl ScriptUses {
    pub fn total(self) -> usize {
        self.squads + self.orders + self.triggers
    }

    /// `2 squads, 1 order and 1 trigger`, with what there is none of left
    /// out. Empty with none at all.
    pub fn words(self) -> String {
        let all = [(self.squads, "squad"), (self.orders, "order"), (self.triggers, "trigger")];
        let mut words: Vec<String> = all
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, one)| format!("{n} {one}{}", if n == 1 { "" } else { "s" }))
            .collect();
        let Some(last) = words.pop() else { return String::new() };
        if words.is_empty() { last } else { format!("{} and {last}", words.join(", ")) }
    }
}

/// How many of `all`, each the places it can name a script at, name `name`.
fn count<'a>(all: impl Iterator<Item = Vec<(&'a [u8], usize)>>, name: &str) -> usize {
    all.filter(|places| places.iter().any(|(raw, at)| names(raw, *at, name))).count()
}

/// Scripts ignore case in a name.
fn names(raw: &[u8], at: usize, name: &str) -> bool {
    !name.is_empty() && name32(raw, at).eq_ignore_ascii_case(name)
}

impl Encounters {
    /// What names the script `name`.
    pub fn script_uses(&self, name: &str) -> ScriptUses {
|rows: &'_ [Vec<u8>], at: usize| rows.iter().map(|r| (r.clone(), at)).collect::<Vec<_>>();
        let _ = inner;
        ScriptUses {
            squads: count(
                self.squads.iter().map(|s| {
                    let starts = s.starts.iter().map(|r| (r.as_slice(), START));
                    std::iter::once((s.raw.as_slice(), SQUAD)).chain(starts).collect()
                }),
                name,
            ),
            orders: self.orders.iter().filter(|o| names(&o.raw, ORDER, name)).count(),
            triggers: count(
                self.triggers.iter().map(|t| t.conditions.iter().map(|r| (r.as_slice(), CONDITION)).collect()),
                name,
            ),
        }
    }

    /// Gives the script `old` the name `new` in everything that names it.
    /// Answers what did.
    pub fn rename_script(&mut self, old: &str, new: &str) -> Result<ScriptUses> {
        let uses = self.script_uses(old);
        let squads = self.squads.iter_mut().flat_map(|s| {
            std::iter::once((&mut s.raw, SQUAD)).chain(s.starts.iter_mut().map(|r| (r, START)))
        });
        let orders = self.orders.iter_mut().map(|o| (&mut o.raw, ORDER));
        let conditions = self.triggers.iter_mut().flat_map(|t| t.conditions.iter_mut().map(|r| (r, CONDITION)));
        for (raw, at) in squads.chain(orders).chain(conditions) {
            if names(raw, at, old) {
                put_name32(raw, at, new)?;
            }
        }
        Ok(uses)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Order, Squad, Trigger, layout};
    use super::*;

    fn element(size: usize, at: usize, script: &str) -> Vec<u8> {
        let mut raw = vec![0; size];
        put_name32(&mut raw, at, script).unwrap();
        raw
    }

    fn level() -> Encounters {
        let squad = |own: &str, starts: &[&str]| Squad {
            raw: element(layout::SQUADS.1, SQUAD, own),
            starts: starts.iter().map(|s| element(layout::STARTS.1, START, s)).collect(),
        };
        let trigger = |asks: &[&str]| Trigger {
            raw: vec![0; layout::TRIGGERS.1],
            conditions: asks.iter().map(|s| element(layout::CONDITIONS.1, CONDITION, s)).collect(),
        };
        Encounters {
            squads: vec![squad("guard", &["guard", "Guard"]), squad("", &["guard"]), squad("guards", &[""])],
            orders: vec![Order { raw: element(layout::ORDERS.1, ORDER, "guard"), ..Order::default() }],
            triggers: vec![trigger(&["", "guard", "guard"]), trigger(&["other"])],
            ..Encounters::default()
        }
    }

    #[test]
    fn a_script_takes_another_name_in_all_that_names_it() {
        let mut e = level();
        let was = e.clone();
        let uses = ScriptUses { squads: 2, orders: 1, triggers: 1 };
        assert_eq!(e.script_uses("GUARD"), uses);
        assert_eq!(e.rename_script("guard", "watch").unwrap(), uses);
        assert_eq!(e.script_uses("guard"), ScriptUses::default());
        assert_eq!(e.script_uses("watch"), uses);
        // A name that only starts with it stays, and so does one of nothing.
        assert_eq!(e.squads[2], was.squads[2]);
        assert_eq!(e.triggers[1], was.triggers[1]);
        assert_eq!(e.script_uses(""), ScriptUses::default());
    }

    #[test]
    fn the_words_leave_out_what_there_is_none_of() {
        let words = |squads, orders, triggers| ScriptUses { squads, orders, triggers }.words();
        assert_eq!(words(2, 1, 1), "2 squads, 1 order and 1 trigger");
        assert_eq!(words(0, 0, 3), "3 triggers");
        assert_eq!(words(1, 2, 0), "1 squad and 2 orders");
        assert_eq!(words(0, 0, 0), "");
    }
}
