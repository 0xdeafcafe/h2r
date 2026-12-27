//! What changed in a level's document (`levels/<map>.level.toml`), by the
//! things that stand in the level: which moved, came and went, and what else
//! of each is another.

use std::collections::{BTreeSet, HashMap};

use content::level_doc::{BlockDoc, LevelDoc, RowDoc, RowId, SUFFIX, Val};

use super::{Value, says};
use crate::app::field_addr::FieldPath;
use crate::app::field_says::{self, Angles, Says};

/// The most values that are shown of one document.
const VALUES: usize = 300;
/// The most things whose places are looked for in a picture.
const PLACES: usize = 48;
/// A thing that went less far than this did not move, in world units.
const STILL: f32 = 0.02;

/// Where a thing of the level stood.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    /// It was not there.
    Gone,
    At([f32; 3]),
    /// Its place in its list: the level says where that is.
    Row(usize),
}

/// A thing of the level that changed, before and after.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// The list it is in: `crates`.
    pub list: String,
    pub name: String,
    pub spots: [Spot; 2],
}

/// What a level's document says is another.
#[derive(Debug, Default)]
pub(super) struct Changed {
    pub places: Vec<Place>,
    pub values: Vec<Value>,
    pub note: String,
}

/// The map whose document `file` of a package is.
pub(super) fn map_of(file: &str) -> Option<&str> {
    file.strip_prefix("levels/")?.strip_suffix(SUFFIX)
}

/// One list of a level, as a document has it.
struct List<'a> {
    /// The place of each row in it.
    at: HashMap<RowId, usize>,
    changed: HashMap<RowId, &'a RowDoc>,
}

impl<'a> List<'a> {
    /// The list `block` says; the map's own `rows` where there is none.
    fn of(block: Option<&'a BlockDoc>, rows: u32) -> Option<Self> {
        let ids = match block {
            Some(block) => block.ids().ok()?,
            None => (0..rows).map(RowId::Source).collect(),
        };
        let changed = block.into_iter().flat_map(|b| &b.changed).filter_map(|row| Some((row.id.parse().ok()?, row))).collect();
        Some(Self { at: ids.into_iter().enumerate().map(|(n, id)| (id, n)).collect(), changed })
    }

    fn spot(&self, id: RowId) -> Spot {
        let Some(at) = self.at.get(&id) else { return Spot::Gone };
        match self.changed.get(&id).and_then(|row| row.set.get("position")) {
            Some(Val::Vec(p)) => Spot::At(p.map(|v| v as f32)),
            _ => Spot::Row(*at),
        }
    }
}

/// What is another between two states of a level's document, `None` where
/// there was none. None where one does not read, or nothing that stands in
/// the level changed.
pub(super) fn changed(was: Option<&[u8]>, is: Option<&[u8]>) -> Option<Changed> {
    let read = |bytes: Option<&[u8]>| match bytes {
        Some(bytes) => LevelDoc::parse(std::str::from_utf8(bytes).ok()?).ok(),
        None => Some(LevelDoc::default()),
    };
    let docs = [read(was)?, read(is)?];
    let key = docs.iter().rev().map(|d| d.scenario.as_str()).find(|s| !s.is_empty()).unwrap_or_default();
    let kinds: BTreeSet<&str> = docs.iter().flat_map(|d| &d.blocks).map(|b| b.kind.as_str()).collect();
    let mut out = Changed::default();
    let [mut moved, mut came, mut went, mut other] = [0usize; 4];
    for kind in kinds {
        let blocks = docs.each_ref().map(|d| d.blocks.iter().find(|b| b.kind == kind));
        let rows = blocks.iter().flatten().next().map_or(0, |b| b.rows);
        let [Some(a), Some(b)] = blocks.map(|b| List::of(b, rows)) else { continue };
        let mut ids: BTreeSet<RowId> = a.changed.keys().chain(b.changed.keys()).copied().collect();
        ids.extend(a.at.keys().filter(|id| !b.at.contains_key(id)));
        ids.extend(b.at.keys().filter(|id| !a.at.contains_key(id)));
        for id in ids {
            let spots = [a.spot(id), b.spot(id)];
            let set = [&a, &b].map(|list| list.changed.get(&id).copied());
            let same = set[0].map(|r| (&r.set, &r.raw)) == set[1].map(|r| (&r.set, &r.raw));
            let name = name(kind, id, set);
            let value = |field: &str, words: &str, was: String, is: String| Value {
                id: format!("level/{kind}/{id}/{field}"),
                name: if words.is_empty() { name.clone() } else { format!("{name} \u{203a} {words}") },
                was,
                is,
                off: Some("Undo the whole level's edit, or change this one in the level".to_owned()),
                ..Value::default()
            };
            match spots {
                [Spot::Gone, Spot::Gone] => continue,
                [Spot::Gone, _] => {
                    came += 1;
                    out.values.push(value("row", "", String::new(), "New".into()));
                }
                [_, Spot::Gone] => {
                    went += 1;
                    out.values.push(value("row", "", "There".into(), "Removed".into()));
                }
                _ if same => continue,
                [was, is] => {
                    let still = match (was, is) {
                        (Spot::At(a), Spot::At(b)) => a.iter().zip(b).all(|(a, b)| (a - b).abs() < STILL),
                        (Spot::Row(_), Spot::Row(_)) => true,
                        _ => false,
                    };
                    if still { other += 1 } else { moved += 1 }
                    let at = b.at.get(&id).copied().unwrap_or(0);
                    out.values.extend(fields(key, &format!("{kind}[{at}]"), set).map(|(field, words, was, is)| value(&field, &words, was, is)));
                }
            }
            if out.places.len() < PLACES {
                out.places.push(Place { list: kind.to_owned(), name, spots });
            }
        }
    }
    if out.places.is_empty() {
        return None;
    }
    out.values.truncate(VALUES);
    let parts = [(moved, "moved"), (came, "new"), (went, "removed"), (other, "changed")];
    out.note = parts.iter().filter(|(n, _)| *n > 0).map(|(n, did)| format!("{n} {did}")).collect::<Vec<_>>().join(", ");
    Some(out)
}

/// A row by the tag it places, else by its list and its id.
fn name(kind: &str, id: RowId, set: [Option<&RowDoc>; 2]) -> String {
    let tag = set.iter().rev().flatten().find_map(|row| match row.set.get("palette_index") {
        Some(Val::Text(tag)) => Some(says::name_of_tag(tag)),
        _ => None,
    });
    let number = match id {
        RowId::Source(n) | RowId::Added(n) => n,
    };
    tag.unwrap_or_else(|| format!("{} {number}", says::one_of(kind)))
}

/// The fields of a row that differ: each by its key and its name, and in the
/// form's words before and after.
fn fields<'a>(key: &'a str, place: &'a str, set: [Option<&'a RowDoc>; 2]) -> impl Iterator<Item = (String, String, String, String)> + 'a {
    let names: BTreeSet<&str> = set.into_iter().flatten().flat_map(|row| row.set.keys()).map(String::as_str).collect();
    let of = move |side: usize, field: &str| set[side].and_then(|row| row.set.get(field));
    names.into_iter().filter(move |field| of(0, field) != of(1, field)).map(move |field| {
        let path = format!("{place}.{field}");
        let said = |v: Option<&Val>| match v {
            Some(v) => serde_json::to_value(v).map_or_else(|_| String::new(), |v| field_says::value(key, &path, &v, Angles::Stored)),
            None => "As in the map".to_owned(),
        };
        let words = Says::of(key, &path).map_or_else(|| FieldPath::new(field).words(), |says| says.label());
        (field.to_owned(), words, said(of(0, field)), said(of(1, field)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(block: &str) -> Vec<u8> {
        format!("version = 1\nmap = \"coast\"\nscenario = 'scnr:scenarios\\multi\\coast\\coast'\nnext = 2\n\n[[block]]\nkind = \"crates\"\nrows = 4\nhash = \"0f1e2d3c4b5a6978\"\n{block}").into_bytes()
    }

    #[test]
    fn it_says_which_things_moved_came_and_went() {
        let was = doc("[[block.row]]\nid = \"1\"\n[block.row.set]\nposition = [1.0, 2.0, 3.0]\n");
        let is = doc(
            "listed = 1\npalette = ['bloc:objects\\big_crate']\norder = \"0-2 +1\"\n\
             [[block.row]]\nid = \"1\"\n[block.row.set]\nposition = [4.0, 2.0, 3.0]\n\
             [[block.row]]\nid = \"2\"\n[block.row.set]\nposition = [9.0, 0.0, 0.0]\n\
             [[block.row]]\nid = \"+1\"\n[block.row.set]\npalette_index = 'bloc:objects\\big_crate'\nposition = [0.0, 0.0, 1.0]\n",
        );
        let all = changed(Some(&was), Some(&is)).unwrap();
        assert_eq!(all.note, "2 moved, 1 new, 1 removed");
        let place = |n: usize| (all.places[n].name.as_str(), all.places[n].spots);
        assert_eq!(place(0), ("Crate 1", [Spot::At([1.0, 2.0, 3.0]), Spot::At([4.0, 2.0, 3.0])]));
        assert_eq!(place(1), ("Crate 2", [Spot::Row(2), Spot::At([9.0, 0.0, 0.0])]), "the map says where it stood");
        assert_eq!(place(2), ("Crate 3", [Spot::Row(3), Spot::Gone]));
        assert_eq!(place(3), ("Big crate", [Spot::Gone, Spot::At([0.0, 0.0, 1.0])]));
        assert_eq!(all.values.len(), 4);
        assert_eq!((all.values[1].was.as_str(), all.values[3].is.as_str()), ("As in the map", "New"));
    }

    #[test]
    fn a_first_edit_and_one_of_nothing_that_stands_there() {
        let one = doc("[[block.row]]\nid = \"1\"\n[block.row.set]\nposition = [1.0, 2.0, 3.0]\n");
        assert_eq!(changed(None, Some(&one)).unwrap().places.len(), 1);
        assert!(changed(Some(&one), Some(&one)).is_none());
        assert!(changed(Some(b"not a level"), Some(&one)).is_none());
        assert_eq!((map_of("levels/coast.level.toml"), map_of("levels/coast.fog.json")), (Some("coast"), None));
    }
}
