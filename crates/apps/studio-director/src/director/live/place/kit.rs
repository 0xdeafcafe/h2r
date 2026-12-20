//! The same reviewed site parts supply the visible surfaces and collision.
//! Keep all authored coordinates local to the slot. The deck always has a
//! continuous ramp, whatever the landmark and side the Director chooses.

use super::{BED, DECK, Exit, Instance, Kind, Layout, MAX_INDEX, Opening, Patch};
use crate::director::site::{self, Part, place_on_chord};

mod forerunner;
mod human;
pub(super) mod landscape;

const CONCRETE: &str = "starter/human_concrete";
const STEEL: &str = "starter/human_wall";
const TRIM: &str = "starter/human_trim";

fn wall(from: [f32; 2], to: [f32; 2], height: f32, thick: f32) -> Part {
    Part::Wall {
        from,
        to,
        height,
        thick,
    }
}
fn slab(at: [f32; 2], size: [f32; 2], z: f32, thick: f32) -> Part {
    Part::Slab { at, size, z, thick }
}

struct Kit {
    prefix: String,
    origin: [f32; 3],
    items: Vec<Instance>,
}

impl Kit {
    fn add(&mut self, name: &str, material: &str, parts: Vec<Part>) -> Result<(), String> {
        self.panel(name, material, parts, [0., 0.], 0.)
    }

    fn panel(
        &mut self,
        name: &str,
        material: &str,
        parts: Vec<Part>,
        offset: [f32; 2],
        slope: f32,
    ) -> Result<(), String> {
        let spec = site::Spec {
            parts,
            materials: site::Materials {
                wall: material.into(),
                floor: material.into(),
                trim: TRIM.into(),
                ..Default::default()
            },
            sink: 0.5,
            ..Default::default()
        };
        let id = format!("{}.{name}", self.prefix);
        let mut batch = site::build(&spec, &id, None)
            .map_err(|e| format!("{id}: {e}"))?
            .instances;
        let [x, y, z] = self.origin;
        place_on_chord(&mut batch, [x + offset[0], y + offset[1], z], [slope, 0.]);
        self.items.extend(batch);
        Ok(())
    }
}

/// The bank rock kit's pieces that retail ground replaces.
const RETAIL_DROPS: [&str; 3] = [".stone:", ".wall:", ".overhang:"];
/// The station pieces retail ground replaces: the ridge's summit gates,
/// the fork's landmark spire and the ridge undercroft with its cave (the
/// encounter starts without them). The veranda gives way too, below.
/// The coast's sandstone kit the beach family's banks replace: the shore
/// front, the dune shelf and the fork's landmark spire. The seabed
/// (`strand`, `shoal`) stays: it is the water's floor.
const COAST_DROPS: [&str; 3] = [".shorefront:", ".dune_shelf:", ".cleft:"];
const RETAIL_STATION_DROPS: [&str; 3] = [".summits:", ".cleft:", ".undercroft"];

impl Layout {
    pub(super) fn experimental_roof_finishes(&self) -> Option<[&'static str; 5]> {
        if self.index == 0 || self.index == MAX_INDEX || self.design.exit != Exit::Tunnel {
            return None;
        }
        self.design.shape?;
        forerunner::experimental_roof_finishes(self.design.section)
    }

    pub(super) fn structures(
        &self,
        patches: &[Patch],
    ) -> Result<(Vec<Instance>, Vec<String>), String> {
        let mut kit = Kit {
            prefix: format!("live.{}", self.index),
            origin: [self.x, 0., BED],
            items: Vec::new(),
        };
        self.rocks(&mut kit, patches)?;
        if self.retail_style().is_some() {
            // Retail ground gives the banks and the cover: the bank rock
            // kit (outcrops, ribs, exit cheeks) gives way to it
            // (docs/apps/studio-director/retail-ground.md, "In the game").
            kit.items.retain(|item| !RETAIL_DROPS.iter().any(|kind| item.id.contains(kind)));
        }
        let first = kit.items.len();
        if self.index != 0 {
            if let Some(env) = self.design.environment {
                self.station(&mut kit, env)?;
            } else {
                self.facility(&mut kit)?;
            }
            self.side_room(&mut kit)?;
        } else if !matches!(self.opening(), Some(Opening::Beach | Opening::Alpine)) {
            self.lookout(&mut kit)?;
        }
        if let Some(shape) = self.design.shape {
            self.sanctuary(&mut kit, first, shape);
        }
        let gate = self.monuments(&mut kit)?;
        if self.retail_style() == Some(super::region::retail_ground::Style::Beach) {
            kit.items.retain(|item| !COAST_DROPS.iter().any(|kind| item.id.contains(kind)));
        }
        if self.retail_leads() {
            kit.items.retain(|item| !RETAIL_STATION_DROPS.iter().any(|kind| item.id.contains(kind)));
        }
        if self.retail_style().is_some() {
            // A retail bank screens the dismount where the checks walk it
            // (`ground::retail`, `Layout::screen`); elsewhere (an environment,
            // the coast) nothing reads the veranda.
            kit.items.retain(|item| !item.id.contains(".veranda:"));
        }
        if let Some(env) = self.design.environment.filter(|env| env.is_coast()) {
            let island = env == super::Environment::Island;
            let name = if island { "shoal" } else { "strand" };
            let bed = site::seabed(self.x + agent_proto::hot::ISLAND_U, self.side(), island)?;
            kit.items.push(Instance { id: format!("{}.{name}:0", kit.prefix), hulls: vec![bed] });
        }
        Ok((kit.items, gate))
    }
}
