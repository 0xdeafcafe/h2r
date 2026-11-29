//! The tag tree of the web build's Tags panel: the open map's tags by
//! group, then by the folders of their paths, as the native Tags tool
//! shows them. Built once when a map opens.

use std::collections::BTreeMap;

use h2_web::doc::TagEntry;

/// A folder of tag paths: its subfolders and the tags directly in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folder {
    pub name: String,
    pub folders: Vec<Folder>,
    /// The last part of each tag's path, and the tag's index in the
    /// document's tag list.
    pub tags: Vec<(String, usize)>,
}

impl Folder {
    /// Put the tag `index` at `path`, splitting it on `\` and `/`.
    fn insert(&mut self, path: &str, index: usize) {
        let mut parts: Vec<&str> = path.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
        let leaf = parts.pop().unwrap_or(path).to_owned();
        let mut at = self;
        for part in parts {
            let k = match at.folders.iter().position(|f| f.name == part) {
                Some(k) => k,
                None => {
                    at.folders.push(Folder { name: part.to_owned(), ..Folder::default() });
                    at.folders.len() - 1
                }
            };
            at = &mut at.folders[k];
        }
        at.tags.push((leaf, index));
    }

    fn sort(&mut self) {
        self.folders.sort_by(|a, b| a.name.cmp(&b.name));
        self.tags.sort_by(|a, b| a.0.cmp(&b.0));
        for f in &mut self.folders {
            f.sort();
        }
    }
}

/// One tag group's branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The group's four characters (`weap`).
    pub group: String,
    /// How many tags of the group the map has.
    pub count: usize,
    pub root: Folder,
}

/// Every tag of the open map, by group (alphabetical) and folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagTree {
    pub groups: Vec<Group>,
}

impl TagTree {
    pub fn build(entries: &[TagEntry]) -> Self {
        let mut by_group: BTreeMap<String, (usize, Folder)> = BTreeMap::new();
        for (i, t) in entries.iter().enumerate() {
            let entry = by_group.entry(tags::defs::fourcc_text(t.group)).or_default();
            entry.0 += 1;
            entry.1.insert(&t.name, i);
        }
        let groups = by_group
            .into_iter()
            .map(|(group, (count, mut root))| {
                root.sort();
                Group { group, count, root }
            })
            .collect();
        Self { groups }
    }
}

/// The indices of the tags whose `group:path` contains `filter`, ignoring
/// case, in the document's order. An empty filter matches nothing (the
/// panel shows the tree then).
pub fn matching(entries: &[TagEntry], filter: &str) -> Vec<usize> {
    let needle = filter.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    entries
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            let text = format!("{}:{}", tags::defs::fourcc_text(t.group), t.name);
            text.to_ascii_lowercase().contains(&needle)
        })
        .map(|(i, _)| i)
        .collect()
}
