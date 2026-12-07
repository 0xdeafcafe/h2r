//! The Repository's tag tree (docs/apps/studio/frame.md, "Content"): the
//! tags' paths split on `\` and `/` into folders like a file tree, each
//! folder with the count of the tags under it. Only the rows of expanded
//! folders are listed (`Tree::rows`), so 24 000 tags cost the rows on view.
use std::collections::{BTreeMap, HashSet};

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
        let mut out = Vec::new();
        let mut stack: Vec<Row> = self.roots.iter().rev().map(|&node| Row { node, depth: 0 }).collect();
        while let Some(row) = stack.pop() {
            out.push(row);
            if let Node::Folder { path, children, .. } = &self.nodes[row.node]
                && open.contains(path)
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

    #[test]
    fn folders_of_a_path_are_its_ancestors() {
        assert_eq!(folders_of("a/b\\c"), ["a", "a\\b"]);
        assert_eq!(folders_of("a\\b\\c"), ["a", "a\\b"]);
        assert!(folders_of("c").is_empty());
    }
}
