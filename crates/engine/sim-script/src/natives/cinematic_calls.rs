//! The camera, cinematic and fade builtins whose whole body is one guest call
//! (same shape as [`super::calls`]): the camera animation and point setters,
//! the cutscene title and subtitle, `fade_in`, the depth of field and the
//! bitmap and tint calls. Each body is checked against its evaluator's
//! disassembly (`h2 disasm`); `a[i]` are the cells `0x209d50` hands back,
//! each short is read zero-extended (`mov dx,[eax+n]` after an `xor`), and
//! each answers void through `0x209ae0`. The callee is a [`SoundCall`]
//! (entry, registers, XMM singles, stack words), run between segments.
//!
//! | Evaluator | Builtin | Call |
//! |---|---|---|
//! | `0x2a8a00` | `camera_set_relative` | `0x16c2f0(a1 short, a2; dx a0 short)` |
//! | `0x2a8a50` | `camera_set_animation` | `0x16bf70(-1, -1; eax a0, ebx a1)` |
//! | `0x2a8aa0` | `camera_set_animation_relative` | `0x16bf70(a2, a3 short; eax a0, ebx a1)` |
//! | `0x2a8af0` | `camera_predict_resources_at_frame` | `0x16c110(a1, a2, a3 short, a4; eax a0)` |
//! | `0x2a8b40` | `camera_predict_resources_at_point` | `0x16c0b0(; ax a0 short)` |
//! | `0x2a8c70` | `camera_set_pan` | `0x16c4f0(; dx a0 short, di a1 short)` |
//! | `0x2a8cc0` | `camera_pan` (7 args) | `0x16c5f0(a1s, a3s, a4, a5s, a6; ax a2s, dx a0s)` |
//! | `0x2a9640` | `fade_in` | `0x154220(a1, a2; xmm0 a0, ax a3 short)` |
//! | `0x2a9870` | `cinematic_set_title` | `0x13c1e0(a0 short, 0)` |
//! | `0x2a98c0` | `cinematic_set_title_delayed` | `0x13c1e0(a0 short, a1)` |
//! | `0x2a9960` | `cinematic_subtitle` | `0x13cb50(a1; eax a0)` |
//! | `0x2a99b0` | `game_won` | `0x1388e0()` |
//! | `0x2a99d0` | `game_lost` | `0x138960(; al a0)` |
//! | `0x2ab210` | `cinematic_screen_effect_set_depth_of_field` | `0x1fc30(a1..a6; xmm0 a0)` |
//! | `0x2ab4e0` | `rasterizer_set_cinematic_environment_map_bitmap` | `0x204b0(; edx a0)` |
//! | `0x2ab620` | `rasterizer_set_cinematic_layer` | `0x204f0(a2; esi a0, xmm5 a1)` |
//!
//! `0x2ab130` and `0x2ab6c0`, the stubs unimplemented slots share, have no
//! body here: the Halo 1 campaign hooks both (`HS_UNUSED_EVALUATOR`,
//! `HS_DISCARDED_EVALUATE`), so they run in the guest
//! (`engine::hs_runtime::builtins::HOOKED`). A body here would answer them
//! before the hook and let the lift prune their entries, which turns the
//! features that hook them off at install.
use super::sound::{SoundCall, SoundThen};
use super::{Body, Host, HostResult, Spec, VOID};
use hs::vm::Cell;

/// Every guest function the bodies hand the host to run; the lift keeps
/// them (see [`super::calls::GUEST_CALLS`]).
pub const GUEST_CALLS: &[u32] = &[
    0x0016_c2f0, // camera_set_relative
    0x0016_bf70, // camera_set_animation, _relative
    0x0016_c110, // camera_predict_resources_at_frame
    0x0016_c0b0, // camera_predict_resources_at_point
    0x0016_c4f0, // camera_set_pan
    0x0016_c5f0, // camera_pan
    0x0015_4220, // fade_in
    0x0013_c1e0, // cinematic_set_title, _delayed
    0x0013_cb50, // cinematic_subtitle
    0x0013_88e0, // game_won
    0x0013_8960, // game_lost
    0x0001_fc30, // depth of field
    0x0002_04b0, // rasterizer_set_cinematic_environment_map_bitmap
    0x0002_04f0, // rasterizer_set_cinematic_layer
];

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_8a00, "camera_set_relative", set_relative as Body),
    Spec::new(0x002a_8a50, "camera_set_animation", set_animation),
    Spec::new(0x002a_8aa0, "camera_set_animation_relative", set_animation_relative),
    Spec::new(0x002a_8af0, "camera_predict_resources_at_frame", predict_resources_at_frame),
    Spec::new(0x002a_8b40, "camera_predict_resources_at_point", predict_resources_at_point),
    Spec::new(0x002a_8c70, "camera_set_pan", set_pan),
    Spec::new(0x002a_8cc0, "camera_pan", pan),
    Spec::new(0x002a_9640, "fade_in", fade_in),
    Spec::new(0x002a_9870, "cinematic_set_title", set_title),
    Spec::new(0x002a_98c0, "cinematic_set_title_delayed", set_title_delayed),
    Spec::new(0x002a_9960, "cinematic_subtitle", subtitle),
    Spec::new(0x002a_99b0, "game_won", game_won),
    Spec::new(0x002a_99d0, "game_lost", game_lost),
    Spec::new(0x002a_b210, "cinematic_screen_effect_set_depth_of_field", depth_of_field),
    Spec::new(0x002a_b4e0, "rasterizer_set_cinematic_environment_map_bitmap", set_cinematic_environment_map_bitmap),
    Spec::new(0x002a_b620, "rasterizer_set_cinematic_layer", set_cinematic_layer),
];

/// A short read zero-extended.
fn short(c: Cell) -> u32 {
    c.0 & 0xffff
}

fn run(h: &mut dyn Host, call: SoundCall) -> HostResult<Cell> {
    h.sound_call(call)?;
    Ok(VOID)
}

fn void(entry: u32) -> SoundCall {
    SoundCall::new(entry, SoundThen::Void)
}

/// `0x2a8a00`.
fn set_relative(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0016_c2f0);
    (c.edx, c.stack) = (short(a[0]), vec![short(a[1]), a[2].0]);
    run(h, c)
}

/// `0x2a8a50`.
fn set_animation(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0016_bf70);
    (c.eax, c.ebx, c.stack) = (a[0].0, a[1].0, vec![u32::MAX, u32::MAX]);
    run(h, c)
}

/// `0x2a8aa0`.
fn set_animation_relative(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0016_bf70);
    (c.eax, c.ebx, c.stack) = (a[0].0, a[1].0, vec![a[2].0, short(a[3])]);
    run(h, c)
}

/// `0x2a8af0`.
fn predict_resources_at_frame(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0016_c110);
    (c.eax, c.stack) = (a[0].0, vec![a[1].0, a[2].0, short(a[3]), a[4].0]);
    run(h, c)
}

/// `0x2a8b40`: `ax` is the short; the rest of `eax` is the argument
/// pointer, which the callee does not read.
fn predict_resources_at_point(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0016_c0b0);
    c.eax = short(a[0]);
    run(h, c)
}

/// `0x2a8c70`.
fn set_pan(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0016_c4f0);
    (c.edx, c.edi) = (short(a[0]), short(a[1]));
    run(h, c)
}

/// `0x2a8cc0`: `eax` takes the third argument's short (`mov ax,[ecx+8]` over a
/// zeroed `eax`), `edx` the first's.
fn pan(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0016_c5f0);
    (c.eax, c.edx) = (short(a[2]), short(a[0]));
    c.stack = vec![short(a[1]), short(a[3]), a[4].0, short(a[5]), a[6].0];
    run(h, c)
}

/// `0x2a9640`: `mov ax,[ecx+0xc]` over `eax` = the second real's word, so the
/// register's high half is that word's.
fn fade_in(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0015_4220);
    c.eax = (a[1].0 & 0xffff_0000) | short(a[3]);
    c.xmm = vec![(0, a[0].0)];
    c.stack = vec![a[1].0, a[2].0];
    run(h, c)
}

/// `0x2a9870`.
fn set_title(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0013_c1e0);
    c.stack = vec![short(a[0]), 0];
    run(h, c)
}

/// `0x2a98c0`.
fn set_title_delayed(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0013_c1e0);
    c.stack = vec![short(a[0]), a[1].0];
    run(h, c)
}

/// `0x2a9960`.
fn subtitle(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0013_cb50);
    (c.eax, c.stack) = (a[0].0, vec![a[1].0]);
    run(h, c)
}

/// `0x2a99b0`: no arguments are read.
fn game_won(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    run(h, void(0x0013_88e0))
}

/// `0x2a99d0`: `mov al,[eax]`.
fn game_lost(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0013_8960);
    c.eax = a[0].0 & 0xff;
    run(h, c)
}

/// `0x2ab210`.
fn depth_of_field(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0001_fc30);
    c.xmm = vec![(0, a[0].0)];
    c.stack = a[1..7].iter().map(|x| x.0).collect();
    run(h, c)
}

/// `0x2ab4e0`.
fn set_cinematic_environment_map_bitmap(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0002_04b0);
    c.edx = a[0].0;
    run(h, c)
}

/// `0x2ab620`: `esi` the long, `xmm5` the first real, the stack word the second.
fn set_cinematic_layer(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0002_04f0);
    (c.esi, c.xmm, c.stack) = (a[0].0, vec![(5, a[1].0)], vec![a[2].0]);
    run(h, c)
}
