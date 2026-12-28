//! The VR session's tuning: the numbers that shape how VR feels and where its
//! HUD stands, as data the `content/vr` package's `vr-tuning` item sets
//! (docs/extensions/game/vr-head-look.md, "Tuning is content").
//!
//! The defaults are the shipped values; a package that names none changes
//! nothing. Every field shapes one player's input or what that player sees
//! (the hand-aim feel shapes the aim the player's own input carries; the rest
//! is rendering and the headset), and none is read by the simulation, so the
//! item has client scope and peers may differ. The one exception is
//! [`GruntThrow`]: its throw numbers decide where a thrown body goes, are read
//! by the carrying player's glue alone, and want one package across a match. The loader
//! (`game::vr_tuning_package`) installs a read with [`set`] at a map load and
//! on a live edit; readers call [`get`] where they use a value, so a changed
//! value reaches them at their next read.
//!
//! Plain data, here so the renderer, the input crate and the VR extension share
//! one type without depending on each other.

use std::sync::RwLock;

use serde::{Deserialize, Serialize};

pub mod controls;
pub mod pacing;
pub use controls::Controls;
pub use pacing::Pacing;

/// The first and only `vr-tuning` format.
pub const FORMAT: u32 = 1;

/// Every tunable of the VR session.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VrTuning {
    /// [`FORMAT`].
    pub format: u32,
    pub hud: Hud,
    pub rest: Rest,
    pub scope: Scope,
    pub sight: Sight,
    pub hand_aim: HandAim,
    pub snap: Snap,
    pub limits: Limits,
    pub haptics: Haptics,
    pub bench: Bench,
    pub chase_look: ChaseLook,
    pub eye_height: EyeHeight,
    pub hand_pose: HandPose,
    pub arm_ik: ArmIk,
    pub own_body: OwnBody,
    pub cull: Cull,
    pub grunt_throw: GruntThrow,
    pub middle_finger: MiddleFinger,
    pub menu: Menu,
    pub stream: Stream,
    pub pacing: Pacing,
    pub controls: Controls,
}

impl Default for VrTuning {
    fn default() -> Self {
        Self {
            format: FORMAT,
            hud: Hud::default(),
            rest: Rest::default(),
            scope: Scope::default(),
            sight: Sight::default(),
            hand_aim: HandAim::default(),
            snap: Snap::default(),
            limits: Limits::default(),
            haptics: Haptics::default(),
            bench: Bench::default(),
            chase_look: ChaseLook::default(),
            eye_height: EyeHeight::default(),
            hand_pose: HandPose::default(),
            arm_ik: ArmIk::default(),
            own_body: OwnBody::default(),
            cull: Cull::default(),
            grunt_throw: GruntThrow::default(),
            middle_finger: MiddleFinger::default(),
            menu: Menu::default(),
            stream: Stream::default(),
            pacing: Pacing::default(),
            controls: Controls::default(),
        }
    }
}

impl VrTuning {
    /// Reads one `vr-tuning` item's text: every field known by YAML path, a
    /// field left out keeps its default, and the numbers are finite and
    /// positive where a zero or a negative would divide or invert a reader.
    pub fn parse(text: &str) -> Result<Self, String> {
        let t: Self = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        t.check()?;
        Ok(t)
    }

    /// Whether the values are ones the readers can run on.
    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("format {} is not {FORMAT}", self.format));
        }
        self.pacing.check()?;
        let a = &self.hand_aim;
        let s = &self.snap;
        let positive = [
            ("hud.distance_m", self.hud.distance_m),
            ("hud.width_deg", self.hud.width_deg),
            ("hud.height_deg", self.hud.height_deg),
            ("hud.alpha_gain", self.hud.alpha_gain),
            ("rest.dwell_s", self.rest.dwell_s),
            ("rest.still_mps", self.rest.still_mps),
            ("rest.still_dps", self.rest.still_dps),
            ("rest.raise_dps", self.rest.raise_dps),
            ("rest.leave_mps", self.rest.leave_mps),
            ("rest.blend_s", self.rest.blend_s),
            ("hud.layer_fov_deg", self.hud.layer_fov_deg),
            ("hud.layer_distance_m", self.hud.layer_distance_m),
            ("scope.ring_deg", self.scope.ring_deg),
            ("scope.feather", self.scope.feather),
            ("sight.align_full_deg", self.sight.align_full_deg),
            ("sight.align_zero_deg", self.sight.align_zero_deg),
            ("sight.lens_scale", self.sight.lens_scale),
            ("hand_aim.converge_tau", a.converge_tau),
            ("hand_aim.jump_ratio", a.jump_ratio),
            ("hand_aim.jump_tau", a.jump_tau),
            ("hand_aim.zoom_release_tau", a.zoom_release_tau),
            ("hand_aim.min_cutoff", a.min_cutoff),
            ("hand_aim.d_cutoff", a.d_cutoff),
            ("hand_aim.zoom_gain_min", a.zoom_gain_min),
            ("hand_aim.zoom_gain_max", a.zoom_gain_max),
            ("hand_aim.two_hand_min_barrel_m", a.two_hand_min_barrel_m),
            ("hand_aim.fore_grip_in_m", a.fore_grip_in_m),
            ("hand_aim.fore_grip_out_m", a.fore_grip_out_m),
            ("hand_aim.fore_min_ahead_m", a.fore_min_ahead_m),
            ("hand_aim.fore_fade_m", a.fore_fade_m),
            ("snap.cone_deg", s.cone_deg),
            ("snap.friction_relax", s.friction_relax),
            ("snap.time_constant", s.time_constant),
            ("haptics.min_freq", self.haptics.min_freq),
            ("haptics.max_freq", self.haptics.max_freq),
            ("bench.ipd_m", self.bench.ipd_m),
            ("eye_height.below_m", self.eye_height.below_m),
            ("eye_height.above_m", self.eye_height.above_m),
            ("arm_ik.two_hand_span", self.arm_ik.two_hand_span),
            ("arm_ik.layer_settle_s", self.arm_ik.layer_settle_s),
            ("arm_ik.layer_max", self.arm_ik.layer_max),
            ("arm_ik.gun_layer_max_deg", self.arm_ik.gun_layer_max_deg),
            ("cull.latency_ms", self.cull.latency_ms),
            ("cull.floor_deg", self.cull.floor_deg),
            ("cull.ceiling_deg", self.cull.ceiling_deg),
            ("grunt_throw.cap_mps", self.grunt_throw.cap_mps),
            ("grunt_throw.gain", self.grunt_throw.gain),
            ("menu.distance_m", self.menu.distance_m),
            ("menu.width_m", self.menu.width_m),
            ("menu.ray_width_m", self.menu.ray_width_m),
            ("menu.dot_m", self.menu.dot_m),
            ("menu.cursor_deg", self.menu.cursor_deg),
            ("menu.fast_dps", self.menu.fast_dps),
            ("menu.resume_deg", self.menu.resume_deg),
            ("menu.stick_threshold", self.menu.stick_threshold),
            ("menu.trigger_press", self.menu.trigger_press),
            ("menu.follow_delay_s", self.menu.follow_delay_s),
            ("menu.follow_glide_s", self.menu.follow_glide_s),
            ("menu.follow_view_deg", self.menu.follow_view_deg),
            ("menu.cinema_distance_m", self.menu.cinema_distance_m),
            ("menu.cinema_width_m", self.menu.cinema_width_m),
        ];
        for (name, v) in positive {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("{name} must be a number above 0, not {v}"));
            }
        }
        for (name, v) in [("hud.width_deg", self.hud.width_deg), ("hud.height_deg", self.hud.height_deg)] {
            if v >= 180.0 {
                return Err(format!("{name} must be under 180, not {v}"));
            }
        }
        if !(self.rest.waist_below_head_m.is_finite() && self.rest.waist_below_head_m > 0.0 && self.rest.raise_above_waist_m.is_finite()) {
            return Err("rest.waist_below_head_m must be above 0 and rest.raise_above_waist_m a number".into());
        }
        if self.rest.leave_mps < self.rest.still_mps {
            return Err("rest.leave_mps is below rest.still_mps".into());
        }
        if self.hud.layer_fov_deg >= 180.0 {
            return Err(format!("hud.layer_fov_deg must be under 180, not {}", self.hud.layer_fov_deg));
        }
        if self.sight.align_full_deg >= self.sight.align_zero_deg {
            return Err("sight.align_full_deg is not below align_zero_deg".into());
        }
        if self.sight.lens_scale > 1.0 {
            return Err(format!("sight.lens_scale must be at most 1, not {}", self.sight.lens_scale));
        }
        if !(0.0..1.0).contains(&self.sight.min_iris) {
            return Err(format!("sight.min_iris must be in 0..1, not {}", self.sight.min_iris));
        }
        if !(0.0..1.0).contains(&a.turn_dead) {
            return Err(format!("hand_aim.turn_dead must be in 0..1, not {}", a.turn_dead));
        }
        if !(-1.0..=1.0).contains(&self.eye_height.lift_m) {
            return Err(format!("eye_height.lift_m must be in -1..1, not {}", self.eye_height.lift_m));
        }
        if a.zoom_gain_min > a.zoom_gain_max {
            return Err("hand_aim.zoom_gain_min is above zoom_gain_max".into());
        }
        if a.fore_grip_in_m >= a.fore_grip_out_m {
            return Err("hand_aim.fore_grip_in_m is not below fore_grip_out_m".into());
        }
        if !(a.beta.is_finite() && a.beta >= 0.0) {
            return Err(format!("hand_aim.beta must be 0 or more, not {}", a.beta));
        }
        if self.cull.floor_deg > self.cull.ceiling_deg {
            return Err("cull.floor_deg is above ceiling_deg".into());
        }
        if self.cull.ceiling_deg >= 60.0 {
            return Err(format!("cull.ceiling_deg must be under 60, not {}", self.cull.ceiling_deg));
        }
        if self.haptics.min_freq > self.haptics.max_freq {
            return Err("haptics.min_freq is above max_freq".into());
        }
        let g = &self.grunt_throw;
        let non_negative = [
            ("grunt_throw.spin_gain", g.spin_gain),
            ("grunt_throw.spin_cap", g.spin_cap),
            ("grunt_throw.assist_cone_deg", g.assist_cone_deg),
            ("grunt_throw.assist_max_deg", g.assist_max_deg),
            ("grunt_throw.assist_range_m", g.assist_range_m),
        ];
        for (name, v) in non_negative {
            if !(v.is_finite() && v >= 0.0) {
                return Err(format!("{name} must be 0 or more, not {v}"));
            }
        }
        for (name, v) in [
            ("grunt_throw.assist_strength", g.assist_strength),
            ("grunt_throw.pulse_grab", g.pulse_grab),
            ("grunt_throw.pulse_release", g.pulse_release),
        ] {
            if !(0.0..=1.0).contains(&v) {
                return Err(format!("{name} must be in 0..1, not {v}"));
            }
        }
        if g.assist_cone_deg >= 90.0 {
            return Err(format!("grunt_throw.assist_cone_deg must be under 90, not {}", g.assist_cone_deg));
        }
        let f = &self.middle_finger;
        for (name, v) in [
            ("middle_finger.hold_s", f.hold_s),
            ("middle_finger.blend_in_s", f.blend_in_s),
            ("middle_finger.blend_out_s", f.blend_out_s),
            ("middle_finger.range_wu", f.range_wu),
            ("middle_finger.view_deg", f.view_deg),
        ] {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("{name} must be above 0, not {v}"));
            }
        }
        for (name, v) in [
            ("middle_finger.grip_max", f.grip_max),
            ("middle_finger.trigger_min", f.trigger_min),
            ("middle_finger.stick_min", f.stick_min),
        ] {
            if !(v.is_finite() && v > 0.0 && v <= 1.0) {
                return Err(format!("{name} must be in 0..1, not {v}"));
            }
        }
        if f.view_deg > 180.0 {
            return Err(format!("middle_finger.view_deg must be at most 180, not {}", f.view_deg));
        }
        for (name, value) in [("smooth_ms", self.menu.smooth_ms), ("press_hold_ms", self.menu.press_hold_ms)] {
            if !(0.0..=1000.0).contains(&value) {
                return Err(format!("menu.{name} must be in 0..1000"));
            }
        }
        if self.menu.cursor_deg >= 180.0 || self.menu.resume_deg >= 90.0 || self.menu.stick_threshold > 1.0 {
            return Err("menu.cursor_deg must be below 180, resume_deg below 90 and stick_threshold at most 1".into());
        }
        if !self.menu.drop_m.is_finite() {
            return Err(format!("menu.drop_m must be a number, not {}", self.menu.drop_m));
        }
        if self.menu.trigger_release <= 0.0
            || !self.menu.trigger_release.is_finite()
            || self.menu.trigger_release >= self.menu.trigger_press
            || self.menu.trigger_press > 1.0
        {
            return Err("menu.trigger_release must be above 0 and below trigger_press, which is at most 1".into());
        }
        if !(Stream::MIN_RENDER_SCALE..=Stream::MAX_RENDER_SCALE).contains(&self.stream.render_scale) {
            return Err(format!(
                "stream.render_scale must be in {}..{}, not {}",
                Stream::MIN_RENDER_SCALE,
                Stream::MAX_RENDER_SCALE,
                self.stream.render_scale
            ));
        }
        if !self.stream.overscan_deg.is_finite() || !(0.0..=Stream::MAX_OVERSCAN_DEG).contains(&self.stream.overscan_deg) {
            return Err(format!("stream.overscan_deg must be in 0..{}, not {}", Stream::MAX_OVERSCAN_DEG, self.stream.overscan_deg));
        }
        let st = &self.stream;
        if !st.inset_deg.is_finite() || !(Stream::MIN_INSET_DEG..=Stream::MAX_INSET_DEG).contains(&st.inset_deg) {
            return Err(format!("stream.inset_deg must be in {}..{}, not {}", Stream::MIN_INSET_DEG, Stream::MAX_INSET_DEG, st.inset_deg));
        }
        for (name, v) in [("inset_ppd", st.inset_ppd), ("periphery_ppd", st.periphery_ppd)] {
            if !v.is_finite() || !(Stream::MIN_PPD..=Stream::MAX_PPD).contains(&v) {
                return Err(format!("stream.{name} must be in {}..{}, not {v}", Stream::MIN_PPD, Stream::MAX_PPD));
            }
        }
        if !(Stream::MIN_RENDER_SCALE..=Stream::MAX_RENDER_SCALE).contains(&st.periphery_scale) {
            return Err(format!(
                "stream.periphery_scale must be in {}..{}, not {}",
                Stream::MIN_RENDER_SCALE,
                Stream::MAX_RENDER_SCALE,
                st.periphery_scale
            ));
        }
        if !st.inset_feather.is_finite() || !(0.0..=Stream::MAX_INSET_FEATHER).contains(&st.inset_feather) {
            return Err(format!("stream.inset_feather must be in 0..{}, not {}", Stream::MAX_INSET_FEATHER, st.inset_feather));
        }
        for (axis, name) in ["width", "height"].into_iter().enumerate() {
            let cap = self.stream.eye_cap[axis];
            if !(Stream::MIN_EYE_CAP[axis]..=Stream::MAX_EYE_CAP[axis]).contains(&cap) {
                return Err(format!(
                    "stream.eye_cap {name} must be in {}..{}, not {cap}",
                    Stream::MIN_EYE_CAP[axis],
                    Stream::MAX_EYE_CAP[axis]
                ));
            }
        }
        self.arm_ik.check()?;
        self.own_body.check()
    }
}

/// The eye stream's draw size (docs/extensions/game/vr-head-look.md,
/// "Foveated encoding", "Frame rate"). The encoded eye is set by the VR
/// Resolution setting; this is how much larger each eye is drawn than it
/// is encoded.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Stream {
    /// Drawn pixels per encoded pixel on each axis. 1 draws the encoded
    /// size and sends it unwarped; above 1 draws larger and squeezes the
    /// edges into the encoded eye (`gfx::foveation`), which raises the
    /// centre's sharpness and the GPU's time by the square of the number
    /// (1.4 is about twice the pixels). The default is 1.4, the
    /// reference scale (`gfx::foveation::RENDER_SCALE`); 1.8 is the most
    /// the stock warp closes at, and sharper centres cost draw time by
    /// the square (docs/extensions/game/notes/2026-12-07-vr-centre-sharpness.md;
    /// `gfx::foveation::scale_for_budget` gives the largest that fits a
    /// 72 Hz frame).
    pub render_scale: f32,
    /// The margin drawn around each eye past the headset's field of view,
    /// in degrees on every side: the picture is shown 100 to 150 ms after
    /// its pose, and a head turning at 80 to 100 degrees a second moves
    /// that far, so the margin keeps the picture's edge outside the view.
    /// It costs encoded resolution (the encoded eye is capped:
    /// `eye_cap`). `vr.projection.set` overrides it for a session.
    pub overscan_deg: f32,
    /// The largest encoded eye, width and height in pixels at VR
    /// Resolution 100; the row's percentage scales it (125 by default).
    /// The recommended extent grown by the margin is fitted inside it,
    /// aspect kept. The two eyes side by side are twice the width, which
    /// the headset's decoder must take (`codec.c`'s `MAX_W`).
    pub eye_cap: [u32; 2],
    /// How each eye is drawn for the stream ([`Foveation`]): one wide view
    /// warped to the encoded size, or a wide periphery and a sharp centre
    /// inset packed into one frame (docs/extensions/game/vr-head-look.md,
    /// "Inset foveation"). `render_scale` and `eye_cap` size `warp`; the
    /// `inset_*` and `periphery_*` values size `inset`.
    pub foveation: Foveation,
    /// The centre inset's field of view, degrees across and up, centred on
    /// the eye's forward axis and kept inside the headset's own field.
    pub inset_deg: f32,
    /// The inset's sharpness at its centre, pixels a degree, at the
    /// default VR Resolution (125); the row scales it.
    pub inset_ppd: f32,
    /// The periphery's sharpness where the inset ends (the least sharp
    /// part of the periphery that shows), pixels a degree, at the default
    /// VR Resolution; the row scales it. The planar view is sharper
    /// further out.
    pub periphery_ppd: f32,
    /// The periphery's drawn pixels over encoded pixels on each axis: the
    /// stock warp (`gfx::foveation`) squeezes its edges, which need no
    /// more than the centre. 1 sends it unwarped.
    pub periphery_scale: f32,
    /// The band over which the inset blends into the periphery, a fraction
    /// of the inset's half-width in from its edge.
    pub inset_feather: f32,
    /// Encode the eye stream as HEVC Main10 (P010 from the GPU pass),
    /// which the headset decodes to a 10-bit surface: the foveation warp's
    /// smooth ramps (dark scenes, sky) keep four times the steps 8-bit
    /// limited range has. A Mac whose encoder refuses Main10 logs once and
    /// streams 8-bit; so does a headset whose decoder fails Main10
    /// (`ship/platform/quest/README.md`). Switching it live restarts the
    /// encoder, whose first picture is a key.
    pub ten_bit: bool,
}

/// How the stream's eyes are drawn (`stream.foveation`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Foveation {
    /// One wide planar view per eye at the centre's density, squeezed to
    /// the encoded size by the separable warp (`stream.render_scale`).
    Warp,
    /// Two views per eye from the same pose: the periphery (the whole
    /// field and margin, low density, warped) and the centre inset (high
    /// density, sent one to one); the headset lays the inset over the
    /// periphery's centre with a feathered edge.
    #[default]
    Inset,
}

impl Stream {
    /// The smallest scale (the encoded size) and the largest the warp can
    /// close its curve at (`gfx::foveation::Axis::new`).
    pub const MIN_RENDER_SCALE: f32 = 1.0;
    /// The stock warp (`CENTRE` 0.4, `EDGE_RATIO` 4) cannot close its curve
    /// above 1 / 0.55 = 1.818.
    pub const MAX_RENDER_SCALE: f32 = 1.8;
    /// The widest margin (`xr_projection::MAX_OVERSCAN_DEGREES`).
    pub const MAX_OVERSCAN_DEG: f32 = 30.0;
    /// The eye cap's bounds, width then height: the smallest a stream is
    /// worth, and the largest at which two eyes at VR Resolution 125 (the
    /// row's top choice) stay inside the decoder's 8192 width and HEVC
    /// level 6.2's 35.65 million luma samples (`codec.c`).
    pub const MIN_EYE_CAP: [u32; 2] = [256, 256];
    pub const MAX_EYE_CAP: [u32; 2] = [3276, 3440];
    /// The inset's field of view bounds, degrees.
    pub const MIN_INSET_DEG: f32 = 10.0;
    pub const MAX_INSET_DEG: f32 = 90.0;
    /// Pixel density bounds for the inset and the periphery, pixels a
    /// degree.
    pub const MIN_PPD: f32 = 2.0;
    pub const MAX_PPD: f32 = 40.0;
    /// The feather's largest value, a fraction of the inset's half-width.
    pub const MAX_INSET_FEATHER: f32 = 0.5;
}

impl Default for Stream {
    fn default() -> Self {
        Self {
            render_scale: 1.4,
            overscan_deg: 20.0,
            eye_cap: [2064, 2304],
            foveation: Foveation::Inset,
            inset_deg: 40.0,
            inset_ppd: 18.0,
            periphery_ppd: 8.0,
            periphery_scale: 1.8,
            inset_feather: 0.15,
            ten_bit: true,
        }
    }
}

/// The menu panel: in VR a menu (the main menu, Pause, a dialog) is a flat
/// panel standing in the world where the head looked when the menu opened,
/// showing the menu frame, with a laser pointer from a controller
/// (`game_vr::menu_panel`, docs/extensions/game/vr-menu-panel.md).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Menu {
    /// The main menu is a panel like Pause. Off, the main menu draws in the
    /// tracked eyes, head-locked.
    pub panel: bool,
    /// Metres ahead of the head, along its level heading, the panel stands.
    pub distance_m: f32,
    /// The panel's width, metres; its height follows the frame's aspect.
    pub width_m: f32,
    /// Metres the panel's centre stands below the head's eye height.
    pub drop_m: f32,
    /// The laser comes from the left controller (a left-handed player); the
    /// right otherwise.
    pub dominant_left: bool,
    /// The laser's thickness, metres.
    pub ray_width_m: f32,
    /// Fallback disc diameter in metres for clients without cursor art.
    pub dot_m: f32,
    /// Apparent diameter of the cursor motif at the panel.
    pub cursor_deg: f32,
    /// Time constant at rest, and angular speed at which smoothing stops.
    pub smooth_ms: f32,
    pub fast_dps: f32,
    /// Maximum freeze during a partial squeeze, before a full press.
    pub press_hold_ms: f32,
    /// Hand travel to reclaim hover from the left stick, and its dead zone.
    pub resume_deg: f32,
    pub stick_threshold: f32,
    /// The trigger value that clicks, and the one it releases at.
    pub trigger_press: f32,
    pub trigger_release: f32,
    /// Seconds the panel (or the cutscene screen) may stay out of view
    /// before it glides back in front of the head.
    pub follow_delay_s: f32,
    /// Seconds the glide back takes, eased at both ends.
    pub follow_glide_s: f32,
    /// The panel counts as in view while its centre is within this many
    /// degrees of where the head faces.
    pub follow_view_deg: f32,
    /// A cutscene's screen: metres ahead of the head at eye height, and its
    /// width (the height follows the frame's aspect).
    pub cinema_distance_m: f32,
    pub cinema_width_m: f32,
}

impl Default for Menu {
    fn default() -> Self {
        Self {
            panel: true,
            distance_m: 2.0,
            width_m: 1.6,
            drop_m: 0.0,
            dominant_left: false,
            ray_width_m: 0.004,
            dot_m: 0.025,
            cursor_deg: 0.8,
            smooth_ms: 40.0,
            fast_dps: 60.0,
            press_hold_ms: 90.0,
            resume_deg: 0.65,
            stick_threshold: 0.35,
            trigger_press: 0.6,
            trigger_release: 0.4,
            follow_delay_s: 1.5,
            follow_glide_s: 0.4,
            follow_view_deg: 35.0,
            cinema_distance_m: 3.0,
            cinema_width_m: 5.0,
        }
    }
}

/// The first-person arms posed from the tracked hands
/// (`native_render::hand_pose::arms`): two-bone IK from a shoulder the head
/// sets to the hand, with the retail animation layered on. World units
/// (10 ft) unless named; frames are (forward, out, up), `out` away from the
/// body's midline on each side.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ArmIk {
    /// Pose the arms by IK. Off: the shoulders and upper arms are hidden
    /// and the forearms ride the gun rigidly.
    pub enabled: bool,
    /// Each shoulder in the head's levelled (yaw only) frame.
    pub shoulder_in_head: [f32; 3],
    /// How far behind the eye plane a shoulder is kept, whatever the head's
    /// pitch, so a shoulder never stands in view.
    pub shoulder_behind_eye: f32,
    /// The elbow's pole in the levelled body frame: down, out and a little back.
    pub elbow_pole: [f32; 3],
    /// How much the pole turns toward the hand's own down (0: the body pole only, 1: the hand's).
    pub pole_bias: f32,
    /// The share of the arm's full length a solved arm reaches (below 1 keeps the elbow from locking).
    pub max_reach: f32,
    /// How far the bones may lengthen (a factor, 1 or more) before an
    /// out-of-reach hand is pulled back toward the shoulder.
    pub stretch_max: f32,
    /// The retail left hand within this of the right hand marks a two-handed
    /// hold: the off hand goes to the fore-grip.
    pub two_hand_span: f32,
    /// A tracked left controller within this of the fore-grip takes it;
    /// farther, the left hand follows the controller.
    pub fore_grip_reach: f32,
    /// The wrist of a free (gunless) hand from the controller's grip, in the
    /// controller's frame.
    pub wrist_from_grip: [f32; 3],
    /// A free hand's turn at its controller, degrees about the hand's
    /// forward, left and up (the left hand's; the right mirrors it).
    pub free_hand_turn_deg: [f32; 3],
    /// The share of the retail weapon's own motion (recoil, melee, switch) laid onto the tracked gun.
    pub gun_layer: f32,
    /// The share of the retail off hand's own motion (grenade throw, melee) laid onto a free hand.
    pub hand_layer: f32,
    /// Seconds the layers' rest pose takes to follow the retail pose: a
    /// motion shorter than this shows, a held pose fades out.
    pub layer_settle_s: f32,
    /// The farthest a layer moves the hand or gun from the tracked pose.
    pub layer_max: f32,
    /// The most the gun's layer turns the gun off the tracked hand, degrees:
    /// a recoil kicks it, but its barrel stays near the aim.
    pub gun_layer_max_deg: f32,
    /// The body heading the shoulders and the elbow pole hang from: it
    /// stays while the head turns less than this either side of it.
    pub heading_dead_deg: f32,
    /// How fast the heading turns after a head that left the dead zone.
    pub heading_rate_dps: f32,
    /// The farthest the heading lags the head: past it the heading is
    /// carried along at once.
    pub heading_max_lag_deg: f32,
    /// The share of the turn from the head's yaw toward the tracked hands'
    /// midpoint the heading aims at (0: the head alone).
    pub hand_lean: f32,
    /// The hands' midpoint nearer the head than this, across the floor,
    /// gives no lean.
    pub hand_lean_min: f32,
    /// What the elbow pole adds (forward, out, up, in the body frame) for a
    /// hand raised above its shoulder by the arm's length.
    pub pole_raised: [f32; 3],
    /// And for a hand an arm's length across the body's midline.
    pub pole_across: [f32; 3],
    /// And for a hand an arm's length behind the shoulder.
    pub pole_behind: [f32; 3],
    /// Seconds the drawn pole takes to follow the wanted one.
    pub pole_smooth_s: f32,
    /// The fastest the drawn pole turns, so the elbow never flips in a frame.
    pub pole_max_dps: f32,
    /// The share of the arm's reach past which the shoulder starts to move
    /// toward the hand.
    pub reach_shift_from: f32,
    /// How far the shoulder moves toward the hand at full reach.
    pub reach_forward: f32,
    /// And how far it rises.
    pub reach_raise: f32,
    /// The share of the hand's twist about the forearm the forearm takes.
    pub forearm_twist: f32,
    /// The share of the stretch range (1 to `stretch_max`) past which the
    /// upper arm starts to fade.
    pub fade_stretch_from: f32,
    /// How far behind the shoulder's plane the hand fades the upper arm out.
    pub fade_behind: f32,
    /// The wanted pole turning faster than this starts to fade the upper arm.
    pub fade_pole_from_dps: f32,
    /// And at this it is gone.
    pub fade_pole_to_dps: f32,
    /// Seconds a faded upper arm takes to come back.
    pub fade_in_s: f32,
    /// Seconds a poor pose takes to fade it.
    pub fade_out_s: f32,
    /// A confidence below this collapses the upper arm outright.
    pub collapse_below: f32,
    /// Draw the upper arms. Off: they collapse at once, as for a poor
    /// pose, leaving the forearms and hands.
    pub upper_arm: bool,
}

impl Default for ArmIk {
    fn default() -> Self {
        Self {
            enabled: true,
            shoulder_in_head: [-0.03, 0.065, -0.085],
            shoulder_behind_eye: 0.02,
            elbow_pole: [-0.2, 0.6, -1.0],
            pole_bias: 0.3,
            max_reach: 0.995,
            stretch_max: 1.1,
            two_hand_span: 0.18,
            fore_grip_reach: 0.06,
            wrist_from_grip: [-0.025, 0.0, 0.0],
            free_hand_turn_deg: [90.0, 40.0, 0.0],
            gun_layer: 0.6,
            hand_layer: 1.0,
            layer_settle_s: 0.6,
            layer_max: 0.08,
            gun_layer_max_deg: 3.0,
            heading_dead_deg: 20.0,
            heading_rate_dps: 240.0,
            heading_max_lag_deg: 50.0,
            hand_lean: 0.3,
            hand_lean_min: 0.05,
            pole_raised: [0.2, 0.8, 0.4],
            pole_across: [0.5, 0.0, -0.2],
            pole_behind: [-0.6, 0.5, 0.2],
            pole_smooth_s: 0.06,
            pole_max_dps: 540.0,
            reach_shift_from: 0.85,
            reach_forward: 0.015,
            reach_raise: 0.008,
            forearm_twist: 0.5,
            fade_stretch_from: 0.5,
            fade_behind: 0.03,
            fade_pole_from_dps: 360.0,
            fade_pole_to_dps: 900.0,
            fade_in_s: 0.25,
            fade_out_s: 0.05,
            collapse_below: 0.1,
            upper_arm: true,
        }
    }
}

impl ArmIk {
    fn check(&self) -> Result<(), String> {
        let unit = [
            ("arm_ik.pole_bias", self.pole_bias),
            ("arm_ik.gun_layer", self.gun_layer),
            ("arm_ik.hand_layer", self.hand_layer),
            ("arm_ik.hand_lean", self.hand_lean),
            ("arm_ik.reach_shift_from", self.reach_shift_from),
            ("arm_ik.forearm_twist", self.forearm_twist),
            ("arm_ik.fade_stretch_from", self.fade_stretch_from),
            ("arm_ik.collapse_below", self.collapse_below),
        ];
        for (name, v) in unit {
            if !(0.0..=1.0).contains(&v) {
                return Err(format!("{name} must be in 0..1, not {v}"));
            }
        }
        if !(self.max_reach > 0.0 && self.max_reach <= 1.0) {
            return Err(format!("arm_ik.max_reach must be above 0 and at most 1, not {}", self.max_reach));
        }
        if !(self.stretch_max >= 1.0 && self.stretch_max.is_finite()) {
            return Err(format!("arm_ik.stretch_max must be 1 or more, not {}", self.stretch_max));
        }
        if !(self.shoulder_behind_eye >= 0.0 && self.fore_grip_reach >= 0.0) {
            return Err("arm_ik.shoulder_behind_eye and fore_grip_reach must be 0 or more".into());
        }
        let vectors = [self.shoulder_in_head, self.elbow_pole, self.wrist_from_grip, self.pole_raised, self.pole_across, self.pole_behind];
        if !vectors.iter().flatten().all(|v| v.is_finite()) {
            return Err("arm_ik's points must be numbers".into());
        }
        let positive = [
            ("arm_ik.heading_rate_dps", self.heading_rate_dps),
            ("arm_ik.pole_smooth_s", self.pole_smooth_s),
            ("arm_ik.pole_max_dps", self.pole_max_dps),
            ("arm_ik.fade_behind", self.fade_behind),
            ("arm_ik.fade_in_s", self.fade_in_s),
            ("arm_ik.fade_out_s", self.fade_out_s),
        ];
        for (name, v) in positive {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("{name} must be a number above 0, not {v}"));
            }
        }
        let non_negative = [
            ("arm_ik.heading_dead_deg", self.heading_dead_deg),
            ("arm_ik.hand_lean_min", self.hand_lean_min),
            ("arm_ik.reach_forward", self.reach_forward),
            ("arm_ik.reach_raise", self.reach_raise),
        ];
        for (name, v) in non_negative {
            if !(v.is_finite() && v >= 0.0) {
                return Err(format!("{name} must be 0 or more, not {v}"));
            }
        }
        if !(self.heading_max_lag_deg.is_finite() && self.heading_max_lag_deg >= self.heading_dead_deg && self.heading_max_lag_deg < 180.0) {
            return Err("arm_ik.heading_max_lag_deg must be at least heading_dead_deg and under 180".into());
        }
        if !(self.fade_pole_from_dps.is_finite() && self.fade_pole_from_dps > 0.0 && self.fade_pole_to_dps > self.fade_pole_from_dps && self.fade_pole_to_dps.is_finite()) {
            return Err("arm_ik.fade_pole_from_dps must be above 0 and below fade_pole_to_dps".into());
        }
        Ok(())
    }
}

/// The player's own body seen when looking down in VR
/// (`native_render::hand_pose::body`): retail's look-down body, posed by
/// the sim's unit, hung from the neck the headset's head pivots on and
/// turned to the arms' body heading. World units (10 ft) unless named; render only.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OwnBody {
    /// Draw the body while the gun is at the hand. Off: hidden, as
    /// retail's look-down body is during placement.
    pub enabled: bool,
    /// How far forward of the neck pivot the eyes sit in the head's frame
    /// (0.0295 is 9 cm), for a unit whose first-person camera height does
    /// not give it (`BodyRig::eye_from_camera`).
    pub eye_forward: f32,
    /// And how far above it (0.0361 is 11 cm).
    pub eye_above: f32,
    /// The share of the height between the unit's neck and the neck pivot
    /// the body follows (0: the body stays on the sim's feet, 1: the neck
    /// is on the pivot).
    pub follow_height: f32,
    /// No triangle of the body with a vertex nearer the eye than this
    /// (0.066 is 0.2 m) is drawn: the near clip cuts it, and the body stays
    /// where the neck pivot hangs it.
    pub near_eye: f32,
    /// How far behind the neck pivot along the body's yaw the whole body
    /// hangs (0.10 is 30 cm): the eye ahead of the chest's front, so
    /// looking 60 and 80 degrees down the near clip cuts nothing.
    pub torso_back: f32,
    /// And how far below it (0.03 is 9 cm).
    pub torso_down: f32,
    /// Skip the body's triangles whose every vertex stands higher than
    /// this far under the neck pivot (0: off). A large value leaves the
    /// belt and legs; a small one a chest plate. Read each frame.
    pub chest_cut: f32,
    /// Draw the third-person arm parts when the IK leaves them to the
    /// body. Off: never.
    pub draw_arms_tp: bool,
    /// Debug: draw the body alone, without the first-person arms and gun,
    /// so a capture shows what the body draws. Read each frame.
    pub only: bool,
}

impl Default for OwnBody {
    fn default() -> Self {
        Self { enabled: true, eye_forward: 0.0295, eye_above: 0.0361, follow_height: 1.0, near_eye: 0.066, torso_back: 0.08, torso_down: 0.03, chest_cut: 0.0, draw_arms_tp: true, only: false }
    }
}

impl OwnBody {
    /// This tuning with the eye `[forward, up]` from the neck pivot.
    pub fn with_eye(&self, eye: [f32; 2]) -> Self {
        Self { eye_forward: eye[0], eye_above: eye[1], ..*self }
    }

    fn check(&self) -> Result<(), String> {
        let non_negative = [
            ("own_body.eye_forward", self.eye_forward),
            ("own_body.eye_above", self.eye_above),
            ("own_body.near_eye", self.near_eye),
        ];
        for (name, v) in non_negative {
            if !(v.is_finite() && v >= 0.0) {
                return Err(format!("{name} must be 0 or more, not {v}"));
            }
        }
        if !(self.chest_cut.is_finite() && self.chest_cut >= 0.0) {
            return Err(format!("own_body.chest_cut must be 0 or more, not {}", self.chest_cut));
        }
        for (name, v) in [("own_body.torso_back", self.torso_back), ("own_body.torso_down", self.torso_down)] {
            if !v.is_finite() {
                return Err(format!("{name} must be a number, not {v}"));
            }
        }
        if !(0.0..=1.0).contains(&self.follow_height) {
            return Err(format!("own_body.follow_height must be in 0..1, not {}", self.follow_height));
        }
        Ok(())
    }
}

/// Where the HUD plane stands in front of the head (`native_render::immersive`),
/// how large it is by angle, and the field of view the headset's own HUD layer
/// is sent with.
///
/// The plane covers a fixed visual angle: its width and height in metres are
/// `2 * distance * tan(angle / 2)` ([`Hud::width_m`], [`Hud::height_m`]), so
/// moving it nearer or farther does not change how much of the view it fills.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hud {
    /// Metres from the head to the plane (0.6, the owner's pick).
    pub distance_m: f32,
    /// The horizontal and vertical angle, degrees, the plane covers
    /// (4:3, the canvas's shape).
    pub width_deg: f32,
    pub height_deg: f32,
    /// World units along the aim ray at which the reticle stands until the
    /// sim gives the shot's landing point.
    pub aim_stub: f32,
    /// The horizontal field of view, degrees, the headset's HUD layer is
    /// sized for (`ship/platform/quest` `hud_layer.h`).
    pub layer_fov_deg: f32,
    /// Metres ahead of the head the headset's HUD layer stands, sent to the
    /// headset with every picture (the render record).
    pub layer_distance_m: f32,
    /// The retail HUD art's alpha is multiplied by this and held at 1
    /// (`native_render::ui_fit::place_hud`): 1 draws retail's own colours;
    /// above 1 lifts the art retail draws translucent.
    pub alpha_gain: f32,
}

impl Hud {
    /// The plane's width in metres at its distance.
    pub fn width_m(&self) -> f32 {
        2.0 * self.distance_m * (self.width_deg.to_radians() * 0.5).tan()
    }

    /// The plane's height in metres at its distance.
    pub fn height_m(&self) -> f32 {
        2.0 * self.distance_m * (self.height_deg.to_radians() * 0.5).tan()
    }
}

impl Default for Hud {
    fn default() -> Self {
        Self { distance_m: 0.6, width_deg: 70.0, height_deg: 55.8, aim_stub: 30.0, layer_fov_deg: 70.0, layer_distance_m: 0.6, alpha_gain: 1.5 }
    }
}

/// Hands at rest (`input_hands::hand_rest`): a controller that is still, below the
/// waist and not raised to aim, for `dwell_s`, lets go of hand aim, so the
/// weapon is held in retail's own lowered pose and head aim drives the
/// reticle; it leaves rest the moment the hand moves to aim.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rest {
    /// Seconds the three conditions hold before the hand counts as at rest.
    pub dwell_s: f32,
    /// The hand's speed (metres a second) and its aim direction's turn
    /// (degrees a second) under which it is still.
    pub still_mps: f32,
    pub still_dps: f32,
    /// A hand turning faster than this (degrees a second), or whose grip
    /// rises above the waist line by `raise_above_waist_m`, ends rest.
    pub raise_dps: f32,
    pub raise_above_waist_m: f32,
    /// The waist line: metres below the head. A grip below it is "low".
    pub waist_below_head_m: f32,
    /// A hand at rest that moves faster than this (metres a second) has left
    /// it; above `still_mps` so a hand's own tremor does not.
    pub leave_mps: f32,
    /// Seconds the gun takes to blend between the hand's pose and the
    /// retail viewmodel when rest starts or ends.
    pub blend_s: f32,
}

impl Default for Rest {
    fn default() -> Self {
        Self {
            dwell_s: 0.5,
            still_mps: 0.08,
            still_dps: 12.0,
            raise_dps: 40.0,
            raise_above_waist_m: 0.10,
            waist_below_head_m: 0.60,
            leave_mps: 0.2,
            blend_s: 0.15,
        }
    }
}

/// The zoomed-scope look.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scope {
    /// The lens's angular radius, degrees.
    pub ring_deg: f32,
    /// The brightness the world keeps outside the lens.
    pub dim: f32,
    /// The art is drawn no larger than the lens times this.
    pub art_scale: f32,
    /// Lens radii past the edge over which the dimming eases in.
    pub feather: f32,
    /// The zoom label's engine font.
    pub label_font: i16,
    /// The label box's bottom-right corner, as fractions of the lens's half
    /// width and half height from its centre, and its height as a fraction
    /// of the half height.
    pub label_right: f32,
    pub label_bottom: f32,
    pub label_height: f32,
}

impl Default for Scope {
    fn default() -> Self {
        Self { ring_deg: 9.0, dim: 0.35, art_scale: 1.25, feather: 0.35, label_font: 6, label_right: 0.55, label_bottom: 0.82, label_height: 0.2 }
    }
}

/// The gun's scope as a sight (`native_render::sight`): the lens a raised
/// eyepiece shows an eye. Where the eyepiece stands and how near it must be
/// is per weapon (`content/vr/sights`); these are what every weapon shares.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sight {
    /// Whether a raised eyepiece zooms an eye at all.
    pub enabled: bool,
    /// The angle between the sight's axis and the line from the eye to the
    /// eyepiece within which the lens is fully open, degrees.
    pub align_full_deg: f32,
    /// The angle at and past which the lens is shut, degrees.
    pub align_zero_deg: f32,
    /// The lens pass's size against the eye's, per axis (0 to 1).
    pub lens_scale: f32,
    /// The fraction of the eyepiece's radius the lens shows at the faintest
    /// engagement that draws (it opens to 1).
    pub min_iris: f32,
    /// The engagement below which no lens is drawn.
    pub floor: f32,
}

impl Default for Sight {
    fn default() -> Self {
        Self { enabled: true, align_full_deg: 6.0, align_zero_deg: 20.0, lens_scale: 0.5, min_iris: 0.2, floor: 0.02 }
    }
}

/// The hand-aim feel (`input_hands::hand_aim`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HandAim {
    /// The nearest the convergence point stands, world units.
    pub min_distance: f32,
    /// Low-pass time of the convergence's 1/d on a miss, seconds.
    pub converge_tau: f32,
    /// A hit is the aim point itself unless it jumps by more than this ratio
    /// either way between two ticks; the jump eases over `jump_tau` seconds.
    pub jump_ratio: f32,
    pub jump_tau: f32,
    /// A game yaw change this large that was not written is a reseed.
    pub absorb_eps: f32,
    /// The right stick's dead zone.
    pub turn_dead: f32,
    /// Turn rate at full deflection, radians a second.
    pub turn_rate: f32,
    /// Seconds a push the other way turns nothing after a deflection ends.
    pub turn_grace: f32,
    /// A fall of less than this between two ticks is steady.
    pub turn_eps: f32,
    /// The aim filter's slow cutoff (Hz), the cutoff's rise for each radian a
    /// second the hand turns, and the cutoff (Hz) of the speed's own smoothing
    /// (`input_hands::hand_aim`, a One Euro filter on the direction).
    pub min_cutoff: f32,
    pub beta: f32,
    pub d_cutoff: f32,
    /// The zoomed hand gain is `1 / zoom` held between these.
    pub zoom_gain_max: f32,
    pub zoom_gain_min: f32,
    /// The slow cutoff while zoomed, as a fraction of the unzoomed one.
    pub zoom_cutoff_scale: f32,
    /// Seconds the aim's offset from the hand takes to fall by 1/e once unzoomed.
    pub zoom_release_tau: f32,
    /// The walk heading's dead band around the head's, degrees.
    pub walk_deadband_deg: f32,
    /// What the left stick's forward goes by.
    pub walk_by: WalkBy,
    /// Legacy barrel-length threshold, accepted when reading older packages.
    pub two_hand_min_barrel_m: f32,
    /// The left hand's distance from the support palm (metres) under which it
    /// holds the gun fully, and over which it holds it not at all.
    pub fore_grip_in_m: f32,
    pub fore_grip_out_m: f32,
    /// Legacy along-barrel thresholds in older packages.
    pub fore_min_ahead_m: f32,
    pub fore_fade_m: f32,
}

impl Default for HandAim {
    fn default() -> Self {
        Self {
            min_distance: 0.2,
            converge_tau: 0.08,
            jump_ratio: 2.0,
            jump_tau: 0.03,
            absorb_eps: 0.35,
            turn_dead: 0.15,
            turn_rate: 2.1,
            turn_grace: 0.125,
            turn_eps: 1e-3,
            min_cutoff: 2.0,
            beta: 3.0,
            d_cutoff: 1.0,
            zoom_gain_max: 0.5,
            zoom_gain_min: 1.0 / 6.0,
            zoom_cutoff_scale: 0.4,
            zoom_release_tau: 0.4,
            walk_deadband_deg: 5.0,
            walk_by: WalkBy::Head,
            two_hand_min_barrel_m: 0.35,
            fore_grip_in_m: 0.08,
            fore_grip_out_m: 0.16,
            fore_min_ahead_m: 0.12,
            fore_fade_m: 0.08,
        }
    }
}

/// Which way the left stick's forward is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WalkBy {
    /// Where the head faces.
    #[default]
    Head,
    /// Where the hand with the gun points.
    Hand,
}

/// The soft snap toward a target (`input_hands::hand_snap`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Snap {
    /// Half-angle of the cone the pull and friction act in, degrees.
    pub cone_deg: f32,
    pub pull_gain: f32,
    pub friction_gain: f32,
    pub friction_relax: f32,
    pub time_constant: f32,
    /// While zoomed the cone and the pull scale by these.
    pub zoom_cone_scale: f32,
    pub zoom_pull_scale: f32,
}

impl Default for Snap {
    fn default() -> Self {
        Self { cone_deg: 6.0, pull_gain: 1.15, friction_gain: 0.55, friction_relax: 0.3, time_constant: 0.08, zoom_cone_scale: 1.5, zoom_pull_scale: 1.5 }
    }
}

/// How far the hand may go from the head (`input_hands::hand_limits`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub roll_max_deg: f32,
    pub roll_knee_deg: f32,
    pub aim_max_deg: f32,
    pub aim_knee_deg: f32,
    pub ray_max_deg: f32,
    pub ray_knee_deg: f32,
    pub eye_radius_m: f32,
    pub eye_knee_m: f32,
    pub grip_above_eye_m: f32,
    pub ceiling_knee_m: f32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            roll_max_deg: 70.0,
            roll_knee_deg: 15.0,
            aim_max_deg: 110.0,
            aim_knee_deg: 15.0,
            ray_max_deg: 90.0,
            ray_knee_deg: 10.0,
            eye_radius_m: 0.18,
            eye_knee_m: 0.04,
            grip_above_eye_m: 0.10,
            ceiling_knee_m: 0.04,
        }
    }
}

/// Throwing a carried Grunt (`game::grunt_carry_glue`,
/// docs/extensions/game/vr-grunt-carry.md, "Throw"). Unlike the rest of this
/// item, the throw's numbers (everything but the pulses) change where the
/// body goes in the simulation: the carrier's own tuning decides its throw,
/// so peers in one match share one package.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GruntThrow {
    /// The fastest a throw leaves the hand, m/s (an overarm throw is 8 to
    /// 12 for a person; the fit already caps the hand at 12).
    pub cap_mps: f32,
    /// A multiplier on the hand's speed before the cap.
    pub gain: f32,
    /// A multiplier on the hand's turning before the cap, and the cap, rad/s.
    pub spin_gain: f32,
    pub spin_cap: f32,
    /// The assist's cone around the throw line, degrees: a hostile inside it
    /// within `assist_range_m` pulls the throw toward it. 0 turns it off.
    pub assist_cone_deg: f32,
    /// The share of the angle to the target the throw bends by (0 to 1), and
    /// the most it ever bends, degrees.
    pub assist_strength: f32,
    pub assist_max_deg: f32,
    /// How far from the hand a hostile counts, metres.
    pub assist_range_m: f32,
    /// The hand's pulse at a grab and at the release (0 to 1), and how long
    /// it lasts, game ticks.
    pub pulse_grab: f32,
    pub pulse_release: f32,
    pub pulse_ticks: u32,
}

impl Default for GruntThrow {
    fn default() -> Self {
        Self {
            cap_mps: 10.0,
            gain: 1.0,
            spin_gain: 1.0,
            spin_cap: 14.0,
            assist_cone_deg: 12.0,
            assist_strength: 0.5,
            assist_max_deg: 6.0,
            assist_range_m: 25.0,
            pulse_grab: 0.4,
            pulse_release: 0.9,
            pulse_ticks: 3,
        }
    }
}

/// The middle-finger gesture (`game_vr::middle_finger`,
/// docs/extensions/game/vr-head-look.md, "The middle finger"): the left
/// controller's grip let go, the index finger on its trigger and the thumb
/// on a face button or the stick, held for `hold_s`. The numbers read the
/// controller and the camera; the reaction they start is one the sim makes
/// only in a solo campaign.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MiddleFinger {
    /// How long the three finger states hold before the gesture starts, seconds.
    pub hold_s: f32,
    /// The left grip reads released at or under this (0 to 1).
    pub grip_max: f32,
    /// A trigger pulled to this counts as the index finger on it, with or
    /// without the capacitive touch (0 to 1).
    pub trigger_min: f32,
    /// A stick pushed this far counts as the thumb on it, with or without
    /// the capacitive touch (0 to 1).
    pub stick_min: f32,
    /// The hand's finger pose blends in and out over these, seconds.
    pub blend_in_s: f32,
    pub blend_out_s: f32,
    /// A Covenant actor reacts within this many world units of the player's
    /// eye (a world unit is 3.048 m) and inside `view_deg` of where the head
    /// faces.
    pub range_wu: f32,
    pub view_deg: f32,
}

impl Default for MiddleFinger {
    fn default() -> Self {
        Self {
            hold_s: 0.25,
            grip_max: 0.35,
            trigger_min: 0.2,
            stick_min: 0.25,
            blend_in_s: 0.12,
            blend_out_s: 0.15,
            range_wu: 20.0,
            view_deg: 50.0,
        }
    }
}

/// The controller's haptics (`input::haptics`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Haptics {
    /// The band the routed sound's pitch is held to, Hz.
    pub min_freq: f32,
    pub max_freq: f32,
    /// The loudness below which the routed sound is silence.
    pub gate: f32,
    /// The rumble's tones, Hz, and the level under which it is off.
    pub heavy_freq: f32,
    pub light_freq: f32,
    pub rumble_floor: f32,
}

impl Default for Haptics {
    fn default() -> Self {
        Self { min_freq: 60.0, max_freq: 1000.0, gate: 0.01, heavy_freq: 35.0, light_freq: 90.0, rumble_floor: 0.02 }
    }
}

/// The desktop test headset an agent's `vr.pose.set` stands in with.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bench {
    /// Eye separation, metres.
    pub ipd_m: f32,
    /// `[left, right, up, down]`, radians.
    pub fov: [f32; 4],
}

impl Default for Bench {
    fn default() -> Self {
        Self { ipd_m: 0.064, fov: [-0.92, 0.92, 0.85, -0.85] }
    }
}

/// How far past the drawn eyes the draw's culls reach: the headset shows
/// the picture at a head pose newer than the one drawn
/// (`native_render::immersive::reprojection_margin`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cull {
    /// Milliseconds between the pose a picture is drawn from and the one the
    /// headset's timewarp shows it at, plus the sim's tick gap: the
    /// headset's 100 and one 33 ms sim tick.
    pub latency_ms: f32,
    /// The least margin, degrees, on every side: the box tests' rounding.
    pub floor_deg: f32,
    /// The most margin, degrees, however fast the head turns.
    pub ceiling_deg: f32,
}

impl Default for Cull {
    fn default() -> Self {
        Self { latency_ms: 133.0, floor_deg: 2.0, ceiling_deg: 25.0 }
    }
}

/// How far the head may take the eye up or down from the unit's camera
/// (`game_vr::head_pose_server::eye_lift`): the head's height over the
/// recentre origin is the eye's offset from the camera, so a recentre taken
/// with the head high, or an origin from an earlier stance, would otherwise
/// put the eye through the floor.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EyeHeight {
    /// The most the eye goes below the camera, metres: the retail standing
    /// camera (0.64 u) less the crouching one (0.42 u) at 3.048 m a unit, so
    /// the eye stops at a crouched unit's eye height.
    pub below_m: f32,
    /// The most the eye goes above the camera, metres.
    pub above_m: f32,
    /// How much higher than the unit's camera a head at the recentre height
    /// is, metres: for a player who sits low, or wants to look down on more.
    pub lift_m: f32,
}

impl Default for EyeHeight {
    fn default() -> Self {
        Self { below_m: 0.67, above_m: 0.5, lift_m: 0.0 }
    }
}

/// A chase camera's look from the head's yaw.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChaseLook {
    /// The head yaw beyond which the camera starts to swing, degrees.
    pub deadzone_deg: f32,
    /// The swing per radian of head yaw past the deadzone.
    pub k: f32,
}

impl Default for ChaseLook {
    fn default() -> Self {
        Self { deadzone_deg: 15.0, k: 0.3 }
    }
}

/// The first-person rig's fallbacks (`native_render::hand_pose`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HandPose {
    /// Where the grip sits in the retail camera frame when the first person
    /// holds no weapon root: forward, left, up, world units.
    pub grip_in_camera: [f32; 3],
    /// The fist, in node 0's frame (cm), of a weapon with no measured grip.
    pub typical_fist_cm: [i16; 3],
}

impl Default for HandPose {
    fn default() -> Self {
        Self { grip_in_camera: [0.13, -0.05, -0.06], typical_fist_cm: [-1, -4, -3] }
    }
}

/// The tuning in force; `None` is the defaults, so the static needs no
/// literal copy of them.
static CURRENT: RwLock<Option<VrTuning>> = RwLock::new(None);

/// The tuning in force.
pub fn get() -> VrTuning {
    CURRENT.read().unwrap_or_else(|e| e.into_inner()).unwrap_or_default()
}

/// Makes `tuning` the one in force; readers see it at their next [`get`].
pub fn set(tuning: VrTuning) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(tuning);
}

/// Puts the shipped defaults back in force.
pub fn reset() {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_pointer_tuning_accepts_instant_tracking_and_rejects_bad_limits() {
        let t = VrTuning::parse("menu: {smooth_ms: 0, press_hold_ms: 0, cursor_deg: 1.2}").unwrap();
        assert_eq!(t.menu.cursor_deg, 1.2);
        for bad in ["smooth_ms: -1", "fast_dps: 0", "cursor_deg: 180", "press_hold_ms: .nan",
                    "resume_deg: 0", "stick_threshold: 2"] {
            assert!(VrTuning::parse(&format!("menu: {{{bad}}}")).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_stream_is_ten_bit_by_default_and_the_tuning_turns_it_off() {
        assert!(Stream::default().ten_bit);
        assert!(VrTuning::parse("stream:\n  render_scale: 1.4\n").unwrap().stream.ten_bit);
        assert!(!VrTuning::parse("stream:\n  ten_bit: false\n").unwrap().stream.ten_bit);
    }

    #[test]
    fn the_stream_margin_and_encoded_size_are_tuning_values_with_bounds() {
        let d = Stream::default();
        assert_eq!((d.overscan_deg, d.eye_cap), (20.0, [2064, 2304]));
        let t = VrTuning::parse("stream:\n  overscan_deg: 8\n  eye_cap: [1200, 1400]\n").unwrap();
        assert_eq!((t.stream.overscan_deg, t.stream.eye_cap), (8.0, [1200, 1400]));
        for bad in ["-1", "31", ".nan"] {
            let e = VrTuning::parse(&format!("stream:\n  overscan_deg: {bad}\n")).unwrap_err();
            assert!(e.contains("stream.overscan_deg"), "{bad}: {e}");
        }
        for bad in ["[100, 1400]", "[3300, 1400]", "[1200, 3500]"] {
            let e = VrTuning::parse(&format!("stream:\n  eye_cap: {bad}\n")).unwrap_err();
            assert!(e.contains("stream.eye_cap"), "{bad}: {e}");
        }
    }

    #[test]
    fn the_stream_foveation_is_inset_by_default_and_warp_stays_a_choice() {
        let d = Stream::default();
        assert_eq!(d.foveation, Foveation::Inset);
        assert_eq!((d.inset_deg, d.inset_ppd, d.periphery_ppd, d.periphery_scale, d.inset_feather), (40.0, 18.0, 8.0, 1.8, 0.15));
        let t = VrTuning::parse("stream:\n  foveation: warp\n  inset_deg: 30\n  inset_ppd: 22\n").unwrap();
        assert_eq!((t.stream.foveation, t.stream.inset_deg, t.stream.inset_ppd), (Foveation::Warp, 30.0, 22.0));
        assert!(VrTuning::parse("stream:\n  foveation: radial\n").is_err());
        for (key, bad) in [
            ("inset_deg", "5"),
            ("inset_deg", "95"),
            ("inset_ppd", "1"),
            ("periphery_ppd", "41"),
            ("periphery_scale", "1.9"),
            ("inset_feather", "0.6"),
            ("inset_feather", ".nan"),
        ] {
            let e = VrTuning::parse(&format!("stream:\n  {key}: {bad}\n")).unwrap_err();
            assert!(e.contains(&format!("stream.{key}")), "{key} {bad}: {e}");
        }
    }

    #[test]
    fn the_stream_render_scale_is_one_to_two_and_a_file_can_set_it() {
        let t = VrTuning::parse("stream:\n  render_scale: 1.4\n").unwrap();
        assert_eq!(t.stream.render_scale, 1.4);
        for bad in ["0.9", "2.5", ".nan"] {
            let e = VrTuning::parse(&format!("stream:\n  render_scale: {bad}\n")).unwrap_err();
            assert!(e.contains("stream.render_scale"), "{bad}: {e}");
        }
    }

    #[test]
    fn the_defaults_are_the_constants_they_replaced() {
        let t = VrTuning::default();
        assert_eq!((t.hud.distance_m, t.hud.width_deg, t.hud.height_deg, t.hud.aim_stub), (0.6, 70.0, 55.8, 30.0));
        assert_eq!((t.hud.layer_fov_deg, t.hud.layer_distance_m, t.hud.alpha_gain), (70.0, 0.6, 1.5));
        let r = t.rest;
        assert_eq!((r.dwell_s, r.still_mps, r.still_dps, r.raise_dps), (0.5, 0.08, 12.0, 40.0));
        assert_eq!((r.raise_above_waist_m, r.waist_below_head_m, r.leave_mps, r.blend_s), (0.10, 0.60, 0.2, 0.15));
        assert_eq!(t.scope.ring_deg * std::f32::consts::PI / 180.0, 9.0 * std::f32::consts::PI / 180.0);
        assert_eq!((t.scope.dim, t.scope.art_scale, t.scope.feather, t.scope.label_font), (0.35, 1.25, 0.35, 6));
        assert_eq!((t.sight.enabled, t.sight.align_full_deg, t.sight.align_zero_deg), (true, 6.0, 20.0));
        assert_eq!((t.sight.lens_scale, t.sight.min_iris, t.sight.floor), (0.5, 0.2, 0.02));
        assert_eq!((t.scope.label_right, t.scope.label_bottom, t.scope.label_height), (0.55, 0.82, 0.2));
        let a = t.hand_aim;
        assert_eq!((a.min_distance, a.converge_tau, a.absorb_eps), (0.2, 0.08, 0.35));
        assert_eq!((a.jump_ratio, a.jump_tau), (2.0, 0.03));
        assert_eq!((a.turn_dead, a.turn_rate, a.turn_grace, a.turn_eps), (0.15, 2.1, 0.125, 1e-3));
        assert_eq!((a.walk_by, t.eye_height.lift_m), (WalkBy::Head, 0.0));
        assert_eq!(t.controls, Controls::default());
        assert_eq!((a.min_cutoff, a.beta, a.d_cutoff), (2.0, 3.0, 1.0));
        assert_eq!((a.zoom_gain_max, a.zoom_gain_min, a.zoom_cutoff_scale, a.zoom_release_tau), (0.5, 1.0 / 6.0, 0.4, 0.4));
        assert_eq!(a.walk_deadband_deg, 5.0);
        assert_eq!((a.two_hand_min_barrel_m, a.fore_grip_in_m, a.fore_grip_out_m), (0.35, 0.08, 0.16));
        assert_eq!((a.fore_min_ahead_m, a.fore_fade_m), (0.12, 0.08));
        let s = t.snap;
        assert_eq!((s.cone_deg, s.pull_gain, s.friction_gain, s.friction_relax), (6.0, 1.15, 0.55, 0.3));
        assert_eq!((s.time_constant, s.zoom_cone_scale, s.zoom_pull_scale), (0.08, 1.5, 1.5));
        let l = t.limits;
        assert_eq!((l.roll_max_deg, l.roll_knee_deg, l.aim_max_deg, l.aim_knee_deg), (70.0, 15.0, 110.0, 15.0));
        assert_eq!((l.ray_max_deg, l.ray_knee_deg, l.eye_radius_m, l.eye_knee_m), (90.0, 10.0, 0.18, 0.04));
        assert_eq!((l.grip_above_eye_m, l.ceiling_knee_m), (0.10, 0.04));
        let h = t.haptics;
        assert_eq!((h.min_freq, h.max_freq, h.gate), (60.0, 1000.0, 0.01));
        assert_eq!((h.heavy_freq, h.light_freq, h.rumble_floor), (35.0, 90.0, 0.02));
        assert_eq!(t.stream.render_scale, 1.4);
        assert_eq!((t.bench.ipd_m, t.bench.fov), (0.064, [-0.92, 0.92, 0.85, -0.85]));
        assert_eq!((t.chase_look.deadzone_deg, t.chase_look.k), (15.0, 0.3));
        assert_eq!((t.eye_height.below_m, t.eye_height.above_m), (0.67, 0.5));
        assert_eq!((t.cull.latency_ms, t.cull.floor_deg, t.cull.ceiling_deg), (133.0, 2.0, 25.0));
        assert_eq!(t.hand_pose.grip_in_camera, [0.13, -0.05, -0.06]);
        assert_eq!(t.hand_pose.typical_fist_cm, [-1, -4, -3]);
        let k = t.arm_ik;
        assert!(k.enabled);
        assert_eq!((k.shoulder_in_head, k.shoulder_behind_eye, k.elbow_pole), ([-0.03, 0.065, -0.085], 0.02, [-0.2, 0.6, -1.0]));
        assert_eq!((k.pole_bias, k.max_reach, k.stretch_max), (0.3, 0.995, 1.1));
        assert_eq!((k.two_hand_span, k.fore_grip_reach, k.wrist_from_grip), (0.18, 0.06, [-0.025, 0.0, 0.0]));
        assert_eq!((k.gun_layer, k.hand_layer, k.layer_settle_s, k.layer_max), (0.6, 1.0, 0.6, 0.08));
        assert_eq!((k.heading_dead_deg, k.heading_rate_dps, k.heading_max_lag_deg, k.hand_lean, k.hand_lean_min), (20.0, 240.0, 50.0, 0.3, 0.05));
        assert_eq!((k.pole_raised, k.pole_across, k.pole_behind), ([0.2, 0.8, 0.4], [0.5, 0.0, -0.2], [-0.6, 0.5, 0.2]));
        assert_eq!((k.pole_smooth_s, k.pole_max_dps, k.reach_shift_from, k.reach_forward, k.reach_raise), (0.06, 540.0, 0.85, 0.015, 0.008));
        assert_eq!((k.forearm_twist, k.fade_stretch_from, k.fade_behind, k.fade_pole_from_dps, k.fade_pole_to_dps), (0.5, 0.5, 0.03, 360.0, 900.0));
        assert_eq!((k.fade_in_s, k.fade_out_s, k.collapse_below), (0.25, 0.05, 0.1));
        assert_eq!((k.free_hand_turn_deg, k.gun_layer_max_deg), ([90.0, 40.0, 0.0], 3.0));
        let b = t.own_body;
        assert!(b.enabled);
        assert_eq!((b.eye_forward, b.eye_above, b.follow_height, b.near_eye), (0.0295, 0.0361, 1.0, 0.066));
        assert_eq!((b.torso_back, b.torso_down), (0.08, 0.03));
        assert_eq!((b.chest_cut, b.draw_arms_tp, k.upper_arm), (0.0, true, true));
        assert!(!b.only);
        let g = t.grunt_throw;
        assert_eq!((g.cap_mps, g.gain, g.spin_gain, g.spin_cap), (10.0, 1.0, 1.0, 14.0));
        assert_eq!((g.assist_cone_deg, g.assist_strength, g.assist_max_deg, g.assist_range_m), (12.0, 0.5, 6.0, 25.0));
        assert_eq!((g.pulse_grab, g.pulse_release, g.pulse_ticks), (0.4, 0.9, 3));
    }

    /// The plane covers its angle at any distance: the metres follow it.
    #[test]
    fn the_hud_plane_covers_a_fixed_angle_at_any_distance() {
        for distance_m in [0.3, 0.6, 2.0] {
            let h = Hud { distance_m, ..Hud::default() };
            let seen = 2.0 * (h.width_m() * 0.5 / distance_m).atan().to_degrees();
            assert!((seen - h.width_deg).abs() < 1e-3, "{distance_m} m: {seen}");
            let seen = 2.0 * (h.height_m() * 0.5 / distance_m).atan().to_degrees();
            assert!((seen - h.height_deg).abs() < 1e-3, "{distance_m} m: {seen}");
        }
    }

    #[test]
    fn a_text_names_what_it_changes_and_keeps_the_rest() {
        let t = VrTuning::parse("format: 1\nhand_aim:\n  turn_rate: 3.0\n").unwrap();
        assert_eq!(t.hand_aim.turn_rate, 3.0);
        assert_eq!(t.hand_aim.turn_dead, HandAim::default().turn_dead);
        assert_eq!(t.hud, Hud::default());
        assert_eq!(VrTuning::parse("").unwrap_or_default(), VrTuning::default());
    }

    #[test]
    fn a_text_with_an_unknown_field_or_an_unusable_value_is_refused() {
        assert!(VrTuning::parse("hand_aim:\n  turn_rte: 3.0\n").is_err());
        assert!(VrTuning::parse("format: 2\n").is_err());
        assert!(VrTuning::parse("hud:\n  distance_m: 0\n").unwrap_err().contains("hud.distance_m"));
        assert!(VrTuning::parse("hand_aim:\n  turn_dead: 1.0\n").is_err());
        assert!(VrTuning::parse("snap:\n  cone_deg: .nan\n").is_err());
        assert!(VrTuning::parse("arm_ik:\n  max_reach: 1.2\n").unwrap_err().contains("arm_ik.max_reach"));
        assert!(VrTuning::parse("arm_ik:\n  stretch_max: 0.9\n").is_err());
        assert!(VrTuning::parse("arm_ik:\n  gun_layer: 2\n").is_err());
        assert!(VrTuning::parse("arm_ik:\n  heading_max_lag_deg: 10\n").unwrap_err().contains("heading_max_lag_deg"));
        assert!(VrTuning::parse("arm_ik:\n  fade_pole_to_dps: 100\n").is_err());
        assert!(VrTuning::parse("arm_ik:\n  pole_smooth_s: 0\n").unwrap_err().contains("arm_ik.pole_smooth_s"));
        assert!(VrTuning::parse("arm_ik:\n  forearm_twist: 1.5\n").is_err());
        assert!(VrTuning::parse("own_body:\n  near_eye: -1\n").unwrap_err().contains("own_body.near_eye"));
        assert!(VrTuning::parse("own_body:\n  follow_height: 2\n").is_err());
        assert!(VrTuning::parse("own_body:\n  chest_cut: -1\n").unwrap_err().contains("own_body.chest_cut"));
        let b = VrTuning::parse("own_body:\n  chest_cut: 0.2\n  draw_arms_tp: false\narm_ik:\n  upper_arm: false\n").unwrap();
        assert_eq!((b.own_body.chest_cut, b.own_body.draw_arms_tp, b.arm_ik.upper_arm), (0.2, false, false));
        assert!(VrTuning::parse("own_body:\n  only: true\n").unwrap().own_body.only);
        assert!(VrTuning::parse("own_body:\n  only: 1.5\n").is_err());
        assert!(VrTuning::parse("own_body:\n  torso_back: .nan\n").unwrap_err().contains("own_body.torso_back"));
        let b = VrTuning::parse("own_body:\n  torso_back: 0.03\n  torso_down: -0.01\n").unwrap().own_body;
        assert_eq!((b.torso_back, b.torso_down), (0.03, -0.01));
        assert!(VrTuning::parse("sight:\n  align_full_deg: 30.0\n").is_err());
        assert!(VrTuning::parse("sight:\n  lens_scale: 1.5\n").is_err());
        assert!(VrTuning::parse("grunt_throw:\n  cap_mps: 0\n").unwrap_err().contains("grunt_throw.cap_mps"));
        assert!(VrTuning::parse("grunt_throw:\n  assist_strength: 1.5\n").is_err());
        assert!(VrTuning::parse("grunt_throw:\n  assist_cone_deg: 90\n").is_err());
        assert!(VrTuning::parse("middle_finger:\n  hold_s: 0\n").unwrap_err().contains("middle_finger.hold_s"));
        assert!(VrTuning::parse("middle_finger:\n  grip_max: 1.5\n").is_err());
        assert!(VrTuning::parse("middle_finger:\n  view_deg: 200\n").is_err());
        assert_eq!(VrTuning::parse("middle_finger:\n  hold_s: 0.4\n").unwrap().middle_finger.hold_s, 0.4);
    }

    /// A value `set` puts in force is the one `get` reads, and `reset` undoes it.
    #[test]
    fn a_set_value_reaches_the_reader_and_reset_restores_the_default() {
        let mut t = VrTuning::default();
        t.hand_aim.turn_rate = 3.5;
        set(t);
        assert_eq!(get().hand_aim.turn_rate, 3.5);
        reset();
        assert_eq!(get(), VrTuning::default());
    }
}
