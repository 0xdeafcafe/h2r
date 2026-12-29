//! The water a level has of its own (docs/apps/studio/water-and-sky.md, "In
//! the editor"): one `water_edit::Waters`, laid on the level's ground. All
//! below the ground's water level is under water, and lakes, rivers and pools
//! stand where they are put. The rectangles of the Water tool (`app::water`)
//! are another document, beside this one.

use std::path::Path;
use std::sync::Arc;

use ground_edit::sheet::LATTICE;
use ground_edit::{Ground, Stretch};
use hostfs as fs;
use level_packs::water_authored::{Doc, Shore, ShoreKind};
use level_packs::water_sheets::{MAX_TRIANGLES, Sheet, SheetLook, SheetUnder};
use level_picture::dress::{Pool, UNKNOWN};
use water_edit::{LEVEL, Op, Pools, Shape, Waters};

use super::level_docs;
use super::level_sky;
use crate::app::App;
use crate::app::environment_undo::{self, Step};

/// The document, in `sources/<map>/` of its package.
pub const FILE: &str = "water.json";
/// Triangles all of a level's water has together, and while it is dragged.
const TRIANGLES: usize = 16_384;
const TRIANGLES_DRAGGED: usize = 4_096;
/// The fewest a body gets, however many there are.
const FEWEST: usize = 128;

/// The package file the game reads the water of `map` in.
pub(super) fn item_file(map: &str) -> String {
    format!("water/{map}-document.water.yaml")
}

pub(super) fn read(sources: &Path) -> Result<Option<Waters>, String> {
    let at = sources.join(FILE);
    let bytes = match fs::read(&at) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", at.display())),
    };
    let waters: Waters = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", at.display()))?;
    waters.check().map_err(|e| format!("{}: {e}", at.display()))?;
    Ok(Some(waters))
}

/// All of a level's water as the game and Studio's picture draw it, in its own
/// colours; and where its bodies stand on the ground, when it was drawn fine.
#[derive(Debug, Default)]
pub(super) struct Drawn {
    sheets: Vec<Sheet>,
    stands: Vec<Stretch>,
    /// Of each sheet, how far out foam lies and how much, and how far the shore
    /// is from every corner: [`UNKNOWN`] where there is no height sheet.
    shores: Vec<([f32; 2], Vec<f32>)>,
}

/// Lays `waters` on `ground` and makes its surfaces. With no height sheet
/// under the level, only rectangles and outlines are laid ([`lay`]).
pub(super) fn draw(waters: &Waters, ground: Option<Arc<Ground>>, fine: bool) -> Result<Drawn, String> {
    let on_sheet = ground.is_some();
    let laid = lay(waters, ground)?;
    let stands = if fine && on_sheet { laid.pools.stands(&laid.ground) } else { Vec::new() };
    let whole = if fine { TRIANGLES } else { TRIANGLES_DRAGGED };
    let each = (whole / laid.pools.all.len().max(1)).clamp(FEWEST, MAX_TRIANGLES / 2);
    let (mut out, mut shores) = (Vec::new(), Vec::new());
    for body in &laid.pools.all {
        let Some(look) = waters.look(&body.look).map(|look| body.of.wears(look)) else { continue };
        let mesh = body.mesh(&laid.ground, &look, each).map_err(|e| e.to_string())?;
        if mesh.triangles.is_empty() {
            continue;
        }
        let foam = if look.shore == ShoreKind::None { [0.0; 2] } else { [look.foam.width, look.foam.amount] };
        shores.push((foam, mesh.vertices.iter().map(|v| if on_sheet { v.shore } else { UNKNOWN }).collect()));
        let round = |v: f32| (v * 1_000.0).round() / 1_000.0;
        let corners = mesh
            .vertices
            .iter()
            .map(|v| [v.at[0], v.at[1], v.at[2], v.depth, v.waves, v.foam, v.uv[0], v.uv[1]].map(round));
        out.push(Sheet {
            id: body.id.clone(),
            look: SheetLook {
                material: look.material.clone(),
                style: (!body.of.is_usual()).then(|| body.of.id().to_owned()),
                colour: look.colour,
                clarity: look.clarity,
                waves: [look.waves.height, look.waves.length, look.waves.speed],
                ripples: look.ripples,
                crests: look.foam.crests,
                shine: look.shine,
            },
            drift: drift(waters, &body.id),
            // Its look's `clarity` is what it is clear to.
            shore: Some(Shore { kind: look.shore, foam: look.foam.amount, reach: look.foam.width, clear: None }),
            floats: body.floats,
            under: Some(SheetUnder { fog: body.under.fog, colour: body.under.colour }),
            corners: corners.collect(),
            triangles: mesh.triangles,
        });
    }
    Ok(Drawn { sheets: out, stands, shores })
}

/// How the pattern of body `id` goes along its texture: a river's v runs
/// against it, other water's u and v are x and y.
fn drift(waters: &Waters, id: &str) -> [f32; 2] {
    match waters.body(id) {
        None => waters.level.flow,
        Some(body) => match body.shape {
            Shape::River { speed, .. } => [0.0, -speed],
            _ => body.flow,
        },
    }
}

impl Drawn {
    /// Where the bodies stand on the ground, for its shores.
    pub fn stands(&self) -> &[Stretch] {
        &self.stands
    }

    /// For Studio's picture, in the light level ground gets.
    pub fn pools(&self, light: Option<[f32; 3]>) -> Vec<Pool> {
        self.sheets
            .iter()
            .zip(&self.shores)
            .map(|(s, (shore, away))| Pool {
                colour: s.look.colour,
                light: light.into_iter().collect(),
                clarity: s.look.clarity,
                ripples: s.look.ripples,
                shine: s.look.shine,
                waves: [s.look.waves[0], s.look.waves[1]],
                shore: *shore,
                corners: s.corners.iter().zip(away).map(|(&[x, y, z, depth, ..], &away)| [x, y, z, depth, away]).collect(),
                triangles: s.triangles.clone(),
            })
            .collect()
    }

    /// For the game, with the sky it mirrors when the level has one of its
    /// own.
    pub fn doc(&self, sky: Option<&level_sky::Drawn>) -> Doc {
        let light = sky.map(|s| s.on_level);
        let sheet = |s: &Sheet| {
            let look = SheetLook { colour: lit(s.look.colour, light), ..s.look.clone() };
            Sheet { look, ..s.clone() }
        };
        Doc { sheets: self.sheets.iter().map(sheet).collect(), sky: sky.map(|s| s.mirror.clone()), ..Doc::default() }
    }
}

/// Deep water's colour under a light; as it is with no sky to take it from.
fn lit(colour: [f32; 3], light: Option<[f32; 3]>) -> [f32; 3] {
    let light = light.unwrap_or([1.0; 3]);
    std::array::from_fn(|i| (colour[i] * light[i]).clamp(0.0, 1.0))
}

/// Water on the ground it was laid on.
pub struct OnGround {
    pub ground: Arc<Ground>,
    pub pools: Pools,
    /// The bodies left out: lakes and rivers of a level with no height sheet.
    pub left_out: Vec<String>,
}

/// Lays `waters`. A level with no height sheet has no ground a lake could
/// fill or a river run down: what is left is laid over none, as deep as it
/// says it is.
pub(super) fn lay(waters: &Waters, ground: Option<Arc<Ground>>) -> Result<OnGround, String> {
    let said = |e: water_edit::Error| e.to_string();
    if let Some(ground) = ground {
        let pools = waters.lay(&ground).map_err(said)?;
        return Ok(OnGround { ground, pools, left_out: Vec::new() });
    }
    // The last block of the lattice, where no level is.
    let nowhere = Ground::flat([LATTICE; 2], [1, 1], 0.0).map_err(|e| e.to_string())?;
    let needs = |shape: &Shape| matches!(shape, Shape::Lake { .. } | Shape::River { .. });
    let (left, kept): (Vec<_>, Vec<_>) = waters.bodies.iter().cloned().partition(|b| needs(&b.shape));
    let pools = Waters { bodies: kept, ..waters.clone() }.lay(&nowhere).map_err(said)?;
    Ok(OnGround { ground: Arc::new(nowhere), pools, left_out: left.into_iter().map(|b| b.id).collect() })
}

/// The water before a step.
#[derive(Clone, Debug, PartialEq)]
pub struct Before {
    waters: Option<Box<Waters>>,
    /// Which control the step is of: two in a row are one step. None for a
    /// step that stands alone.
    control: Option<String>,
    gesture: Option<u64>,
}

impl Before {
    fn now(app: &App, control: Option<String>, gesture: Option<u64>) -> Before {
        Before { waters: app.pairing.environment.own.water.doc.clone().map(Box::new), control, gesture }
    }

    pub(crate) fn joins(&self, other: &Before) -> bool {
        match (self.gesture, other.gesture) {
            (Some(a), Some(b)) => a == b,
            (None, None) => self.control.is_some() && self.control == other.control,
            _ => false,
        }
    }

    pub(crate) fn is_drag(&self) -> bool {
        self.gesture.is_some()
    }

    /// Puts it back, and answers the step the other way.
    pub(crate) fn put_back(self, app: &mut App) -> Before {
        let inverse = Before::now(app, None, None);
        put(app, self.waters.map(|w| *w));
        inverse
    }
}

fn put(app: &mut App, waters: Option<Waters>) {
    let own = &mut app.pairing.environment.own;
    own.water.put(waters);
    own.water_moved();
}

/// Does all of `ops` or none, and answers the water before: the caller has
/// it in a step of its own. `None` when nothing changed.
pub(in crate::app) fn unlisted(app: &mut App, ops: &[Op]) -> Result<Option<Before>, String> {
    if ops.is_empty() {
        return Ok(None);
    }
    level_docs::follow(app)?;
    let was = app.pairing.environment.own.water.open()?.cloned().unwrap_or_default();
    let mut next = was.clone();
    for op in ops {
        next.apply(op).map_err(|e| e.to_string())?;
    }
    if next == was {
        return Ok(None);
    }
    let before = Before::now(app, None, None);
    put(app, Some(next));
    Ok(Some(before))
}

/// The control an op is of. An op that adds or takes away is a step of its
/// own.
fn control(waters: &Waters, op: &Op) -> Option<String> {
    match op {
        Op::Level { .. } => Some(LEVEL.to_owned()),
        Op::Put { body, .. } => waters.body(&body.id).map(|b| b.id.clone()),
        Op::PutLook { look, .. } => {
            waters.looks.iter().find(|l| l.name == look.name).map(|l| format!("look {}", l.name))
        }
        Op::Remove { .. } | Op::RemoveLook { .. } => None,
    }
}

/// What the panes and the socket call.
impl App {
    /// The water the open level has of its own; `None` while nothing of it was
    /// changed. The height of the water level is the ground's
    /// (`ground_edit::Ground::water`), changed where the ground is.
    pub fn level_water(&self) -> Option<&Waters> {
        self.pairing.environment.own.water.doc.as_ref()
    }

    /// Does `op`. A drag of one body is one step of Undo.
    pub fn level_water_edit(&mut self, op: &Op) -> Result<(), String> {
        self.level_water_edit_all(std::slice::from_ref(op))
    }

    /// Does all of `ops` or none, as one step of Undo.
    pub fn level_water_edit_all(&mut self, ops: &[Op]) -> Result<(), String> {
        self.edit_level_water(ops, None)
    }

    /// Does `op` as a step of Undo that joins no other: a tool's press, not a
    /// field that is typed in.
    pub(in crate::app) fn level_water_once(&mut self, op: Op) -> Result<(), String> {
        level_docs::follow(self)?;
        if let Some(before) = unlisted(self, &[op])? {
            environment_undo::note(self, Step::LevelWater(before));
        }
        Ok(())
    }

    pub(in crate::app) fn level_water_drag(&mut self, op: &Op, gesture: u64) -> Result<(), String> {
        self.edit_level_water(std::slice::from_ref(op), Some(gesture))
    }

    fn edit_level_water(&mut self, ops: &[Op], gesture: Option<u64>) -> Result<(), String> {
        level_docs::follow(self)?;
        let was = self.pairing.environment.own.water.open()?.cloned().unwrap_or_default();
        let mut next = was.clone();
        for op in ops {
            next.apply(op).map_err(|e| e.to_string())?;
        }
        if next == was {
            return Ok(());
        }
        let control = if let [op] = ops { control(&was, op) } else { None };
        let step = Step::LevelWater(Before::now(self, control, gesture));
        environment_undo::note(self, step);
        put(self, Some(next));
        Ok(())
    }

    /// The level's water laid on its ground now: where each body stands, how
    /// large and deep it is, and what its author should know.
    pub fn level_water_laid(&mut self) -> Result<OnGround, String> {
        level_docs::follow(self)?;
        let waters = self.level_water().cloned().unwrap_or_default();
        lay(&waters, level_docs::ground(self))
    }

    /// Why the water's file cannot be read.
    pub fn level_water_problem(&self) -> Option<&str> {
        self.pairing.environment.own.water.unread.as_deref()
    }
}

#[cfg(test)]
#[path = "level_water_tests.rs"]
mod tests;
