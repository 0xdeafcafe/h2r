//! Objects in the Library. Walk one map at a time, then merge
//! memberships by Library address. Joining edges before walking would let a
//! weapon in one map pick up a different map's version of its projectile.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use map::FourCC;
use tags::repo::TagKey;

use super::{Address, Index};
use crate::app::in_hands;

mod read;
pub(crate) use read::Cache;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Kind {
    Weapons,
    Vehicles,
    Characters,
    Equipment,
    Scenery,
    Lights,
    Sounds,
    Devices,
    Levels,
    Menus,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Weapons => "Weapons",
            Self::Vehicles => "Vehicles",
            Self::Characters => "Characters",
            Self::Equipment => "Equipment",
            Self::Scenery => "Scenery",
            Self::Lights => "Lights",
            Self::Sounds => "Sounds",
            Self::Devices => "Devices",
            Self::Levels => "Levels and skies",
            Self::Menus => "Menus and HUD",
        }
    }

    /// Name the first child by what it edits. Its row keeps the root
    /// address, so it opens the same settings even with duplicate names.
    pub fn singular(self) -> &'static str {
        match self {
            Self::Weapons => "Weapon",
            Self::Vehicles => "Vehicle",
            Self::Characters => "Character",
            Self::Equipment => "Equipment",
            Self::Scenery => "Scenery",
            Self::Lights => "Light",
            Self::Sounds => "Sound",
            Self::Devices => "Device",
            Self::Levels => "Level",
            Self::Menus => "Menu",
        }
    }

    fn of(group: FourCC) -> Option<Self> {
        let mut code = group.0;
        code.make_ascii_lowercase();
        Some(match &code {
            b"weap" => Self::Weapons,
            b"vehi" => Self::Vehicles,
            b"bipd" | b"crea" => Self::Characters,
            b"eqip" => Self::Equipment,
            b"scen" | b"bloc" => Self::Scenery,
            b"lifi" => Self::Lights,
            b"ssce" => Self::Sounds,
            b"mach" | b"ctrl" => Self::Devices,
            b"scnr" | b"sky " => Self::Levels,
            b"wgit" | b"wgtz" | b"wigl" | b"hudg" => Self::Menus,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Part {
    Model,
    Hands,
    Animation,
    Pictures,
    Shots,
    Effects,
    Sounds,
    Character,
    Hud,
    Structure,
    Other,
    Links,
    Shared,
}

impl Part {
    pub fn label(self) -> &'static str {
        match self {
            Self::Model => "Models",
            Self::Hands => "First person",
            Self::Animation => "Animations",
            Self::Pictures => "Pictures and materials",
            Self::Shots => "Shots and damage",
            Self::Effects => "Effects",
            Self::Sounds => "Sounds",
            Self::Character => "Behaviour and variants",
            Self::Hud => "HUD and text",
            Self::Structure => "Structure and weather",
            Self::Other => "Other parts",
            Self::Links => "Other objects",
            Self::Shared => "Shared with others",
        }
    }

    /// Keep existing fold paths independent of the words shown in the tree.
    pub fn key(self) -> &'static str {
        match self {
            Self::Model => "Model and collision",
            Self::Hands => "In your hands",
            _ => self.label(),
        }
    }

    fn of(group: FourCC) -> Self {
        let mut code = group.0;
        code.make_ascii_lowercase();
        match &code {
            b"hlmt" | b"mode" | b"phmo" | b"phys" | b"coll" => Self::Model,
            b"jmad" | b"trak" => Self::Animation,
            b"shad" | b"bitm" | b"stem" | b"vrtx" | b"spas" | b"colo" | b"pixl" => Self::Pictures,
            b"proj" | b"jpt!" | b"cdmg" => Self::Shots,
            b"effe" | b"ligh" | b"lens" | b"deca" | b"prt3" | b"prtm" | b"egor" | b"pmov" | b"foot" | b"cont" | b"tdtl" | b"mgs2"
            | b"pphy" | b"garb" => Self::Effects,
            b"snd!" | b"lsnd" | b"sncl" | b"snmx" | b"snde" | b"sfx+" | b"udlg" | b"adlg" | b"mdlg" | b"ugh!" => Self::Sounds,
            b"char" | b"styl" => Self::Character,
            b"nhdt" | b"unic" | b"hmt " | b"skin" => Self::Hud,
            b"sbsp" | b"ltmp" | b"fog " | b"weat" | b"clwd" | b"bsdt" => Self::Structure,
            _ => Self::Other,
        }
    }
}

/// (element, tag reference offset in the element, position in uses).
/// Only for weap.first_person and matg.player_representations. Positions
/// survive key renumbering and allow two slots to name the same model.
pub(super) type Slots = Vec<(u32, u32, u32)>;

#[derive(Clone, Debug)]
pub(crate) struct Object {
    pub root: usize,
    pub name: String,
    pub kind: Kind,
    pub parts: BTreeMap<Part, Vec<usize>>,
}

#[derive(Default)]
pub(crate) struct Book {
    pub addresses: Vec<String>,
    /// One label per part address, even when several objects share it.
    /// Empty for objects and tags outside the object tree.
    pub part_names: Vec<String>,
    pub objects: Vec<Object>,
    pub owners: Vec<usize>,
    pub incomplete: bool,
}

#[derive(Clone, Default)]
struct Gather {
    keys: Vec<TagKey>,
    names: HashMap<usize, String>,
    parts: HashMap<usize, HashMap<usize, Part>>,
    incomplete: bool,
}

#[derive(Default)]
struct Level {
    // All ids are indices into Gather.keys. Absent targets are not members.
    edges: HashMap<usize, Vec<usize>>,
    slots: HashMap<usize, Slots>,
}

/// Extra edges from player representations and from AI definitions that
/// select the unit, which has no forward reference to those definitions.
impl Level {
    fn extra(&self, keys: &[TagKey]) -> HashMap<usize, Vec<(usize, Part)>> {
        let mut extra = HashMap::<usize, Vec<_>>::new();
        let mut hands = HashMap::<usize, Vec<usize>>::new();
        for (&from, links) in &self.edges {
            match &keys[from].group.0 {
                b"char" => {
                    for &to in links {
                        if to < keys.len() && matches!(&keys[to].group.0, b"bipd" | b"crea") {
                            extra.entry(to).or_default().push((from, Part::Character));
                        }
                    }
                }
                b"matg" => {
                    let mut players = BTreeMap::<u32, (Option<usize>, Vec<usize>)>::new();
                    for &(slot, offset, i) in self.slots.get(&from).into_iter().flatten() {
                        let Some(&to) = links.get(i as usize) else { continue };
                        let player = players.entry(slot).or_default();
                        match offset {
                            0 => {
                                hands.entry(in_hands::weapon_entry(slot as usize)).or_default().push(to);
                                player.1.push(to);
                            }
                            8 => player.1.push(to),
                            0xb0 => player.0 = Some(to),
                            _ => {}
                        }
                    }
                    for (unit, models) in players.into_values() {
                        if let Some(unit) = unit {
                            extra.entry(unit).or_default().extend(models.iter().map(|&m| (m, Part::Hands)));
                        }
                    }
                }
                _ => {}
            }
        }
        for (&from, slots) in &self.slots {
            if keys[from].group.0 != *b"weap" {
                continue;
            }
            let parts = extra.entry(from).or_default();
            for &(slot, _, i) in slots {
                if let Some(&id) = self.edges[&from].get(i as usize) {
                    parts.push((id, Part::Hands));
                    parts.extend(hands.get(&(slot as usize)).into_iter().flatten().map(|&m| (m, Part::Hands)));
                }
            }
        }
        extra
    }
}

impl Gather {
    fn include(&mut self, level: Level) {
        let extra = level.extra(&self.keys);
        let mut seen = HashSet::new();
        let mut todo = Vec::new();
        for &root in level.edges.keys() {
            if Kind::of(self.keys[root].group).is_none() {
                continue;
            }
            let parts = self.parts.entry(root).or_default();
            seen.clear();
            seen.insert(root);
            todo.push(root);
            while let Some(from) = todo.pop() {
                let Some(edges) = level.edges.get(&from) else { continue };
                for &id in edges {
                    if !seen.insert(id) || !level.edges.contains_key(&id) {
                        continue;
                    }
                    let group = self.keys[id].group;
                    let part = if Kind::of(group).is_some() {
                        Part::Links
                    } else {
                        todo.push(id);
                        Part::of(group)
                    };
                    parts.entry(id).or_insert(part);
                }
                // Synthetic links belong only to the actual owner.
                if from == root {
                    for &(id, part) in extra.get(&root).into_iter().flatten() {
                        if id == root || !level.edges.contains_key(&id) {
                            continue;
                        }
                        if seen.insert(id) {
                            todo.push(id);
                        }
                        parts.insert(id, part);
                    }
                }
            }
        }
    }

    fn finish(self) -> Book {
        let keys = self.keys;
        let mut owners = vec![0; keys.len()];
        for parts in self.parts.values() {
            for (&id, &part) in parts {
                if part != Part::Links {
                    owners[id] += 1;
                }
            }
        }
        let mut objects = Vec::new();
        let mut names = HashMap::<String, Vec<usize>>::new();
        let mut part_names = vec![String::new(); keys.len()];
        let shared: Vec<_> = (0..keys.len()).filter(|&id| owners[id] > 1).collect();
        name_parts(&keys, &shared, None, &mut part_names);
        for (root, members) in self.parts {
            let Some(kind) = Kind::of(keys[root].group) else { continue };
            let name = self.names.get(&root).cloned().unwrap_or_else(|| clean(&keys[root].path));
            names.entry(name.to_lowercase()).or_default().push(objects.len());
            let mut parts = BTreeMap::<Part, Vec<usize>>::new();
            for (id, part) in members {
                let part = if owners[id] > 1 { Part::Shared } else { part };
                parts.entry(part).or_default().push(id);
            }
            let owner = leaf(&keys[root].path).replace('_', " ");
            for (&part, ids) in &parts {
                if !matches!(part, Part::Shared | Part::Links) {
                    name_parts(&keys, ids, Some(&owner), &mut part_names);
                }
            }
            objects.push(Object { root, name, kind, parts });
        }
        // Shortest distinguishing suffix, including the class if necessary.
        for same in names.values().filter(|v| v.len() > 1) {
            for &i in same {
                let key = &keys[objects[i].root];
                let mut suffix = key.path.as_str();
                for (start, _) in key.path.rmatch_indices(['\\', '/']) {
                    let candidate = &key.path[start + 1..];
                    if same.iter().all(|&j| i == j || !keys[objects[j].root].path.ends_with(candidate)) {
                        suffix = candidate;
                        break;
                    }
                }
                let class = same.iter().any(|&j| i != j && keys[objects[j].root].path == key.path);
                let which = if class {
                    let label = crate::app::kinds::group_label(key.group);
                    if same.iter().any(|&j| keys[objects[j].root].path != key.path) { format!("{label}, {suffix}") } else { label }
                } else {
                    suffix.to_owned()
                };
                objects[i].name.push_str(&format!(" ({which})"));
            }
        }
        objects.sort_by_cached_key(|t| (t.kind, t.name.to_lowercase(), t.root));
        let mut order: Vec<_> = part_names.iter().map(|s| s.to_lowercase()).collect();
        for object in &objects {
            order[object.root] = object.name.to_lowercase();
        }
        for object in &mut objects {
            for ids in object.parts.values_mut() {
                ids.sort_unstable_by_key(|&id| (&order[id], &keys[id]));
            }
        }
        let addresses = keys.iter().map(|k| Address::tag(k).to_string()).collect();
        Book { addresses, part_names, objects, owners, incomplete: self.incomplete }
    }
}

fn leaf(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn clean(path: &str) -> String {
    let name = leaf(path)
        .split(['_', ' '])
        .filter(|s| !s.is_empty())
        .map(|word| match word {
            "bkd" => "background",
            "fp" => "first person",
            "lod" => "LOD",
            "hud" => "HUD",
            _ if word.eq_ignore_ascii_case("smg") => "SMG",
            _ => word,
        })
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => path.to_owned(),
    }
}

fn part_type(key: &TagKey) -> String {
    match &key.group.0 {
        b"bitm" => "Picture".into(),
        b"shad" => "Material".into(),
        _ => crate::app::kinds::group_label(key.group),
    }
}

/// Only drop whole words from a private part. A shared tag keeps the
/// same name in every branch, regardless of which owner we walk first.
fn part_name(key: &TagKey, owner: Option<&str>) -> String {
    let name = leaf(&key.path).replace('_', " ");
    let mut name = name.trim();
    if name.is_empty() {
        return part_type(key);
    }
    if let Some(owner) = owner {
        if name.eq_ignore_ascii_case(owner) || name.strip_prefix("fp ").is_some_and(|s| s.eq_ignore_ascii_case(owner)) {
            return part_type(key);
        }
        if let Some((prefix, rest)) = name.split_at_checked(owner.len())
            && prefix.eq_ignore_ascii_case(owner)
            && rest.starts_with(' ')
        {
            name = rest.trim_start();
        }
    }
    if name.eq_ignore_ascii_case("bump") && key.group.0 == *b"bitm" {
        "Bump map".into()
    } else if name.eq_ignore_ascii_case("lod") {
        "Level of detail".into()
    } else {
        clean(name)
    }
}

fn name_parts(keys: &[TagKey], ids: &[usize], owner: Option<&str>, names: &mut [String]) {
    let mut same = HashMap::<String, Vec<usize>>::new();
    for &id in ids {
        names[id] = part_name(&keys[id], owner);
        same.entry(names[id].to_lowercase()).or_default().push(id);
    }
    // Same leaf, different type (a picture and its material), or the
    // same type in two folders (first-person and world materials).
    for ids in same.values().filter(|ids| ids.len() > 1) {
        let mut which: Vec<_> = ids.iter().map(|&id| part_type(&keys[id])).collect();
        let mut parents: Vec<_> = ids.iter().map(|&id| keys[id].path.rsplit(['\\', '/']).skip(1)).collect();
        while which.iter().map(|s| s.to_lowercase()).collect::<HashSet<_>>().len() != ids.len() {
            which = parents.iter_mut().map(|path| path.next().map(clean).unwrap_or_default()).collect();
            if which.iter().all(String::is_empty) {
                which = ids.iter().map(|&id| keys[id].to_string()).collect();
                break;
            }
        }
        let all_named = which.iter().all(|s| !s.is_empty());
        for (&id, label) in ids.iter().zip(which) {
            if !label.is_empty() && !(all_named && owner.is_some_and(|s| s.eq_ignore_ascii_case(&label))) {
                names[id].push_str(&format!(" ({label})"));
            }
        }
    }
}

impl Index {
    /// The Library needs no per-variant hashes or copies to filter its rows.
    #[cfg(feature = "native")]
    pub(crate) fn object_keys<'a>(&'a self, origin: Option<&'a str>) -> impl Iterator<Item = &'a TagKey> {
        let mut previous = None;
        self.reach.iter().filter_map(move |(&(key, _), maps)| {
            if previous == Some(key) {
                return None;
            }
            if let Some(origin) = origin
                && !maps.iter().any(|&i| {
                    let map = &self.maps[&self.names.maps[i as usize]];
                    (map.set == "mappack") == (origin == "map pack")
                })
            {
                return None;
            }
            previous = Some(key);
            Some(&self.names.keys[key as usize])
        })
    }

    fn begin(&self) -> Gather {
        Gather { keys: self.names.keys.clone(), incomplete: !self.problems.is_empty(), ..Default::default() }
    }

    fn include_map(&self, all: &mut Gather, map: &super::MapEntry) {
        let mut level = Level::default();
        for &file in &map.tags {
            let id = file.0 as usize;
            let Some(edges) = self.files.get(&file) else { continue };
            level.edges.insert(id, edges.uses.iter().map(|&i| i as usize).collect());
            if let Some(slots) = self.slots.get(&file) {
                level.slots.insert(id, slots.clone());
            }
        }
        all.include(level);
    }

    fn gather(&self, except: Option<&str>) -> Gather {
        let mut all = self.begin();
        for (name, map) in &self.maps {
            if except.is_some_and(|s| s.eq_ignore_ascii_case(name)) {
                continue;
            }
            self.include_map(&mut all, map);
        }
        all
    }
}

/// Keep the two block positions the plain file graph loses. The extracted
/// datum is at +4 in a tag reference (repo::Value::Ref).
pub(super) fn slots(tag: &tags::repo::LooseTag, uses: &[TagKey]) -> Slots {
    use tags::repo::Value;
    let offset = match &tag.key.group.0 {
        b"weap" => in_hands::WEAP_FIRST_PERSON as u32,
        b"matg" => 0x138,
        _ => return Vec::new(),
    };
    let Some(tree) = tag.tree() else { return Vec::new() };
    let Some(root) = tree.nodes.first() else { return Vec::new() };
    let block = root.fields.iter().find_map(|(at, v)| match v {
        Value::Block(i) if *at == offset => tree.nodes.get(*i as usize),
        _ => None,
    });
    let Some(block) = block.filter(|b| b.size != 0) else { return Vec::new() };
    block
        .fields
        .iter()
        .filter_map(|(at, v)| {
            let Value::Ref(key) = v else { return None };
            let field = (*at % block.size).checked_sub(4)?;
            Some((*at / block.size, field, uses.iter().position(|k| k == key)? as u32))
        })
        .collect()
}

#[cfg(test)]
mod tests;

/// One invented level. Paths disagree with ownership on purpose.
#[cfg(test)]
pub(crate) fn fixture() -> Book {
    use crate::app::graph::Gathered;
    let mut maps = Gathered::default();
    let rows = [
        (b"weap", "rifles\\sniper_rifle", vec![3, 5, 6, 8, 9]),
        (b"weap", "turret", vec![3]),
        (b"vehi", "buggy", vec![1]),
        (b"effe", "spark", vec![4]),
        (b"bitm", "flash", vec![3]),
        (b"mode", "in_hand", vec![]),
        (b"jmad", "arms", vec![]),
        (b"matg", "globals", vec![10, 11]),
        (b"nhdt", "sight", vec![]),
        (b"proj", "dart", vec![3, 12]),
        (b"mode", "hands", vec![]),
        (b"mode", "other_hands", vec![]),
        (b"jpt!", "wound", vec![]),
        (b"bitm", "rifles\\sniper_rifle\\sniper", vec![]),
        (b"bipd", "elite", vec![15]),
        (b"hlmt", "armour", vec![16]),
        (b"effe", "shield", vec![]),
        (b"char", "major", vec![14]),
    ];
    let tags = rows
        .into_iter()
        .enumerate()
        .map(|(i, (g, name, uses))| {
            let slots = match i {
                0 => vec![(0, 0, 1), (0, 8, 2)],
                7 => vec![(2, 0, 0), (2, 8, 1), (3, 0, 1)],
                _ => Vec::new(),
            };
            (TagKey::new(FourCC(*g), name), uses, slots)
        })
        .collect();
    maps.add_slots("one", None, tags);
    let index = maps.finish();
    let kept = Index::read(&index.write("stamp"), "stamp").unwrap();
    assert_eq!(kept, index);
    kept.gather(None).finish()
}
