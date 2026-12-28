//! Whether the game can walk the open level's collision. Its walks stop 256
//! nodes down a tree (docs/tools/mesh-edit/modeling.md, "The depth of a
//! tree"), and in a level deeper than that players have no body and fall
//! through the ground. A level is refused before it is built so
//! (`collision_build::too_deep`); one saved by an earlier Studio may be. The
//! level is read when it opens: Studio says it, lists it in Problems (source
//! `check`, area [`AREA`]) and offers the build on the Ground page.
use std::sync::Mutex;

use geometry_edit::collision_build::WALKED_DEPTH;
use scenario_edit::collision_view::structure_trees;
use scenario_edit::geometry::scenario_bsps;
use scenario_edit::save::MapSource;
use tags::collision::Bsp;

use super::problems::Problem;
use super::App;
use crate::api::checks::Severity;

/// The area of the rows in Problems.
pub const AREA: &str = "level";
/// Their code.
pub const CODE: &str = "level.too_deep";

/// A structure of the open map the game cannot walk: its name, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Deep {
    pub structure: String,
    pub why: String,
}

/// What was read of the open map, by the map's revision.
#[derive(Default)]
pub struct OpenMap(Mutex<Option<(u64, Vec<Deep>)>>);

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The structures of the open map the game cannot walk, when it is one
    /// made here: the disc's own levels are not read for it, as none is so.
    /// The map is read once for each open.
    pub fn deep_level(&self) -> Vec<Deep> {
        if self.opened_package().is_none() && !matches!(self.source, Some(editor_core::MapSource::Loose(_))) {
            return Vec::new();
        }
        let rev = self.session.world_rev();
        let mut last = self.open_map_trees.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, found)) = last.as_ref()
            && *at == rev
        {
            return found.clone();
        }
        let found = self.session.source().map(read).unwrap_or_default();
        *last = Some((rev, found.clone()));
        found
    }

    pub(super) fn deep_level_rows(&self) -> Vec<Problem> {
        self.deep_level()
            .into_iter()
            .map(|d| Problem {
                source: super::problems::source_of(AREA),
                area: AREA.to_owned(),
                code: CODE.to_owned(),
                severity: Severity::Error,
                message: format!("{}. {AGAIN}", d.why),
                target: d.structure,
                path: None,
                asset: None,
                tool: Some(super::ToolKind::Scenario),
                field: None,
                at: None,
            })
            .collect()
    }

    /// List what of the open map the game cannot walk, and say so when there
    /// is any.
    pub(super) fn warn_deep_level(&mut self) {
        let rows = self.deep_level_rows();
        let say = rows.first().map(|p| format!("{}: {}", p.target, p.message));
        self.problems.replace_rows(AREA, rows);
        if let Some(say) = say {
            self.notice(say);
        }
    }
}

/// What to do about it.
pub const AGAIN: &str = "Build the level again before you play it: Build it in, on the Ground page, or the build of its brushes or its mesh";

fn read(source: &MapSource) -> Vec<Deep> {
    let Ok(mut map) = source.open() else { return Vec::new() };
    let Ok(bsps) = scenario_bsps(&mut map) else { return Vec::new() };
    let mut out = Vec::new();
    for id in bsps {
        let Ok(tag) = map.tag(id) else { continue };
        let name = tag.name.clone().unwrap_or_default();
        let structure = name.rsplit('\\').next().unwrap_or(&name).to_owned();
        let Some(address) = tag.location.as_ref().map(|l| l.address) else { continue };
        let Ok(bytes) = map.read_tag_bytes(id) else { continue };
        // One that does not read is another check's to say.
        let Ok(trees) = structure_trees(&bytes, address) else { continue };
        out.extend(why(&trees).map(|why| Deep { structure, why }));
    }
    out
}

/// Why the game cannot walk a structure's trees: its own, or the first of
/// its instanced objects' that it cannot.
fn why(trees: &[(Option<usize>, Bsp)]) -> Option<String> {
    trees.iter().find_map(|(object, bsp)| {
        let why = match bsp.depth().zip(bsp.depth_2d()).map(|(d, flat)| d.max(flat)) {
            Some(depth) if depth < WALKED_DEPTH => return None,
            Some(depth) => format!(
                "Its collision is {depth} levels deep and the game stops looking at {WALKED_DEPTH}, so players have no body in it"
            ),
            None => "Its collision leads back to itself, so the game never gets to the end of it".to_owned(),
        };
        Some(match object {
            Some(i) => format!("Instanced object {i}: {why}"),
            None => why,
        })
    })
}

#[cfg(test)]
#[path = "level_tree_tests.rs"]
mod tests;
