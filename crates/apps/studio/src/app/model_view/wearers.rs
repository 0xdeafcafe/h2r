//! Who else wears the pictures of a model's material: what is painted on
//! them for one shows on the others
//! (docs/apps/studio/design/model.md, "Wrap"). Which material names which
//! picture is read once for a map ([`crate::app::shader_users`]).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use map::TagId;

use super::laid::Made;
use crate::app::frame::plural;
use crate::app::shader_users::{self, Graph};
use crate::app::{App, tag_api};

/// The most that are named.
const NAMED: usize = 12;

/// What wears a picture beside the model that is looked at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wearers {
    /// What the models are called, by name.
    pub models: Vec<String>,
    /// Surfaces of the level itself do.
    pub level: bool,
}

impl Wearers {
    /// How many there are, in words; nothing for none.
    pub fn many(&self) -> Option<String> {
        const LEVEL: &str = "the level itself";
        match (self.models.len(), self.level) {
            (0, false) => None,
            (0, true) => Some(LEVEL.to_owned()),
            (n, level) => {
                let models = plural(n, "model", "models");
                Some(if level { format!("{models} and {LEVEL}") } else { models })
            }
        }
    }

    pub fn names(&self) -> String {
        let more = self.models.len().saturating_sub(NAMED);
        let mut out: Vec<String> = self.models.iter().take(NAMED).cloned().collect();
        if more > 0 {
            out.push(format!("{more} more"));
        }
        if self.level {
            out.push("surfaces of the level".to_owned());
        }
        out.join(", ")
    }
}

/// The last part of each path. Where that does not tell it from another, or
/// from `ours`, the part before goes with it.
fn called(paths: BTreeSet<&str>, ours: &str) -> Vec<String> {
    let leaf = |p: &str| p.rsplit('\\').next().unwrap_or(p).to_owned();
    let mut many: BTreeMap<String, usize> = BTreeMap::from([(leaf(ours), 1)]);
    for p in &paths {
        *many.entry(leaf(p)).or_default() += 1;
    }
    let name = |p: &str| match (many[&leaf(p)], p.rsplit('\\').nth(1)) {
        (2.., Some(before)) => format!("{} ({before})", leaf(p)),
        _ => leaf(p),
    };
    let mut out: Vec<String> = paths.into_iter().map(name).collect();
    out.sort();
    out
}

/// The pictures of `made` that lie on it once: those that are painted when
/// its faces move.
pub(super) fn once(made: &Made) -> BTreeSet<(TagId, usize)> {
    made.sheets.iter().filter(|s| s.tile.unwrap_or_default().times == [1.0; 2]).map(|s| (s.bitmap, s.image)).collect()
}

/// What wears one of `shaders` beside `mode`, and beside `two`, the other
/// model of the same weapon, where that is no other.
pub(super) fn wearing(shaders: &HashSet<TagId>, mode: TagId, two: Option<TagId>, graph: &Graph) -> Wearers {
    let any = |of: &[TagId]| of.iter().any(|s| shaders.contains(s));
    let name = |id: TagId| graph.names.get(&id).map_or("", String::as_str);
    let models = graph.modes.iter().filter(|(id, of)| *id != mode && Some(*id) != two && any(of)).map(|(id, _)| name(*id)).collect();
    Wearers { models: called(models, name(mode)), level: graph.levels.iter().any(|(_, of)| any(of)) }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Who else wears the pictures of material `made` of render model
    /// `mode` that are painted when its faces move ([`once`]).
    pub(crate) fn also_worn(&self, graph: &Graph, mode: TagId, made: &Made) -> Wearers {
        self.wearers_of(graph, mode, &once(made), None)
    }

    /// Who wears one of `ours`, images of bitmaps, beside `mode`, by another
    /// material than `but`.
    pub(super) fn wearers_of(&self, graph: &Graph, mode: TagId, ours: &BTreeSet<(TagId, usize)>, but: Option<TagId>) -> Wearers {
        // Which image of a bitmap a material shows is asked of those with
        // several alone: a plain one can be on hundreds of materials.
        let stored = |id: TagId| tag_api::read_tag(self.shown_tags(), id).ok().and_then(|t| t["fields"]["bitmaps"].as_array().map(Vec::len)).unwrap_or(1);
        let images = |id: TagId| stored(id) + self.new_images(id);
        let alone: HashSet<TagId> = ours.iter().map(|(id, _)| *id).filter(|id| images(*id) < 2).collect();
        let shows = |shader: TagId, named: &[TagId]| {
            named.iter().any(|id| alone.contains(id))
                || named.iter().any(|id| ours.iter().any(|(b, _)| b == id)) && self.shader_sheets(shader).iter().any(|s| ours.contains(&(s.bitmap, s.image)))
        };
        let shaders = graph.pictures.iter().filter(|(id, named)| Some(*id) != but && shows(*id, named)).map(|(id, _)| *id).collect();
        wearing(&shaders, mode, None, graph)
    }

    /// Which material names which picture, read now.
    pub(crate) fn worn_graph(&self) -> Result<Graph, String> {
        shader_users::graph(&mut self.shown_map()?.open()?.0, HashSet::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OURS: TagId = TagId(1);

    fn graph() -> Graph {
        let names = [(1, r"weapons\axe\axe"), (2, r"weapons\fp\axe"), (3, r"scenery\rack"), (4, r"scenery\rock")];
        Graph {
            names: names.map(|(id, n)| (TagId(id), n.to_owned())).into(),
            modes: vec![(OURS, vec![TagId(10)]), (TagId(2), vec![TagId(10)]), (TagId(3), vec![TagId(12), TagId(11)]), (TagId(4), vec![TagId(12)])],
            levels: vec![(TagId(20), vec![TagId(12)])],
            ..Graph::default()
        }
    }

    #[test]
    fn those_with_a_material_that_shows_them_are_told_apart_by_name() {
        let on = wearing(&[TagId(10), TagId(11)].into(), OURS, None, &graph());
        assert_eq!(on, Wearers { models: vec!["axe (fp)".to_owned(), "rack".to_owned()], level: false });
        assert_eq!(on.many().as_deref(), Some("2 models"));
        assert_eq!(on.names(), "axe (fp), rack");
        let two = wearing(&[TagId(10)].into(), OURS, Some(TagId(2)), &graph());
        assert_eq!(two.many(), None, "the other model of the same weapon is no other");
        let level = wearing(&[TagId(12)].into(), OURS, None, &graph());
        assert_eq!(level.many().as_deref(), Some("2 models and the level itself"));
        assert_eq!(wearing(&HashSet::new(), OURS, None, &graph()).many(), None);
    }

    #[test]
    fn a_long_list_is_cut_short() {
        let many = Wearers { models: (0..NAMED + 3).map(|n| format!("m{n}")).collect(), level: true };
        assert!(many.names().ends_with("m11, 3 more, surfaces of the level"));
    }
}
