//! The unit's type slots: the pose `112070` (`unit` slot `+6c`) and the
//! after-root `112dc0` (`unit` slot `+70`), as typed kernels over a
//! [`Callout`] and a [`SlotHost`] (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Unit pose and after-root slots"), transcribed from the disassembly.
//! The animation operations it repeats each update run in Rust (the table's
//! last column); its other callees stay guest calls, made where retail
//! makes them: `E` is the entry `ESP`, `A` is `E` less the frame
//! ([`UNIT_POSE_FRAME`], [`UNIT_AFTER_ROOT_FRAME`]), and a retail
//! `[esp + x]` at the frame's depth is `A + x`. Every local retail keeps
//! in its frame is written there and read back where retail reads it, so a
//! callee that takes a pointer into the frame sees retail's bytes.
//!
//! | Kernel | Retail | Guest calls | In Rust |
//! |---|---|---|---|
//! | [`unit_pose`] | `(unit, s0, s1, s2)`; `ret 10` | `apply_weighted_node_orientations` `1c6f60`, `c8fc0`, `set_animation` `1c6470`, `1cc150`, `1cb490`, `apply_weighted_node_orientations_at_fractional_time` `1c7200`, `b9fc0`, `precache_animation` `1dd9d0`, `apply_weighted_blend_screen_node_orientations` `1c7100`, `1cb410` | `running_damage_overlay`, `get_ratio` `1d9370` and `set_status` `1d9240` ([`interpolation`]), the channel reset `1c62f0`, `euler_angles2d_from_vector3d` `11df30` ([`angles`]), `10ee20` ([`block_done`]), the track lookups `1daf30`, `111590` and `get_animation` `1daea0` ([`tracks`]; the preload `1dd9d0` it makes only while `[510c20]` and `[510c21]` are set) |
//! | [`unit_after_root`] | `(unit, matrix)`; `ret 8` | `badc0(eax parent; -1)` | `142a60` ([`SlotHost::compose`]) |
//!
//! `112070` in order: the unit part `U` (body `+ [body+33e]`); the scratch
//! channel at `A+48` (`20` bytes); the base, second and action channels
//! (`U+9c`, `U+bc`, `U+dc`, the action weighted by `c8fc0`'s `+1c` when
//! `10f890` answers) and the two overlays (`U+104`, `U+108`, bound into the
//! scratch channel by `1c6470` with masks `400` and `800`), each evaluated
//! by `1c6f60`; `U+0 &= 9f`. Unless the definition's `+bc` bit 11 or no
//! graph: the scale channel (`1cc150`, `1cb490`, weighted by body `+208`),
//! then, unless the block's `+7c` is `e0000c2`, with `U+0` bit 1 the three
//! aim channels (`U+118`, weights body `+288`, `1c7200`). Unless the
//! definition's `+bc` bit 10: the basis (`b9fc0`) and the side axis, the two
//! aim tracks (`1daf30` of `U+fc` and `U+100`, in Rust) and their yaw and pitch
//! ([`angles::aim_angles`], x87), the track's extents into `U+4..U+10`,
//! the aim blend (`1d9370`, `1c62f0`, `1cb490`, `1c7100`) and its state
//! step (`1d9240`); the look track (`U+114`, `11df30`, extents into
//! `U+14..U+20`, `1c7100`) and its step. Last the seat overlays (`U+10c`,
//! `U+110`) by body `+212`/`+213`.

use guest_layout::entry::GuestCall;
use guest_layout::points;
use x87::abi::{self as fp, X87Abi, arith_op, src_kind, unary_op};

use guest_layout::ObjectHeader;
use sim_tags::generated::layout::{Hlmt, Obje, Unit};

use crate::callout::Callout;
use crate::damage::guest::{ONE, SMALL, ZERO};
use crate::fields::{Fields, kind_part};
use crate::object_core::{ObjectCore, header_address, header_data, header_offset, slot_body};
use crate::poses_crate::{CHANNEL_EVALUATE, LOOKUP, SlotHost};
use crate::scenery::{AnimationBlock, block_tail};
use crate::sse::Sse;
use crate::unit_part::UnitPart;
use crate::anim_channels::{OverlayField::{Action as ActionField, PoseFlags}, Playback, running_damage_overlay};
use crate::unit_update::anim_leaves::{AnimationChannel, block_done};

pub mod angles;
pub mod interpolation;
pub mod tracks;

use angles::{aim_angles, euler_angles2d_from_vector3d};
use interpolation::{ratio_at, set_status_at};
use tracks::{PRELOAD, graph_track, track_gate};

const NONE: u32 = u32::MAX;
/// binary32 1.0, as the `push 3F800000h` immediates.
const ONE_BITS: u32 = 0x3f80_0000;

guest_layout::layout! {
    /// `112070`'s frame at `A`. A slot retail reuses has a field for each of its uses.
    pub struct Frame: 0xe4 {
        /// The aim track's gate answer.
        GATE gate @ 0x12: u8,
        /// Whether the yaw and pitch are within the small angle.
        SETTLED settled @ 0x13: u8,
        /// The aim channel's weight, clamped.
        AIM_WEIGHT aim_weight @ 0x14: f32,
        /// The second aim track's handle.
        TRACK_B track_b @ 0x14: u32,
        /// The second aim channel's weight.
        BLEND_SECOND blend_second @ 0x14: f32,
        /// The word of the second aim track's handle that tells it has one.
        TRACK_B_INDEX track_b_index @ 0x16: u16,
        /// The animation block.
        BLOCK block @ 0x18: u32,
        /// The scale animation's handle.
        SCALE_HANDLE scale_handle @ 0x1c: u32,
        /// The scale animation's index.
        SCALE_INDEX scale_index @ 0x1e: u16,
        /// The aim channels left.
        AIM_COUNT aim_count @ 0x1c: u32,
        /// The first blend state's weight.
        BLEND_A blend_a @ 0x1c: u32,
        /// The same weight as a float.
        BLEND_A_WEIGHT blend_a_weight @ 0x1c: f32,
        /// The render model's graph definition.
        MODEL_GRAPH model_graph @ 0x20: u32,
        /// The aim channel's handle.
        AIM_HANDLE aim_handle @ 0x20: u32,
        /// The look track's handle.
        LOOK_HANDLE look_handle @ 0x20: u32,
        /// The look state's weight.
        LOOK_WEIGHT look_weight @ 0x20: u32,
        /// The second blend state's weight.
        BLEND_B blend_b @ 0x20: u32,
        /// The same weight as a float.
        BLEND_B_WEIGHT blend_b_weight @ 0x20: f32,
        /// The unit's definition.
        DEFINITION definition @ 0x24: u32,
        /// The first aim track's handle.
        TRACK_A track_a @ 0x24: u32,
        /// The aim state's step rate.
        AIM_RATE aim_rate @ 0x24: u32,
        /// The first aim channel's weight.
        BLEND_FIRST blend_first @ 0x24: f32,
        /// The same weight as bits.
        BLEND_FIRST_BITS blend_first_bits @ 0x24: u32,
        /// The body.
        BODY body @ 0x2c: u32,
        /// The look track's yaw, less the aim's.
        LOOK_YAW look_yaw @ 0x2c: f32,
        /// The look state's step rate.
        LOOK_RATE look_rate @ 0x2c: u32,
        /// The look track's pitch, less the aim's.
        LOOK_PITCH look_pitch @ 0x30: f32,
        /// The aim's yaw.
        YAW yaw @ 0x34: u32,
        /// The aim's pitch.
        PITCH pitch @ 0x38: u32,
        /// The direction's dot with the forward.
        DOT_FORWARD dot_forward @ 0x3c: f32,
        /// The direction's dot with the side.
        DOT_SIDE dot_side @ 0x40: f32,
        /// The direction's dot with the up.
        DOT_UP dot_up @ 0x44: f32,
        /// The scratch channel.
        CHANNEL channel @ 0x48: [u32; 8],
        /// The graph's definition.
        GRAPH_DEFINITION graph_definition @ 0x68: u32,
        /// The unit's slot, scaled by 12.
        SCALED scaled @ 0x6c: u32,
        /// The basis' forward.
        FORWARD forward @ 0x74: [f32; 3],
        /// The side axis.
        SIDE side @ 0x80: [f32; 3],
        /// The basis' up.
        UP up @ 0x8c: [f32; 3],
        /// The first aim blend channel.
        BLEND_CHANNEL_A blend_channel_a @ 0xa4: [u32; 8],
        /// The second aim blend channel.
        BLEND_CHANNEL_B blend_channel_b @ 0xc4: [u32; 8],
    }
}

guest_layout::layout! {
    /// The scratch channel's fields.
    pub struct Channel: 0x20 {
        /// The graph tag, none first.
        TAG tag @ 0x00: u32,
        CLIP_LOW clip_low @ 0x04: u16,
        /// The animation index, `ffff` for none.
        INDEX index @ 0x06: u16,
        NONE_A none_a @ 0x08: u32,
        NONE_B none_b @ 0x0c: u8,
        NONE_C none_c @ 0x0d: u8,
        NONE_WORD none_word @ 0x0e: u16,
        ZERO_A zero_a @ 0x10: u8,
        ZERO_B zero_b @ 0x11: u8,
        ZERO_WORD zero_word @ 0x12: u16,
        WORD_A word_a @ 0x14: u16,
        WORD_B word_b @ 0x16: u16,
        /// The weight, 1.0.
        WEIGHT weight @ 0x18: u32,
        ZERO zero @ 0x1c: u32,
    }
}

guest_layout::layout! {
    /// The unit's animation channels, at body + `UnitPart::CHANNELS_OFFSET`.
    pub struct Pose: 0x124 {
        /// Bit 1 aim channels, bit 5 aim set, bit 6 look set.
        FLAGS flags @ 0x00: u8,
        /// Bit zero permits the animation update to continue at `111883`.
        UPDATE_FLAGS update_flags @ 0x01: u8,
        /// Replaces the requested state name when set (`111650`).
        STATE_OVERRIDE state_override @ 0x2c: u32,
        /// The scale channel's word.
        BLINK_WORD blink_word @ 0x36: u16,
        /// The seat state.
        SEAT_STATE seat_state @ 0x80: u32,
        /// Whether the seat state is live.
        SEAT_LIVE seat_live @ 0x81: u8,
        /// The second blend state.
        BLEND_STATE_B blend_state_b @ 0x88: u32,
        /// The look state.
        LOOK_STATE look_state @ 0x8c: u32,
        /// Whether the look state is live.
        LOOK_LIVE look_live @ 0x8d: u8,
        /// The aim state.
        AIM_STATE aim_state @ 0x90: u32,
        /// Whether the aim state is live.
        AIM_LIVE aim_live @ 0x91: u8,
        /// The base channel.
        BASE base @ 0x9c: u32,
        /// The second channel.
        SECOND second @ 0xbc: u32,
        /// The action channel.
        ACTION action @ 0xdc: u32,
        /// The action's animation index.
        ACTION_INDEX action_index @ 0xe2: u16,
        /// The first aim track.
        TRACK_A track_a @ 0xfc: u32,
        /// The second aim track.
        TRACK_B track_b @ 0x100: u32,
        /// The first overlay's handle.
        OVERLAY_A overlay_a @ 0x104: u32,
        /// The first overlay's index.
        OVERLAY_A_INDEX overlay_a_index @ 0x106: u16,
        /// The second overlay's handle.
        OVERLAY_B overlay_b @ 0x108: u32,
        /// The second overlay's index.
        OVERLAY_B_INDEX overlay_b_index @ 0x10a: u16,
        /// The first seat overlay's handle.
        SEAT_A seat_a @ 0x10c: u32,
        /// The first seat overlay's index.
        SEAT_A_INDEX seat_a_index @ 0x10e: u16,
        /// The second seat overlay's handle.
        SEAT_B seat_b @ 0x110: u32,
        /// The second seat overlay's index.
        SEAT_B_INDEX seat_b_index @ 0x112: u16,
        /// The look track.
        LOOK_TRACK look_track @ 0x114: u32,
        /// The three aim channels.
        AIM_CHANNELS aim_channels @ 0x118: [u32; 3],
        /// The parent's handle.
        PARENT parent @ 0x28: u32,
    }
}

guest_layout::layout! {
    /// A channel's head: its graph and animation index.
    pub struct ChannelHead: 8 {
        /// The graph tag.
        TAG tag @ 0x00: u32,
        /// The animation index.
        INDEX index @ 0x06: u16,
    }
}

guest_layout::layout! {
    /// An aim track's extents, in half-words and floats.
    pub struct Track: 0x18 {
        LEFT left @ 0x00: f32,
        RIGHT right @ 0x04: f32,
        LEFT_STEPS left_steps @ 0x08: u16,
        RIGHT_STEPS right_steps @ 0x0a: u16,
        TOP top @ 0x0c: f32,
        BOTTOM bottom @ 0x10: f32,
        TOP_STEPS top_steps @ 0x14: u16,
        BOTTOM_STEPS bottom_steps @ 0x16: u16,
    }
}

guest_layout::layout! {
    /// The extents a track writes into the pose.
    pub struct Extents: 0x14 {
        LEFT left @ 0x04: f32,
        RIGHT right @ 0x08: f32,
        TOP top @ 0x0c: f32,
        BOTTOM bottom @ 0x10: f32,
    }
}

guest_layout::layout! {
    /// The animation state's and the swept record's fields.
    pub struct Action: 0x20 {
        /// The action's weight.
        WEIGHT weight @ 0x1c: f32,
    }
}

guest_layout::layout! {
    /// The global default angles.
    pub struct Angles: 8 {
        YAW yaw @ 0: u32,
        PITCH pitch @ 4: u32,
    }
}

/// `112070`'s frame below `E`: `sub esp, d4`, then `ebx`, `ebp`, `esi`,
/// `edi` saved.
pub const UNIT_POSE_FRAME: u32 = 0xe4;
/// `112dc0`'s at its calls: `esi`, `edi` saved.
pub const UNIT_AFTER_ROOT_FRAME: u32 = 8;

/// `c8fc0 (ecx unit) -> eax`: the unit's action animation record (`+1c`
/// its weight), or 0.
pub const ACTION_ANIMATION: u32 = points::UNIT_ACTION_ANIMATION.base;
/// `1c6470 (eax channel, edx mask; handle, -1, -1, -1, -1) -> al`; `ret 14`.
pub const CHANNEL_BIND: u32 = points::ANIMATION_CHANNEL_BIND.base;
/// `1cc150 (eax block, esi out)`: the block's scale animation.
pub const BLOCK_SCALE: u32 = points::ANIMATION_BLOCK_SCALE.base;
/// `1cb490 (eax block, ebx flags; channel, handle) -> al`; `ret 8`.
pub const CHANNEL_SET: u32 = points::ANIMATION_CHANNEL_SET.base;
/// `1c7200 (ebx channel, edx s0; weight, 1.0, s1, s2)`; `ret 10`.
pub const CHANNEL_OVERLAY: u32 = points::ANIMATION_CHANNEL_OVERLAY.base;
/// `b9fc0 (eax object, esi forward, edi up)`.
pub const WORLD_BASIS: u32 = points::OBJECT_WORLD_BASIS.base;
/// `1daf30 (eax graph; handle) -> eax`; `ret 4`: the aim track, or 0. The
/// kernel runs it in Rust ([`tracks::graph_track`]); the point is what the
/// differential runs the lifted original of.
pub const GRAPH_TRACK: u32 = points::ANIM_GRAPH_TRACK.base;
/// `111590 (eax unit; which) -> al`; `ret 4`. The kernel runs it in Rust
/// ([`tracks::track_gate`]).
pub const UNIT_TRACK_GATE: u32 = points::UNIT_TRACK_GATE.base;
/// `1c7100 (esi channel; yaw, pitch, weight, s0, s1, s2)`; `ret 18`.
pub const CHANNEL_AIM: u32 = points::ANIMATION_CHANNEL_AIM.base;
/// `1cb410 (eax block, ebx flags; channel, handle, -1, -1, -1, -1) -> al`; `ret 18`.
pub const CHANNEL_SET_FLAGS: u32 = points::ANIMATION_CHANNEL_SET_FLAGS.base;

/// Every guest function the two kernels call.
pub const GUEST_CALLS: [u32; 11] = [
    CHANNEL_EVALUATE,
    ACTION_ANIMATION,
    CHANNEL_BIND,
    BLOCK_SCALE,
    CHANNEL_SET,
    CHANNEL_OVERLAY,
    WORLD_BASIS,
    PRELOAD,
    CHANNEL_AIM,
    CHANNEL_SET_FLAGS,
    LOOKUP,
];

/// `.rdata` constants `112070` reads.
pub mod global {
    /// `0.5`: the aim weight's scale and offset.
    pub const HALF: u32 = 0x0045_dbbc;
    /// The blend weight below which the aim's second channel is skipped.
    pub const FULL: u32 = 0x0045_dc78;
    /// The state step's rate when the track gate answers.
    pub const RATE_ON: u32 = 0x0044_54e4;
    /// The state step's rate otherwise.
    pub const RATE_OFF: u32 = 0x0045_dcd0;
    /// The pointer to the two default aim angles.
    pub const DEFAULT_ANGLES: u32 = 0x0046_87c4;
    /// The scale-animation block word that skips the aim (`+7c`).
    pub const NO_AIM: u32 = 0x0e00_00c2;
    /// The two block words (`+7c`) whose aim waits on `10ee20`.
    pub const WAIT_A: u32 = 0x0700_005c;
    pub const WAIT_B: u32 = 0x0700_005d;
}
use global::*;

/// The game thread's x87 control word (53-bit precision, round to
/// nearest, every exception masked).
const CONTROL_WORD: u16 = 0x027f;

/// The x87 steps `112070` runs, on the `x87` model under the game's
/// control word, retail's operands in retail's order. A step the model
/// does not take logs a gap and carries on with what the model left.
struct X87(X87Abi);

impl X87 {
    fn new() -> Self {
        X87(X87Abi { control: CONTROL_WORD, ..X87Abi::default() })
    }

    fn ok(&self, what: &str, code: u32) -> u32 {
        if code & fp::status::MASK != fp::status::OK {
            logging::gap!((), "unit pose 112070: the x87 model does not take the {what} ({code:#x})");
        }
        code
    }

    /// `fld dword`.
    fn ld(&mut self, bits: u32) {
        let c = fp::ld_f32(&mut self.0, bits);
        self.ok("fld", c);
    }

    /// `f<op> st, dword`.
    fn op(&mut self, op: u32, bits: u32) {
        let c = fp::arith(&mut self.0, op, 0, src_kind::F32, u64::from(bits));
        self.ok("arithmetic", c);
    }

    fn unary(&mut self, what: &str, op: u32) {
        let c = fp::unary(&mut self.0, op);
        self.ok(what, c);
    }

    /// `fld [small]; fcomip st, st(1); fstp st(0)`: whether `small` is
    /// above `st(0)` (`ja`), both popped.
    fn small_above(&mut self, small: u32) -> bool {
        self.ld(small);
        let flags = fp::cmp(&mut self.0, 0, src_kind::ST, 1, 1, true);
        let flags = self.ok("fcomip", flags);
        let c = fp::st_st(&mut self.0, 0, true);
        self.ok("fstp st", c);
        flags & (fp::EFL_CF | fp::EFL_ZF) == 0
    }

    /// `fld dword; fabs; fld [small]; fcomip; fstp st(0)`: `small > |v|`.
    fn small_above_abs(&mut self, v: u32, small: u32) -> bool {
        self.ld(v);
        self.unary("fabs", unary_op::ABS);
        self.small_above(small)
    }
}


guest_layout::layout! {
    /// A vector.
    pub struct Vector: 0xc {
        X x @ 0x0: f32,
        Y y @ 0x4: f32,
        Z z @ 0x8: f32,
    }
}

/// `cvtsi2ss` of a signed half-word.
fn half_word(v: u16) -> f32 {
    f32::from(v as i16)
}

/// A track's four extents (`[p] * (i16)[p+8]` negated, `[p+4] *
/// (i16)[p+a]`, `[p+c] * (i16)[p+14]` negated, `[p+10] * (i16)[p+16]`)
/// into `out..out+10`.
fn extents<H: Callout>(h: &mut H, x: &mut Sse, p: u32, out: u32) {
    let a = x.mul(half_word(h.field(p, Track::LEFT_STEPS)), h.field(p, Track::LEFT));
    let a = x.sub(0.0, a);
    h.set_field(out, Extents::LEFT, a);
    let b = x.mul(half_word(h.field(p, Track::RIGHT_STEPS)), h.field(p, Track::RIGHT));
    h.set_field(out, Extents::RIGHT, b);
    let c = x.mul(half_word(h.field(p, Track::TOP_STEPS)), h.field(p, Track::TOP));
    let c = x.sub(0.0, c);
    h.set_field(out, Extents::TOP, c);
    let d = x.mul(half_word(h.field(p, Track::BOTTOM_STEPS)), h.field(p, Track::BOTTOM));
    h.set_field(out, Extents::BOTTOM, d);
}

/// The dot products of the vector at `v` (`x`, `y`, `z`) with the forward,
/// the side and the up of the frame at `a`, in retail's order:
/// `(f.z v.z + f.y v.y) + v.x f.x` and the same for the other two.
fn dots<H: Callout>(h: &H, x: &mut Sse, a: u32, v: u32) -> [f32; 3] {
    let (vx, vy, vz) = (h.field(v, Vector::X), h.field(v, Vector::Y), h.field(v, Vector::Z));
    let mut out = [0.0; 3];
    for (k, base) in [Frame::FORWARD, Frame::SIDE, Frame::UP].into_iter().enumerate() {
        let z = x.mul(h.element(a, base, 2), vz);
        let y = x.mul(h.element(a, base, 1), vy);
        let s = x.add(z, y);
        let xx = x.mul(vx, h.element(a, base, 0));
        out[k] = x.add(s, xx);
    }
    out
}

/// The unit part's channels, from the body: `body + [body+33e]`.
fn channels_of<H: Callout>(h: &H, body: u32) -> u32 {
    (h.field(kind_part(body), UnitPart::CHANNELS_OFFSET) as i32 as u32).wrapping_add(body)
}

/// `1c62f0 (ecx channel)`: the channel record cleared, no graph or
/// animation (`-1` and `ffff`s), its flags and words 0, its weight `one`
/// (`[45dbc0]`). `112070`'s prologue clears the scratch channel inline, with
/// the same stores.
fn reset_channel<H: Callout>(h: &mut H, channel: u32) {
    let one = h.read_u32(ONE);
    h.set_field(channel, Channel::TAG, NONE);
    h.set_field(channel, Channel::CLIP_LOW, 0xffff);
    h.set_field(channel, Channel::INDEX, 0xffff);
    h.set_field(channel, Channel::NONE_A, NONE);
    h.set_field(channel, Channel::NONE_B, 0xff);
    h.set_field(channel, Channel::NONE_C, 0xff);
    h.set_field(channel, Channel::NONE_WORD, 0xffff);
    h.set_field(channel, Channel::ZERO_A, 0);
    h.set_field(channel, Channel::ZERO_B, 0);
    h.set_field(channel, Channel::ZERO_WORD, 0);
    h.set_field(channel, Channel::WORD_A, 0);
    h.set_field(channel, Channel::WORD_B, 0);
    h.set_field(channel, Channel::WEIGHT, one);
    h.set_field(channel, Channel::ZERO, 0);
}

/// `112070 (unit, s0, s1, s2)`; `ret 10`, entered at `entry` (`E`).
pub async fn unit_pose<H: Callout>(h: &mut H, entry: u32, unit: u32, s: [u32; 3]) {
    let a = entry.wrapping_sub(UNIT_POSE_FRAME);
    h.enter(a);
    let [s0, s1, s2] = s;
    let mut x = Sse::new();

    // The prologue: the body, the animation block, the unit part `U`, the
    // definitions, and the scratch channel.
    let scaled = header_offset(unit);
    let body = slot_body(h, scaled);
    let tag = h.field(body, ObjectCore::DEFINITION).0;
    let block = (h.field(body, ObjectCore::ANIMATION_MANAGER) as i32 as u32).wrapping_add(body);
    let graph = h.field(block, AnimationBlock::STATE);
    let u = channels_of(h, body);
    h.set_field(a, Frame::SCALED, scaled);
    let def = h.definition(tag);
    h.set_field(a, Frame::DEFINITION, def);
    let model = h.field(def, Obje::MODEL).0;
    let graph_def = h.definition(graph);
    h.set_field(a, Frame::GRAPH_DEFINITION, graph_def);
    let model_graph = h.field(h.definition(model), Hlmt::RENDER_MODEL).0;
    let model_graph_def = h.definition(model_graph);
    let channel = a.wrapping_add(Frame::CHANNEL.offset);
    reset_channel(h, channel);
    h.set_field(a, Frame::BODY, body);
    h.set_field(a, Frame::BLOCK, block);
    h.set_field(a, Frame::MODEL_GRAPH, model_graph_def);

    let (mut esi, mut edi) = (block, body);
    let evaluate = |at: u32, weight: u32, esi: u32, edi: u32| {
        GuestCall::new(CHANNEL_EVALUATE).ebx(at).esi(esi).edi(edi).args([weight, s0, s1, s2])
    };

    // The base and second channels.
    for (at, regs) in [(u.wrapping_add(Pose::BASE.offset), (s0, s1)), (u.wrapping_add(Pose::SECOND.offset), (s1, s0))] {
        if h.field(at, ChannelHead::TAG) != NONE && h.field(at, ChannelHead::INDEX) != 0xffff {
            let c = evaluate(at, ONE_BITS, esi, edi).eax(at).ecx(regs.0).edx(regs.1);
            h.call("unit pose channel 1c6f60", c).await;
        }
    }
    // The action channel, weighted by its record when `10f890` answers.
    if h.field(u, Pose::ACTION) != NONE && h.field(u, Pose::ACTION_INDEX) != 0xffff {
        let c = GuestCall::new(ACTION_ANIMATION).ecx(unit).ebx(NONE).esi(esi).edi(edi);
        let record = h.call("unit pose action animation c8fc0", c).await.eax;
        // The record lookup may have changed the unit or its channels.
        let pose = channels_of(h, slot_body(h, scaled));
        let action = Pose::ACTION.at(pose);
        let Ok(weighted) = running_damage_overlay(h.field(pose, Pose::ACTION), |field| {
            Ok::<_, std::convert::Infallible>(match field {
                ActionField(Playback::Index) => h.field(action, AnimationChannel::INDEX).into(),
                ActionField(Playback::Playing) => h.field(action, AnimationChannel::PLAYING).into(),
                ActionField(Playback::State) => h.field(action, AnimationChannel::STATE).into(),
                PoseFlags => h.field(pose, Pose::FLAGS).into(),
            })
        });
        let at = u.wrapping_add(Pose::ACTION.offset);
        let c = if weighted && record != 0 && x.above(h.field(record, Action::WEIGHT), h.f32_at(ZERO)) {
            let w = h.field(record, Action::WEIGHT).to_bits();
            evaluate(at, w, esi, edi).eax(w).ecx(s1).edx(s0)
        } else {
            evaluate(at, ONE_BITS, esi, edi).eax(s0).ecx(s2).edx(s1)
        };
        h.call("unit pose action channel 1c6f60", c).await;
    }
    // The two overlays, bound into the scratch channel.
    for (word, handle, mask) in
        [(Pose::OVERLAY_A_INDEX, Pose::OVERLAY_A, 0x400u32), (Pose::OVERLAY_B_INDEX, Pose::OVERLAY_B, 0x800)]
    {
        if h.field(u, word) == 0xffff {
            continue;
        }
        let graph = h.field(block, AnimationBlock::STATE);
        if graph == NONE {
            continue;
        }
        let handle = h.field(u, handle);
        let c = GuestCall::new(CHANNEL_BIND)
            .eax(channel)
            .ecx(graph)
            .edx(mask)
            .ebx(NONE)
            .esi(esi)
            .edi(edi)
            .args([handle, NONE, NONE, NONE, NONE]);
        if h.call("unit pose overlay bind 1c6470", c).await.eax as u8 != 0 {
            let c = evaluate(channel, ONE_BITS, esi, edi).eax(s0).ecx(s2).edx(s1);
            h.call("unit pose overlay 1c6f60", c).await;
        }
    }
    let flags = h.field(u, Pose::FLAGS);
    h.set_field(u, Pose::FLAGS, flags & 0x9f);

    let def = h.field(a, Frame::DEFINITION);
    'aim: {
        let block = h.field(a, Frame::BLOCK);
        if (h.field(def, Unit::UNIT_FLAGS) >> 11) & 1 != 0 || h.field(block, AnimationBlock::STATE) == NONE {
            break 'aim;
        }
        // The scale channel, weighted by the unit's dialogue decay.
        if x.above(h.field(kind_part(edi), UnitPart::DIALOGUE_DECAY), h.f32_at(ZERO)) {
            let b = slot_body(h, h.field(a, Frame::SCALED));
            let off = h.field(kind_part(b), UnitPart::CHANNELS_OFFSET) as i32 as u32;
            if h.field(off.wrapping_add(b), Pose::BLINK_WORD) == 0xffff {
                esi = a.wrapping_add(Frame::SCALE_HANDLE.offset);
                // `ecx` is the offset still: `1cc150` pushes it as its out word's slot.
                let c = GuestCall::new(BLOCK_SCALE).eax(h.field(a, Frame::BLOCK)).ebx(NONE).esi(esi).edi(edi).ecx(off);
                h.call("unit pose scale 1cc150", c).await;
                if h.field(a, Frame::SCALE_INDEX) != 0xffff {
                    let handle = h.field(a, Frame::SCALE_HANDLE);
                    let c = GuestCall::new(CHANNEL_SET)
                        .eax(h.field(a, Frame::BLOCK))
                        .edx(handle)
                        .ebx(0)
                        .esi(esi)
                        .edi(edi)
                        .args([channel, handle]);
                    if h.call("unit pose scale channel 1cb490", c).await.eax as u8 != 0 {
                        let w = h.field(kind_part(edi), UnitPart::DIALOGUE_DECAY).to_bits();
                        let c = evaluate(channel, w, esi, edi).eax(s0).ecx(w).edx(s1);
                        h.call("unit pose scale 1c6f60", c).await;
                    }
                }
            }
        }
        if h.field(h.field(a, Frame::BLOCK), block_tail::OVERLAY_NAME) == NO_AIM {
            break 'aim;
        }
        // The three aim channels, each weighted `[288 + 4i] * 0.5 + 0.5`
        // clamped to `[0, 1]`, skipped within `[45dbdc]` of the half.
        if (h.field(u, Pose::FLAGS) >> 1) & 1 != 0 {
            esi = kind_part(body).wrapping_add(UnitPart::CONTROL_BLEND.offset);
            edi = u.wrapping_add(Pose::AIM_CHANNELS.offset);
            h.set_field(a, Frame::AIM_COUNT, 3);
            loop {
                let handle = h.read_u32(edi);
                // 0x1123fa stores even an empty channel before branching.
                // This slot still holds MODEL_GRAPH on the first iteration.
                h.set_field(a, Frame::AIM_HANDLE, handle);
                if (handle >> 16) as u16 != 0xffff {
                    let half = h.f32_at(HALF);
                    let w = x.mul(h.f32_at(esi), half);
                    let w = x.add(w, half);
                    h.set_field(a, Frame::AIM_WEIGHT, w);
                    if x.above(0.0, w) {
                        h.set_field(a, Frame::AIM_WEIGHT, 0.0);
                    } else {
                        let one = h.f32_at(ONE);
                        if x.above(w, one) {
                            h.set_field(a, Frame::AIM_WEIGHT, one);
                        }
                    }
                    let mut f = X87::new();
                    f.ld(h.field(a, Frame::AIM_WEIGHT).to_bits());
                    f.op(arith_op::SUB, h.read_u32(HALF));
                    f.unary("fabs", unary_op::ABS);
                    if !f.small_above(h.read_u32(SMALL)) {
                        let c = GuestCall::new(CHANNEL_SET)
                            .eax(h.field(a, Frame::BLOCK))
                            .ecx(channel)
                            .ebx(0)
                            .esi(esi)
                            .edi(edi)
                            .args([channel, handle]);
                        if h.call("unit pose aim channel 1cb490", c).await.eax as u8 != 0 {
                            let w = h.field(a, Frame::AIM_WEIGHT).to_bits();
                            let c = GuestCall::new(CHANNEL_OVERLAY)
                                .eax(s1)
                                .ecx(w)
                                .edx(s0)
                                .ebx(channel)
                                .esi(esi)
                                .edi(edi)
                                .args([w, ONE_BITS, s1, s2]);
                            h.call("unit pose aim overlay 1c7200", c).await;
                        }
                    }
                }
                let n = h.field(a, Frame::AIM_COUNT).wrapping_sub(1);
                edi = edi.wrapping_add(4);
                esi = esi.wrapping_add(4);
                h.set_field(a, Frame::AIM_COUNT, n);
                if n == 0 {
                    break;
                }
            }
        }
        if (h.field(h.field(a, Frame::DEFINITION), Unit::UNIT_FLAGS) >> 10) & 1 != 0 {
            break 'aim;
        }
        // The basis, the side axis and the two aim tracks.
        let angles = h.read_u32(DEFAULT_ANGLES);
        let (yaw0, pitch0) = (h.field(angles, Angles::YAW), h.field(angles, Angles::PITCH));
        esi = a.wrapping_add(Frame::FORWARD.offset);
        edi = a.wrapping_add(Frame::UP.offset);
        h.set_field(a, Frame::YAW, yaw0);
        h.set_field(a, Frame::PITCH, pitch0);
        let c = GuestCall::new(WORLD_BASIS).eax(unit).ebx(NONE).esi(esi).edi(edi);
        h.call("unit pose basis b9fc0", c).await;
        let mut ebx = NONE;
        aim_and_look(h, &mut x, a, unit, body, u, s, &mut esi, &mut edi, &mut ebx).await;
    }
    seat_overlays(h, a, u, s, esi, edi).await;
}

/// `112070` from the basis's return (`1124e6`) to the look step's end
/// (`112c59`): the aim tracks and their blend, then the look track.
#[allow(clippy::too_many_arguments)]
async fn aim_and_look<H: Callout>(
    h: &mut H,
    x: &mut Sse,
    a: u32,
    unit: u32,
    body: u32,
    u: u32,
    s: [u32; 3],
    esi: &mut u32,
    edi: &mut u32,
    ebx: &mut u32,
) {
    let [s0, s1, s2] = s;
    let channel = a.wrapping_add(Frame::CHANNEL.offset);
    let small = h.f32_at(SMALL);

    // The side axis `up x forward`.
    let (fx, fy, fz) =
        (h.element(a, Frame::FORWARD, 0), h.element(a, Frame::FORWARD, 1), h.element(a, Frame::FORWARD, 2));
    let (ux, uy, uz) = (h.element(a, Frame::UP, 0), h.element(a, Frame::UP, 1), h.element(a, Frame::UP, 2));
    let fc = h.field(u, Pose::TRACK_A);
    let track_b = h.field(u, Pose::TRACK_B);
    let t5 = x.mul(uz, fy);
    let t3 = x.mul(fz, uy);
    let sx = x.sub(t3, t5);
    h.set_field(a, Frame::TRACK_A, fc);
    let t4 = x.mul(uz, fx);
    let t6 = x.mul(fz, ux);
    let t0 = x.mul(fy, ux);
    let t1 = x.mul(uy, fx);
    let sy = x.sub(t4, t6);
    let sz = x.sub(t0, t1);
    h.set_element(a, Frame::SIDE, 0, sx);
    h.set_element(a, Frame::SIDE, 1, sy);
    h.set_element(a, Frame::SIDE, 2, sz);
    h.set_field(a, Frame::GATE, 0);
    h.set_field(a, Frame::TRACK_B, track_b);

    // Whether a track was found: else straight to the state step (`1129c5`).
    let tracked = 'tracks: {
        if (fc >> 16) as u16 == 0xffff && (track_b >> 16) as u16 == 0xffff {
            break 'tracks false;
        }
        *esi = 0;
        *edi = 0;
        if (fc >> 16) as u16 != 0xffff {
            // `1daf30`, in Rust.
            let (graph, handle) = (h.field(a, Frame::GRAPH_DEFINITION), h.field(a, Frame::TRACK_A));
            *esi = graph_track(h, a, graph, handle).await;
        }
        if h.field(a, Frame::TRACK_B_INDEX) != 0xffff {
            let (graph, handle) = (h.field(a, Frame::GRAPH_DEFINITION), h.field(a, Frame::TRACK_B));
            *edi = graph_track(h, a, graph, handle).await;
        }
        if *esi == 0 && *edi == 0 {
            break 'tracks false;
        }
        // The aim direction against the basis: yaw and pitch.
        let [d_f, d_s, d_u] = dots(h, x, a, kind_part(body).wrapping_add(UnitPart::AIM.offset));
        h.set_field(a, Frame::DOT_FORWARD, d_f);
        h.set_field(a, Frame::DOT_SIDE, d_s);
        h.set_field(a, Frame::DOT_UP, d_u);
        let flags = h.field(u, Pose::FLAGS);
        h.set_field(u, Pose::FLAGS, flags | 0x20);
        let [yaw, pitch] = aim_angles([d_f, d_s, d_u]);
        h.set_field(a, Frame::YAW, yaw.to_bits());
        h.set_field(a, Frame::PITCH, pitch.to_bits());
        if *esi != 0 {
            extents(h, x, *esi, u);
        } else if *edi != 0 {
            extents(h, x, *edi, u);
        }
        true
    };
    // `112769`: the gate, whether both angles are within `[45dbdc]`, and
    // the blend.
    let rate = if !tracked {
        h.read_u32(RATE_OFF)
    } else {
        // `111590`, in Rust.
        let gate = track_gate(h, a, unit, 4).await;
        h.set_field(a, Frame::GATE, gate);
        let block = h.field(a, Frame::BLOCK);
        let word = h.field(block, block_tail::OVERLAY_NAME);
        if word == WAIT_A || word == WAIT_B {
            // `10ee20`, in Rust.
            if !block_done(&*h, block) {
                h.set_field(a, Frame::GATE, 0);
            }
        }
        let mut f = X87::new();
        if f.small_above_abs(h.field(a, Frame::PITCH), h.read_u32(SMALL)) {
            h.set_field(a, Frame::SETTLED, 1);
            if !f.small_above_abs(h.field(a, Frame::YAW), h.read_u32(SMALL)) {
                h.set_field(a, Frame::SETTLED, 0);
            }
        } else {
            h.set_field(a, Frame::SETTLED, 0);
        }
        aim_blend(h, x, a, u, s, esi, edi, ebx, small).await;
        if h.field(a, Frame::GATE) != 0 { h.read_u32(RATE_ON) } else { h.read_u32(RATE_OFF) }
    };
    // `1129cd`: the aim state's step.
    let bl = h.field(a, Frame::GATE);
    *ebx = (*ebx & !0xff) | u32::from(bl);
    h.set_field(a, Frame::AIM_RATE, rate);
    // `1d9240`, in Rust.
    set_status_at(h, u.wrapping_add(Pose::AIM_STATE.offset), f32::from_bits(rate), bl != 0);

    // `1129e7`: the look track.
    *esi = h.field(a, Frame::BODY);
    let b = *esi;
    h.set_field(a, Frame::GATE, 0);
    let look = 'look: {
        if h.field(kind_part(b), UnitPart::WEAPON_INDEX) == -1 && h.field(kind_part(b), UnitPart::PLAYER).0 == NONE {
            break 'look None;
        }
        *edi = h.field(u, Pose::LOOK_TRACK);
        h.set_field(a, Frame::LOOK_HANDLE, *edi);
        if (*edi >> 16) as u16 == 0xffff {
            break 'look None;
        }
        *ebx = 0;
        let c = GuestCall::new(CHANNEL_SET)
            .eax(h.field(a, Frame::BLOCK))
            .ecx(channel)
            .ebx(0)
            .esi(*esi)
            .edi(*edi)
            .args([channel, *edi]);
        h.call("unit pose look channel 1cb490", c).await;
        if h.field(channel, Channel::TAG) == NONE || h.field(channel, Channel::INDEX) == 0xffff {
            break 'look None;
        }
        let graph = h.field(a, Frame::GRAPH_DEFINITION);
        let track = graph_track(h, a, graph, *edi).await;
        if track == 0 {
            break 'look None;
        }
        Some(track)
    };
    let rate = match look {
        None => h.read_u32(RATE_OFF),
        Some(track) => {
            let [d_f, d_s, d_u] = dots(h, x, a, kind_part(b).wrapping_add(UnitPart::LOOK.offset));
            h.set_field(a, Frame::DOT_FORWARD, d_f);
            h.set_field(a, Frame::DOT_SIDE, d_s);
            h.set_field(a, Frame::DOT_UP, d_u);
            // `11df30 (eax A+2c, ecx A+3c)`, in Rust.
            let [yaw, pitch] = euler_angles2d_from_vector3d([d_f, d_s, d_u]);
            h.set_field(a, Frame::LOOK_YAW, yaw);
            h.set_field(a, Frame::LOOK_PITCH, pitch);
            let flags = h.field(u, Pose::FLAGS);
            h.set_field(u, Pose::FLAGS, flags | 0x40);
            let dyaw = x.sub(h.field(a, Frame::LOOK_YAW), f32::from_bits(h.field(a, Frame::YAW)));
            h.set_field(a, Frame::LOOK_YAW, dyaw);
            let dpitch = x.sub(h.field(a, Frame::LOOK_PITCH), f32::from_bits(h.field(a, Frame::PITCH)));
            h.set_field(a, Frame::LOOK_PITCH, dpitch);
            extents(h, x, track, u.wrapping_add(0x10));
            let bl = track_gate(h, a, unit, 5).await;
            *ebx = u32::from(bl);
            h.set_field(a, Frame::GATE, bl);
            if h.field(u, Pose::LOOK_LIVE) != 0 {
                // `1d9370`, in Rust.
                let w = ratio_at(&*h, u.wrapping_add(Pose::LOOK_STATE.offset));
                h.set_field(a, Frame::LOOK_WEIGHT, w.to_bits());
                if x.above(w, small) {
                    let mut f = X87::new();
                    let settled = !x.above(h.f32_at(FULL), w)
                        && f.small_above_abs(h.field(a, Frame::LOOK_YAW).to_bits(), h.read_u32(SMALL))
                        && f.small_above_abs(h.field(a, Frame::LOOK_PITCH).to_bits(), h.read_u32(SMALL));
                    if !settled {
                        let (w, dp, dy) = (
                            h.field(a, Frame::LOOK_WEIGHT),
                            h.field(a, Frame::LOOK_PITCH).to_bits(),
                            h.field(a, Frame::LOOK_YAW).to_bits(),
                        );
                        let c = GuestCall::new(CHANNEL_AIM)
                            .eax(dp)
                            .ecx(dy)
                            .edx(w)
                            .ebx(*ebx)
                            .esi(channel)
                            .edi(*edi)
                            .args([dy, dp, w, s0, s1, s2]);
                        h.call("unit pose look 1c7100", c).await;
                        *esi = channel;
                    }
                }
            }
            if bl != 0 { h.read_u32(RATE_ON) } else { h.read_u32(RATE_OFF) }
        }
    };
    // `112c3f`: the look state's step.
    let bl = h.field(a, Frame::GATE);
    *ebx = (*ebx & !0xff) | u32::from(bl);
    h.set_field(a, Frame::LOOK_RATE, rate);
    // `1d9240`, in Rust.
    set_status_at(h, u.wrapping_add(Pose::LOOK_STATE.offset), f32::from_bits(rate), bl != 0);
    *ebx = NONE;
}

/// `112070`'s aim blend (`1127cb` to `1129b5`): with the blend state
/// (`U+90`) live, the two aim channels in the frame set from the tracks and
/// evaluated by `1c7100` at the yaw and pitch, weighted by the states'
/// weights.
#[allow(clippy::too_many_arguments)]
async fn aim_blend<H: Callout>(
    h: &mut H,
    x: &mut Sse,
    a: u32,
    u: u32,
    s: [u32; 3],
    esi: &mut u32,
    edi: &mut u32,
    ebx: &mut u32,
    small: f32,
) {
    let [s0, s1, s2] = s;
    let channel_a = a.wrapping_add(Frame::BLEND_CHANNEL_A.offset);
    let channel_b = a.wrapping_add(Frame::BLEND_CHANNEL_B.offset);
    if h.field(u, Pose::AIM_LIVE) == 0 {
        return;
    }
    // `1d9370` twice and `1c62f0` twice, in Rust.
    let wa = ratio_at(&*h, u.wrapping_add(Pose::AIM_STATE.offset));
    h.set_field(a, Frame::BLEND_A_WEIGHT, wa);
    let wb = ratio_at(&*h, u.wrapping_add(Pose::BLEND_STATE_B.offset));
    h.set_field(a, Frame::BLEND_B_WEIGHT, wb);
    reset_channel(h, channel_a);
    reset_channel(h, channel_b);
    *ebx = 0;
    let fc = h.field(a, Frame::TRACK_A);
    let block = h.field(a, Frame::BLOCK);
    let c = GuestCall::new(CHANNEL_SET).eax(block).ecx(channel_a).ebx(0).esi(*esi).edi(*edi).args([channel_a, fc]);
    h.call("unit pose blend channel 1cb490", c).await;
    let b = h.field(a, Frame::TRACK_B);
    let block = h.field(a, Frame::BLOCK);
    let c = GuestCall::new(CHANNEL_SET).eax(block).edx(b).ebx(0).esi(*esi).edi(*edi).args([channel_b, b]);
    h.call("unit pose blend channel 1cb490", c).await;
    let wa = h.field(a, Frame::BLEND_A_WEIGHT);
    if !x.above(wa, small) {
        return;
    }
    let skip_unsettled = |h: &H| h.field(a, Frame::SETTLED) != 0;
    match (*esi != 0, *edi != 0) {
        (true, true) => {
            let one = h.f32_at(ONE);
            let wb = h.field(a, Frame::BLEND_B_WEIGHT);
            let (yaw, pitch) = (h.field(a, Frame::YAW), h.field(a, Frame::PITCH));
            *edi = yaw;
            *ebx = pitch;
            let w0 = x.sub(one, wb);
            let w0 = x.mul(w0, wa);
            let w0_small = x.above(small, w0);
            let w1 = x.mul(wb, wa);
            h.set_field(a, Frame::BLEND_FIRST, w0);
            h.set_field(a, Frame::BLEND_SECOND, w1);
            // Whether the first channel runs, then whether the second does.
            let second = if w0_small {
                h.set_field(a, Frame::BLEND_SECOND, one);
                true
            } else {
                let first = if x.above(small, w1) {
                    h.set_field(a, Frame::BLEND_FIRST, one);
                    h.set_field(a, Frame::BLEND_SECOND, 0.0);
                    !skip_unsettled(h)
                } else if !x.above(w0, small) {
                    false
                } else {
                    x.above(h.f32_at(FULL), w0) || !skip_unsettled(h)
                };
                if first {
                    let w = h.field(a, Frame::BLEND_FIRST_BITS);
                    *esi = channel_a;
                    let c = GuestCall::new(CHANNEL_AIM)
                        .eax(s0)
                        .ecx(w)
                        .edx(s1)
                        .ebx(pitch)
                        .esi(*esi)
                        .edi(yaw)
                        .args([yaw, pitch, w, s0, s1, s2]);
                    h.call("unit pose aim blend 1c7100", c).await;
                }
                x.above(h.field(a, Frame::BLEND_SECOND), small)
            };
            if second {
                let w = h.field(a, Frame::BLEND_SECOND).to_bits();
                *esi = channel_b;
                let c = GuestCall::new(CHANNEL_AIM)
                    .eax(s1)
                    .ecx(s0)
                    .edx(w)
                    .ebx(pitch)
                    .esi(*esi)
                    .edi(yaw)
                    .args([yaw, pitch, w, s0, s1, s2]);
                h.call("unit pose aim blend 1c7100", c).await;
            }
        }
        (true, false) => {
            if x.above(h.f32_at(FULL), wa) || !skip_unsettled(h) {
                aim_one(h, a, channel_a, s, *ebx, *edi).await;
                *esi = channel_a;
            }
        }
        (false, true) => {
            aim_one(h, a, channel_b, s, *ebx, *edi).await;
            *esi = channel_b;
        }
        (false, false) => {}
    }
}

/// One aim channel at `at` evaluated by `1c7100` at the yaw and pitch,
/// weighted by the first blend state's weight.
async fn aim_one<H: Callout>(h: &mut H, a: u32, at: u32, s: [u32; 3], ebx: u32, edi: u32) {
    let [s0, s1, s2] = s;
    let (w, pitch, yaw) = (h.field(a, Frame::BLEND_A), h.field(a, Frame::PITCH), h.field(a, Frame::YAW));
    let c = GuestCall::new(CHANNEL_AIM)
        .eax(w)
        .ecx(pitch)
        .edx(yaw)
        .ebx(ebx)
        .esi(at)
        .edi(edi)
        .args([yaw, pitch, w, s0, s1, s2]);
    h.call("unit pose aim 1c7100", c).await;
}

/// `112070`'s last part (`112c5e`): the seat overlays. A unit with no
/// weapon, or no left weapon, sets the seat channel `U+10c` through
/// `1cb410` (flag `400` when the seat state `U+80` is live and below
/// `[45dbdc]`); any other binds `U+10c` and `U+110` through `1c6470`. Each
/// evaluated by `1c6f60` into the scratch channel.
async fn seat_overlays<H: Callout>(h: &mut H, a: u32, u: u32, s: [u32; 3], esi: u32, edi: u32) {
    let [s0, s1, s2] = s;
    let channel = a.wrapping_add(Frame::CHANNEL.offset);
    let body = slot_body(h, h.field(a, Frame::SCALED));
    let block = h.field(a, Frame::BLOCK);
    if h.field(kind_part(body), UnitPart::WEAPON_INDEX) == -1 || h.field(kind_part(body), UnitPart::LEFT_WEAPON_INDEX) == -1 {
        if h.field(u, Pose::SEAT_A_INDEX) == 0xffff {
            return;
        }
        let mut esi = 0;
        if h.field(u, Pose::SEAT_LIVE) != 0 {
            // `1d9370`, in Rust.
            let w = ratio_at(&*h, u.wrapping_add(Pose::SEAT_STATE.offset));
            if Sse::new().above(h.f32_at(SMALL), w) {
                esi = 0x400;
            }
        }
        if h.field(h.field(a, Frame::BLOCK), AnimationBlock::STATE) == NONE {
            return;
        }
        let handle = h.field(u, Pose::SEAT_A);
        let c = GuestCall::new(CHANNEL_SET_FLAGS)
            .eax(h.field(a, Frame::BLOCK))
            .ecx(channel)
            .ebx(esi)
            .esi(esi)
            .edi(edi)
            .args([channel, handle, NONE, NONE, NONE, NONE]);
        if h.call("unit pose seat channel 1cb410", c).await.eax as u8 != 0 {
            let c = GuestCall::new(CHANNEL_EVALUATE)
                .eax(s1)
                .ecx(s0)
                .edx(s2)
                .ebx(channel)
                .esi(esi)
                .edi(edi)
                .args([ONE_BITS, s0, s1, s2]);
            h.call("unit pose seat 1c6f60", c).await;
        }
        return;
    }
    for (word, handle, mask, regs) in [
        (Pose::SEAT_A_INDEX, Pose::SEAT_A, 0x400u32, (s2, s1, s0)),
        (Pose::SEAT_B_INDEX, Pose::SEAT_B, 0x800, (s0, s2, s1)),
    ] {
        if h.field(u, word) == 0xffff {
            continue;
        }
        let graph = h.field(block, AnimationBlock::STATE);
        if graph == NONE {
            continue;
        }
        let handle = h.field(u, handle);
        let c = GuestCall::new(CHANNEL_BIND)
            .eax(channel)
            .ecx(graph)
            .edx(mask)
            .ebx(NONE)
            .esi(esi)
            .edi(edi)
            .args([handle, NONE, NONE, NONE, NONE]);
        if h.call("unit pose seat bind 1c6470", c).await.eax as u8 != 0 {
            let c = GuestCall::new(CHANNEL_EVALUATE)
                .eax(regs.0)
                .ecx(regs.1)
                .edx(regs.2)
                .ebx(channel)
                .esi(esi)
                .edi(edi)
                .args([ONE_BITS, s0, s1, s2]);
            h.call("unit pose seat 1c6f60", c).await;
        }
    }
}

/// `112dc0 (unit, matrix)`; `ret 8`. The parent (the handle at the unit
/// part's `+28`, the part at body `+ [body+33e]`), when not none and
/// `badc0(parent, -1)` answers an object, composes the matrix after its
/// root node matrix (the parent's body `+ [body+116]`). Retail reads the
/// parent's body from its slot, through the objects' data it loaded on
/// entry, not from `badc0`.
pub async fn unit_after_root<H: SlotHost>(h: &mut H, unit: u32, matrix: u32) {
    let data = header_data(h);
    let body = h.field(header_address(data, unit), ObjectHeader::BODY);
    let part = h.field(kind_part(body), UnitPart::CHANNELS_OFFSET) as i32 as u32;
    let parent = h.field(part.wrapping_add(body), Pose::PARENT);
    if parent == NONE {
        return;
    }
    let found = h.call("unit after root lookup badc0", GuestCall::new(LOOKUP).eax(parent).args([NONE])).await.eax;
    if found == 0 {
        return;
    }
    let parent_body = h.field(header_address(data, parent), ObjectHeader::BODY);
    let node = h.field(parent_body, ObjectCore::NODES_OFFSET) as i32 as u32;
    h.compose(node.wrapping_add(parent_body), matrix);
}
