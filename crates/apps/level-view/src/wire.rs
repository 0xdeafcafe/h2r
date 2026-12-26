//! The `level.*` methods (docs/apps/studio/level-view.md, "Interfaces").
//! The picture, camera, size and capture calls are the game's own
//! (`agent_proto::picture`, `agent_proto_render`, `agent_proto::host_window`).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sky_clouds::SkyClouds;

pub mod method {
    /// Reads a map in the background and draws it; a newer open replaces
    /// one still reading.
    pub const OPEN: &str = "level.open";
    pub const STATUS: &str = "level.status";
    pub const LOOK: &str = "level.look";
    /// The placements to draw, all of them.
    pub const PLACE: &str = "level.place";

    /// Every method the process answers.
    pub const ALL: &[&str] = &[
        OPEN,
        STATUS,
        LOOK,
        PLACE,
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
}

/// A level's image in the tag store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreAt {
    pub root: PathBuf,
    pub map: String,
    /// The image's recorded SHA-256: another image under the name is refused.
    pub hash: String,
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
    /// What is being read, while it opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// Why the level failed to open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Frames of this open drawn.
    pub frames: u64,
    /// Nothing is compiling and the last change has been drawn.
    pub settled: bool,
    /// The picture's size in pixels.
    pub size: [u32; 2],
    /// What this process does not draw of the level, each with its cause.
    #[serde(default)]
    pub gaps: Vec<String>,
}

/// Where the sun stands (`level_frame::Sun`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SunAt {
    /// The sky tag's own.
    #[default]
    Own,
    /// The map's clock, noon 12.
    Hour(f32),
    /// `[yaw, pitch]` in degrees.
    Angles([f32; 2]),
}

/// How the level looks. Each call gives all of it: a field left out is its
/// default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LookParams {
    pub sun: SunAt,
    pub sun_scale: f32,
    /// Toward an edited sky tag's sun; the open map's without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag_sun: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clouds: Option<SkyClouds>,
    /// The Lighting row: Dynamic, or Retail.
    pub dynamic: bool,
    /// The Lighting look, an id of `scenario_edit::native_view::Lighting`.
    pub view: String,
    /// The layers drawn.
    pub world: bool,
    pub transparent: bool,
    pub objects: bool,
    pub fog: bool,
}

impl Default for LookParams {
    fn default() -> Self {
        Self {
            sun: SunAt::Own,
            sun_scale: 1.0,
            tag_sun: None,
            clouds: None,
            dynamic: true,
            view: "game".into(),
            world: true,
            transparent: true,
            objects: true,
            fog: true,
        }
    }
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

/// `level.place`'s params.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceParams {
    /// The open these placements are of; refused for another.
    pub serial: u64,
    pub placements: Vec<Placement>,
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
    fn a_look_left_out_is_the_games_picture_with_every_layer() {
        let look: LookParams = serde_json::from_str("{}").unwrap();
        assert_eq!(look, LookParams::default());
        assert!(look.world && look.objects && look.dynamic);
        let look: LookParams =
            serde_json::from_str(r#"{"sun":{"hour":6.5},"objects":false}"#).unwrap();
        assert_eq!(look.sun, SunAt::Hour(6.5));
        assert!(!look.objects && look.world);
        assert!(
            serde_json::from_str::<LookParams>(r#"{"suns":1}"#).is_err(),
            "a misspelt field is refused"
        );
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
