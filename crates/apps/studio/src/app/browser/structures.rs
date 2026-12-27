//! The level's structures in the browser, under the native build's names
//! (`app::rendered_bsp`). A structure's bounds are those of its collision,
//! which is read with the level.

use std::sync::Arc;

use super::App;
use super::rendered_bsp::ScenarioBsp;

/// The open level's structures, and the level they are of (`App::level`).
#[derive(Default)]
pub(super) struct Structures(Option<(u64, Arc<Vec<ScenarioBsp>>)>);

impl App {
    /// The level's structures, in the game's order.
    pub fn scenario_bsps(&mut self) -> Arc<Vec<ScenarioBsp>> {
        if let Some((of, list)) = &self.structures.0
            && *of == self.level
        {
            return list.clone();
        }
        let list = Arc::new(self.read_structures());
        self.structures.0 = Some((self.level, list.clone()));
        list
    }

    fn read_structures(&self) -> Vec<ScenarioBsp> {
        let Some(scenario) = self.session.scenario() else { return Vec::new() };
        let bounds_of = |n: usize| {
            let surfaces = self.session.collision()?.surfaces.iter().filter(|s| s.bsp == n);
            surfaces.flat_map(|s| &s.ring).fold(None, |all: Option<([f32; 3], [f32; 3])>, p| {
                let (min, max) = all.unwrap_or((*p, *p));
                Some((std::array::from_fn(|k| min[k].min(p[k])), std::array::from_fn(|k| max[k].max(p[k]))))
            })
        };
        let tags = scenario.structure_bsps().unwrap_or_default();
        let listed = tags.into_iter().enumerate().filter_map(|(n, tag)| {
            let name = scenario.tag_name(tag).map_or_else(|| format!("{:08x}", tag.0), str::to_owned);
            let name = geometry_edit::areas::short_name(&name).to_owned();
            Some(ScenarioBsp { index: u16::try_from(n).ok()?, tag, name, bounds: bounds_of(n) })
        });
        listed.collect()
    }
}
