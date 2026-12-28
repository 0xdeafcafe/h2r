//! The height sheet on its way to the renderer's process
//! (docs/apps/studio/level-view.md, "The ground"): the blocks that changed,
//! and which blocks there are, so one that is gone goes there too.

use std::collections::BTreeMap;

use std::path::Path;

use ::level_view::wire::{GROUND_AT_ONCE, GroundBlock, GroundParams, GroundRock};
use agent_proto::hot::encode_base64;
use ground_edit::Patch;

use crate::app::terrain::TerrainTool;

/// Blocks to send, and the sheet's every block, each by its lattice cell.
#[derive(Debug, Default)]
pub(super) struct Laid {
    blocks: BTreeMap<[i32; 2], Patch>,
    cells: Vec<[i32; 2]>,
    /// The rock of the caves the map it read does not have, and its material.
    rock: Option<(String, Vec<[f32; 8]>)>,
}

impl Laid {
    /// What the process lacks of the sheet, all of it when it has none.
    /// None when it lacks nothing or the sheet is being made, and none to a
    /// process that has no sheet while the level it reads was built with
    /// this one; `there` is whether the process has one.
    pub(super) fn of(terrain: &mut TerrainTool, there: &mut bool) -> Option<Self> {
        if terrain.opening().is_some() {
            return None;
        }
        let changed = std::mem::take(&mut terrain.undrawn);
        if !*there && terrain.as_built() {
            return None;
        }
        let had = std::mem::replace(there, terrain.sheet().is_some());
        let Some(sheet) = terrain.sheet() else { return had.then(Self::default) };
        if had && changed.is_empty() {
            return None;
        }
        let ground = sheet.ground();
        let at = ground.at();
        let blocks = ground.block_ids().filter(|id| !had || changed.contains(id)).filter_map(|id| ground.patch(id));
        Some(Self {
            blocks: blocks.map(|patch| (patch.at, patch)).collect(),
            cells: ground.block_ids().map(|[i, j]| [at[0] + i as i32, at[1] + j as i32]).collect(),
            // It draws the rock of the caves in the map it read by itself.
            rock: ground.rock_beside(&terrain.built_caves()),
        })
    }

    /// Takes in `newer`: a block still waiting goes as it is by then.
    pub(super) fn merge(&mut self, mut newer: Self) {
        self.blocks.append(&mut newer.blocks);
        self.cells = newer.cells;
        self.rock = newer.rock;
        self.blocks.retain(|at, _| self.cells.contains(at));
    }

    /// The rock in a file of `dir`, which the process has read when it
    /// answers.
    pub(super) fn rock(&self, dir: &Path) -> Result<Option<GroundRock>, String> {
        let Some((material, corners)) = &self.rock else { return Ok(None) };
        let file = dir.join("ground-rock.f32");
        let bytes: Vec<u8> = corners.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(&file, bytes).map_err(|e| format!("writing {}: {e}", file.display()))?;
        Ok(Some(GroundRock { material: material.clone(), file }))
    }

    /// The calls that bring it over, each with [`Laid::rock`] still to name. A sheet that is gone is one call with
    /// no block.
    pub(super) fn calls(&self, serial: u64) -> Vec<GroundParams> {
        let blocks: Vec<&Patch> = self.blocks.values().collect();
        let call = |patches: &[&Patch]| GroundParams {
            serial,
            materials: patches.first().map_or_else(Vec::new, |p| p.materials.clone()),
            blocks: patches.iter().map(|p| block(p)).collect(),
            cells: self.cells.clone(),
            rock: None,
        };
        if blocks.is_empty() {
            return vec![call(&[])];
        }
        // Those that waited longest may have the materials of before.
        blocks.chunk_by(|a, b| a.materials == b.materials).flat_map(|same| same.chunks(GROUND_AT_ONCE)).map(call).collect()
    }
}

fn block(patch: &Patch) -> GroundBlock {
    GroundBlock {
        at: patch.at,
        z0: patch.base,
        heights: encode_base64(&patch.height_bytes()),
        holes: patch.hole_bytes().map(|b| encode_base64(&b)),
        weights: patch.weight_bytes().map(encode_base64),
    }
}

#[cfg(test)]
mod tests {
    use crate::app::terrain::sheet::Recipe;

    use super::*;

    fn sheet(terrain: &mut TerrainTool, at: [i32; 2], blocks: [usize; 2]) {
        terrain.lay_for_test(Recipe { at, blocks, z: 1.0, steps: Vec::new(), pools: Vec::new() });
    }

    #[test]
    fn a_new_process_gets_the_whole_sheet_and_then_what_changed_of_it() {
        let mut terrain = TerrainTool::default();
        let mut there = false;
        assert!(Laid::of(&mut terrain, &mut there).is_none(), "a level with no sheet");
        sheet(&mut terrain, [-1, 0], [5, 4]);
        terrain.undrawn.clear();
        let all = Laid::of(&mut terrain, &mut there).unwrap();
        let calls = all.calls(3);
        assert_eq!(calls.iter().map(|c| c.blocks.len()).collect::<Vec<_>>(), [16, 4]);
        assert!(calls.iter().all(|c| c.serial == 3 && c.cells.len() == 20 && !c.materials.is_empty()));
        for call in &calls {
            let line = serde_json::to_string(call).unwrap();
            assert!(line.len() < agent_proto::MAX_REQUEST_LINE / 2, "{}", line.len());
        }
        assert!(Laid::of(&mut terrain, &mut there).is_none(), "nothing changed");
        terrain.undrawn.insert([1, 2]);
        let some = Laid::of(&mut terrain, &mut there).unwrap();
        assert_eq!(some.blocks.keys().collect::<Vec<_>>(), [&[0, 2]]);
        assert_eq!(some.cells.len(), 20);
    }

    /// The built ground is drawn as it was built until it is changed here,
    /// and from then on the sheet is, also once a change is taken back.
    #[test]
    fn a_ground_as_it_was_built_is_not_sent() {
        let mut terrain = TerrainTool::default();
        let mut there = false;
        sheet(&mut terrain, [0, 0], [2, 1]);
        terrain.build_for_test();
        assert!(Laid::of(&mut terrain, &mut there).is_none() && !there);
        let built = terrain.sheet().unwrap().recipe().clone();
        sheet(&mut terrain, [0, 0], [3, 1]);
        let changed = Laid::of(&mut terrain, &mut there).unwrap();
        assert_eq!((changed.blocks.len(), there), (3, true), "every block of it");
        terrain.lay_for_test(built);
        assert!(terrain.as_built());
        assert_eq!(Laid::of(&mut terrain, &mut there).unwrap().cells.len(), 2);
    }

    /// The map the process reads has no rock for a new cave, so it goes
    /// there beside the ground, whose opening is open.
    #[test]
    fn a_new_cave_is_sent_open_with_its_rock_until_the_map_has_it() {
        use ground_edit::{Op, Step};
        let field = Recipe { at: [0, 0], blocks: [1, 2], z: 0.0, steps: Vec::new(), pools: Vec::new() };
        let ways = crate::app::terrain::caves::CaveWays::default();
        let cave = ways.plan(1).cave("den", &field.make().unwrap(), &[[16.0, 8.0], [16.0, 40.0]]).unwrap();
        let dug = Recipe { steps: vec![Step::new("Cave", vec![Op::Cave(cave)])], ..field };
        let mut terrain = TerrainTool::default();
        terrain.lay_for_test(dug);
        let laid = Laid::of(&mut terrain, &mut false).unwrap();
        assert!(laid.blocks.values().any(|p| p.holes.iter().any(|row| *row != 0)));
        let dir = tempfile::tempdir().unwrap();
        let rock = laid.rock(dir.path()).unwrap().unwrap();
        let size = std::fs::metadata(&rock.file).unwrap().len() as usize;
        assert!(size > 0 && size % (3 * ::level_view::wire::ROCK_BYTES) == 0, "{size}");
        terrain.build_for_test();
        assert!(Laid::of(&mut terrain, &mut false).is_none(), "it is in the map as it is");
        let caves = terrain.built_caves();
        let ground = terrain.sheet().unwrap().ground();
        assert!(ground.patches_with(ground.block_ids(), &caves).iter().any(|p| p.holes.iter().any(|row| *row != 0)));
    }

    #[test]
    fn what_waits_is_replaced_and_ends_with_its_sheet() {
        let mut terrain = TerrainTool::default();
        let mut there = false;
        sheet(&mut terrain, [0, 0], [2, 1]);
        let mut waits = Laid::of(&mut terrain, &mut there).unwrap();
        sheet(&mut terrain, [1, 0], [2, 1]);
        waits.merge(Laid::of(&mut terrain, &mut there).unwrap());
        assert_eq!(waits.blocks.keys().collect::<Vec<_>>(), [&[1, 0], &[2, 0]]);

        waits.merge(Laid::of(&mut TerrainTool::default(), &mut there).unwrap());
        assert!(!there);
        let calls = waits.calls(1);
        assert_eq!(calls, [GroundParams { serial: 1, ..Default::default() }]);
    }

    /// The process holds a block as it was painted here.
    #[test]
    fn a_block_crosses_as_it_is() {
        let mut terrain = TerrainTool::default();
        sheet(&mut terrain, [-2, 3], [1, 1]);
        let laid = Laid::of(&mut terrain, &mut false).unwrap();
        let patch = &laid.blocks[&[-2, 3]];
        let call = &laid.calls(1)[0];
        let held = ::level_view::ground::block(&call.materials, &call.blocks[0]).unwrap();
        assert_eq!((held.grid.at, held.materials.as_slice()), (patch.at, patch.materials.as_slice()));
        assert_eq!(held.grid.z(0, 0), 1.0);
        assert_eq!(held.weights.as_deref(), patch.weight_bytes());
    }
}
