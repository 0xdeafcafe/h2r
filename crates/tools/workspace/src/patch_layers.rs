//! A field's value everywhere and its value for one map
//! (docs/apps/studio/editor-tags.md, "Everywhere, or one level"), as `set`
//! patches of one package.
//!
//! The value everywhere is a line of a patch whose `maps` is a class word;
//! the value for one map a line of a patch that names it. Patches apply in
//! list order and the last wins, so a map's own line sits after the line it
//! stands over. [`file_layers`] keeps it that way: it changes the one line a
//! value is in, never the other layer's, and a map's line goes when it says
//! what the map has without it.
use std::collections::BTreeSet;

use content::package::{MapScope, Maps};
use serde_yaml_ng::Value;

use crate::edit::{SetLine, TagEdit};
use crate::patches::{Filed, Patch, next_id};

/// Which maps a field's value is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// Every map that has the tag.
    Everywhere,
    /// The map it was made on.
    Level,
}

/// The map a draft is of, and what its lines are for.
pub struct Draft<'a> {
    pub map: &'a str,
    /// Whether a patch's `maps` reaches the map.
    pub reaches: &'a dyn Fn(&Maps) -> bool,
    /// The maps a tag's `block` lines take.
    pub blocks: &'a dyn Fn(&str) -> Maps,
    /// What a `(tag, path)` value is for.
    pub layer: &'a dyn Fn(&str, &str) -> Layer,
    /// The value the map has for `(tag, path)` without this package.
    pub under: &'a dyn Fn(&str, &str) -> Option<Value>,
}

/// Whether two line values are one value: a number written as an integer
/// is the same number written as a float.
pub fn same(a: &Value, b: &Value) -> bool {
    a == b || matches!((a.as_f64(), b.as_f64()), (Some(x), Some(y)) if x == y)
}

fn plain(p: &Patch) -> bool {
    p.block.is_empty() && p.raw.is_none() && p.new.is_none() && p.take.is_none()
}

fn is_level(maps: &Maps) -> bool {
    matches!(maps, Maps::Names(_))
}

/// Whether `maps` names `map` and no other.
fn only(maps: &Maps, map: &str) -> bool {
    matches!(maps, Maps::Names(n) if !n.is_empty() && n.iter().all(|x| x.eq_ignore_ascii_case(map)))
}

/// Whether `path` is inside an element of `list` (`parts[2].value` of
/// `parts`).
pub fn in_list(path: &str, list: &str) -> bool {
    path.strip_prefix(list).is_some_and(|rest| rest.starts_with('['))
}

/// Whether patch `p` has a `set` line for `path` of `tag`.
fn holds(p: &Patch, tag: &str, path: &str) -> bool {
    plain(p) && p.tag == tag && p.set.iter().any(|l| l.path == path)
}

/// Take `path`'s line out of patch `p`; a patch left with none is
/// `emptied`, and goes when the whole draft is filed.
fn drop_line(p: &mut Patch, path: &str, emptied: &mut BTreeSet<String>) {
    p.set.retain(|l| l.path != path);
    if p.set.is_empty() {
        emptied.insert(p.id.clone());
    }
}

/// Take `map`'s own value of `path` out of the patches from `floor` on;
/// other maps a patch names keep theirs. Whether there was one.
fn drop_level(
    list: &mut Vec<Patch>,
    floor: usize,
    tag: &str,
    path: &str,
    map: &str,
    emptied: &mut BTreeSet<String>,
) -> bool {
    let mut had = false;
    let mut i = floor;
    while i < list.len() {
        let names = match &list[i].maps {
            Maps::Names(n) if n.iter().any(|x| x.eq_ignore_ascii_case(map)) && holds(&list[i], tag, path) => n.clone(),
            _ => {
                i += 1;
                continue;
            }
        };
        had = true;
        let others: Vec<String> = names.into_iter().filter(|x| !x.eq_ignore_ascii_case(map)).collect();
        if others.is_empty() {
            drop_line(&mut list[i], path, emptied);
        } else if list[i].set.len() == 1 {
            list[i].maps = Maps::Names(others);
        } else {
            // The patch's other lines stay for every map it names.
            let mut apart = list[i].clone();
            apart.id = next_id(list);
            apart.maps = Maps::Names(others);
            apart.set.retain(|l| l.path == path);
            list[i].set.retain(|l| l.path != path);
            list.insert(i + 1, apart);
            i += 1;
        }
        i += 1;
    }
    had
}

/// Set `path`'s line of patch `p` to `line`'s value.
fn update(p: &mut Patch, line: &SetLine) -> String {
    if let Some(x) = p.set.iter_mut().find(|x| x.path == line.path) {
        x.value = line.value.clone();
        if x.from.is_none() {
            x.from = line.from.clone();
        }
    }
    p.id.clone()
}

/// A Save of a draft into `list`, each value into the layer it is for.
/// A tag's `block` lines become one new patch as
/// [`crate::patches::file_draft`] files them, and a line inside a list they
/// change goes after it. `resets` are the values that are the disc's again:
/// one for everywhere comes out of the package.
pub fn file_layers(list: &mut Vec<Patch>, now: &[TagEdit], resets: &[(String, String)], at: &Draft) -> Filed {
    let mut out = Filed::default();
    let mut emptied = BTreeSet::new();
    let own = || Maps::Names(vec![at.map.to_owned()]);
    for e in now {
        let mut after = 0;
        if !e.block.is_empty() {
            let id = next_id(list);
            list.push(Patch {
                id: id.clone(),
                label: None,
                tag: e.tag.clone(),
                maps: (at.blocks)(&e.tag),
                on: true,
                block: e.block.clone(),
                set: Vec::new(),
                raw: None,
                new: None,
                take: None,
            });
            out.blocks.push((e.tag.clone(), id));
            after = list.len();
        }
        for l in &e.set {
            let key = (e.tag.clone(), l.path.clone());
            // Inside a changed list the entry's number is after the change.
            let floor = if e.block.iter().any(|b| in_list(&l.path, &b.path)) { after } else { 0 };
            let last = |list: &[Patch], skip: Option<usize>| {
                (floor..list.len())
                    .rev()
                    .find(|&i| Some(i) != skip && holds(&list[i], &e.tag, &l.path) && (at.reaches)(&list[i].maps))
            };
            match (at.layer)(&e.tag, &l.path) {
                Layer::Level => {
                    let held = last(list, None).filter(|&i| only(&list[i].maps, at.map));
                    // What the map has without a line of its own.
                    let under = match last(list, held) {
                        Some(i) => list[i].set.iter().find(|x| x.path == l.path).map(|x| x.value.clone()),
                        None => (at.under)(&e.tag, &l.path),
                    };
                    let spare = floor == 0 && under.is_some_and(|v| same(&v, &l.value));
                    match held {
                        Some(i) if spare => {
                            drop_line(&mut list[i], &l.path, &mut emptied);
                            out.reset.push(key);
                        }
                        Some(i) => out.sets.push((key.0, key.1, update(&mut list[i], l))),
                        None if spare && last(list, None).is_none() => out.reset.push(key),
                        None => {
                            let id = next_id(list);
                            list.push(Patch::set(&id, &e.tag, own(), l.clone()));
                            out.sets.push((key.0, key.1, id));
                        }
                    }
                }
                Layer::Everywhere => {
                    drop_level(list, floor, &e.tag, &l.path, at.map, &mut emptied);
                    if resets.contains(&key) {
                        while let Some(i) = last(list, None) {
                            drop_line(&mut list[i], &l.path, &mut emptied);
                        }
                        out.reset.push(key);
                        continue;
                    }
                    if let Some(i) = last(list, None) {
                        out.sets.push((key.0, key.1, update(&mut list[i], l)));
                        continue;
                    }
                    // Before the lines other maps have of their own, and
                    // after the change of the list it is in.
                    let floor = list
                        .iter()
                        .rposition(|p| p.tag == e.tag && !plain(p) && (p.block.is_empty() || p.block.iter().any(|b| in_list(&l.path, &b.path))))
                        .map_or(floor, |i| floor.max(i + 1));
                    let id = next_id(list);
                    let patch = Patch::set(&id, &e.tag, Maps::Scope(MapScope::All), l.clone());
                    let to = (floor..list.len())
                        .find(|&i| is_level(&list[i].maps) && holds(&list[i], &e.tag, &l.path))
                        .unwrap_or(list.len());
                    list.insert(to, patch);
                    out.sets.push((key.0, key.1, id));
                }
            }
        }
    }
    // After the new patches: an id a reset frees is never given again.
    list.retain(|p| !emptied.contains(&p.id));
    out
}

/// Make the value `path` of `tag` has everywhere `map`'s own: the lines
/// that reach every map come out, and the map keeps the value. The id of
/// the patch that has it.
pub fn keep_for(
    list: &mut Vec<Patch>,
    tag: &str,
    path: &str,
    map: &str,
    reaches: &dyn Fn(&Maps) -> bool,
) -> Result<String, String> {
    let mut emptied = BTreeSet::new();
    let mut line = None;
    for p in list.iter_mut().filter(|p| !is_level(&p.maps) && reaches(&p.maps)) {
        if holds(p, tag, path) {
            line = p.set.iter().find(|l| l.path == path).cloned();
            drop_line(p, path, &mut emptied);
        }
    }
    let line = line.ok_or_else(|| format!("{path} of {tag} has no value everywhere in this package"))?;
    let own = list.iter().rev().find(|p| only(&p.maps, map) && holds(p, tag, path)).map(|p| p.id.clone());
    let id = own.unwrap_or_else(|| {
        let id = next_id(list);
        list.push(Patch::set(&id, tag, Maps::Names(vec![map.to_owned()]), line));
        id
    });
    list.retain(|p| !emptied.contains(&p.id));
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAG: &str = "vehi:objects\\vehicles\\warthog\\warthog";

    fn line(path: &str, v: f64) -> SetLine {
        SetLine { path: path.into(), from: None, value: v.into() }
    }

    fn names(n: &[&str]) -> Maps {
        Maps::Names(n.iter().map(|s| (*s).to_owned()).collect())
    }

    fn all() -> Maps {
        Maps::Scope(MapScope::All)
    }

    /// File `path = v` on `lockout`, whose disc value is 7.
    fn file(list: &mut Vec<Patch>, path: &str, v: f64, layer: Layer) -> Filed {
        let edit = TagEdit { tag: TAG.into(), was: None, block: Vec::new(), set: vec![line(path, v)] };
        let resets = if v == 7.0 { vec![(TAG.to_owned(), path.to_owned())] } else { Vec::new() };
        let at = Draft {
            map: "lockout",
            reaches: &|m| match m {
                Maps::Names(n) => n.iter().any(|x| x == "lockout"),
                Maps::Scope(s) => matches!(s, MapScope::All | MapScope::Multiplayer),
            },
            blocks: &|_| names(&["lockout"]),
            layer: &|_, _| layer,
            under: &|_, _| Some(7.into()),
        };
        file_layers(list, &[edit], &resets, &at)
    }

    fn shown(list: &[Patch]) -> Vec<(String, String, f64)> {
        list.iter()
            .flat_map(|p| {
                let maps = match &p.maps {
                    Maps::Names(n) => n.join("+"),
                    Maps::Scope(_) => "all".into(),
                };
                p.set.iter().map(move |l| (maps.clone(), l.path.clone(), l.value.as_f64().unwrap())).collect::<Vec<_>>()
            })
            .collect()
    }

    fn row(maps: &str, path: &str, v: f64) -> (String, String, f64) {
        (maps.into(), path.into(), v)
    }

    /// A level's value is a line of its own after the value everywhere, and
    /// changing either leaves the other.
    #[test]
    fn a_levels_value_stands_over_the_one_everywhere() {
        let mut list = vec![Patch::set("p-0001", TAG, all(), line("mass", 8.0))];
        file(&mut list, "mass", 9.0, Layer::Level);
        assert_eq!(shown(&list), [row("all", "mass", 8.0), row("lockout", "mass", 9.0)]);
        let again = file(&mut list, "mass", 9.5, Layer::Level);
        assert_eq!(again.sets, [(TAG.to_owned(), "mass".to_owned(), "p-0002".to_owned())]);
        assert_eq!(shown(&list), [row("all", "mass", 8.0), row("lockout", "mass", 9.5)]);
        // The value everywhere again: the level's own line goes.
        let gone = file(&mut list, "mass", 8.0, Layer::Level);
        assert_eq!(gone.reset, [(TAG.to_owned(), "mass".to_owned())]);
        assert_eq!(shown(&list), [row("all", "mass", 8.0)]);
        // The disc's value, where everywhere has another, is a value.
        file(&mut list, "mass", 7.0, Layer::Level);
        assert_eq!(shown(&list), [row("all", "mass", 8.0), row("lockout", "mass", 7.0)]);
    }

    /// A value everywhere takes this map's own line out and goes before
    /// another map's, which that map keeps.
    #[test]
    fn a_value_everywhere_leaves_other_levels_theirs() {
        let mut list = vec![
            Patch::set("p-0001", TAG, names(&["lockout", "midship"]), line("mass", 9.0)),
            Patch::set("p-0002", TAG, names(&["lockout"]), line("speed", 3.0)),
        ];
        file(&mut list, "mass", 10.0, Layer::Everywhere);
        assert_eq!(
            shown(&list),
            [row("all", "mass", 10.0), row("midship", "mass", 9.0), row("lockout", "speed", 3.0)]
        );
        // Back to the disc's: out of the package, for every map but midship.
        let gone = file(&mut list, "mass", 7.0, Layer::Everywhere);
        assert_eq!(gone.reset.len(), 1);
        assert_eq!(shown(&list), [row("midship", "mass", 9.0), row("lockout", "speed", 3.0)]);
    }

    /// A patch of two maps and two lines comes apart: only the one value
    /// changes hands.
    #[test]
    fn a_patch_of_two_maps_comes_apart_for_one_value() {
        let mut list = vec![Patch::set("p-0001", TAG, names(&["lockout", "midship"]), line("mass", 9.0))];
        list[0].set.push(line("speed", 3.0));
        file(&mut list, "mass", 9.0, Layer::Everywhere);
        assert_eq!(
            shown(&list),
            [row("lockout+midship", "speed", 3.0), row("all", "mass", 9.0), row("midship", "mass", 9.0)]
        );
        let mut ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 3);
    }

    /// The disc's value with no line anywhere is no line.
    #[test]
    fn nothing_is_written_for_the_value_the_map_has() {
        let mut list = Vec::new();
        assert_eq!(file(&mut list, "mass", 7.0, Layer::Level).reset.len(), 1);
        assert!(list.is_empty());
        file(&mut list, "mass", 9.0, Layer::Level);
        file(&mut list, "mass", 7.0, Layer::Level);
        assert!(list.is_empty(), "the patch goes with its last line");
    }

    #[test]
    fn a_value_everywhere_is_kept_for_one_map() {
        let mut list = vec![Patch::set("p-0001", TAG, all(), line("mass", 8.0))];
        let reaches = |_: &Maps| true;
        assert_eq!(keep_for(&mut list, TAG, "mass", "lockout", &reaches).unwrap(), "p-0002");
        assert_eq!(shown(&list), [row("lockout", "mass", 8.0)]);
        assert!(keep_for(&mut list, TAG, "mass", "lockout", &reaches).is_err());
    }

    #[test]
    fn a_path_in_a_list_is_told_from_one_beside_it() {
        assert!(in_list("parts[2].value", "parts"));
        assert!(!in_list("parts_used[2].value", "parts"));
        assert!(!in_list("speed", "parts"));
    }
}
