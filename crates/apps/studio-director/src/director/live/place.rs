//! Solve a Director proposal without touching the running world. Every
//! destination fits the same west and east ports, so a new proposal needs
//! neither the previous mesh nor a rewrite of ground under a player.

use crate::director::{site::Instance, terrain::Patch};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod check;
mod ground;
mod margin;
mod settle;
mod kit;
mod native;
pub mod playspace;
pub mod neural;
pub mod region;

type Point = [f32; 3];

// Six rows, from the cell behind the start pad through column 38, use
// 240 of the 256 live patches. One destination per run may raise an
// offshore island on the 16 that remain; the creative policy enforces
// one island per run. The level seabed uses one convex hull per crossing.
pub const MAX_INDEX: u32 = 4;
/// Patches of the opening and of each mainland destination.
pub const MAINLAND_PATCHES: usize = 48;
/// The most patches an island may add to its destination.
pub const ISLAND_PATCHES_MAX: usize = 16;
/// Patches the game holds at once (sim-collision `patches::MAX_PATCHES`).
pub const LIVE_PATCHES: usize = 256;
const _: () = assert!(
    MAINLAND_PATCHES * (MAX_INDEX as usize + 1) + ISLAND_PATCHES_MAX <= LIVE_PATCHES
);
/// Full drivable width of the mainland launch in local slot coordinates.
pub const COAST_LAUNCH: [f32; 2] = [88., 105.];
/// Island-local shelter and the first exposed step around each shoulder.
/// The same two segments guide the wear in the published sand and the
/// beach recovery in the expedition driver.
pub const BEACH_PATHS: [[[f32; 2]; 2]; 2] =
    [[[7.75, -16.], [3., -14.75]], [[-10., -13.5], [-3., -12.5]]];
const CANYON: f32 = 224.;
const WIDTH: f32 = 256.;
const BED: f32 = 4.;
const DECK: f32 = BED + 3.5;
// Front to back, measured from the join in the last two roofed bays.
const WEB_OFFSETS: [f32; 3] = [9., 6., 3.];

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Design {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<Environment>,
    pub kind: Kind,
    pub side: Side,
    pub approach: Approach,
    pub scale: Scale,
    pub exit: Exit,
    /// Outer span, inner bend, timing, elevation, relief, cut, crosslink, vault.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<[u8; 8]>,
    /// Tunnel shoulder projection, skylight position and aperture width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<[u8; 3]>,
    /// The look laid over the landform: ground, plants, structures and
    /// cast. None keeps the default Coagulation palette.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub biome: Option<Biome>,
}

/// A Delta Halo look: moss and granite ground, the ancient trees and
/// the base map's own Forerunner pieces (`content/new-map/incursion.yaml`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Biome {
    Delta,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    Gorge,
    Island,
    Seafront,
    Ridge,
}

impl Environment {
    pub fn is_coast(self) -> bool {
        matches!(self, Self::Island | Self::Seafront)
    }

    fn offset(self) -> i32 {
        match self {
            Self::Gorge => 48,
            Self::Island | Self::Seafront => 56,
            Self::Ridge => 62,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Freight,
    Shore,
    Landing,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    North,
    South,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Approach {
    #[default]
    Split,
    Switchback,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    #[default]
    Compact,
    Wide,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Exit {
    #[default]
    Tunnel,
    Pass,
}

#[derive(Debug, Serialize)]
pub struct SideRoom {
    pub shutter: String,
    pub approach: Point,
    pub door: Point,
    pub cache: Point,
}

#[derive(Debug)]
pub struct Place {
    pub route: Option<pathfind::incursion::environment::Route>,
    pub patches: Vec<Patch>,
    pub instances: Vec<Instance>,
    pub gate: Vec<String>,
    pub webs: Vec<String>,
    pub side_room: Option<SideRoom>,
    pub reveal_x: f32,
    pub entry: Point,
    pub yard: Point,
    pub deck: Point,
    pub exit: Point,
    pub arrivals: Vec<Point>,
    pub waypoints: Vec<Point>,
    pub alternative: Vec<Point>,
    shape: Option<[u8; 8]>,
    kind: Kind,
    pub to_deck: Vec<Point>,
    pub report: Value,
}

impl Kind {
    // Local x and whether the opening lies against the rear wall.
    fn bulkheads(self) -> [(f32, bool); 2] {
        match self {
            Self::Freight => [(115., true), (119., false)],
            Self::Shore => [(116., false), (120., true)],
            Self::Landing => [(115., true), (117.5, true)],
        }
    }
}

impl Place {
    pub fn stores_point(&self) -> Point {
        if let Some(route) = &self.route {
            return *route.intel.last().unwrap();
        }
        let [x, y, _] = self.deck;
        [x + 6., y + 3.5 * y.signum(), self.yard[2] + 0.03]
    }
}

pub fn canyon() -> Result<Place, String> {
    Layout::start(Design { exit: Exit::Pass, ..Design::default() }).solve()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Opening {
    Facility,
    Terrace,
    Beach,
    Alpine,
}

/// Terrain patches an island destination adds beyond its 48 mainland
/// patches: a square of 2, 3 or 4 a side, or none for other environments.
pub fn island_patches(design: &Design) -> u32 {
    match (design.environment, design.shape) {
        (Some(Environment::Island), Some(shape)) => u32::from(ground::island_sides(shape)).pow(2),
        _ => 0,
    }
}

pub fn opening(design: Design) -> Result<Place, String> {
    if design.shape.is_none() || design.section.is_some() || design.environment.is_some() {
        return Err("opening requires shape and no destination section".into());
    }
    Layout::start(design).solve()
}

pub fn build(index: u32, design: &Design) -> Result<Place, String> {
    if design.environment.is_some() && design.shape.is_none() {
        return Err("a procedural environment requires shape".into());
    }
    if !(1..=MAX_INDEX).contains(&index) {
        return Err(format!("destination index must be in 1..={MAX_INDEX}"));
    }
    if design.section.is_some()
        && (design.shape.is_none() || design.exit != Exit::Tunnel || index == MAX_INDEX)
    {
        return Err("section requires shape and a nonterminal tunnel exit".into());
    }
    Layout::destination(index, *design).solve()
}

struct Layout {
    index: u32,
    x: f32,
    len: f32,
    design: Design,
}

impl Layout {
    fn start(design: Design) -> Self {
        Self { index: 0, x: 0., len: CANYON, design }
    }

    fn opening(&self) -> Option<Opening> {
        (self.index == 0 && self.design.shape.is_some()).then_some(match (self.design.exit, self.design.scale) {
            (Exit::Tunnel, Scale::Compact) => Opening::Facility,
            (Exit::Tunnel, Scale::Wide) => Opening::Terrace,
            (Exit::Pass, Scale::Compact) => Opening::Alpine,
            (Exit::Pass, Scale::Wide) => Opening::Beach,
        })
    }

    fn destination(index: u32, design: Design) -> Self {
        Self {
            index,
            x: CANYON + WIDTH * (index - 1) as f32,
            len: WIDTH,
            design,
        }
    }

    fn side(&self) -> f32 {
        if self.design.side == Side::North {
            1.
        } else {
            -1.
        }
    }

    fn depth(&self) -> f32 {
        if self.design.scale == Scale::Wide {
            34.
        } else {
            23.
        }
    }

    fn solve(&self) -> Result<Place, String> {
        let (patches, retail) = self.ground_and_retail()?;
        let mut place = self.with_ground(patches)?;
        if let Some(retail) = retail {
            place.report["retail_ground"] = retail;
        }
        Ok(place)
    }

    fn with_ground(&self, patches: Vec<Patch>) -> Result<Place, String> {
        // The yard's margins stay clear of everything the checks walk, but
        // if one still fails with them, build the leg bare and say so.
        match self.assemble(patches.clone(), true) {
            Ok(place) => Ok(place),
            Err((why, true)) => {
                let mut place = self.assemble(patches, false).map_err(|(why, _)| why)?;
                place.report["checks"]["margin"] = json!({ "dropped": why });
                Ok(place)
            }
            Err((why, false)) => Err(why),
        }
    }

    /// Build the place; an error says whether the margins were dressed.
    fn assemble(&self, mut patches: Vec<Patch>, margins: bool) -> Result<Place, (String, bool)> {
        let mut dressed = false;
        let fail = |why: String| (why, false);
        let canyon = self.index == 0;
        let terminal = self.index == MAX_INDEX;
        let (mut instances, gate) = self.structures(&patches).map_err(fail)?;
        if gate.is_empty() != terminal {
            return Err(fail("incorrect gate for slot".into()));
        }
        let x = self.x;
        let y = self.side() * self.depth();
        let route = self
            .design
            .environment
            .map(|environment| {
                pathfind::incursion::environment::route(
                    self.index as u8,
                    environment.offset() * self.side() as i32,
                )
                .ok_or_else(|| fail("unpacked environment".into()))
            })
            .transpose()?;
        let yard = if let Some(path) = &route {
            path.outbound[0]
        } else if canyon {
            [x + 152., 0., BED]
        } else {
            [x + 96., 0., BED]
        };
        let deck = if let Some(path) = &route {
            *path.outbound.last().unwrap()
        } else if canyon {
            self.line(96., false)
        } else {
            [x + 116., y, DECK]
        };
        let to_deck = if let Some(path) = &route {
            path.outbound.clone()
        } else if canyon {
            (96..=152)
                .rev()
                .step_by(4)
                .map(|u| self.line(u as f32, false))
                .collect()
        } else {
            vec![
                yard,
                [x + 76., y * 0.4, BED],
                [x + 62., y, BED],
                [x + 68., y, BED],
                [x + 104., y, DECK],
                deck,
            ]
        };
        let arrivals = if canyon {
            Vec::new()
        } else {
            [(-8., -8.), (-4., -8.), (4., -8.), (8., -8.)]
                .map(|(a, b)| [yard[0] + a, yard[1] + b * self.side(), BED])
                .into()
        };
        let end = if terminal { self.len - 44. } else { self.len };
        let waypoints = (0..=end as i32)
            .step_by(4)
            .map(|u| self.line(u as f32, false))
            .collect::<Vec<_>>();
        let alternative = (0..=if canyon { 152 } else { 96 })
            .step_by(4)
            .map(|u| self.line(u as f32, true))
            .collect::<Vec<_>>();
        // Retail ground gives the yard's margins their cover: no rock batch.
        if margins && self.retail_style().is_none() {
            let mut keep = margin::Keep { lines: vec![&waypoints, &alternative, &to_deck], stops: arrivals.clone() };
            if let Some(path) = &route {
                keep.lines.extend([&path.outbound[..], &path.back, &path.intel, &path.drive]);
            }
            let side = self.side();
            keep.stops.extend([yard, deck, [x, 0., BED], [x + 140., side * 16., BED], [x + self.len, 0., BED]]);
            if let Some(batch) = margin::dress(self, &mut patches, &instances, &keep).map_err(fail)? {
                instances.push(batch);
                dressed = true;
            }
        }
        settle::part(&mut instances, &|x, y| ground::rubble::z_at(&patches, x, y));
        ground::rubble::paint(&mut patches, &instances);
        let mut result = Place {
            route,
            patches,
            side_room: (!canyon).then(|| SideRoom {
                shutter: format!("live.{}.shutter:0", self.index),
                approach: [x + 140., self.side() * 12., BED],
                door: [x + 140., self.side() * 16., BED],
                cache: [x + 140., self.side() * 21., BED],
            }),
            webs: if terminal {
                Vec::new()
            } else {
                (0..WEB_OFFSETS.len())
                    .map(|i| format!("live.{}.web.{i}:0", self.index))
                    .collect()
            },
            instances,
            gate,
            reveal_x: if terminal {
                x + end - 4.
            } else {
                // Past the blind bend, twelve units before the front leaves.
                x + self.len - 24.
            },
            entry: if canyon { [0.; 3] } else { [x + 8., 0., BED] },
            yard,
            deck,
            exit: [x + end, 0., BED],
            arrivals,
            waypoints,
            alternative,
            // Only destinations have the shaped fork and crossing.
            shape: if canyon { None } else { self.design.shape },
            kind: self.design.kind,
            to_deck,
            report: Value::Null,
        };
        let mut checks = check::verify(&result, &result.alternative).map_err(|why| (why, dressed))?;
        if !canyon {
            checks["native_corridor"] = native::verify(&result)
                .map_err(|why| (format!("front ramp navigation: {why}"), dressed))?;
        }
        result.report = json!({
            "index":self.index, "design":(!canyon).then_some(self.design), "terminal":terminal,
            "entry":result.entry,"yard":yard,"deck":deck,"exit":result.exit,
            "to_deck":result.to_deck,"arrivals":result.arrivals,"reveal_x":result.reveal_x,
            "waypoints":result.waypoints,"alternative":result.alternative,"checks":checks,
            "patches":result.patches.len(),"instances":result.instances.len(),"gate":result.gate,
            "webs":result.webs,"side_room":result.side_room,
        });
        if let Some(opening) = self.opening() {
            result.report["opening"] = json!(opening);
            result.report["design"] = json!(self.design);
        }
        if let Some(predictions) = self.experimental_roof_finishes() {
            result.report["experimental_roof_finishes"] = json!(predictions);
        }
        Ok(result)
    }
}

pub use check::{seam, survey, sweep};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod live_nav_tests;
