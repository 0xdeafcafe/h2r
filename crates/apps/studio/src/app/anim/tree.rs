//! A graph's mode tree: which clip it plays for an action, looked up as the
//! engine does.

use tags::anim::AnimationGraph;

/// One leaf of a graph's mode tree, its names resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeEntry {
    pub mode: String,
    pub class: String,
    pub kind: String,
    pub name: String,
    /// From the type's overlay block; else its action block.
    pub overlay: bool,
    /// -1 for this graph, else a place in its inheritance list.
    pub graph_index: i16,
    pub animation: i16,
}

impl TreeEntry {
    /// `mode:class:type:name`, as the answer names where it was found.
    pub fn path(&self) -> String {
        format!("{}:{}:{}:{}", self.mode, self.class, self.kind, self.name)
    }
}

/// Every action and overlay of `graph`'s mode tree, names resolved
/// through `strings` (a name that does not resolve is empty and matches
/// nothing).
pub fn tree(graph: &AnimationGraph, strings: &[Option<String>]) -> Vec<TreeEntry> {
    let name = |id: tags::StringId| id.resolve(strings).ok().flatten().unwrap_or("").to_owned();
    let mut out = Vec::new();
    for mode in &graph.modes {
        for class in &mode.classes {
            for kind in &class.types {
                for (overlay, list) in [(false, &kind.actions), (true, &kind.overlays)] {
                    for a in list {
                        out.push(TreeEntry {
                            mode: name(mode.name),
                            class: name(class.name),
                            kind: name(kind.name),
                            name: name(a.name),
                            overlay,
                            graph_index: a.graph_index,
                            animation: a.animation_index,
                        });
                    }
                }
            }
        }
    }
    out
}

/// The engine's lookup order over `tree`: `key` in the overlay (or action)
/// block of `mode:class:type`, each tried exact and then `any`, mode
/// outermost.
pub fn find<'t>(
    tree: &'t [TreeEntry],
    [mode, class, kind]: [&str; 3],
    key: &str,
    overlay: bool,
) -> Option<&'t TreeEntry> {
    let (modes, classes, kinds) = (either(mode), either(class), either(kind));
    for m in &modes {
        for c in &classes {
            for t in &kinds {
                if let Some(e) = tree.iter().find(|e| {
                    e.overlay == overlay
                        && e.mode == *m
                        && e.class == *c
                        && e.kind == *t
                        && e.name == key
                }) {
                    return Some(e);
                }
            }
        }
    }
    None
}

/// A lookup word, then `any` unless it is `any`.
fn either(exact: &str) -> Vec<&str> {
    if exact == "any" {
        vec!["any"]
    } else {
        vec![exact, "any"]
    }
}

