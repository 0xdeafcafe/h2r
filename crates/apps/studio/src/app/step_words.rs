//! Undo step names shared by the window and browser for scripts, materials and
//! skies. See docs/apps/studio/design/game-types.md and
//! docs/apps/studio/design/material.md.

use shader_edit::graph::Graph;

use super::App;
use super::game_setup::game_type::Lens;

/// How many steps a held list shows.
pub const LISTED: usize = 15;

/// A step's number on the map's counter, and its name.
pub(super) type Numbered<'a> = (u64, std::borrow::Cow<'a, str>);

/// `steps` in the order Undo (`undo`), or Redo, takes them. A redo of a step
/// made before `floor`, the newest one not undone, is wrong by now; 0 is none.
pub(super) fn in_order(mut steps: Vec<Numbered<'_>>, undo: bool, floor: u64, most: usize) -> Vec<String> {
    if undo {
        steps.sort_by_key(|(serial, _)| std::cmp::Reverse(*serial));
    } else {
        steps.retain(|(serial, _)| floor == 0 || *serial > floor);
        steps.sort_by_key(|(serial, _)| *serial);
    }
    steps.into_iter().take(most).map(|(_, name)| name.into_owned()).collect()
}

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
    /// The Sky tool's: its own list, with the steps of the tags it changes in
    /// their place in it.
    pub(crate) fn sky_steps(&self, undo: bool, most: usize) -> Vec<String> {
        let made = self.sky_made();
        let mut steps: Vec<Numbered<'_>> = self.environment_list(undo, made).map(|(serial, does)| (serial, does.into())).collect();
        steps.extend(self.tags.group_steps(undo, made, super::map_undo::of_the_sky).map(|(serial, label)| (serial, label.into())));
        in_order(steps, undo, self.sky_newest(), most)
    }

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

/// `word` with a capital first.
pub(super) fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A placement edit's label as it is said: the second word is a field's or
/// a block's own name (`set starting_profile`, `add NetgameFlags`).
pub(super) fn spoken(label: &str) -> std::borrow::Cow<'_, str> {
    let mut words = label.splitn(3, ' ');
    let (Some(verb), Some(name)) = (words.next(), words.next()) else { return label.into() };
    if !name.contains(|c: char| c == '_' || c.is_uppercase()) {
        return label.into();
    }
    let mut out = verb.to_owned();
    let mut last = ' ';
    out.push(' ');
    for c in name.chars() {
        if c.is_uppercase() && last.is_lowercase() {
            out.push(' ');
        }
        out.push(if c == '_' { ' ' } else { c.to_ascii_lowercase() });
        last = c;
    }
    if let Some(rest) = words.next() {
        out.push(' ');
        out.push_str(rest);
    }
    out.into()
}

impl App {
    /// The steps the open level has had since it was saved, the newest first,
    /// each with its number.
    pub fn unsaved_level_steps(&self) -> impl Iterator<Item = (u64, String)> {
        self.session.unsaved_steps().map(|(serial, name)| (serial, capital(name)))
    }
}
