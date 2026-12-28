//! Script and material edit descriptions shared by the desktop and browser.
//! See docs/apps/studio/design/game-types.md and docs/apps/studio/design/material.md.

use shader_edit::graph::Graph;

use super::App;
use super::game_setup::game_type::Lens;

/// How many steps a held list shows.
pub const LISTED: usize = 15;

/// `n` of `one`, in words: "a node", "3 nodes".
pub(super) fn some(n: usize, one: &str) -> String {
    if n == 1 { format!("a {one}") } else { format!("{n} {one}s") }
}

pub(crate) fn graph_change(before: &Graph, after: &Graph) -> String {
    let missing = |of: &Graph, from: &Graph| -> Vec<String> {
        let gone = of.nodes.iter().filter(|n| !from.nodes.iter().any(|m| m.id == n.id));
        gone.map(|n| n.title().to_owned()).collect()
    };
    match (&missing(after, before)[..], &missing(before, after)[..]) {
        ([one], _) => return format!("add {one}"),
        ([], [one]) => return format!("remove {one}"),
        ([], []) => {}
        ([], many) => return format!("remove {}", some(many.len(), "node")),
        (many, _) => return format!("add {}", some(many.len(), "node")),
    }
    let changed: Vec<_> = after.nodes.iter().filter_map(|n| before.nodes.iter().find(|m| m.id == n.id && *m != n).map(|m| (m, n))).collect();
    let moved = changed.iter().all(|(m, n)| m.at != n.at && m.kind == n.kind && m.values == n.values && m.name == n.name && m.off == n.off);
    match (&changed[..], after.wires.len().cmp(&before.wires.len())) {
        ([(_, one)], _) => format!("{} {}", if moved { "move" } else { "change" }, one.title()),
        ([], std::cmp::Ordering::Greater) => "connect two nodes".to_owned(),
        ([], std::cmp::Ordering::Less) => "take a wire away".to_owned(),
        ([], _) => "change the material".to_owned(),
        (many, _) => format!("{} {}", if moved { "move" } else { "change" }, some(many.len(), "node")),
    }
}

impl App {
    /// The form changes of the open Game type tab, even when its text
    /// widget owns the window's Undo command.
    pub(crate) fn game_type_steps(&self, undo: bool, most: usize) -> Vec<String> {
        let text = &self.rules.text;
        if self.game_setup.game_type.lens == Lens::Presets {
            self.game_setup.presets.changes(text, undo).take(most).map(|(a, b)| text_change(a, b)).collect()
        } else {
            self.rules.form.changes(text, undo).take(most).map(|(a, b)| text_change(a, b)).collect()
        }
    }
}

/// The first line that differs, which is where an edit of a script or of a
/// file starts.
pub(super) fn text_change(before: &str, after: &str) -> String {
    const LONGEST: usize = 40;
    let (was, now) = (before.lines().count(), after.lines().count());
    let at = before.lines().zip(after.lines()).position(|(a, b)| a != b).unwrap_or(was.min(now));
    let (verb, line) = match now.cmp(&was) {
        std::cmp::Ordering::Less => ("remove", before.lines().nth(at)),
        std::cmp::Ordering::Equal => ("change to", after.lines().nth(at)),
        std::cmp::Ordering::Greater => ("add", after.lines().nth(at)),
    };
    let line = line.unwrap_or_default().trim();
    if line.is_empty() {
        return "change the text".to_owned();
    }
    let short: String = line.chars().take(LONGEST).collect();
    let more = if short.len() < line.len() { "\u{2026}" } else { "" };
    format!("{verb} {}{more}", short.trim_end())
}
