//! The `level.*` methods (docs/apps/studio/level-view.md, "Interfaces").
//! The picture, camera, size and capture calls are the game's own
//! (`agent_proto::picture`, `agent_proto_render`, `agent_proto::host_window`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub use level_picture::LevelLook;
pub use level_picture::dress::Pool;
use serde::{Deserialize, Serialize};
pub use level_mist::Shown;
pub use level_packs::water_authored::Shore;
pub use sky_edit::Veils;

pub mod method {
    /// Reads a map in the background and draws it; a newer open replaces
    /// one still reading.
    pub const OPEN: &str = "level.open";
    pub const STATUS: &str = "level.status";
    /// One offscreen view of a single structure, returned as lowercase RGBA hex.
    pub const BSP_PICTURE: &str = "level.bsp_picture";
    /// How the level looks: a whole [`level_picture::LevelLook`] each call.
    pub const LOOK: &str = "level.look";
    /// The placements to draw, all of them.
    pub const PLACE: &str = "level.place";
    /// The creatures that go about the level, all of them: drawn beside the
    /// placements, which stay as they are.
    pub const LIFE: &str = "level.life";
    /// What a run of the simulation has in the level at a moment, all of it,
    /// posed as the run has it: drawn in place of the placements it moves.
    pub const BODIES: &str = "level.bodies";
    /// The lenses of a headset to draw through, side by side in the picture,
    /// in place of the one camera; none any more without them.
    pub const EYES: &str = "level.eyes";
    /// A bitmap's pixels as they are being painted, or none any more.
    pub const IMAGE: &str = "level.image";
    /// What the map wears over its own picture: a sky and water, all of it
    /// each call ([`level_picture::dress`]).
    pub const DRESS: &str = "level.dress";
    /// The air and the mist over the picture, all of it each call
    /// ([`level_picture::air`]).
    pub const AIR: &str = "level.air";
    /// The styles and the shores of the level's own water, all of them each call.
    pub const WATER: &str = "level.water";
    /// Blocks of the height sheet under the level, and which it has.
    pub const GROUND: &str = "level.ground";
    /// Plants laid on the level that its own structures do not have.
    pub const PLANTS: &str = "level.plants";
    /// Structures that stand on the level and are not in its map yet.
    pub const STAND: &str = "level.stand";
    /// Lets go now of what is kept only so that a level opens again quickly:
    /// nothing of the picture.
    pub const SPARE: &str = "level.spare";

    /// Every method the process answers.
    pub const ALL: &[&str] = &[
        OPEN,
        STATUS,
        BSP_PICTURE,
        LOOK,
        PLACE,
        LIFE,
        BODIES,
        EYES,
        IMAGE,
        DRESS,
        AIR,
        WATER,
        GROUND,
        PLANTS,
        STAND,
        SPARE,
        agent_proto::method::STATUS,
        agent_proto::method::METHODS,
        agent_proto::picture::OPEN,
        agent_proto::picture::CLOSE,
        agent_proto_render::method::RENDER_VIEW,
        agent_proto_render::method::RENDER_VIEW_LIVE,
        agent_proto_render::method::RENDER_CAPTURE,
        agent_proto::host_window::method::RESIZE,
    ];
}

/// A 192 × 108 view from inside one BSP, or its 360 × 360 plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BspPicture {
    /// The open map's name, as in `level.open`.
    pub name: String,
    pub bsp: usize,
    pub eye: [f32; 3],
    pub forward: [f32; 3],
    /// Centre X, centre Y, world span and roof cut Z, in place of the camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overhead: Option<[f32; 4]>,
}

impl BspPicture {
    pub fn check(&self) -> Result<(), &'static str> {
        if self.name.is_empty() {
            return Err("name is empty");
        }
        if !self.eye.iter().chain(&self.forward).all(|v| v.is_finite()) {
            return Err("the BSP camera must be finite");
        }
        if let Some(plan) = self.overhead {
            if !plan.iter().all(|v| v.is_finite()) || plan[2] <= 0.0 {
                return Err("the BSP plan must be finite with a positive span");
            }
        } else if self.forward == [0.0; 3] {
            return Err("the BSP camera has no direction");
        }
        Ok(())
    }
}

/// Where a level's bytes are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenParams {
    /// The map's name, with no `.map`.
    pub name: String,
    /// The map file, or the disc image that holds it at `region`.
    pub map: PathBuf,
    /// `(offset, length)` inside `map`; the whole file without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<(u64, u64)>,
    /// The tag store's image of the level, in place of `map`'s bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<StoreAt>,
    /// Where the shared maps are when they are not beside `map`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<PathBuf>,
    /// Halo 2 discs to read `default.xbe` from, the first that has one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub discs: Vec<PathBuf>,
    /// Where the level's light bakes are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bakes: Option<Bakes>,
    /// The game's data folder, where an import writes a level's light,
    /// pictures and water. Without it, the one the bakes name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<PathBuf>,
    /// The level is a custom one, lit by our bakes
    /// (`scenario_edit::Session::is_custom`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub custom: bool,
    /// Object tags to read besides those the level places, so that
    /// `level.place` can place them: `group:path`, such as
    /// `scen:objects\a\b`. One the map does not have is a gap.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<String>,
    /// The open level again, from a file with its edits: the picture,
    /// camera, placements and images stay until it is read, and stay for
    /// good when it does not read. Refused for a level of another name.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
}

impl OpenParams {
    /// The game's data folder.
    pub fn data(&self) -> Option<&Path> {
        self.data.as_deref().or_else(|| Some(self.bakes.as_ref()?.data.as_path()))
    }
}

/// A level's image in the tag store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreAt {
    pub root: PathBuf,
    pub map: String,
    /// The image's recorded SHA-256: another image under the name is refused.
    pub hash: String,
    /// The files of a level built from the store (an imported Halo 1 or
    /// Halo 3 level, or one with packages laid over it), which are not among
    /// the store's own maps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageAt>,
}

/// `tags::repo::skeleton::ImageFiles` on the wire.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageAt {
    pub skeleton: PathBuf,
    pub extents: PathBuf,
}

/// `scenario_edit::session::BakeRoots` on the wire.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bakes {
    pub checkout: PathBuf,
    pub data: PathBuf,
}

/// `level.open`'s answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    /// This open, counted from 1. `level.status` names the open it is of.
    pub serial: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// No level was opened.
    #[default]
    Empty,
    Opening,
    Ready,
    Failed,
}

/// `level.status`'s answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub serial: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub state: State,
    /// The open the picture is of: an earlier one than `serial` while the
    /// level is read again (`keep`), and after that failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<u64>,
    /// More of the level is on its way: the picture so far is a sketch of
    /// it, or the level before an edit.
    #[serde(default)]
    pub reading: bool,
    /// What is being read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// Why the level failed to open, or, when it is `ready`, why it was not
    /// read again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Frames of this level drawn.
    pub frames: u64,
    /// Sequence of the frame this status describes, as in the picture
    /// stream. Unlike `frames` it continues across level opens.
    #[serde(default)]
    pub present: u64,
    /// From `level.open` to the first picture of the level, a sketch, and to
    /// the whole of it on show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole_ms: Option<u64>,
    /// Levels kept decoded, to be opened again quickly.
    #[serde(default)]
    pub kept: usize,
    /// The whole level is on show, nothing is compiling and the last change
    /// has been drawn.
    pub settled: bool,
    /// The picture's size in pixels.
    pub size: [u32; 2],
    /// What this process does not draw of the level, each with its cause.
    #[serde(default)]
    pub gaps: Vec<String>,
    /// The bitmaps of `level.image` that no texture of the level took: only
    /// a copy of the level with their pixels shows them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undrawn: Vec<u32>,
    /// The sets of `level.plants` that are drawn. What was laid of another
    /// is not seen, and is among `gaps`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plants: Vec<String>,
    /// The placed object tags whose models were not read with the level.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<u32>,
    /// How many of `level.bodies` are drawn.
    #[serde(default)]
    pub bodies: usize,
    /// The ids of those that are not: their models are being read, or there
    /// is none that fits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<u32>,
}

/// One placed object (`scenario_edit::geometry::Marker`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    /// The block's name (`map::scenario_layout::BlockKind::name`).
    pub block: String,
    pub index: usize,
    pub position: [f32; 3],
    /// Forward, left, up.
    pub axes: [[f32; 3]; 3],
    pub scale: f32,
    /// The object tag it places.
    pub object: u32,
}

/// `level.place`'s and `level.life`'s params.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceParams {
    /// The open these placements are of; refused for another.
    pub serial: u64,
    pub placements: Vec<Placement>,
}

/// One thing of a run, as `film::state::Object` has it. A matrix is its
/// scale, forward, left, up and position, in the level's space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    /// Its own through the run: it goes from where the last call had it.
    pub id: u32,
    /// Its object tag, or the render model that is drawn by itself.
    pub object: u32,
    pub at: [f32; 13],
    /// Its nodes, in its model's order; none draws it at rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<[f32; 13]>,
    /// Its change colours, 0 to 1; its own tag's without them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colours: Option<[[f32; 3]; 4]>,
}

/// The longest a move of `level.bodies` takes, milliseconds.
pub const BODIES_OVER: u32 = 1000;

/// `level.bodies`'s params. With no `bodies` and nothing it `hides` the
/// level is its placements again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodiesParams {
    /// The open they are in; refused for another.
    pub serial: u64,
    /// How long they take to get here from where the last call had them, at
    /// most [`BODIES_OVER`]. At once without it.
    #[serde(default)]
    pub over_ms: u32,
    /// The blocks whose placements are not drawn while the run is: it has
    /// them where they are by then.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hides: Vec<String>,
    pub bodies: Vec<Body>,
}

/// One lens of a headset, where it is in the level.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Eye {
    pub at: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    /// How far it sees to the left, right, up and down of `forward`: the
    /// tangents, the left and the down one negative.
    pub lens: [f32; 4],
}

impl Eye {
    /// Why it cannot be looked through.
    pub fn problem(&self) -> Option<&'static str> {
        let all = self.at.iter().chain(&self.forward).chain(&self.up).chain(&self.lens);
        if !all.clone().all(|v| v.is_finite()) {
            return Some("a number that is not finite");
        }
        let [left, right, up, down] = self.lens;
        if right - left < 0.01 || up - down < 0.01 {
            return Some("a lens with no width or no height");
        }
        let ([a, b, c], [x, y, z]) = (self.forward, self.up);
        let across = [b * z - c * y, c * x - a * z, a * y - b * x];
        (across.iter().map(|v| v * v).sum::<f32>() < 1e-6).then_some("an up along its forward")
    }
}

/// `level.eyes`'s params.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EyesParams {
    /// The left one first, or one by itself; without any the picture is the
    /// camera's again.
    #[serde(default)]
    pub eyes: Vec<Eye>,
}

/// `level.image`'s params.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageParams {
    /// The open the bitmap is of; refused for another.
    pub serial: u64,
    /// The `bitm` tag. The pixels are its image 0's.
    pub tag: u32,
    /// Without it the tag's pixels are let go: the next read of the level
    /// draws its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixels: Option<Pixels>,
}

/// Pixels in a file, read before the call is answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    /// `width * height` pixels, four bytes each: red, green, blue, alpha.
    pub file: PathBuf,
}

/// `level.dress`' params. With nothing in them the level is drawn as the map
/// has it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DressParams {
    /// The open they are of; refused for another.
    pub serial: u64,
    /// The sky as one picture, twice as wide as high ([`level_picture::dress::Dome`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sky: Option<Pixels>,
    /// A file with a JSON list of [`Pool`]s, read before the call is
    /// answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<PathBuf>,
    /// A file with the JSON of its weather ([`level_picture::dress::Falls`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weather: Option<PathBuf>,
}

/// `level.air`'s params.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AirParams {
    /// The open it is of; refused for another.
    pub serial: u64,
    /// The level's own fog is drawn without it. An empty one is clear air.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub air: Option<Veils>,
    /// Its mists as volumes, at an hour, which Retail's lighting draws none
    /// of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mist: Option<Shown>,
}

/// `level.water`'s params.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaterParams {
    /// The open they are of; refused for another.
    pub serial: u64,
    /// The style of each water somebody chose one for, `original` too, by its
    /// ID (`bsp:<structure checksum>:<index>`,
    /// `level_packs::water_authored::Doc::styles`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub styles: BTreeMap<String, String>,
    /// How each water somebody chose a shore for meets its bank, by the same
    /// IDs. The rest are measured from the ground.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shores: BTreeMap<String, Shore>,
}

/// The bytes of one plant in a [`PlantSet`]'s file: nine little-endian
/// `f32`s, where it stands, the surface's normal there, its turn in radians
/// and, from 0 to 1, its size and its tint in what its set gives them.
pub const PLANT_BYTES: usize = 36;

/// `level.plants`' params. A set that was sent before stays as it was until
/// it is sent again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantsParams {
    /// The open the plants are of; refused for another.
    pub serial: u64,
    pub sets: Vec<PlantSet>,
}

/// Every plant laid of one decorator set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantSet {
    /// The path of its `DECR` tag.
    pub tag: String,
    /// They are of the stroke in hand, beside those already laid of the set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    /// They are not to be laid: the client's document had them when it
    /// opened. A map built with that document has them of its own, and its
    /// own are not drawn there. Never with `held`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub built: bool,
    /// The plants, [`PLANT_BYTES`] each, read before the call is answered.
    /// Without it the set has none any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
}

/// The bytes of one corner in a [`StandPiece`]'s file: three little-endian
/// `f32`s, about the structure's own middle, in world units.
pub const STAND_BYTES: usize = 12;

/// `level.stand`'s params: every structure that stands, each call.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandParams {
    /// The open they stand on; refused for another.
    pub serial: u64,
    #[serde(default)]
    pub pieces: Vec<StandPiece>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandPiece {
    /// What its triangles are known by: held from the call that gives their
    /// `file` until one that lists no piece of the name.
    pub shape: String,
    /// The triangles, three corners of [`STAND_BYTES`] each, read before the
    /// call is answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    pub at: [f32; 3],
    /// Radians from +x towards +y.
    pub yaw: f32,
}

/// Blocks in one `level.ground`: a request line holds
/// `agent_proto::MAX_REQUEST_LINE` bytes.
pub const GROUND_AT_ONCE: usize = 16;

/// `level.ground`'s params. A block sent before stays until it is sent
/// again or `cells` lacks it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundParams {
    /// The open the ground is of; refused for another.
    pub serial: u64,
    /// What `blocks` are painted with: 1 to 4 names, as a live patch has
    /// them (`world.patch.set`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<String>,
    /// The blocks that changed, at most [`GROUND_AT_ONCE`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<GroundBlock>,
    /// Every block the ground has. With none the level has no ground.
    pub cells: Vec<[i32; 2]>,
    /// The rock beside the blocks, named by every call while there is any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rock: Option<GroundRock>,
}

/// The bytes of one corner in a [`GroundRock`]'s file: eight little-endian
/// `f32`s, its place, its normal, and how far along and across the rock it
/// lies, in world units.
pub const ROCK_BYTES: usize = 32;

/// The rock of the caves the map was not built with, which no block can hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundRock {
    /// What it is made of, as the materials of a block are named.
    pub material: String,
    /// Its triangles, three corners of [`ROCK_BYTES`] each, read before the
    /// call is answered.
    pub file: PathBuf,
}

/// One block: 64 by 64 cells of half a world unit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundBlock {
    /// World x from `32 * at[0]`, y from `32 * at[1]`.
    pub at: [i32; 2],
    /// Added to every height, in 1/512 of a world unit as they are.
    pub z0: i32,
    /// Base64 of 65 by 65 little-endian 16-bit heights, `c` along +x first.
    pub heights: String,
    /// Base64 of 64 little-endian 64-bit rows: row `r`, bit `c` is a cell
    /// with no ground.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holes: Option<String>,
    /// Base64 of four bytes a cell, how much of it each material is; all the
    /// first without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weights: Option<String>,
}

impl Placement {
    pub fn of(m: &scenario_edit::geometry::Marker) -> Option<Self> {
        Some(Self {
            block: m.block.name().into(),
            index: m.index,
            position: m.position,
            axes: m.axes,
            scale: m.scale,
            object: m.object?.0,
        })
    }

    pub fn marker(&self) -> Result<scenario_edit::geometry::Marker, String> {
        let block = scenario_edit::BlockKind::from_name(&self.block)
            .ok_or_else(|| format!("no placement block is named {}", self.block))?;
        let numbers = self
            .position
            .iter()
            .chain(self.axes.iter().flatten())
            .chain([&self.scale]);
        if !numbers.into_iter().all(|v| v.is_finite()) {
            return Err(format!(
                "{} {}: its place is not finite",
                self.block, self.index
            ));
        }
        Ok(scenario_edit::geometry::Marker {
            block,
            index: self.index,
            position: self.position,
            axes: self.axes,
            scale: self.scale,
            object: Some(map::TagId(self.object)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bsp_picture_checks_camera_and_plan() {
        assert!(method::ALL.contains(&"level.bsp_picture"));
        let mut picture: BspPicture = serde_json::from_str(
            r#"{"name":"first","bsp":0,"eye":[1,2,3],"forward":[1,0,0]}"#,
        ).unwrap();
        assert_eq!(picture.overhead, None);
        picture.check().unwrap();
        picture.forward = [0.0; 3];
        assert!(picture.check().is_err());
        picture.overhead = Some([1.0, 2.0, 25.0, -3.0]);
        picture.check().unwrap();
        let sent = serde_json::to_value(&picture).unwrap();
        assert_eq!(serde_json::from_value::<BspPicture>(sent).unwrap(), picture);
        for bad in [[0.0; 4], [1.0, 2.0, -1.0, 3.0], [1.0, 2.0, 3.0, f32::NAN]] {
            picture.overhead = Some(bad);
            assert!(picture.check().is_err());
        }
        picture.overhead = None;
        picture.forward = [f32::INFINITY, 0.0, 0.0];
        assert!(picture.check().is_err());
    }

    #[test]
    fn a_body_crosses_the_wire_with_no_more_than_it_has() {
        let body = Body { id: 1, object: 2, at: [1.0; 13], nodes: Vec::new(), colours: None };
        let sent = serde_json::to_value(&body).unwrap();
        assert_eq!(sent.as_object().unwrap().len(), 3, "{sent}");
        assert_eq!(serde_json::from_value::<Body>(sent).unwrap(), body);
        let none: BodiesParams = serde_json::from_str(r#"{"serial": 4, "bodies": []}"#).unwrap();
        assert_eq!((none.over_ms, none.hides.len()), (0, 0));
    }

    #[test]
    fn a_placement_crosses_the_wire_whole() {
        let marker = scenario_edit::geometry::Marker {
            block: scenario_edit::BlockKind::Scenery,
            index: 3,
            position: [1.0, 2.0, 3.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            scale: 1.5,
            object: Some(map::TagId(0xe123_0007)),
        };
        let sent = serde_json::to_string(&Placement::of(&marker).unwrap()).unwrap();
        let read: Placement = serde_json::from_str(&sent).unwrap();
        assert_eq!(read.marker(), Ok(marker));
        assert_eq!(
            Placement::of(&scenario_edit::geometry::Marker {
                object: None,
                ..marker
            }),
            None,
            "a spawn point places no object"
        );
        assert!(
            Placement {
                block: "nothing".into(),
                ..read.clone()
            }
            .marker()
            .is_err()
        );
        assert!(
            Placement {
                scale: f32::NAN,
                ..read
            }
            .marker()
            .is_err()
        );
    }
}
