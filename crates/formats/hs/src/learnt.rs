//! The builtin names a whole disc spells: each map's own calls, taken
//! together (docs/formats/hs/haloscript.md, "Executable builtin and type
//! tables"). It is read from the owner's disc and kept beside it, never
//! committed.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Catalog, Result, Scenario};

/// Names by builtin index, each with the first map that spells it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learnt {
    names: BTreeMap<u16, Spelt>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Spelt {
    name: String,
    map: String,
}

impl Learnt {
    /// The names `scenario`, the scripts of `map`, calls builtins by.
    pub fn of(map: &str, scenario: &Scenario, catalog: &Catalog) -> Result<Self> {
        scenario.validate(catalog)?;
        let spelt = |name| Spelt { name, map: map.to_owned() };
        Ok(Self { names: scenario.builtin_names()?.into_iter().map(|(i, name)| (i, spelt(name))).collect() })
    }

    /// Takes another map's names in; a builtin named already keeps its name.
    /// The answer says which are spelt another way there.
    pub fn take(&mut self, other: Self) -> Vec<String> {
        let mut disagree = Vec::new();
        for (index, spelt) in other.names {
            match self.names.get(&index) {
                None => {
                    self.names.insert(index, spelt);
                }
                Some(was) if was.name != spelt.name => {
                    disagree.push(format!("function {index} is {} in {} and {} in {}", was.name, was.map, spelt.name, spelt.map));
                }
                Some(_) => {}
            }
        }
        disagree
    }

    /// Names given by index, as `map` is said to spell them.
    pub fn from_names(map: &str, names: impl IntoIterator<Item = (u16, String)>) -> Self {
        let spelt = |name| Spelt { name, map: map.to_owned() };
        Self { names: names.into_iter().map(|(i, name)| (i, spelt(name))).collect() }
    }

    pub fn name(&self, index: usize) -> Option<&str> {
        Some(self.at(index)?.name.as_str())
    }

    /// The map that names the builtin.
    pub fn map(&self, index: usize) -> Option<&str> {
        Some(self.at(index)?.map.as_str())
    }

    fn at(&self, index: usize) -> Option<&Spelt> {
        self.names.get(&u16::try_from(index).ok()?)
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{Exe, Tables};

    fn calls(map: &str, names: &[(u16, &str)]) -> Learnt {
        let catalog = Exe { types: vec!["void".into()], ..Exe::default() }.catalog();
        let mut t = Tables::new();
        for (i, (index, name)) in names.iter().enumerate() {
            let root = t.call(*index, name, 0, &[]);
            t.script(&format!("script_{i}"), 0, 0, root);
        }
        Learnt::of(map, &t.scenario(), &catalog).unwrap()
    }

    #[test]
    fn a_name_is_the_first_maps_that_spells_it() {
        let mut all = calls("tower", &[(3, "invented_open")]);
        assert_eq!(all.take(calls("yard", &[(3, "invented_open"), (8, "invented_shut")])), [""; 0]);
        assert_eq!((all.name(3), all.map(3)), (Some("invented_open"), Some("tower")));
        assert_eq!((all.name(8), all.map(8)), (Some("invented_shut"), Some("yard")));
        assert_eq!((all.name(4), all.len()), (None, 2));

        let disagree = all.take(calls("wall", &[(8, "invented_close")]));
        assert_eq!(disagree, ["function 8 is invented_shut in yard and invented_close in wall"]);
        assert_eq!(all.name(8), Some("invented_shut"));
    }

    #[test]
    fn it_is_kept_as_text_and_read_again() {
        let all = calls("tower", &[(3, "invented_open")]);
        let text = serde_json::to_string(&all).unwrap();
        assert_eq!(serde_json::from_str::<Learnt>(&text).unwrap(), all);
    }
}
