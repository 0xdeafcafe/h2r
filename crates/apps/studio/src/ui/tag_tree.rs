//! The Repository's tag tree (docs/apps/studio/frame.md, "Content"): the
//! tags' paths split on `\` and `/` into folders like a file tree, each
//! folder with the count of the tags under it. Only the rows of expanded
//! folders are listed (`Tree::rows`), so 24 000 tags cost the rows on view.
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// One tag the tree holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    /// The tag's path, folders and name.
    pub path: String,
    /// Its type's group (`scnr`).
    pub group: String,
    /// Its address (`tag:scnr:scenarios\multi\lockout\lockout`).
    pub address: String,
}

/// A node of the tree: a folder with its children, or a tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Folder {
        name: String,
        /// The folder's own path, its segments joined with `\`.
        path: String,
        /// The tags under it.
        count: usize,
        children: Vec<usize>,
    },
    Tag {
        name: String,
        group: String,
        address: String,
    },
}

/// One row on view: a node and how deep it sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub node: usize,
    pub depth: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    pub nodes: Vec<Node>,
    roots: Vec<usize>,
    /// Every tag.
    pub total: usize,
}

/// A path's segments: the text between `\` and `/`.
pub fn segments(path: &str) -> Vec<&str> {
    path.split(['\\', '/']).filter(|s| !s.is_empty()).collect()
}

/// The folders above a tag's path, each as its own path: `a`, `a\b` for
/// `a\b\c`.
pub fn folders_of(path: &str) -> Vec<String> {
    let segs = segments(path);
    (1..segs.len()).map(|n| segs[..n].join("\\")).collect()
}

#[derive(Default)]
struct Trie {
    folders: BTreeMap<String, Trie>,
    tags: Vec<(String, String, String)>,
}

impl Tree {
    pub fn build<'a>(tags: impl IntoIterator<Item = &'a Tag>) -> Self {
        let mut root = Trie::default();
        let mut total = 0;
        for t in tags {
            total += 1;
            let segs = segments(&t.path);
            let Some((name, folders)) = segs.split_last() else {
                continue;
            };
            let mut at = &mut root;
            for f in folders {
                at = at.folders.entry((*f).to_owned()).or_default();
            }
            at.tags.push(((*name).to_owned(), t.group.clone(), t.address.clone()));
        }
        let mut tree = Tree { nodes: Vec::new(), roots: Vec::new(), total };
        tree.roots = tree.add(&root, "");
        tree
    }

    /// The nodes of one trie level: its folders (by name), then its tags.
    fn add(&mut self, at: &Trie, parent: &str) -> Vec<usize> {
        let mut out = Vec::new();
        let mut folders: Vec<_> = at.folders.iter().collect();
        folders.sort_by_key(|(n, _)| n.to_lowercase());
        for (name, sub) in folders {
            let path = if parent.is_empty() { name.clone() } else { format!("{parent}\\{name}") };
            let here = self.nodes.len();
            self.nodes.push(Node::Folder { name: name.clone(), path: path.clone(), count: 0, children: Vec::new() });
            let children = self.add(sub, &path);
            let count = children
                .iter()
                .map(|&c| match &self.nodes[c] {
                    Node::Folder { count, .. } => *count,
                    Node::Tag { .. } => 1,
                })
                .sum();
            if let Node::Folder { count: n, children: c, .. } = &mut self.nodes[here] {
                *n = count;
                *c = children;
            }
            out.push(here);
        }
        let mut tags: Vec<_> = at.tags.iter().collect();
        tags.sort_by_key(|(n, g, _)| (n.to_lowercase(), g.clone()));
        for (name, group, address) in tags {
            out.push(self.nodes.len());
            self.nodes.push(Node::Tag { name: name.clone(), group: group.clone(), address: address.clone() });
        }
        out
    }

    /// The rows on view: the roots, and the children of each folder in
    /// `open`, depth first.
    pub fn rows(&self, open: &HashSet<String>) -> Vec<Row> {
        self.rows_where(|path| open.contains(path))
    }

    /// The rows on view: the roots, and the children of each folder whose
    /// path `open` answers true for, depth first.
    pub fn rows_where(&self, open: impl Fn(&str) -> bool) -> Vec<Row> {
        let mut out = Vec::new();
        let mut stack: Vec<Row> = self.roots.iter().rev().map(|&node| Row { node, depth: 0 }).collect();
        while let Some(row) = stack.pop() {
            out.push(row);
            if let Node::Folder { path, children, .. } = &self.nodes[row.node]
                && open(path.as_str())
            {
                stack.extend(children.iter().rev().map(|&node| Row { node, depth: row.depth + 1 }));
            }
        }
        out
    }

    /// Every folder's path.
    pub fn folders(&self) -> HashSet<String> {
        self.nodes
            .iter()
            .filter_map(|n| match n {
                Node::Folder { path, .. } => Some(path.clone()),
                Node::Tag { .. } => None,
            })
            .collect()
    }

    /// The addresses of every tag, in tree order.
    pub fn addresses(&self) -> Vec<String> {
        self.rows(&self.folders())
            .into_iter()
            .filter_map(|r| match &self.nodes[r.node] {
                Node::Tag { address, .. } => Some(address.clone()),
                Node::Folder { .. } => None,
            })
            .collect()
    }

    /// The tags under the folder at `path`, its own first and then its
    /// subfolders' (each in tree order): `(name, group, address)`.
    pub fn under(&self, path: &str) -> Vec<(&str, &str, &str)> {
        let mut out = Vec::new();
        let start = self.nodes.iter().position(|n| matches!(n, Node::Folder { path: p, .. } if p == path));
        let mut folders: std::collections::VecDeque<usize> = start.into_iter().collect();
        while let Some(at) = folders.pop_front() {
            let Node::Folder { children, .. } = &self.nodes[at] else { continue };
            for &c in children {
                match &self.nodes[c] {
                    Node::Tag { name, group, address } => out.push((name.as_str(), group.as_str(), address.as_str())),
                    Node::Folder { .. } => folders.push_back(c),
                }
            }
        }
        out
    }

    /// The index among `rows` of the tag at `address`.
    pub fn position(&self, rows: &[Row], address: &str) -> Option<usize> {
        rows.iter().position(|r| matches!(&self.nodes[r.node], Node::Tag { address: a, .. } if a == address))
    }

    /// Whether this tag shares its displayed name with a sibling beside it.
    pub fn has_adjacent_namesake(&self, rows: &[Row], index: usize) -> bool {
        let row = rows[index];
        let Node::Tag { name, .. } = &self.nodes[row.node] else { return false };
        let before = index.checked_sub(1).and_then(|i| rows.get(i));
        let after = rows.get(index + 1);
        before.into_iter().chain(after).any(|other| {
            other.depth == row.depth
                && matches!(&self.nodes[other.node], Node::Tag { name: other_name, .. } if name.eq_ignore_ascii_case(other_name))
        })
    }
}

/// Which folders of a tag tree are open, kept across frames, as the
/// outliner keeps its groups (`ui/outliner/tree.rs`, `TreeState`). With no
/// filter it is the user's own set. While a filter is typed the tree is
/// built from the matches only, so every folder holds one, and every folder
/// is open save those closed since the filter changed. Clearing the filter
/// brings the user's set back as it was.
#[derive(Clone, Debug, Default)]
pub struct Folds {
    open: HashSet<String>,
    closed_in_filter: HashSet<String>,
    filter: String,
}

impl Folds {
    /// Take the filter's words; a new filter reopens every match's folders.
    pub fn set_filter(&mut self, filter: &str) {
        let filter = filter.trim();
        if filter != self.filter {
            self.filter = filter.to_owned();
            self.closed_in_filter.clear();
        }
    }

    pub fn filtering(&self) -> bool {
        !self.filter.is_empty()
    }

    /// Whether the folder at `path` is open as the tree draws it.
    pub fn is_open(&self, path: &str) -> bool {
        if self.filtering() { !self.closed_in_filter.contains(path) } else { self.open.contains(path) }
    }

    /// A click on a folder's row: open it if shut, shut it if open. While
    /// filtering it changes the filter's set, not the user's.
    pub fn toggle(&mut self, path: &str) {
        let set = if self.filtering() { &mut self.closed_in_filter } else { &mut self.open };
        if !set.remove(path) {
            set.insert(path.to_owned());
        }
    }

    /// Open these folders for good (a tag brought to the front elsewhere).
    pub fn reveal(&mut self, folders: impl IntoIterator<Item = String>) {
        for folder in folders {
            self.closed_in_filter.remove(&folder);
            self.open.insert(folder);
        }
    }

    /// The rows of `tree` on view.
    pub fn rows(&self, tree: &Tree) -> Vec<Row> {
        tree.rows_where(|path| self.is_open(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(path: &str, group: &str) -> Tag {
        Tag { path: path.into(), group: group.into(), address: format!("tag:{group}:{path}") }
    }

    fn sample() -> Vec<Tag> {
        vec![
            tag("scenarios\\multi\\lockout\\lockout", "scnr"),
            tag("scenarios\\multi\\lockout\\lockout", "sbsp"),
            tag("scenarios/multi/zanzibar/zanzibar", "scnr"),
            tag("objects\\weapons\\rifle\\rifle", "weap"),
            tag("globals", "matg"),
        ]
    }

    fn label(t: &Tree, r: Row) -> String {
        match &t.nodes[r.node] {
            Node::Folder { name, count, .. } => format!("{}{name} ({count})", " ".repeat(r.depth)),
            Node::Tag { name, group, .. } => format!("{}{name}.{group}", " ".repeat(r.depth)),
        }
    }

    #[test]
    fn paths_split_on_both_slashes_into_folders_with_counts() {
        let t = Tree::build(&sample());
        assert_eq!(t.total, 5);
        // Collapsed: the folders by name, then the tags at the root.
        let rows: Vec<_> = t.rows(&HashSet::new()).into_iter().map(|r| label(&t, r)).collect();
        assert_eq!(rows, ["objects (1)", "scenarios (3)", "globals.matg"]);
        // Only the open folders' rows are listed.
        let open: HashSet<String> =
            ["scenarios", "scenarios\\multi", "scenarios\\multi\\lockout"].map(String::from).into();
        let rows: Vec<_> = t.rows(&open).into_iter().map(|r| label(&t, r)).collect();
        assert_eq!(
            rows,
            [
                "objects (1)",
                "scenarios (3)",
                " multi (3)",
                "  lockout (2)",
                "   lockout.sbsp",
                "   lockout.scnr",
                "  zanzibar (1)",
                "globals.matg"
            ]
        );
    }

    #[test]
    fn adjacent_namesakes_are_marked_in_their_own_folder_only() {
        let tags = [
            tag("weapons/sniper_rifle", "weap"),
            tag("weapons/sniper_rifle", "hlmt"),
            tag("weapons/sniper_rifle", "mode"),
            tag("scenery/sniper_rifle", "scen"),
            tag("weapons/smg", "weap"),
        ];
        let tree = Tree::build(&tags);
        let rows = tree.rows(&tree.folders());
        let namesakes: Vec<_> = (0..rows.len())
            .filter(|&i| tree.has_adjacent_namesake(&rows, i))
            .map(|i| label(&tree, rows[i]))
            .collect();
        assert_eq!(namesakes, [" sniper_rifle.hlmt", " sniper_rifle.mode", " sniper_rifle.weap"]);
    }

    #[test]
    fn a_folder_lists_its_own_tags_then_its_subfolders() {
        let mut tags = sample();
        tags.push(tag("scenarios\\multi\\readme", "unic"));
        let t = Tree::build(&tags);
        let names = |p: &str| t.under(p).into_iter().map(|(n, g, _)| format!("{n}.{g}")).collect::<Vec<_>>();
        assert_eq!(names("scenarios\\multi"), ["readme.unic", "lockout.sbsp", "lockout.scnr", "zanzibar.scnr"]);
        assert_eq!(names("objects"), ["rifle.weap"]);
        assert_eq!(t.under("scenarios\\multi\\zanzibar")[0].2, "tag:scnr:scenarios/multi/zanzibar/zanzibar");
        assert!(t.under("nowhere").is_empty());
    }

    /// A filtered tree in folder order: only the matches, every folder on
    /// their paths open, none without a match; a folder shut while
    /// filtering stays shut until the filter changes, and clearing it gives
    /// back the folders the user had open.
    #[test]
    fn a_filter_in_folder_order_opens_the_matches_folders_and_hides_the_rest() {
        let all = Tree::build(&sample());
        let mut folds = Folds::default();
        folds.toggle("scenarios");
        let labels = |t: &Tree, f: &Folds| f.rows(t).into_iter().map(|r| label(t, r)).collect::<Vec<_>>();
        assert_eq!(labels(&all, &folds), ["objects (1)", "scenarios (3)", " multi (3)", "globals.matg"]);

        // `lockout` matches by name; the tree holds the matches only.
        let hits: Vec<Tag> = sample().into_iter().filter(|t| t.path.contains("lockout")).collect();
        let found = Tree::build(&hits);
        folds.set_filter("lockout");
        assert_eq!(
            labels(&found, &folds),
            ["scenarios (2)", " multi (2)", "  lockout (2)", "   lockout.sbsp", "   lockout.scnr"]
        );
        // Collapsing while filtering hides that folder's rows only.
        folds.toggle("scenarios\\multi\\lockout");
        assert!(!folds.is_open("scenarios\\multi\\lockout") && folds.is_open("scenarios\\multi"));
        assert_eq!(labels(&found, &folds), ["scenarios (2)", " multi (2)", "  lockout (2)"]);
        // A changed filter opens everything again.
        folds.set_filter("lockout ");
        assert!(!folds.is_open("scenarios\\multi\\lockout"), "the same words keep the fold");
        folds.set_filter("lock");
        assert!(folds.is_open("scenarios\\multi\\lockout"));

        // Clearing it restores the user's own folders.
        folds.set_filter("");
        assert_eq!(labels(&all, &folds), ["objects (1)", "scenarios (3)", " multi (3)", "globals.matg"]);
        assert!(!folds.is_open("scenarios\\multi"));
        // A reveal while filtering opens the folders for good.
        folds.set_filter("rifle");
        folds.toggle("objects");
        folds.reveal(folders_of("objects\\weapons\\rifle\\rifle"));
        assert!(folds.is_open("objects"));
        folds.set_filter("");
        assert!(folds.is_open("objects") && folds.is_open("objects\\weapons\\rifle"));
    }

    #[test]
    fn folders_of_a_path_are_its_ancestors() {
        assert_eq!(folders_of("a/b\\c"), ["a", "a\\b"]);
        assert_eq!(folders_of("a\\b\\c"), ["a", "a\\b"]);
        assert!(folders_of("c").is_empty());
    }
}

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(super) struct Restart {
    open: BTreeSet<String>,
    closed_in_filter: BTreeSet<String>,
    filter: String,
}

impl Folds {
    pub(super) fn restart(&self) -> Restart {
        Restart {
            open: self.open.iter().cloned().collect(),
            closed_in_filter: self.closed_in_filter.iter().cloned().collect(),
            filter: self.filter.clone(),
        }
    }

    pub(super) fn from_restart(kept: Restart) -> Self {
        Self {
            open: kept.open.into_iter().collect(),
            closed_in_filter: kept.closed_in_filter.into_iter().collect(),
            filter: kept.filter,
        }
    }
}
