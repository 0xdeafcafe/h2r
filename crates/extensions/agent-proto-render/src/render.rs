//! `render.*`: frame passes, draws, target layouts, and the
//! render pipeline's counters (docs/extensions/agent/agent-api.md, phase 5).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `render.spawn_view`: select a player starting location, or release the camera.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpawnViewParams {
    pub index: Option<u32>,
    pub yaw_offset: Option<f32>,
    pub reset: bool,
}

/// `render.view`: place the private world camera at an explicit eye, or
/// release it. Angles are radians; `fov` is the horizontal lens in degrees.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ViewParams {
    pub eye: Option<[f32; 3]>,
    /// Heading about +z, from +x towards +y.
    pub yaw: Option<f32>,
    /// Up is positive, within [`ViewParams::PITCH_LIMIT`].
    pub pitch: Option<f32>,
    /// Omit to keep the drawn view's own lens.
    pub fov: Option<f32>,
    pub reset: bool,
}

/// A checked [`ViewParams`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewRequest {
    Reset,
    /// `yaw` is wrapped into `0..TAU`.
    Pose {
        eye: [f32; 3],
        yaw: f32,
        pitch: f32,
        fov: Option<f32>,
    },
}

impl ViewParams {
    /// The private camera's pitch limit (the spectator camera's).
    pub const PITCH_LIMIT: f32 = 1.55;
    /// The horizontal lens range, degrees. Under 5 (narrower than a 10x
    /// scope) is refused, so a lens sent in radians (70 degrees is 1.22) is
    /// named rather than drawn as a pinhole.
    pub const FOV_DEGREES: std::ops::RangeInclusive<f32> = 5.0..=150.0;

    /// `{reset: true}` alone, or an eye, yaw and pitch with an optional
    /// lens, all finite and in range.
    pub fn check(&self) -> Result<ViewRequest, String> {
        let posed =
            self.eye.is_some() || self.yaw.is_some() || self.pitch.is_some() || self.fov.is_some();
        if self.reset {
            return if posed {
                Err("reset takes no other params".into())
            } else {
                Ok(ViewRequest::Reset)
            };
        }
        let (Some(eye), Some(yaw), Some(pitch)) = (self.eye, self.yaw, self.pitch) else {
            return Err(
                "supply eye: [x, y, z], yaw and pitch (fov optional), or reset: true".into(),
            );
        };
        if !eye.iter().all(|v| v.is_finite()) {
            return Err("eye must be three finite numbers".into());
        }
        if !yaw.is_finite() {
            return Err("yaw must be finite".into());
        }
        if !pitch.is_finite() || pitch.abs() > Self::PITCH_LIMIT {
            return Err(format!(
                "pitch must be within -{0}..={0} radians",
                Self::PITCH_LIMIT
            ));
        }
        if let Some(fov) = self.fov
            && !(fov.is_finite() && Self::FOV_DEGREES.contains(&fov))
        {
            let radians = if fov.is_finite() && fov > 0.0 && fov < std::f32::consts::PI {
                format!(" ({fov} looks like radians: {:.0} degrees?)", fov.to_degrees())
            } else {
                String::new()
            };
            return Err(format!(
                "fov must be {}..={} horizontal degrees{radians}",
                Self::FOV_DEGREES.start(),
                Self::FOV_DEGREES.end()
            ));
        }
        Ok(ViewRequest::Pose {
            eye,
            yaw: yaw.rem_euclid(std::f32::consts::TAU),
            pitch,
            fov: self.fov,
        })
    }
}

/// `render.view.current`: read the pose of the view the game draws for a
/// local player.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CurrentViewParams {
    /// The local player's seat, `0..4`; omit for seat 0.
    pub seat: Option<u8>,
}

impl CurrentViewParams {
    /// The local seats a view record can belong to.
    pub const SEATS: u8 = 4;

    /// The seat asked for, within [`CurrentViewParams::SEATS`].
    pub fn check(&self) -> Result<u8, String> {
        let seat = self.seat.unwrap_or(0);
        if seat < Self::SEATS {
            Ok(seat)
        } else {
            Err(format!("seat must be 0..{}", Self::SEATS))
        }
    }
}

/// `render.flycam`: turn the local player's view into a free camera the
/// player's own input flies, or give the view back. `{}` reads the state.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FlycamParams {
    /// On starts the camera at the current view; off returns the view to
    /// the player. Omit to read the state (and set `speed`, if given).
    pub on: Option<bool>,
    /// The flight speed as a multiple of Theater's free camera, `0.05..=50`
    /// (default 1).
    pub speed: Option<f32>,
}

/// A checked [`FlycamParams`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlycamRequest {
    pub on: Option<bool>,
    pub speed: Option<f32>,
}

impl FlycamParams {
    /// The speed multiple range.
    pub const SPEED: std::ops::RangeInclusive<f32> = 0.05..=50.0;

    pub fn check(&self) -> Result<FlycamRequest, String> {
        if let Some(speed) = self.speed
            && !(speed.is_finite() && Self::SPEED.contains(&speed))
        {
            return Err(format!(
                "speed must be {}..={} times Theater's free camera",
                Self::SPEED.start(),
                Self::SPEED.end()
            ));
        }
        Ok(FlycamRequest { on: self.on, speed: self.speed })
    }
}

/// `render.flycam`'s reply: whether it is on, its speed, and while on the
/// pose in `render.view`'s conventions (as `render.view.current` gives it).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlycamReply {
    pub on: bool,
    pub speed: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fov: Option<f32>,
}

/// `render.view.current`'s reply: a pose in the conventions of
/// [`ViewParams`], so `render.view` takes its `eye`, `yaw`, `pitch` and
/// `fov` as they are.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CurrentView {
    pub eye: [f32; 3],
    /// Heading about +z, from +x towards +y, in `0..TAU`.
    pub yaw: f32,
    /// Up is positive, within [`ViewParams::PITCH_LIMIT`].
    pub pitch: f32,
    /// The horizontal lens, degrees.
    pub fov: f32,
    /// The pose is the private `render.view` or `render.spawn_view` camera.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
}

impl CurrentView {
    /// The pose of a camera at `eye` looking along `forward` (any length),
    /// with a horizontal lens of `fov` degrees. `None` for a non-finite
    /// input or a zero-length `forward`.
    pub fn looking(eye: [f32; 3], forward: [f32; 3], fov: f32) -> Option<Self> {
        let [x, y, z] = forward;
        let length = (x * x + y * y + z * z).sqrt();
        if !eye.into_iter().chain(forward).chain([fov, length]).all(f32::is_finite)
            || length < 1e-4
        {
            return None;
        }
        let tau = std::f32::consts::TAU;
        let mut yaw = y.atan2(x).rem_euclid(tau);
        if yaw >= tau {
            // A tiny negative angle rounds up to TAU: the same heading as 0.
            yaw = 0.0;
        }
        Some(Self {
            eye,
            yaw,
            pitch: (z / length)
                .clamp(-1.0, 1.0)
                .asin()
                .clamp(-ViewParams::PITCH_LIMIT, ViewParams::PITCH_LIMIT),
            fov,
            private: false,
        })
    }

    /// The `render.view` params that draw this pose.
    pub fn view_params(&self) -> ViewParams {
        ViewParams {
            eye: Some(self.eye),
            yaw: Some(self.yaw),
            pitch: Some(self.pitch),
            fov: Some(self.fov),
            reset: false,
        }
    }
}

/// `render.head`: turn the drawn camera by a view-only head-look offset
/// (docs/extensions/game/vr-head-look.md), or recenter it. The offset
/// composes with the player's own view: the game's camera record, the
/// player's aim and the netcode never see it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HeadParams {
    /// The local player whose view turns (`0..4`); omit for seat 0.
    pub player: Option<u8>,
    /// Yaw about the world's +z, from +x towards +y, radians; stored
    /// clamped to ±[`HeadCurrent::YAW_LIMIT`].
    pub yaw: Option<f32>,
    /// Pitch about the camera's right, up positive, radians.
    pub pitch: Option<f32>,
    /// Zero the offset (a headset recalibrated to looking straight);
    /// takes no other params.
    pub reset: bool,
}

/// `head.testcard`: stream a known colour, grey and resolution card
/// through the real eye encoder in place of the eyes, or stop
/// (docs/extensions/game/vr-head-look.md, "Colour and the test card").
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HeadTestcardParams {
    /// Card on (true), or the eyes back (false).
    pub on: bool,
}

/// `head.testcard`'s reply.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HeadTestcardReply {
    /// The card is on now.
    pub on: bool,
    /// It was on before this call.
    pub was: bool,
}

/// `render.head`'s request, checked ([`HeadParams::check`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HeadRequest {
    /// Set the offset for a player.
    Set { player: u8, yaw: f32, pitch: f32 },
    /// Zero the offset, keeping the player.
    Reset,
}

impl HeadParams {
    /// The local seats a head-look offset can belong to.
    pub const SEATS: u8 = 4;

    /// The request: a player with both angles, or a reset. Angles are
    /// finite; the seat is `0..4`.
    pub fn check(&self) -> Result<HeadRequest, String> {
        if self.reset {
            return if self.player.is_some() || self.yaw.is_some() || self.pitch.is_some() {
                Err("reset takes no other params".into())
            } else {
                Ok(HeadRequest::Reset)
            };
        }
        let player = self.player.unwrap_or(0);
        if player >= Self::SEATS {
            return Err(format!("player must be 0..{}", Self::SEATS));
        }
        let (Some(yaw), Some(pitch)) = (self.yaw, self.pitch) else {
            return Err("supply yaw and pitch (radians), or reset: true".into());
        };
        if !yaw.is_finite() {
            return Err("yaw must be finite".into());
        }
        if !pitch.is_finite() {
            return Err("pitch must be finite".into());
        }
        Ok(HeadRequest::Set { player, yaw, pitch })
    }
}

/// `render.head.current`'s reply: the offset a producer set, and the game
/// views the last scene turned by it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HeadCurrent {
    /// Whether a producer has spoken and not gone away. A recentered
    /// offset is enabled at (0, 0).
    pub enabled: bool,
    /// The local player whose view the offset turns.
    pub player: u8,
    /// The offset's yaw, radians, already clamped.
    pub yaw: f32,
    /// The offset's pitch, radians, already clamped.
    pub pitch: f32,
    /// The yaw clamp, radians.
    pub yaw_limit: f32,
    /// The pitch clamp, radians.
    pub pitch_limit: f32,
    /// What the window's edge has turned into the player's own facing so
    /// far, radians (`yaw`, `pitch`): the overtake.
    pub overtaken_yaw: f32,
    pub overtaken_pitch: f32,
    /// The game views the last scene turned by the offset, in the order
    /// they opened.
    pub applied: Vec<HeadAppliedView>,
}

/// One game view the last scene turned by the head-look offset.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeadAppliedView {
    /// The view's index among the guest's view records.
    pub view: u8,
    /// The local player whose view turned.
    pub player: u8,
    /// The yaw the view turned by, radians.
    pub yaw: f32,
    /// The pitch the view turned by, radians.
    pub pitch: f32,
}

/// `render.frame`: record the next whole frame
/// (`arm`), or read the last one recorded.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameParams {
    /// Omit for the displayed frame. A private graph runs on an explicit lighting capture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<crate::frame_graph::Source>,
    /// Record the next whole frame: from the next present to the one after.
    /// Replaces an arming not yet done, and forgets the last frame.
    #[serde(default)]
    pub arm: bool,
    /// List each draw.
    #[serde(default)]
    pub draws: bool,
    /// List at most this many draws (default 2000, at most 20000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_draws: Option<usize>,
    /// Passes (by index in the frame) whose colour target is read back as
    /// a PNG when the pass ends: at most [`FrameParams::MAX_SNAPS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snap: Vec<usize>,
    /// Registers of the view's constant block (`c[0]`..`c[17]`, the
    /// registers `native_render::program` gives a game view) to record on
    /// each listed draw: at most [`FrameParams::MAX_CONSTANTS`],
    /// and only with `draws`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constants: Vec<i32>,
}

impl FrameParams {
    pub const DEFAULT_DRAWS: usize = 2000;
    pub const MAX_DRAWS: usize = 20_000;
    pub const MAX_SNAPS: usize = 4;
    pub const MAX_CONSTANTS: usize = 32;
    /// The view's constant registers (`native_render::program::VIEW_CONSTANTS`).
    pub const CONSTANT_REGISTERS: std::ops::RangeInclusive<i32> = 0..=17;
}

/// `render.frame`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrameReply {
    /// A frame is still to be recorded.
    pub armed: bool,
    /// The arming's number; the frame it records carries it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    /// Presents seen when it was armed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub armed_at_present: Option<u64>,
    /// The last frame recorded, until the next arming.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<FrameRecord>,
}

/// One frame as the native frame graph drew it: its passes, draws and
/// snapshots, from the frame's walk.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrameRecord {
    /// Counters from an actual native graph presented to the display.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_frame: Option<crate::frame_graph::FrameGraphStats>,
    /// Identifies the sealed scene and the draw mode for a private-target recording.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_frame: Option<crate::frame_graph::FrameGraphStats>,
    /// The arming that asked for it.
    pub seq: u64,
    /// The present that began it and the one that ended it.
    pub from_present: u64,
    pub present: u64,
    /// Wall time between the two presents, ms.
    pub ms: f64,
    pub totals: FrameTotals,
    /// Runs of work on one colour target (and depth), in order. The same
    /// target can come back as a later pass.
    pub passes: Vec<PassRecord>,
    /// Each draw, when asked for (`draws`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub draws: Vec<DrawRecord>,
    /// More draws than `max_draws`: the list stops there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    /// Surface copies and readbacks, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ops: Vec<OpRecord>,
    /// Pass images asked for (`snap`): where each went, or why not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snaps: Vec<SnapRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrameTotals {
    pub passes: usize,
    pub draws: u64,
    /// Draws by outcome (`drawn`, or why not: `skipped …`, `error`).
    pub outcomes: BTreeMap<String, u64>,
    pub vertices: u64,
    pub clears: u64,
    pub copies: u64,
    /// Distinct colour targets drawn to or cleared.
    pub targets: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PassRecord {
    /// Named typed stages, in execution order within the attachment run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stages: Vec<String>,
    /// Carried slots in execution order on this pair of private graph attachments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<crate::frame_graph::PassSlot>,
    pub index: usize,
    /// The colour surface (the backend's handle, as text) and its size and
    /// format as the guest describes it (`640x480 X8R8G8B8`), once a draw
    /// says.
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub clears: u64,
    pub draws: u64,
    pub vertices: u64,
    /// The pass's first draw, by index in the frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_draw: Option<u64>,
    pub outcomes: BTreeMap<String, u64>,
    pub primitives: BTreeMap<String, u64>,
    /// The stages that issued each draw, with their draw counts.
    pub entries: BTreeMap<String, u64>,
    /// Texture formats sampled, per draw.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub textures: BTreeMap<String, u64>,
    /// Draws with a pixel program (the rest are fixed function).
    pub programs: u64,
    /// Draws with blending on.
    pub blended: u64,
    /// Draws that write depth.
    pub depth_writes: u64,
}

/// What the backend wrapper tells the recorder about one draw.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DrawRecord {
    pub index: u64,
    pub pass: usize,
    pub entry: String,
    pub primitive: String,
    pub vertices: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub indices: u32,
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub textures: Vec<String>,
    pub program: bool,
    pub blend: bool,
    pub depth_write: bool,
    /// The vertex side: `fvf 0x…` (fixed function) or `prog @start
    /// n=slots #hash` (a vertex program; the hash is of its words, so one
    /// program reads the same in every draw and frame).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vs: String,
    /// How the draw tests depth (`Less`, `LessEqual`, ...); absent with no
    /// depth state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth_func: Option<String>,
    /// The constant registers asked for (`FrameParams::constants`), by
    /// register number, as the draw's stage was given them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub constants: BTreeMap<i32, [f32; 4]>,
    /// The frame-graph targets the draw's stage samples in place, in the
    /// stage's order (`Game(1)`, `Game(22)`, ...): what its engine-texture
    /// stages are bound to (engine texture 3 is `Game(1)`, 17 `Game(19)`,
    /// 18 `Game(18)`). Absent for a stage that samples no target.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<String>,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

/// A surface copy or readback in the frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpRecord {
    /// `copy`, `read` or `read_depth`.
    pub op: String,
    pub surface: String,
    /// A copy's destination; a read's format and size.
    pub detail: String,
    /// Draws in the frame before it.
    pub after_draws: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapRecord {
    pub pass: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `render.stats`' `ui`: the layout the menus and the HUD are drawn with
/// (docs/engine/native-render/post/high-resolution.md, "The game's 640x480 assumptions"),
/// as the game's UI scopes last set it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UiStats {
    /// The window the UI is drawn at, `[width, height]`; the guest's own
    /// 640x480 canvas before the first UI scope.
    pub output: [u32; 2],
    /// The menu's fit in guest window units, `[sx, sy, ox, oy]`:
    /// guest `p` draws at `p * [sx, sy] + [ox, oy]`. The safe area's
    /// `min(w/640, h/480)` centred box; identity `[1, 1, 0, 0]` at 4:3.
    pub scale: [f32; 2],
    /// The fit's translation, guest window units.
    pub offset: [f32; 2],
    /// How the HUD's corner groups anchor: `pinned` to the window's edges
    /// at their physical scale, or `centered` on the safe area's edges.
    pub anchor: String,
    /// The scale the glyph pages rasterise the text atlas at, in whole
    /// multiples of the glyph's own size (0 before the first text run).
    pub atlas_scale: u32,
    /// The side of a glyph page in texels.
    pub atlas_page: u32,
}

/// `render.stats`: the render pipeline's counters since the game started,
/// each `null` where that piece isn't running.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderStats {
    /// Counters from an actual native graph presented to the display.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_frame: Option<crate::frame_graph::DisplayStats>,
    /// The latest completed private-target draw while its renderer is installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_frame: Option<crate::frame_graph::FrameGraphStats>,
    /// The frame owner's display-rate loop: display frames between sealed
    /// scenes (docs/engine/frame-scene/frame-scene.md, section 7). Absent without a
    /// paced frame owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_rate: Option<DisplayRateStats>,
    /// The layout the menus and the HUD are drawn with. Absent before the
    /// game's UI has drawn a scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<UiStats>,
    /// Effects, particle systems and lens flares since the game started:
    /// what was updated, drawn and refused, by reason
    /// (docs/engine/native-render/objects/native-particles.md). Absent
    /// without the native renderer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects: Option<EffectStats>,
    /// What the headset's culls rejected since the game started
    /// (`native_render::vr_cull`). Absent without the native renderer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vr_cull: Option<VrCullStats>,
    /// The frame-stats window's per-frame means of the render counters.
    pub counters: Value,
    /// The water: surfaces the loaded BSP holds, draws made and draws not
    /// made by reason. Absent before any water was counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<WaterStats>,
    /// The GPU upload rings' queue writes since the game started. Absent
    /// without the native renderer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uploads: Option<UploadStats>,
    /// The renderer's size-bound targets by kind (`scene`, `game`,
    /// `unbound_depth`, `reflection`, `stereo`, `clouds`; `sets` counts the
    /// live target sets, with no bytes), summed over the display's, each
    /// eye's and the scope's. Absent without the native renderer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub targets: Option<BTreeMap<String, TargetKindStats>>,
    /// The live reflections: each game view's environment probe as the
    /// last display frame planned it, and the marked draws by what they
    /// read (docs/engine/native-render/h1-live-reflections.md, "Checks").
    /// Absent without the native renderer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reflections: Option<ReflectionStats>,
}

/// `render.stats`' `reflections` (docs/extensions/agent/agent-api-render.md,
/// "`render.stats`").
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReflectionStats {
    /// The probes the last display frame planned, one per game view that
    /// has one; empty where it planned none (Retail, and the levels and
    /// rows docs/engine/native-render/h1-live-reflections.md, "The frame",
    /// plans none on).
    pub probes: Vec<ReflectionProbeStats>,
    /// Draws of marked programs since the start, by what their rows
    /// offered where the march finds nothing.
    pub marked_draws: MarkedDrawStats,
}

/// One game view's live environment probe (`native_render::frame_graph::probe`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReflectionProbeStats {
    /// The game view, from 0.
    pub view: u8,
    /// The world point its faces are drawn from.
    pub centre: [f32; 3],
    /// Faces drawn since its cube was made.
    pub faces_drawn: u64,
    /// Every face has been drawn.
    pub whole: bool,
    /// Frames since its oldest face was drawn.
    pub age_frames: u64,
    /// Objects drawn in its faces (0: the faces hold the world and sky).
    pub objects: u64,
    /// Draws each stage recorded into the faces of its last update, by
    /// stage name (`world`, `objects`, `sky`, ...). A stage the faces
    /// replayed that drew nothing reads 0.
    #[serde(default)]
    pub stage_draws: std::collections::BTreeMap<String, u64>,
}

/// Marked draws by what their rows offered (`native_render::frame_graph::reflections::MarkedDraws`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkedDrawStats {
    /// The view's probe.
    pub probe: u64,
    /// The view's lake mirrors (no probe).
    pub mirror: u64,
    /// The material's cube: no rows (Retail), or rows with neither.
    pub cube: u64,
}

/// `render.reflection_probe`: a game view's live environment probe as a
/// cross PNG (docs/extensions/agent/agent-api-render.md,
/// "`render.reflection_probe`").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RenderReflectionProbeParams {
    /// The game view, from 0.
    pub view: u8,
    /// Where the PNG goes; default `frames/probe-<pid>-<n>.png` in the
    /// agent cache.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub out: Option<String>,
}

/// `render.reflection_probe`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderReflectionProbeReply {
    pub path: String,
    /// Four faces across, three down.
    pub width: u32,
    pub height: u32,
    /// A face's edge, in texels.
    pub face: u32,
    /// The cube's format as the renderer holds it; the PNG is RGBA8.
    pub format: String,
}

/// `render.stats`' `vr_cull`: counts since the game started
/// (docs/extensions/agent/agent-api-render.md, "`render.stats`").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VrCullStats {
    /// Two-eye headset draws.
    pub draws: u64,
    /// Draws whose head motion over `cull.latency_ms` passed `cull.ceiling_deg`.
    pub head_over_ceiling: u64,
    /// Main-view gathers published to the guest's visibility struct.
    pub gathers: u64,
    /// Clusters the flood found, summed over the gathers.
    pub clusters_found: u64,
    /// Clusters left out at the struct's 128 regions.
    pub clusters_dropped: u64,
    /// Windows left out at the struct's 512 slots.
    pub windows_dropped: u64,
    /// Resident world parts the CPU selection tested.
    pub parts_seen: u64,
    /// Parts it rejected.
    pub parts_rejected: u64,
    /// Objects the headset's gather walked (listed, clipped or past its
    /// list's room) plus those the model stage packed in headset draws.
    pub objects_seen: u64,
    /// Objects its frustum culled.
    pub objects_culled: u64,
    /// Objects the gather admitted that its list had no room for.
    pub objects_list_full: u64,
}

/// One kind of `render.stats`' `targets`: live textures and their bytes
/// (every mip level and layer).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetKindStats {
    pub count: u64,
    pub bytes: u64,
}

/// `render.stats`' `uploads`: what the upload rings (`gfx::ring`) handed
/// the queue since the start, over every thread. Two readings apart,
/// divided by the frames between them, are a frame's share.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadStats {
    /// `queue.write_buffer` calls: one per ring flush, which is one per
    /// frame-graph submission for its upload arena.
    pub writes: u64,
    /// The bytes those writes carried, alignment gaps included.
    pub bytes: u64,
}

/// `render.stats`' `water` (docs/engine/native-render/world/native-water-fog.md,
/// "Water counts"), each table by name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaterStats {
    /// The surfaces the loaded BSP holds: `edge_materials`, `edge_parts`
    /// (layer 6), `pool_shaders` (sorted layer 15), `oceans` (1 when the
    /// BSP has a water definition).
    pub found: BTreeMap<String, u64>,
    /// Draws made since the start: `edge_views`, `ocean_stages` (an ocean
    /// stage pushed), `oceans` (one per frame the ocean's pass records),
    /// and `oceans_block_cold` (oceans past a geometry block the guest's
    /// cache had not loaded).
    pub drawn: BTreeMap<String, u64>,
    /// Draws not made since the start, by reason: retail's gates
    /// (`ocean_still`, `ocean_not_drawn`, `ocean_occluded`,
    /// `ocean_empty_block`, `ocean_no_shader`) and gaps (`ocean_gap:<name>`,
    /// `ocean_load`, `edge_load:<cause>`, `edge_upload`).
    pub refused: BTreeMap<String, u64>,
}

/// `render.stats`' `effects`: counts since the game started.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EffectStats {
    /// Game views whose effects were prepared (`0x00176bb0`, then the
    /// systems' selection `0x00174220(0)`).
    pub views: u64,
    /// Active particle systems (`[0x00510c74]`) the selection walked, summed
    /// over views: 0 means no system exists.
    pub systems: u64,
    /// Of those, the ones outside the view's visible clusters
    /// (`[0x00547f88 + 0x21c]`) and not the viewer's own.
    pub unseen: u64,
    /// Particle systems given their per-view update (`0x00174420`).
    pub system_updates: u64,
    /// Views whose selection stopped at a system it does not read.
    pub stopped: u64,
    /// Sorted particle locations (handler `0x00173c90`) drawn through
    /// their definition's draw, each one particle walk (`0x00175610`).
    pub sorted_draws: u64,
    /// Particle items of scene list 0 (draw `0x00173d80`): no layer draw
    /// takes them, so they draw nothing.
    pub layer_items: u64,
    pub particles: EffectParticleStats,
    pub flares: EffectFlareStats,
}

/// `render.stats`' `effects.particles`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EffectParticleStats {
    /// Systems in the set the game last published (the systems live in
    /// the latest frame).
    pub live: u64,
    /// Particle walks (`0x00175610`) answered in Rust, and their births.
    pub walks: u64,
    pub births: u64,
    /// Walks refused, by refusal name (`orientation_3`,
    /// `template_particle_alpha_blend_distortion`, ...).
    pub refused: BTreeMap<String, u64>,
    /// Systems the frame graph's particle stage drew.
    pub drawn: u64,
    /// Systems or views the stage passed by, by cause (`capacity`,
    /// `sprites`, `no_camera`); zero causes are left out.
    pub skipped: BTreeMap<String, u64>,
    /// Systems the stage made (buffers and bind groups created) and
    /// systems it reused from an earlier frame.
    pub made: u64,
    pub reused: u64,
    /// CPU microseconds since the start the stage spent in `record`
    /// (choosing and making systems) and in its commands (queue writes,
    /// the update kernels and the draw pass).
    pub record_us: u64,
    pub commands_us: u64,
}

/// `render.stats`' `effects.flares`: the flare draw pass `0x0002df00`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EffectFlareStats {
    /// Passes walked.
    pub passes: u64,
    /// The views' active lens entries the pass's callback was given.
    pub lenses: u64,
    /// Reflections made (billboards).
    pub reflections: u64,
}

/// `render.stats`' `display_rate`: counters since the loop was installed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DisplayRateStats {
    /// The display rate the frame-rate setting asks for; 0 at 30 fps.
    pub rate_hz: u32,
    /// The rate the loop holds after measuring its own frames' cost.
    pub shown_hz: u32,
    /// Whether that cost holds the loop below `rate_hz`.
    pub capped: bool,
    /// Owned presents the loop saw.
    pub swaps: u64,
    /// Display frames drawn with a blended camera, at a Swap or between.
    pub blended: u64,
    /// Of `blended`, the ones shown at a Swap in place of its scene.
    pub swap_blends: u64,
    /// Display frames between Swaps that drew the newest scene as it is
    /// (a cut, a gap, or waiting on the next scene).
    pub between_newest: u64,
    /// Display frames that failed; the window kept the frame before.
    pub failed: u64,
    /// Times the loop dropped its two scenes (a Swap without the graph).
    pub resets: u64,
    /// Mean cost of a display frame on the render thread, microseconds.
    pub avg_cost_us: u64,
    /// Views on display frames whose world marks were moved onto the
    /// camera the frame drew the view with.
    pub marks_moved: u64,
    /// Game views the head-look present-rate motion has turned at
    /// presents, since the loop began (`head_present`).
    pub head_moved: u64,
    /// Views on display frames whose world marks kept their image's
    /// camera (no drawn view at their viewport).
    pub marks_held: u64,
    /// Objects on display frames drawn at the blended pose.
    pub objects_blended: u64,
    /// Objects that snapped to the newer tick's pose (new, teleported,
    /// changed, or moved too far in a tick).
    pub objects_snapped: u64,
    /// Parts' palette rows blended, and snapped.
    pub parts_blended: u64,
    pub parts_snapped: u64,
    /// Subset of the part totals for palettes drawn by a native stage.
    #[serde(default)]
    pub native_parts_blended: u64,
    #[serde(default)]
    pub native_parts_snapped: u64,
    /// Snaps for which the earlier scene had no matching draw.
    #[serde(default)]
    pub native_parts_unmatched: u64,
    /// Lights drawn at the blended position.
    pub lights_blended: u64,
}

/// `render.compare`: two PNG files compared pixel by pixel
/// (docs/engine/frame-scene/frame-scene.md, section 9.2).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompareParams {
    pub a: String,
    pub b: String,
    /// Where to write the difference image (PNG), if wanted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
}

/// `render.compare`'s answer (and `render.parity`'s, with its tick).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CompareReply {
    /// `[width, height]`, the same for both.
    pub size: [u32; 2],
    /// Pixels with any channel off by more than
    /// [`CompareReply::NOISE`].
    pub differing: u64,
    /// The largest difference of any one channel.
    pub max_channel: u8,
    /// The mean absolute difference over every channel of every pixel.
    pub mean: f64,
    /// The first differing pixel in row order, `[x, y]`; `null` when none.
    pub first: Option<[u32; 2]>,
    /// Within the parity bar: `max_channel <= 8` and `differing` at most
    /// 0.01% of the pixels.
    pub within_bar: bool,
    /// The difference image, when one was asked for and written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
}

impl CompareReply {
    /// A channel off by this much or less does not make a pixel differ.
    pub const NOISE: u8 = 2;
    /// The bar's largest channel difference.
    pub const BAR_MAX_CHANNEL: u8 = 8;
    /// The bar's share of differing pixels: one in this many (0.01%).
    pub const BAR_DIFFERING_ONE_IN: u64 = 10_000;

    /// Whether `max_channel` and `differing` over `pixels` meet the bar.
    pub fn meets_bar(max_channel: u8, differing: u64, pixels: u64) -> bool {
        max_channel <= Self::BAR_MAX_CHANNEL
            && u128::from(differing) * u128::from(Self::BAR_DIFFERING_ONE_IN)
                <= u128::from(pixels)
    }
}

/// Lighting for a private draw of one sealed scene: the renderer's
/// lighting mode alone (`evolved` and `vibey`, the names of a removed
/// Lighting value, read as `dynamic`); the shadows, lightmaps
/// and ambient occlusion the row also sets come with `options.lighting`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureLighting {
    Retail,
    #[serde(alias = "evolved", alias = "vibey")]
    Dynamic,
    #[serde(rename = "relight-on")]
    RelightOn,
    #[serde(rename = "relight-off")]
    RelightOff,
}

/// The Graphics rows (docs/engine/native-render/post/graphics-options.md) and the
/// knobs the Lighting row drives (`shadows`,
/// `lightmaps`) by name: what a private capture draws with, or what a frame
/// was drawn with. A row left out is the setting's value, so default
/// options are the same as none; a knob named beside `lighting` overrides
/// what the row set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lighting: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadows: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reflections: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anti_aliasing: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_filtering: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glamour: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clouds: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sun_glare: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightmap_filtering: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightmaps: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sharpen: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soft_particles: Option<String>,
}

impl CaptureOptions {
    /// Each row named, as `(row, value)`, in the page's order.
    pub fn named(&self) -> Vec<(&'static str, &str)> {
        [
            ("lighting", &self.lighting),
            ("shadows", &self.shadows),
            ("reflections", &self.reflections),
            ("anti_aliasing", &self.anti_aliasing),
            ("texture_filtering", &self.texture_filtering),
            ("glamour", &self.glamour),
            ("clouds", &self.clouds),
            ("sun_glare", &self.sun_glare),
            ("lightmap_filtering", &self.lightmap_filtering),
            ("lightmaps", &self.lightmaps),
            ("sharpen", &self.sharpen),
            ("soft_particles", &self.soft_particles),
        ]
        .into_iter()
        .filter_map(|(row, v)| v.as_deref().map(|v| (row, v)))
        .collect()
    }

    /// No row is named.
    pub fn is_empty(&self) -> bool {
        self.named().is_empty()
    }

    /// The values each row takes, as the renderer's options spell them
    /// (`native_render::options`, which a test holds this table to).
    pub const VALUES: [(&'static str, &'static [&'static str]); 12] = [
        ("lighting", &["retail", "dynamic", "relight-on", "relight-off"]),
        ("shadows", &["retail", "high", "ultra", "off"]),
        ("reflections", &["retail", "planar", "full"]),
        ("anti_aliasing", &["off", "edge"]),
        ("texture_filtering", &["retail", "4x", "8x", "16x"]),
        ("glamour", &["off", "on"]),
        ("clouds", &["off", "on", "fast"]),
        ("sun_glare", &["off", "on"]),
        ("lightmap_filtering", &["retail", "bicubic"]),
        ("lightmaps", &["retail", "rebaked"]),
        ("sharpen", &["off", "on"]),
        ("soft_particles", &["off", "on"]),
    ];

    /// Refuses a value no row takes, naming the row and what it takes.
    pub fn check(&self) -> Result<(), String> {
        for (row, value) in self.named() {
            let (_, values) = Self::VALUES.iter().find(|(r, _)| *r == row).expect("a named row has values");
            // The removed Evolved value's names still read as Dynamic.
            let value = if row == "lighting" && matches!(value, "evolved" | "vibey") { "dynamic" } else { value };
            if !values.contains(&value) {
                return Err(format!("options.{row}: {value:?} is not one of {}", values.join(", ")));
            }
        }
        Ok(())
    }
}

/// `render.capture`: the frame of a sim tick as a PNG.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameCaptureParams {
    /// The game tick (as `at.tick` counts) whose frame is wanted; default
    /// the next one. A whole-frame capture before the first tick takes the
    /// next sealed present. At most [`FrameCaptureParams::MAX_AHEAD`] ticks ahead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
    /// A pass of that frame (as `render.frame` numbers them) read back
    /// instead of the presented image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass: Option<usize>,
    /// Draw the selected sealed scene with this mode into private targets.
    /// The tick defaults to the latest sealed scene. Excludes `pass`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lighting: Option<CaptureLighting>,
    /// Draw the selected sealed scene with these Graphics rows into private
    /// targets, a row left out being the setting's value. Like `lighting`
    /// it selects a whole scene and excludes `pass` and `game_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<CaptureOptions>,
    /// Include the rendered package, spawn camera and PNG digest for this
    /// Live capture game. Only whole frames from a spawn view qualify.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
}

impl FrameCaptureParams {
    /// Draws a sealed scene again into private targets: `lighting` or
    /// `options` was given.
    pub fn is_private(&self) -> bool {
        self.lighting.is_some() || self.options.is_some()
    }

    /// How far ahead a tick may be asked for: the answer must come within
    /// the agent's deferred-answer limit (300 ticks).
    pub const MAX_AHEAD: u64 = 240;
}

/// `render.capture`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CaptureReply {
    /// The PNG.
    pub path: String,
    /// The last tick that ended before the frame's present: the tick asked
    /// for, or a later one when the game ran two ticks in one frame. Zero
    /// for a loading frame presented before the first tick.
    pub tick: u64,
    /// The present that showed it (as `frame-N.png` and `render.frame`
    /// number presents).
    pub present: u64,
    /// The pass read back, when one was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass: Option<usize>,
    /// The mode the private renderer drew, when requested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lighting: Option<CaptureLighting>,
    /// The rows the private renderer drew with, when `options` was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<CaptureOptions>,
    /// The sealed scene's summary hash at that present (`render.scene`);
    /// `null` with no scene source.
    pub scene_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<CaptureSource>,
}

/// Render provenance for the captured frame. The capture reply supplies
/// the corresponding game tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureSource {
    pub game_id: String,
    pub map_id: String,
    pub map: String,
    pub camera: CaptureCamera,
    pub digest: String,
}

/// World-space eye position and orientation used to render this frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CaptureCamera {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
}

/// `render.object`: one object, by the id `world.object` takes
/// (`scenery.e591027a`) or a bare handle (`0xe3d00161`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderObjectParams {
    pub id: String,
    /// The view to answer for (`game:0:0`); without it the main player
    /// view (the first game view that is not a texture camera's copy).
    /// `"all"` answers the main view and lists every view's verdict in
    /// `views`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
}

/// The stages of the native gather, in the order an object passes them.
pub mod object_stage {
    /// The guest's state for the handle: its flags, parent and spheres.
    pub const STATE: &str = "state";
    /// The view's visible clusters against the object's own.
    pub const CLUSTER: &str = "cluster";
    /// The gather's object list for the view.
    pub const OBJECT_LIST: &str = "object_list";
    /// The object stage's records and instance.
    pub const RECORDS: &str = "records";
    /// The parts the stage put into the scene.
    pub const PARTS: &str = "parts";
    /// What the object is lit with: its sample point, the cinematic flag,
    /// the lights, ambient and colour slots, and the scene block's lights.
    pub const LIGHTING: &str = "lighting";
    /// The instances the view's first-person view drew for the handle (the
    /// first-person owner's arms and VR own body, a held weapon's
    /// first-person model), each with its role and lighting.
    pub const FIRST_PERSON: &str = "first_person";
    /// What the objects stage's encode did with the object's draws: the
    /// packets it made or why it made none. Filled once the handle is armed
    /// (the first ask arms it) and a later frame has encoded the pass.
    pub const GPU: &str = "gpu";
}

/// The `gpu` stage's `data`: the armed object's draws in the objects
/// encode of one view.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderObjectGpu {
    /// Whether the handle was already armed before this ask. False on the
    /// ask that arms it: the draws then wait for the next encode.
    pub was_armed: bool,
    /// The draws the encode saw, in encode order, plus those dropped
    /// before it (plan refusals, a held pass).
    pub draws: Vec<RenderObjectGpuDraw>,
}

/// One planned draw of the object (a part's record) and what the encode did.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderObjectGpuDraw {
    /// The encode uses `objects:view0:opaque`, `:late`, `:layerN` (including
    /// sorted `:layer15`), or `:mirror` for a replay. A draw dropped before
    /// encoding reports `objects:view0:plan` or `:held`.
    pub pass: String,
    /// `encoded` or `dropped`.
    pub outcome: String,
    /// Why, when `dropped`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The target's size in texels, as the encode saw it (zero for a draw
    /// dropped before it).
    pub target: [u32; 2],
    /// The part's index in the model's lit set (a `planned` record's: its
    /// index in its section).
    pub part: usize,
    /// The part's model section and its index there, as the `parts` stage
    /// names it (`s<section>p<section_part>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_part: Option<u8>,
    /// The draw's packed ARGB colours, [c0, c1] with nine slots each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixel_argb: Option<[[u32; 9]; 2]>,
    /// The bound light already includes sky colour and strength.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fitted_light: Option<bool>,
    /// This program supplies the missing ambient weight for a fitted light.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient_fill: Option<bool>,
    pub implementation: usize,
    /// Indices into the model's lit programs and buffers.
    pub program: usize,
    pub buffer: usize,
    /// Packets made: one per index range.
    pub packets: usize,
    /// Per packet: `[first_index, index_count]`.
    pub ranges: Vec<[u32; 2]>,
    /// Indexed packets read the vertex buffer from vertex 0.
    pub base_vertex: i32,
    /// The part's whole index range: `[first, count]`.
    pub part_indices: [u32; 2],
    /// The part's rows in the scene's node palette: `[first, count]`.
    pub palette: [u32; 2],
    pub cull: String,
    pub front_face: String,
    pub depth_write: bool,
    pub depth_compare: String,
    pub blend: String,
    pub alpha_test: bool,
    pub color_writes: u32,
    pub stencil: bool,
    pub stipple: bool,
}

/// One stage of the gather and what it decided for the object.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderObjectStage {
    /// One of [`object_stage`].
    pub stage: String,
    /// `pass`, `fail` (the object stops here), `info` (read, not a test) or
    /// `unknown` (the frame carries nothing for it).
    pub verdict: String,
    /// What the stage read or decided, as text.
    pub detail: String,
    /// The values behind the text.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub data: serde_json::Value,
}

/// `render.object`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderObject {
    /// As asked.
    pub id: String,
    /// The object handle, `0xe3d00161`.
    pub handle: String,
    /// The sealed frame the answer is for.
    pub frame: u64,
    pub tick: u32,
    pub view: String,
    /// `drawn` (an instance with layer-3 parts), `partial` (an instance
    /// whose parts draw in other layers only), or `not_drawn`.
    pub outcome: String,
    /// The first failing stage's name, when `not_drawn` or `partial`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_at: Option<String>,
    /// Why, as a sentence, when `outcome` is not `drawn`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub stages: Vec<RenderObjectStage>,
    /// For `view: "all"`: each view's own answer, in the scene's order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<RenderObject>,
}

/// `render.census`: the frame step's guest reads that its `FrameWorld`
/// snapshot did not answer (docs/extensions/agent/agent-api-render-checks.md,
/// "render.census").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderCensusParams {
    /// Start the census again after answering.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
    /// Count reads per 4 KiB page from now on (`true`) or stop (`false`);
    /// absent leaves it as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<bool>,
    /// At most this many pages in the answer (default 16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<u32>,
}

/// One frame-ledger step's reads of one region.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderCensusRow {
    /// The frame-ledger step (`sim_frame_<step>_ns`'s name), or `none`.
    pub step: String,
    /// `image`, `arena`, `physical` or `other`.
    pub region: String,
    pub reads: u64,
    pub bytes: u64,
    /// `reads` over the census's frames.
    pub per_frame: f64,
}

/// One 4 KiB page's reads while pages were armed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderCensusPage {
    /// The page's guest address, `0x` hex.
    pub page: String,
    pub region: String,
    pub reads: u64,
}

/// `render.census`' answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderCensus {
    /// Frames begun since the census started.
    pub frames: u64,
    /// Every row's reads, and per frame.
    pub reads: u64,
    pub per_frame: f64,
    /// Reads made on a thread other than the frame step's (the render
    /// thread); zero is the goal.
    pub off_thread: u64,
    /// Frame readers that found no `FrameWorld` installed and read the
    /// sim's tables under their locks (`frame_world::live_reads`), since
    /// the process started.
    pub live_reads: u64,
    pub rows: Vec<RenderCensusRow>,
    pub pages_armed: bool,
    /// The most-read pages, most first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<RenderCensusPage>,
}

/// `render.particles`: the particle systems in the last published set
/// (docs/extensions/agent/agent-api-render-checks.md, "render.particles").
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderParticlesParams {
    /// Keep the systems whose `prt3` path contains this (case-insensitive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    /// At most this many systems (default 50).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Also answer each system's sheet and sprite table, with what each
    /// sprite's window holds at its edges ([`RenderParticleSprite`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sprites: Option<bool>,
}

/// One sprite of a system's table, as `render.particles {sprites: true}`
/// answers it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderParticleSprite {
    /// The sequence and the frame in it (the table's stride is the
    /// longest sequence; a sequence's own count is `frames`).
    pub sequence: u32,
    pub frame: u32,
    /// The sequence's frame count as the table holds it.
    pub frames: u32,
    /// `(u0, u1, v0, v1)` in the sheet's uv.
    pub window: [f32; 4],
    /// The registration point, in the sheet's uv.
    pub registration: [f32; 2],
    /// The window in texels of level 0, `(x0, x1, y0, y1)` inclusive.
    pub texels: [u32; 4],
    /// The largest `max(r, g, b) * a` (0..1) on the window's left, right,
    /// top and bottom edge: above 0 there, the quad's edge can show.
    pub edge: [f32; 4],
    /// The largest alpha on the same edges.
    pub edge_alpha: [f32; 4],
    /// The largest `max(r, g, b) * a` in the window.
    pub peak: f32,
}

/// A value's smallest and largest over a system's particles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ParticleRange {
    pub min: f32,
    pub max: f32,
}

/// One published particle system.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderParticleSystem {
    /// Position in the published set (draw order).
    pub index: u32,
    /// The `prt3` tag's path, when the map names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prt3: Option<String>,
    /// The `prt3` tag's datum, `0xe5a00010`.
    pub datum: String,
    /// The shader template's name.
    pub template: String,
    /// The blend: `Alpha`, `Additive`, `MultiplyAdd`, `Glass`,
    /// `AdditiveTint`, `AlphaTest`, `AlphaTint` or `Distortion`.
    pub blend: String,
    /// Particles held this frame (the frame's births alone).
    pub live: u32,
    /// Of those, the ones at age 0.
    pub births: u32,
    /// Whether the frame graph's particle stage draws the system.
    pub drawn: bool,
    /// The stage that draws it (`particles`, slot 9 after lights); absent
    /// when it is not drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// Why it is not drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
    /// Particles whose size or alpha is not above zero.
    pub invisible: u32,
    pub size: ParticleRange,
    /// Before the pack clamps it to 0..1.
    pub alpha: ParticleRange,
    /// Red, green, blue as drawn, 0..1.
    pub colour: [ParticleRange; 3],
    /// Seconds.
    pub age: ParticleRange,
    /// Age over lifetime.
    pub normalized_age: ParticleRange,
    /// The box around the particles' world positions: min corner, max corner.
    pub bbox: [[f32; 3]; 2],
    /// The nearest particle to the main view's camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nearest: Option<f32>,
    /// With `sprites`: the sheet's size in texels, `[width, height]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<[u32; 2]>,
    /// With `sprites`: the definition's flags (`particle_system` `FLAGS`,
    /// hex) and its sequence fields: the first, how many the random pick
    /// spans, how many the table has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flags: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<[i64; 3]>,
    /// Where the system was born in the world (its effect location's
    /// emitter origin), the point the soft draw's side test reads for all
    /// its particles; absent where the walk gives none (a location riding
    /// with the camera, a pogo layer), and those test each centre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<[f32; 3]>,
    /// The particles the main view sees through a surface (a transparent
    /// structure part the list draws before the effects, glass), by the
    /// draw's side test: with an `origin`, 0 or `live` as the eye-to-origin
    /// segment crosses one; else each eye-to-centre segment; the point
    /// moved 0.05 world units towards the eye first. Those are hidden by
    /// the opaque depth only; the rest of `live` take the surfaces as
    /// occluders too (docs/engine/native-render/objects/native-particles.md,
    /// "Surfaces in front"). Absent when the view hands the particles no
    /// surfaces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind_surface: Option<u32>,
    /// With `sprites`: the sprite table, each sprite's edges read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sprites: Vec<RenderParticleSprite>,
}

/// `render.particles`' answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderParticles {
    /// Systems in the published set, before the filter and limit.
    pub total: u32,
    pub systems: Vec<RenderParticleSystem>,
    /// The surfaces the main view hands its soft particles: how many
    /// transparent structure parts the side test reads. Absent with Soft
    /// Particles off or no surface before the effects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_parts: Option<u32>,
}

/// `render.sun_tiles`: the object-shadow tiles of the last frame
/// (docs/extensions/agent/agent-api-render-checks.md, "render.sun_tiles").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderSunTilesParams {
    /// Also write each tile's atlas region as a grey PNG (white is the
    /// cleared far plane) and name it in the tile's `path`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub png: bool,
}

/// The caster mesh of one tile, as drawn into it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SunTileMesh {
    pub triangles: u32,
    /// The mesh's box in tile space (x, y across the tile, z its depth,
    /// the sphere's diameter being 0..1 in z, -1..1 in x and y): min
    /// corner, max corner.
    pub bounds: [[f32; 3]; 2],
    /// The longest triangle edge in world units.
    pub longest_edge: f32,
    /// Vertices of the drawn mesh farther than 1.5 radii from the sphere's
    /// centre (none, once the skin's guard has dropped those triangles).
    pub far_vertices: u32,
    /// Triangles the guard dropped for a vertex beyond 1.5 radii.
    pub dropped_far_triangles: u32,
}

/// One tile of the last frame's plan.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderSunTile {
    /// The caster's key: the scene view in the high 32 bits, the object
    /// handle in the low.
    pub id: u64,
    pub handle: String,
    /// The object definition tag datum.
    pub definition: String,
    /// `[x, y, width, height]` in the atlas's texels.
    pub rect: [u32; 4],
    /// The caster's sphere: centre, radius.
    pub sphere: [f32; 4],
    pub towards_light: [f32; 3],
    pub strength: f32,
    /// The tile was cleared and drawn this frame, not kept from an earlier.
    pub redrawn: bool,
    /// Absent when the caster's mesh was not made this frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<SunTileMesh>,
    /// With `png`: the atlas region as a PNG.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// `render.sun_tiles`' answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderSunTiles {
    /// The sealed frame the plan was made for.
    pub frame: u64,
    pub atlas_edge: u32,
    pub tiles: Vec<RenderSunTile>,
}

/// `render.target`: one render target of the next frame that walks, as a PNG
/// (docs/extensions/agent/agent-api-render-checks.md, "render.target").
/// Exactly one of `target` and `engine_texture`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderTargetParams {
    /// A frame-graph target: `scene_colour`, `previous_display`, `game:<n>`
    /// (entry `n` of the game's render-target table, decimal or `0x`) or
    /// `game:<n>:<level>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The engine texture a draw binds: only 17, the scene snapshot the
    /// sorted handlers' layers 18 and 21 sample, as the frame took it last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_texture: Option<u8>,
    /// With `target`: read it right after this stage (`Stage::name`, as
    /// `render.frame` lists them) rather than at the frame's end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// With `stage`: its run of the frame to read after, from 0 (default 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nth: Option<usize>,
}

impl RenderTargetParams {
    /// The shape of the call: one source, `stage` only with a `target`.
    pub fn check(&self) -> Result<(), String> {
        match (&self.target, self.engine_texture) {
            (Some(_), None) | (None, Some(_)) => {}
            _ => return Err("give exactly one of target and engine_texture".into()),
        }
        if self.stage.is_none() && self.nth.is_some() {
            return Err("nth goes with stage".into());
        }
        if self.stage.is_some() && self.target.is_none() {
            return Err("stage goes with target".into());
        }
        Ok(())
    }
}

/// `render.target`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderTargetReply {
    /// The PNG, under the game's frames directory.
    pub path: String,
    pub width: u32,
    pub height: u32,
    /// The texture's format as the renderer holds it (`Rgba8Unorm`); the PNG
    /// is always RGBA8.
    pub format: String,
}

/// `render.pick`: what is under one point of the main view
/// (docs/extensions/agent/agent-api-render-checks.md, "render.pick").
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderPickParams {
    /// Across the window: pixels, or a fraction `0..=1` when both `x` and
    /// `y` are at most 1 and `unit` does not say otherwise.
    pub x: f32,
    /// Down the window, as `x`.
    pub y: f32,
    /// `pixels` or `fraction`; without it, `fraction` when `x` and `y` are
    /// both at most 1, else `pixels`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// A view key (`game:0:0`); without it the main player view, as
    /// `render.object` chooses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    /// Hits to answer, nearest first (default 8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    /// Also say which dynamic lights lit the point (the answer's `lights`).
    /// Arms the light probe: the next frame that walks draws each light a
    /// second time into a scratch target, so the call answers a frame or
    /// two later.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lights: bool,
    /// Also list every structure part the ray crosses in layer 15 (the
    /// sorted transparents) and in the other non-opaque structure layers
    /// the frame drew (the answer's `transparents`), including those
    /// behind the opaque hit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub transparents: bool,
}

/// One non-opaque structure part a `render.pick` ray crosses
/// (`transparents: true`): a layer-15 part or a part of another
/// non-opaque layer pass. A part in two layers is two entries.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PickTransparent {
    /// The part's cluster (none for instanced geometry).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster: Option<u16>,
    /// The part's instanced-geometry placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<u16>,
    pub part: u32,
    /// The layer that draws it: 15, or 5, 7, 8, 20 and the like.
    pub layer: u8,
    /// The part's shader tag name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shader: Option<String>,
    pub distance: f32,
    pub point: [f32; 3],
    /// An opaque structure hit is nearer than this part.
    pub behind_opaque: bool,
    /// The `render.toggle` name that hides this part.
    pub toggle: String,
}

/// One light's contribution at a `render.pick` point, on one layer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PickLight {
    /// The light's number (`light.skip<N>`, the `native_lights` log line).
    pub n: u32,
    pub position: [f32; 3],
    /// The light layer: 12 (diffuse) or 13 (specular).
    pub layer: u8,
    /// The luminance the light's draws left over black at the point, `0..1`.
    pub contribution: f32,
    /// The colour behind it.
    pub rgb: [f32; 3],
    /// What made the light when it is not the game: `glow`, a glowing
    /// object's light under Lighting Dynamic
    /// (docs/engine/native-render/lighting/glow-lights.md).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// `render.lights.mask`: the pixels one light touched in the next frame
/// that walks (docs/extensions/agent/agent-api-render-checks.md,
/// "render.lights.mask").
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderLightsMaskParams {
    /// The light's number.
    pub n: u32,
}

/// `render.lights.mask`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderLightsMaskReply {
    pub n: u32,
    pub position: [f32; 3],
    /// A PNG, white where the light left colour, black elsewhere.
    pub path: String,
    pub width: u32,
    pub height: u32,
    /// How many pixels are white.
    pub lit: u64,
    /// Draws of the light the probe left out (they write depth or stencil).
    pub skipped: u32,
}

/// `render.pick`'s `kind`s.
pub mod pick_kind {
    pub const STRUCTURE: &str = "structure";
    pub const OBJECT: &str = "object";
}

/// One native draw part of the picked cluster whose material is the hit's:
/// what `render.toggle structure.layer<N>` and
/// `structure.cluster<C>.part<P>` switch.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickPart {
    pub layer: u8,
    pub part: u32,
    /// The `render.toggle` name that hides exactly this part.
    pub toggle: String,
}

/// One hit of `render.pick`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PickHit {
    /// One of [`pick_kind`].
    pub kind: String,
    /// Along the ray from the camera, world units.
    pub distance: f32,
    pub point: [f32; 3],
    /// A structure hit's cluster (none for instanced geometry), or an
    /// object's cluster as the guest holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster: Option<u16>,
    /// A structure hit's instanced-geometry placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<u16>,
    /// The active BSP's index in the scenario.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bsp: Option<u16>,
    /// A structure hit's index into the BSP's materials.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<u16>,
    /// A structure hit's part in its section, and the triangle in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triangle: Option<u32>,
    /// A structure hit's barycentric weights of the point in the triangle,
    /// in `vertices` order (they sum to 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bary: Option<[f32; 3]>,
    /// A structure hit's three vertex indices in its section's vertex
    /// stream, so a reader finds the same triangle whatever the index order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertices: Option<[u32; 3]>,
    /// A structure hit's shader tag name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shader: Option<String>,
    /// A structure hit's native draw parts with this material, by layer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<PickPart>,
    /// An object's id as `world.object` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// An object's handle, `0xe3d00161`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    /// An object's definition tag name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// An object's region and permutation when known (not read today).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// What the hit was tested against: `triangles` (the drawn world) or
    /// `bounding_sphere`.
    pub tested: String,
}

/// `render.pick`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderPick {
    /// The sealed frame the answer is for.
    pub frame: u64,
    pub view: String,
    /// The window size the point was taken against, `[w, h]`.
    pub window: [u32; 2],
    pub origin: [f32; 3],
    pub direction: [f32; 3],
    /// Nearest first.
    pub hits: Vec<PickHit>,
    /// Which dynamic lights lit the point, by number and layer, brightest
    /// first (only when the call asked, `lights`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lights: Option<Vec<PickLight>>,
    /// The non-opaque structure parts the ray crosses, nearest first,
    /// not cut by `limit` (only when the call asked, `transparents`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transparents: Option<Vec<PickTransparent>>,
    /// Things the pick could not test, as sentences.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// `render.scene`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneParams {
    /// Also write the whole scene as JSON under the cache directory.
    #[serde(default)]
    pub dump: bool,
}

/// `render.settled`: whether what the game took at `since_tick` (a live
/// edit's boundary, the `at.tick` of `edit.batch`'s answer) has reached the
/// picture (docs/extensions/agent/agent-api-edit.md, "Settled").
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SettledParams {
    pub since_tick: u64,
}

/// `render.settled`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SettledReply {
    /// No native refresh is queued, and a tick (and, where a scene is
    /// sealed, a sealed scene) has passed `since_tick`.
    pub settled: bool,
    /// The game's tick now.
    pub tick: Option<u64>,
    /// The last sealed scene's tick, when a renderer seals scenes.
    pub scene_tick: Option<u64>,
    /// The native consumers with live edits still queued
    /// (`render_bridge::native_edits::Consumer`: `world`, `objects`,
    /// `first_person`, `lights`, `decorators`).
    pub pending: Vec<String>,
}

impl SettledReply {
    /// The answer from what the game holds now: `tick`, the last sealed
    /// scene's tick (`None` with no renderer or none sealed yet) and the
    /// queued consumers.
    pub fn of(since_tick: u64, tick: Option<u64>, scene_tick: Option<u64>, pending: Vec<String>) -> Self {
        let ticked = tick.is_some_and(|t| t > since_tick);
        let drawn = scene_tick.is_none_or(|t| t > since_tick);
        SettledReply {
            settled: ticked && drawn && pending.is_empty(),
            tick,
            scene_tick,
            pending,
        }
    }
}

/// `render.scene`'s answer: the last sealed `FrameScene`
/// (docs/engine/frame-scene/frame-scene.md, section 4).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneReply {
    /// Counters from an actual native graph presented to the display.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_frame: Option<crate::frame_graph::DisplayStats>,
    /// The last private-target draw if it used exactly this sealed scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_frame: Option<crate::frame_graph::FrameGraphStats>,
    /// False until a scene has been sealed.
    pub sealed: bool,
    pub map_epoch: u32,
    pub frame: u64,
    pub tick: u32,
    /// The scene's summary hash, hex.
    pub hash: String,
    /// Why this scene is a cut (`map`, `bsp`, `revert`, `load`, `views`); empty when none.
    pub cut: Vec<String>,
    pub views: Vec<SceneViewRecord>,
    /// scene_dropped_*, scene_unresident, scene_readback, scene_held_draws, scenes_sealed, ...
    pub counters: BTreeMap<String, u64>,
    /// The native stages that drew nothing in this frame although its
    /// views gave them work ([`stalled_stages`]); empty when every stage
    /// drew, or when the frame's stages were not counted.
    #[serde(default)]
    pub stalled: Vec<String>,
    /// The entry census (`frame-scene.census`; framescene.md, section 8.2):
    /// per guest entry slices 4 and 5 replace (`layer.scene.3`,
    /// `layer.light.12`, `layer.scene.16`, `light_passes`,
    /// `object_shadow`, `screen_effects`, `colour_pass`, `screen_effect`,
    /// ...), what the guest still does under it since the start. `None`
    /// when the census is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entries: Option<SceneEntries>,
    /// The last frame's carried part (`frame-scene.sink`; framescene.md,
    /// slice 6): the guest's D3D work by slot, the side targets a game
    /// view names and the readbacks. `None` when the sink is off or has
    /// recorded no frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried: Option<SceneCarried>,
    /// Side target uses and readbacks across all frames the device's sink recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_census: Option<SceneCarriedCensus>,
    /// Frozen census corpus at original Swap 3000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_checkpoint: Option<SceneCensusCheckpoint>,
    /// Activation of the requested level on a fresh level boot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_activation: Option<SceneCensusActivation>,
    /// First differing slot or replay record of a first-person light view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_person_visibility_first_mismatch: Option<String>,
    /// The JSON file written when `dump` was asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dump: Option<String>,
    /// The last game view's screen fog call (`0x00025d50`): its branch,
    /// the fog block words it read and what it placed. `None` before a
    /// game view has drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atmosphere: Option<SceneAtmosphere>,
}

/// One game view's screen fog call (`0x00025d50`,
/// docs/graphics/retire-d3d-fog-quad.md): the atmosphere's haze.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneAtmosphere {
    /// Screen fog calls since the start: it advances while game views
    /// draw.
    pub calls: u64,
    /// The branch: `skipped` (the fog byte), `none` (no fan), `quad`
    /// (modes 2 and 3), `strip` (modes 1, 4 and 5: the depth ramp) or
    /// `plate` (the weather plate's composite).
    pub setup: String,
    /// The fog block's mode (`[0x0048574c]`, made by `0x00130de0`): 0
    /// none, 1 a ramp's density (`+0x28` or `+0x40`) above 0, 2 only
    /// `+0x58` above 0, 3 to 5 a fog plane's (`+0xac`) above 0.
    pub mode: u32,
    /// The block's density and colour (`[0x004857b4]`, `[0x004857a8]`).
    pub density: f32,
    pub colour: [f32; 3],
    /// The near and far ramps' start and end (`+0x2c`/`+0x30`,
    /// `+0x44`/`+0x48`) and the clip far the fan is placed at.
    pub near: [f32; 2],
    pub far: [f32; 2],
    pub clip_far: f32,
    /// The ramp bitmap's datum the strip samples at stage 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ramp: Option<u32>,
    /// Whether a stage was placed this call.
    pub placed: bool,
}

/// Totals over sink frames, including targets that only appeared during loading.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneCarriedCensus {
    pub frames: u64,
    /// Frames containing a guest D3D op inside a game view.
    pub game_frames: u64,
    pub targets: Vec<SceneTargetUse>,
    pub reads: Vec<SceneReadUse>,
}

/// Only a consecutive prefix from boot can supply the inventory and the
/// measured window. Each field appears when its own side reaches the Swap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneCensusCheckpoint {
    pub present: u64,
    pub sealed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inventory: Option<SceneCarriedCensus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counters: Option<BTreeMap<String, u64>>,
}

/// The level-boot mark, used as the baseline for post-load deltas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneCensusActivation {
    pub map: String,
    pub present: u64,
    /// The sink frame reached at activation.
    pub frame: u64,
    pub counters: BTreeMap<String, u64>,
}

/// Occurrences of a census row. Sink frames are numbered from one.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneUses {
    pub count: u64,
    pub first_frame: u64,
    pub last_frame: u64,
}

/// A side surface class, where it was used, and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneTargetUse {
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub depth: bool,
    pub slot: String,
    pub operation: String,
    #[serde(flatten)]
    pub uses: SceneUses,
}

/// Guest reads inside or outside a game view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneReadUse {
    pub slot: String,
    pub kind: String,
    #[serde(flatten)]
    pub uses: SceneUses,
}

/// `render.scene`'s entry census.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneEntries {
    /// By entry name.
    pub by_entry: BTreeMap<String, SceneEntryRecord>,
    /// Entries whose exit never ran (dropped unended) and exits with no
    /// entry open.
    pub unbalanced: u64,
    /// Whether `d3d_draws` counts: a D3D draw counter is registered.
    pub draws_counted: bool,
}

/// One guest entry's totals in the entry census.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneEntryRecord {
    pub calls: u64,
    /// Guest draws handed to the D3D backend under the entry: what its
    /// replacement would have to draw (8.2 rule 1 needs zero).
    pub d3d_draws: u64,
    /// Steps of the shared random seeds `+0` and `+4` under the entry.
    pub seed_steps: u64,
    pub effects_seed_steps: u64,
    /// Calls after which a seed was not a run of steps from its value at
    /// the entry.
    pub seed_unmatched: u64,
    /// Calls of `animation_resource_get` and of the particle systems'
    /// per-view update under the entry.
    pub animation_gets: u64,
    pub particle_updates: u64,
}

/// `render.scene`'s carried part: one frame's guest D3D work as the
/// device's scene sink filed it (framescene.md, slice 6).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneCarried {
    /// Ops by slot (`opaque`, `after_opaque`, `after_lights`,
    /// `transparents`, `after_post`, `overlay`, `outside`); slots with
    /// none are left out.
    pub slots: BTreeMap<String, SceneOpCounts>,
    /// Surfaces other than the scene's colour and depth that a game view's
    /// ops name (section 8.3's census).
    pub side_targets: Vec<SceneSideTarget>,
    /// Readbacks in a game view, and outside one, by kind (`surface`,
    /// `depth`, `mirror`, `pixel_count`); kinds with none are left out.
    pub readbacks: BTreeMap<String, u32>,
    pub readbacks_outside: BTreeMap<String, u32>,
}

/// Carried ops of each kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneOpCounts {
    pub draws: u32,
    /// Attachment changes (and the first ops of each slot and view).
    pub binds: u32,
    pub clears: u32,
    /// Whole-surface copies.
    pub copies: u32,
    /// Guest texels written into a target.
    pub uploads: u32,
    /// Targets sampled: framebuffer snapshots, render-to-texture levels in
    /// place, depth bits.
    pub samples: u32,
}

/// A side target named in a game view.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneSideTarget {
    /// Its number in the frame (`TargetRef::Aux`).
    pub aux: u32,
    pub width: u32,
    pub height: u32,
    /// The guest's `D3DFORMAT` code.
    pub format: u32,
    pub depth: bool,
    /// The ops that named it, by slot.
    pub ops: BTreeMap<String, u32>,
}

/// One view of a sealed scene.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneViewRecord {
    /// `game:0:0` (kind:player:view).
    pub key: String,
    pub cut: bool,
    pub clusters: u32,
    /// Upstream cluster counts for this game's camera. The scene dump
    /// has the corresponding IDs for each view ordinal in cluster_gathers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility_clusters: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure_clusters: Option<u32>,
    /// The game view's object list length, from the same gather.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility_objects: Option<u32>,
    /// Who computed the view's visible clusters and objects: `rust`, or
    /// `guest` when the Rust visibility declined for the view
    /// (docs/engine/native-render/world/native-visibility.md).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility_source: Option<String>,
    /// The cluster the view's portal flood started from; null when the eye
    /// is outside every BSP leaf or the guest supplied the lists.
    #[serde(default)]
    pub visibility_start: Option<u16>,
    /// The eye is outside every BSP leaf: the view gathers the clusters in
    /// its frustum and skips the flood.
    #[serde(default)]
    pub eye_outside: bool,
    /// The gathered cluster indices, ascending as the Rust gather lists them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub visibility_clusters_list: Vec<u16>,
    /// The BSP's total cluster count (absent when the guest supplied the lists).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure_cluster_total: Option<u32>,
    pub instances: u32,
    pub parts: u32,
    pub rows: u32,
    /// Guest-selected lights, in the view's draw list.
    pub lights: u32,
    /// All extracted light candidates, including the guest-selected lights.
    #[serde(default)]
    pub lights_candidates: u32,
    /// Candidates with both sets of lighting constants and any projection.
    #[serde(default)]
    pub lights_with_constants: u32,
    /// Lights that cast their shadow: the view's shadow maps.
    pub shadows: u32,
    /// Lights by each layer their passes draw (`"10"` to `"14"`); layers
    /// no light draws are left out.
    #[serde(default)]
    pub light_layers: BTreeMap<String, u32>,
    /// Items of each typed layer draw, by layer (`"1"`, `"5"`, ...);
    /// a layer drawn twice sums.
    #[serde(default)]
    pub layer_items: BTreeMap<String, u32>,
    /// Items of the typed layer draws the guest still draws (refused by
    /// extraction).
    #[serde(default)]
    pub layer_remainder: u32,
    /// Instances the guest still draws (refused by extraction).
    pub remainder: u32,
    /// Parts by how they draw beyond their material (`stencil_mark`,
    /// `strip`); flags no part has are left out.
    #[serde(default)]
    pub part_flags: BTreeMap<String, u32>,
    /// The view's carried ops by slot name (`frame-scene.sink`); empty
    /// without it.
    #[serde(default)]
    pub carried: BTreeMap<String, u32>,
    /// Carried draws by `CameraUse`; empty until the sink classifies them.
    #[serde(default)]
    pub camera_use: BTreeMap<String, u32>,
    /// Model decorator draws (one per placement) of the view's layer 3,
    /// their instances, and the draws the guest still draws (refused by
    /// extraction; docs/engine/native-render/objects/native-decorators.md).
    #[serde(default)]
    pub decorators: u32,
    #[serde(default)]
    pub decorator_instances: u32,
    #[serde(default)]
    pub decorator_remainder: u32,
    /// The view's fog, layer 16, when its draw ran (framescene.md,
    /// slice 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fog: Option<SceneLateRecord>,
    /// The view's water edge blend, layer 6, when its draw ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<SceneLateRecord>,
    /// The view's post passes, when `render_screen_effects` ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<ScenePostRecord>,
}

/// A view's late layer (the fog's 16 or the water's 6) in a sealed scene.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneLateRecord {
    /// The layer's own gate held: it draws at all.
    pub draws: bool,
    /// Its items in the current list: what the guest would draw.
    pub items: u32,
    /// Materials the native stage draws with, their fog words resolved.
    pub materials: u32,
    /// Parts the native stage draws.
    pub parts: u32,
    /// The native stage took the layer (the guest skips its parts).
    pub drawn: bool,
    /// Items the guest still draws on the D3D path.
    pub kept: u32,
    /// Device fog words (of 7) that read at the layer.
    pub device_words: u32,
}

/// A view's post passes in a sealed scene.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScenePostRecord {
    /// `render_screen_effects`' two stack bytes.
    pub colour: bool,
    pub late: bool,
    pub view_kind: u32,
    /// The scenario's screen-effect entries, and whether the loop's gates
    /// read from memory pass.
    pub screen_effects: u32,
    pub screen_effects_gated: bool,
    /// The colour pass ran, with its arguments in the scene.
    pub colour_pass: bool,
    /// Screen effects drawn under the call.
    pub effects: u32,
    /// Every screen-effect entry of the scenario, drawn or not: its
    /// function indices, the functions' state inputs and their values
    /// (`engine::screen_effects::entries`). An entry draws when either
    /// value is not 0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<ScenePostFunction>,
}

/// One scenario screen-effect entry's functions in a sealed scene.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ScenePostFunction {
    /// The entry's index in the scenario's screen-effect block.
    pub entry: u32,
    /// Its `egor` tag datum (`u32::MAX` for none).
    pub datum: u32,
    /// Its two function indices (65535 for none).
    pub indices: [u16; 2],
    /// The functions' state inputs (`[0x004e6740]` entry `+4`).
    pub inputs: [f32; 2],
    /// The functions' values (`0x00134fc0`), 0 for no function.
    pub values: [f32; 2],
}

/// The counter prefix of a sealed frame's stage census: `frame_stage_<name>`
/// is how many stages of that name (`Stage::name`, lower case, other
/// characters `_`) the frame queued.
pub const FRAME_STAGE_PREFIX: &str = "frame_stage_";
/// Set to 1 when the `frame_stage_*` counters are of this reply's frame.
pub const FRAME_STAGES_COUNTED: &str = "frame_stages_counted";

/// The `frame_stage_*` counter name of a stage name.
pub fn frame_stage_counter(stage: &str) -> String {
    let name: String = stage
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("{FRAME_STAGE_PREFIX}{name}")
}

/// The native stages with no stage in the frame where its views gave
/// them work: a stage that waits for good, or returns early, draws
/// nothing and says nothing, which this names. Each stage and what makes
/// work for it, over the frame's views:
///
/// | Stage | Work |
/// |---|---|
/// | `world` | a view other than the first person's with a cluster |
/// | `objects` | such a view with two or more instances (one may be the player's own unit, which the first person draws) |
/// | `first_person` | a first-person view with an instance |
/// | `decorators` | a view with a decorator draw the guest does not keep |
/// | `lights` | a view with a light whose passes draw a layer |
/// | `fog` | a view whose fog layer's gate held with items |
/// | `water` | the same for the water layer |
///
/// Empty unless [`FRAME_STAGES_COUNTED`] says the census is this frame's.
/// A stage in its first frames after a load can show here until its
/// resources publish; one that stays here is stalled.
pub fn stalled_stages(views: &[SceneViewRecord], counters: &BTreeMap<String, u64>) -> Vec<String> {
    if counters.get(FRAME_STAGES_COUNTED) != Some(&1) {
        return Vec::new();
    }
    let first_person = |v: &&SceneViewRecord| v.key.starts_with("first_person:");
    let other = || views.iter().filter(|v| !first_person(v));
    let late = |l: &Option<SceneLateRecord>| l.is_some_and(|l| l.draws && l.items > 0);
    let work = [
        ("world", other().any(|v| v.clusters > 0)),
        ("objects", other().any(|v| v.instances > 1)),
        (
            "first_person",
            views.iter().filter(first_person).any(|v| v.instances > 0),
        ),
        (
            "decorators",
            views.iter().any(|v| v.decorators > v.decorator_remainder),
        ),
        ("lights", views.iter().any(|v| !v.light_layers.is_empty())),
        ("fog", views.iter().any(|v| late(&v.fog))),
        ("water", views.iter().any(|v| late(&v.water))),
    ];
    let drew = |stage| {
        counters
            .get(&frame_stage_counter(stage))
            .is_some_and(|&n| n > 0)
    };
    work.into_iter()
        .filter(|&(stage, work)| work && !drew(stage))
        .map(|(stage, _)| stage.to_owned())
        .collect()
}

/// `render.parity`: arm the in-process two-path comparison for one frame
/// (a diagnostic, deleted with the D3D backend).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParityParams {
    pub arm: bool,
}

/// `render.parity`'s answer: `render.compare`'s, plus the tick compared.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ParityReply {
    /// The last tick that ended before the frame step that drew both paths.
    pub tick: Option<u64>,
    #[serde(flatten)]
    pub compare: CompareReply,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A write at tick 10 settles once a tick and a sealed scene are past
    /// it and nothing is queued; with no renderer the tick alone counts.
    #[test]
    fn settled_needs_a_tick_a_scene_and_an_empty_queue_past_the_write() {
        let of = |tick, scene, pending: &[&str]| {
            SettledReply::of(10, tick, scene, pending.iter().map(|s| s.to_string()).collect()).settled
        };
        assert!(!of(Some(10), Some(11), &[]), "no tick has passed");
        assert!(!of(Some(11), Some(10), &[]), "the scene is the write's own tick");
        assert!(!of(Some(12), Some(11), &["objects"]), "a refresh is queued");
        assert!(of(Some(12), Some(11), &[]));
        assert!(of(Some(11), None, &[]), "no renderer seals scenes");
        assert!(!of(None, None, &[]), "no game state");
    }

    /// `head.testcard` takes `on` alone.
    #[test]
    fn head_testcard_params_take_on_alone() {
        let on: HeadTestcardParams = serde_json::from_value(serde_json::json!({"on": true})).unwrap();
        assert!(on.on);
        assert!(!serde_json::from_value::<HeadTestcardParams>(serde_json::json!({})).unwrap().on);
        assert!(serde_json::from_value::<HeadTestcardParams>(serde_json::json!({"of": true})).is_err());
    }

    /// `render.head`'s params: both angles or a reset alone; a seat
    /// within 0..4; angles finite.
    #[test]
    fn head_params_take_both_angles_or_a_reset_alone() {
        let params = HeadParams { yaw: Some(0.2), pitch: Some(-0.1), ..Default::default() };
        assert_eq!(
            params.check(),
            Ok(HeadRequest::Set { player: 0, yaw: 0.2, pitch: -0.1 })
        );
        let named = HeadParams {
            player: Some(2),
            yaw: Some(0.0),
            pitch: Some(0.0),
            reset: false,
        };
        assert_eq!(named.check(), Ok(HeadRequest::Set { player: 2, yaw: 0.0, pitch: 0.0 }));
        assert_eq!(HeadParams { reset: true, ..Default::default() }.check(), Ok(HeadRequest::Reset));
        assert_eq!(
            HeadParams::default().check(),
            Err("supply yaw and pitch (radians), or reset: true".to_owned())
        );
        assert_eq!(
            HeadParams { yaw: Some(0.1), pitch: Some(0.1), reset: true, ..Default::default() }
                .check(),
            Err("reset takes no other params".to_owned())
        );
        assert_eq!(
            HeadParams { player: Some(4), yaw: Some(0.1), pitch: Some(0.1), ..Default::default() }
                .check(),
            Err("player must be 0..4".to_owned())
        );
        assert_eq!(
            HeadParams { yaw: Some(f32::NAN), pitch: Some(0.1), ..Default::default() }.check(),
            Err("yaw must be finite".to_owned())
        );
        assert_eq!(
            HeadParams { yaw: Some(0.1), pitch: Some(f32::INFINITY), ..Default::default() }
                .check(),
            Err("pitch must be finite".to_owned())
        );
    }

    fn stage_view(key: &str) -> SceneViewRecord {
        SceneViewRecord {
            key: key.into(),
            ..Default::default()
        }
    }

    /// A stage with work in its views and no stage queued is named; one
    /// that drew, or had no work, is not; with no census of this frame
    /// nothing is.
    #[test]
    fn a_stage_with_work_and_nothing_drawn_is_stalled() {
        let game = SceneViewRecord {
            clusters: 14,
            instances: 9,
            decorators: 3,
            decorator_remainder: 1,
            light_layers: BTreeMap::from([("10".to_owned(), 2)]),
            fog: Some(SceneLateRecord {
                draws: true,
                items: 4,
                ..Default::default()
            }),
            water: Some(SceneLateRecord {
                draws: false,
                items: 4,
                ..Default::default()
            }),
            ..stage_view("game:0:0")
        };
        let first_person = SceneViewRecord {
            instances: 2,
            ..stage_view("first_person:0:0")
        };
        let views = [game, first_person];
        // The days-long bug: the sky and every object returned with
        // nothing drawn while the world drew.
        let mut counters = BTreeMap::from([
            (FRAME_STAGES_COUNTED.to_owned(), 1),
            (frame_stage_counter("world"), 1),
            (frame_stage_counter("decorators"), 1),
            (frame_stage_counter("lights"), 6),
            (frame_stage_counter("fog"), 1),
        ]);
        assert_eq!(
            stalled_stages(&views, &counters),
            ["objects", "first_person"]
        );
        counters.insert(frame_stage_counter("objects"), 2);
        counters.insert(frame_stage_counter("first_person"), 1);
        assert!(
            stalled_stages(&views, &counters).is_empty(),
            "the water's gate did not hold: no work"
        );
        counters.insert(frame_stage_counter("world"), 0);
        assert_eq!(stalled_stages(&views, &counters), ["world"]);
        counters.remove(FRAME_STAGES_COUNTED);
        assert!(
            stalled_stages(&views, &counters).is_empty(),
            "no census of this frame"
        );
        // A lone instance may be the player's own unit, and a decorator
        // the guest keeps is not the stage's.
        let quiet = [SceneViewRecord {
            instances: 1,
            decorators: 2,
            decorator_remainder: 2,
            ..stage_view("game:0:0")
        }];
        let counted = BTreeMap::from([(FRAME_STAGES_COUNTED.to_owned(), 1)]);
        assert!(stalled_stages(&quiet, &counted).is_empty());
    }

    #[test]
    fn a_stage_name_is_a_counter_name() {
        assert_eq!(
            frame_stage_counter("first_person"),
            "frame_stage_first_person"
        );
        assert_eq!(frame_stage_counter("post: glow"), "frame_stage_post__glow");
        assert_eq!(frame_stage_counter("fog fan"), "frame_stage_fog_fan");
    }

    #[test]
    fn a_draw_omits_depth_and_constants_when_absent() {
        let d = DrawRecord::default();
        let v = serde_json::to_value(&d).unwrap();
        assert!(v.get("depth_func").is_none());
        assert!(v.get("constants").is_none());
        assert!(v.get("vs").is_none());
        assert!(v.get("samples").is_none());
        assert_eq!(serde_json::from_value::<DrawRecord>(v).unwrap(), d);
    }

    #[test]
    fn a_draw_names_the_targets_its_stage_samples() {
        let d = DrawRecord { samples: vec!["Game(1)".into(), "Game(22)".into()], ..DrawRecord::default() };
        let v = serde_json::to_value(&d).unwrap();
        assert_eq!(v["samples"], serde_json::json!(["Game(1)", "Game(22)"]));
        assert_eq!(serde_json::from_value::<DrawRecord>(v).unwrap(), d);
    }

    #[test]
    fn depth_and_constants_round_trip_with_register_keys() {
        let d = DrawRecord {
            vs: "ShaderId(7)".into(),
            depth_func: Some("LessEqual".into()),
            constants: BTreeMap::from([(0, [1.0, 0.0, 0.0, 0.0]), (10, [320.0, -240.0, 1.0, 1.0])]),
            ..DrawRecord::default()
        };
        let v = serde_json::to_value(&d).unwrap();
        assert_eq!(v["constants"]["0"], serde_json::json!([1.0, 0.0, 0.0, 0.0]));
        assert_eq!(v["depth_func"], "LessEqual");
        let back: DrawRecord = serde_json::from_value(v).unwrap();
        assert_eq!(back, d);
    }

    #[test]
    fn constants_arm_as_a_register_list() {
        let p: FrameParams = serde_json::from_value(serde_json::json!({
            "arm": true,
            "draws": true,
            "constants": [0, 17],
        }))
        .unwrap();
        assert_eq!(p.constants, vec![0, 17]);
    }

    #[test]
    fn the_bar_is_max_channel_8_and_one_pixel_in_ten_thousand() {
        assert!(CompareReply::meets_bar(8, 1, 10_000));
        assert!(!CompareReply::meets_bar(9, 0, 10_000));
        assert!(!CompareReply::meets_bar(8, 2, 10_000));
        assert!(CompareReply::meets_bar(0, 0, 0));
        assert!(!CompareReply::meets_bar(0, 1, 9_999));
    }

    #[test]
    fn a_comparison_prints_first_as_null_and_parity_adds_the_tick() {
        let c = CompareReply {
            size: [4, 2],
            within_bar: true,
            ..Default::default()
        };
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["first"], Value::Null);
        assert!(v.get("diff").is_none());
        let p = ParityReply {
            tick: Some(90),
            compare: c.clone(),
        };
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["tick"], 90);
        assert_eq!(v["size"], serde_json::json!([4, 2]));
        assert_eq!(serde_json::from_value::<ParityReply>(v).unwrap(), p);
    }

    #[test]
    fn a_views_late_passes_print_only_when_they_ran() {
        let v = serde_json::to_value(SceneViewRecord::default()).unwrap();
        for absent in ["fog", "water", "post"] {
            assert!(v.get(absent).is_none(), "{absent}");
        }
        let r = SceneViewRecord {
            fog: Some(SceneLateRecord { draws: true, items: 9, materials: 2, parts: 7, drawn: true, kept: 2, device_words: 7 }),
            post: Some(ScenePostRecord { colour: true, colour_pass: true, effects: 1, ..Default::default() }),
            ..Default::default()
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["fog"]["kept"], 2);
        assert_eq!(v["post"]["effects"], 1);
        assert!(v.get("water").is_none());
        assert_eq!(serde_json::from_value::<SceneViewRecord>(v).unwrap(), r);
    }

    #[test]
    fn a_posts_entry_functions_print_their_indices_inputs_and_values() {
        let none = serde_json::to_value(ScenePostRecord::default()).unwrap();
        assert!(none.get("functions").is_none());
        let post = ScenePostRecord {
            screen_effects: 1,
            functions: vec![ScenePostFunction {
                entry: 0,
                datum: 0xe432_0212,
                indices: [3, u16::MAX],
                inputs: [0.5, 0.0],
                values: [0.25, 0.0],
            }],
            ..Default::default()
        };
        let v = serde_json::to_value(&post).unwrap();
        assert_eq!(v["functions"][0]["indices"], serde_json::json!([3, 65535]));
        assert_eq!(v["functions"][0]["values"], serde_json::json!([0.25, 0.0]));
        assert_eq!(serde_json::from_value::<ScenePostRecord>(v).unwrap(), post);
    }

    #[test]
    fn the_census_preserves_counts_and_frame_bounds_on_the_wire() {
        let uses = SceneUses { count: 3, first_frame: 2, last_frame: 7 };
        let reply = SceneReply {
            carried_checkpoint: Some(SceneCensusCheckpoint {
                present: 3000, sealed: true, inventory: None,
                counters: Some(BTreeMap::from([("scene_window_games".into(), 5)])),
            }),
            carried_activation: Some(SceneCensusActivation {
                map: "invented".into(), present: 2, frame: 2,
                counters: BTreeMap::from([("scene_readback".into(), 1)]),
            }),
            carried_census: Some(SceneCarriedCensus {
                frames: 10,
                game_frames: 8,
                targets: vec![SceneTargetUse {
                    width: 9, height: 7, format: 6, depth: false,
                    slot: "after_lights".into(), operation: "copy_from".into(), uses,
                }],
                reads: vec![SceneReadUse { slot: "outside".into(), kind: "mirror".into(), uses }],
            }),
            ..Default::default()
        };
        let v = serde_json::to_value(&reply).unwrap();
        let saved = &v["carried_checkpoint"];
        assert_eq!(saved["present"], 3000);
        assert_eq!(saved["counters"]["scene_window_games"], 5);
        assert!(saved.get("inventory").is_none());
        let census = &v["carried_census"];
        assert_eq!(census["targets"][0]["first_frame"], 2);
        assert_eq!(census["reads"][0]["last_frame"], 7);
        assert_eq!(census["reads"][0]["count"], 3);
        assert_eq!(serde_json::from_value::<SceneReply>(v).unwrap(), reply);
        let mut old = serde_json::to_value(SceneReply::default()).unwrap();
        assert!(old.get("carried_checkpoint").is_none());
        assert!(old.as_object_mut().unwrap().remove("carried_census").is_none());
        assert!(serde_json::from_value::<SceneReply>(old).unwrap().carried_census.is_none());
    }

    #[test]
    fn a_scenes_carried_part_prints_only_when_the_sink_recorded() {
        let v = serde_json::to_value(SceneReply::default()).unwrap();
        assert!(v.get("carried").is_none());
        let r = SceneReply {
            carried: Some(SceneCarried {
                slots: BTreeMap::from([("opaque".to_owned(), SceneOpCounts { draws: 3, binds: 1, ..Default::default() })]),
                side_targets: vec![SceneSideTarget {
                    aux: 0,
                    width: 256,
                    height: 256,
                    format: 6,
                    depth: false,
                    ops: BTreeMap::from([("after_lights".to_owned(), 2)]),
                }],
                readbacks: BTreeMap::from([("pixel_count".to_owned(), 4)]),
                readbacks_outside: BTreeMap::new(),
            }),
            ..Default::default()
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["carried"]["slots"]["opaque"]["draws"], 3);
        assert_eq!(v["carried"]["side_targets"][0]["ops"]["after_lights"], 2);
        assert_eq!(v["carried"]["readbacks"]["pixel_count"], 4);
        assert_eq!(serde_json::from_value::<SceneReply>(v).unwrap(), r);
    }

    #[test]
    fn render_object_gpu_data_round_trips_and_names_its_stage() {
        assert_eq!(object_stage::GPU, "gpu");
        let g = RenderObjectGpu {
            was_armed: true,
            draws: vec![RenderObjectGpuDraw {
                pass: "objects:view0:opaque".into(),
                outcome: "dropped".into(),
                reason: Some("object pipeline pending or invalid".into()),
                pixel_argb: Some([[0xff00_107f; 9], [0x8010_2020; 9]]),
                fitted_light: Some(true),
                ambient_fill: Some(false),
                ranges: vec![[0, 36]],
                ..Default::default()
            }],
        };
        let v = serde_json::to_value(&g).unwrap();
        assert_eq!(v["draws"][0]["ranges"][0][1], 36);
        assert_eq!(serde_json::from_value::<RenderObjectGpu>(v).unwrap(), g);
        let ok = serde_json::to_value(RenderObjectGpuDraw { outcome: "encoded".into(), ..Default::default() }).unwrap();
        assert!(ok.get("reason").is_none(), "no reason, no key");
        assert!(ok.get("pixel_argb").is_none());
        assert!(ok.get("fitted_light").is_none() && ok.get("ambient_fill").is_none());
    }

    #[test]
    fn render_object_takes_an_id_and_names_its_stages() {
        let p: RenderObjectParams = serde_json::from_value(serde_json::json!({"id": "0xe3d00161"})).unwrap();
        assert_eq!((p.id.as_str(), p.view), ("0xe3d00161", None));
        assert!(serde_json::from_value::<RenderObjectParams>(serde_json::json!({"id": "x", "views": 1})).is_err());
        let r = RenderObject {
            id: "scenery.e591027a".into(),
            outcome: "not_drawn".into(),
            stopped_at: Some(object_stage::OBJECT_LIST.into()),
            stages: vec![RenderObjectStage {
                stage: object_stage::OBJECT_LIST.into(),
                verdict: "fail".into(),
                detail: "no visible cluster references it".into(),
                data: serde_json::Value::Null,
            }],
            ..Default::default()
        };
        let v = serde_json::to_value(&r).unwrap();
        assert!(v["stages"][0].get("data").is_none(), "no data, no key");
        assert_eq!(serde_json::from_value::<RenderObject>(v).unwrap(), r);
    }

    #[test]
    fn params_take_their_defaults_and_refuse_strangers() {
        let s: SceneParams = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(!s.dump);
        let c: FrameCaptureParams = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(c, FrameCaptureParams::default());
        for (name, mode) in [("relight-on", CaptureLighting::RelightOn), ("relight-off", CaptureLighting::RelightOff)] {
            let p: FrameCaptureParams = serde_json::from_value(serde_json::json!({"lighting": name})).unwrap();
            assert_eq!(p.lighting, Some(mode));
            assert_eq!(serde_json::to_value(p).unwrap(), serde_json::json!({"lighting": name}));
        }
        assert!(serde_json::from_value::<FrameCaptureParams>(serde_json::json!({"tik": 3})).is_err());
        assert!(serde_json::from_value::<CompareParams>(serde_json::json!({"a": "x"})).is_err());
        let v = serde_json::to_value(CaptureReply::default()).unwrap();
        assert_eq!(v["scene_hash"], Value::Null, "null, not missing");
        assert!(v.get("pass").is_none());
    }

    #[test]
    fn view_params_are_checked() {
        let parse = |v: Value| serde_json::from_value::<ViewParams>(v).unwrap().check();
        assert_eq!(
            parse(serde_json::json!({"reset": true})),
            Ok(ViewRequest::Reset)
        );
        assert_eq!(
            parse(
                serde_json::json!({"eye": [1.0, 2.0, 3.0], "yaw": -1.0, "pitch": 0.5, "fov": 70.0})
            ),
            Ok(ViewRequest::Pose {
                eye: [1.0, 2.0, 3.0],
                yaw: (-1.0f32).rem_euclid(std::f32::consts::TAU),
                pitch: 0.5,
                fov: Some(70.0),
            })
        );
        assert!(matches!(
            parse(serde_json::json!({"eye": [0, 0, 0], "yaw": 0, "pitch": 0})),
            Ok(ViewRequest::Pose { fov: None, .. })
        ));
        for bad in [
            serde_json::json!({}),
            serde_json::json!({"reset": true, "yaw": 0}),
            serde_json::json!({"eye": [0, 0, 0], "yaw": 0}),
            serde_json::json!({"eye": [0, 0, 0], "pitch": 0}),
            serde_json::json!({"yaw": 0, "pitch": 0}),
            serde_json::json!({"eye": [0, 0, 0], "yaw": 0, "pitch": 1.6}),
            serde_json::json!({"eye": [0, 0, 0], "yaw": 0, "pitch": -1.6}),
            serde_json::json!({"eye": [0, 0, 0], "yaw": 0, "pitch": 0, "fov": 0.5}),
            serde_json::json!({"eye": [0, 0, 0], "yaw": 0, "pitch": 0, "fov": 151}),
        ] {
            assert!(parse(bad.clone()).is_err(), "{bad}");
        }
        let nan = ViewParams {
            eye: Some([f32::NAN, 0.0, 0.0]),
            yaw: Some(0.0),
            pitch: Some(0.0),
            ..Default::default()
        };
        assert!(nan.check().is_err());
        let inf = ViewParams {
            eye: Some([0.0; 3]),
            yaw: Some(f32::INFINITY),
            pitch: Some(0.0),
            ..Default::default()
        };
        assert!(inf.check().is_err());
        for unknown in [
            serde_json::json!({"eye": [0, 0], "yaw": 0, "pitch": 0}),
            serde_json::json!({"index": 0}),
        ] {
            assert!(serde_json::from_value::<ViewParams>(unknown).is_err());
        }
    }

    #[test]
    fn a_current_view_derives_yaw_and_pitch_from_its_forward() {
        use std::f32::consts::{FRAC_PI_2, PI, TAU};
        let at = |forward: [f32; 3]| CurrentView::looking([1.0, 2.0, 3.0], forward, 70.0).unwrap();
        assert_eq!((at([1.0, 0.0, 0.0]).yaw, at([1.0, 0.0, 0.0]).pitch), (0.0, 0.0));
        assert!((at([0.0, 1.0, 0.0]).yaw - FRAC_PI_2).abs() < 1e-6);
        assert!((at([-1.0, 0.0, 0.0]).yaw - PI).abs() < 1e-6);
        // Wrapped into 0..TAU, not -PI..PI.
        assert!((at([0.0, -1.0, 0.0]).yaw - 1.5 * PI).abs() < 1e-5);
        let down = at([2.0, 0.0, -2.0]);
        assert!((down.pitch + std::f32::consts::FRAC_PI_4).abs() < 1e-5, "length is ignored");
        // Straight up clamps to the limit instead of failing the check.
        assert_eq!(at([0.0, 0.0, 1.0]).pitch, ViewParams::PITCH_LIMIT);
        assert_eq!(at([0.0, 0.0, -1.0]).pitch, -ViewParams::PITCH_LIMIT);
        // A tiny negative heading must not round up to TAU.
        let tiny = at([1.0, -1e-9, 0.0]);
        assert!((0.0..TAU).contains(&tiny.yaw), "{}", tiny.yaw);
        assert_eq!(tiny.eye, [1.0, 2.0, 3.0]);
        assert!(!tiny.private);
        for bad in [[0.0; 3], [f32::NAN, 0.0, 0.0], [f32::INFINITY, 0.0, 0.0]] {
            assert!(CurrentView::looking([0.0; 3], bad, 70.0).is_none());
        }
        assert!(CurrentView::looking([f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], 70.0).is_none());
        assert!(CurrentView::looking([0.0; 3], [1.0, 0.0, 0.0], f32::NAN).is_none());
    }

    #[test]
    fn a_current_view_replays_through_render_view() {
        let view = CurrentView::looking([12.5, -3.0, 2.2], [0.3, -0.8, 0.2], 74.0).unwrap();
        let wire = serde_json::to_value(view).unwrap();
        assert!(wire.get("private").is_none(), "{wire}");
        // The reply's pose fields, as a client passes them on.
        let params: ViewParams = serde_json::from_value(serde_json::json!({
            "eye": wire["eye"], "yaw": wire["yaw"], "pitch": wire["pitch"], "fov": wire["fov"],
        }))
        .unwrap();
        assert_eq!(params, view.view_params());
        assert_eq!(
            params.check(),
            Ok(ViewRequest::Pose {
                eye: view.eye,
                yaw: view.yaw,
                pitch: view.pitch,
                fov: Some(74.0),
            })
        );
        let private = serde_json::to_value(CurrentView { private: true, ..view }).unwrap();
        assert_eq!(private["private"], true);
        assert!(serde_json::from_value::<CurrentView>(private).unwrap().private);
    }

    #[test]
    fn current_view_params_check_the_seat() {
        let parse = |v: Value| serde_json::from_value::<CurrentViewParams>(v);
        assert_eq!(parse(serde_json::json!({})).unwrap().check(), Ok(0));
        assert_eq!(parse(serde_json::json!({"seat": 3})).unwrap().check(), Ok(3));
        assert!(parse(serde_json::json!({"seat": 4})).unwrap().check().is_err());
        assert!(parse(serde_json::json!({"seat": -1})).is_err());
        assert!(parse(serde_json::json!({"player": 1})).is_err());
    }

    #[test]
    fn the_reflection_readouts_round_trip() {
        let p: RenderReflectionProbeParams = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(p, RenderReflectionProbeParams { view: 0, out: None });
        let p: RenderReflectionProbeParams = serde_json::from_value(serde_json::json!({"view": 1, "out": "/tmp/p.png"})).unwrap();
        assert_eq!((p.view, p.out.as_deref()), (1, Some("/tmp/p.png")));
        assert!(serde_json::from_value::<RenderReflectionProbeParams>(serde_json::json!({"face": 2})).is_err());
        let reply = RenderReflectionProbeReply { path: "/p.png".into(), width: 512, height: 384, face: 128, format: "Rgba8Unorm".into() };
        let back: RenderReflectionProbeReply = serde_json::from_value(serde_json::to_value(&reply).unwrap()).unwrap();
        assert_eq!(back, reply);
        let stats = ReflectionStats {
            probes: vec![ReflectionProbeStats { view: 0, centre: [1.0, 2.0, 3.0], faces_drawn: 8, whole: true, age_frames: 2, objects: 0, stage_draws: [("world".into(), 12)].into() }],
            marked_draws: MarkedDrawStats { probe: 5, mirror: 1, cube: 2 },
        };
        let v = serde_json::to_value(&stats).unwrap();
        assert_eq!(v["probes"][0]["faces_drawn"], 8);
        assert_eq!(v["probes"][0]["stage_draws"]["world"], 12);
        assert_eq!(v["marked_draws"]["probe"], 5);
        assert_eq!(serde_json::from_value::<ReflectionStats>(v).unwrap(), stats);
    }

    #[test]
    fn flycam_params_parse_and_check_the_speed() {
        let parse = |v: Value| serde_json::from_value::<FlycamParams>(v);
        let on = parse(serde_json::json!({"on": true, "speed": 2.5})).unwrap().check().unwrap();
        assert_eq!((on.on, on.speed), (Some(true), Some(2.5)));
        let read = parse(serde_json::json!({})).unwrap().check().unwrap();
        assert_eq!((read.on, read.speed), (None, None));
        assert!(parse(serde_json::json!({"on": false})).unwrap().check().is_ok());
        for speed in [0.0, -1.0, 51.0] {
            assert!(parse(serde_json::json!({"speed": speed})).unwrap().check().is_err(), "{speed}");
        }
        assert!(parse(serde_json::json!({"on": "yes"})).is_err());
        assert!(parse(serde_json::json!({"fast": true})).is_err());
    }

    #[test]
    fn render_target_takes_one_source() {
        let p = |v: serde_json::Value| serde_json::from_value::<RenderTargetParams>(v).unwrap();
        assert!(p(serde_json::json!({"engine_texture": 17})).check().is_ok());
        assert!(p(serde_json::json!({"target": "scene_colour", "stage": "layers", "nth": 2})).check().is_ok());
        assert!(p(serde_json::json!({})).check().is_err());
        assert!(p(serde_json::json!({"target": "scene_colour", "engine_texture": 17})).check().is_err());
        assert!(p(serde_json::json!({"target": "scene_colour", "nth": 1})).check().is_err());
        assert!(p(serde_json::json!({"engine_texture": 17, "stage": "layers"})).check().is_err());
        assert!(serde_json::from_value::<RenderTargetParams>(serde_json::json!({"layer": 3})).is_err());
    }
}

#[cfg(test)]
mod view_tests {
    use super::*;

    fn pose(fov: Option<f32>) -> ViewParams {
        ViewParams { eye: Some([0.0; 3]), yaw: Some(0.0), pitch: Some(0.0), fov, ..Default::default() }
    }

    #[test]
    fn a_lens_in_radians_is_refused_by_name() {
        let e = pose(Some(1.22)).check().unwrap_err();
        assert!(e.contains("degrees") && e.contains("radians") && e.contains("70"), "{e}");
        assert!(matches!(pose(Some(70.0)).check(), Ok(ViewRequest::Pose { fov: Some(70.0), .. })));
        assert!(matches!(pose(None).check(), Ok(ViewRequest::Pose { fov: None, .. })));
        assert!(pose(Some(200.0)).check().is_err());
    }
}
