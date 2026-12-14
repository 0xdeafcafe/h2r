//! The builtins `cargo xtask gen hs-gen` refuses to emit as a guest call because
//! the evaluator does more than load cells and call a leaf: it branches on
//! its arguments, tests an object's bits, answers a real from the leaf, hands
//! the leaf a pointer to a local, or chains a second call. Each body is
//! checked against its evaluator's disassembly (`h2 disasm`); `a[i]` are the
//! cells `0x209d50` hands back, and the leaf is a [`SoundCall`] the driver
//! runs between segments (`engine::hs_runtime::sound`), with the registers
//! and stack words the evaluator holds at its `call`. Where the evaluator
//! stores before the call (a bit in an object, the sound environment) the
//! body stores first and then names the call.
//!
//! Every evaluator opens the same way when the unpack answers none (it
//! returns without answering); a body always has its cells, so that branch
//! is the VM's. The branches here are on the cells.
//!
//! | Evaluator | Builtin | Branch and call |
//! |---|---|---|
//! | `0x2a1120` | `effect_new` | `0x2a05f0(; ax a1 short, edx a0)` |
//! | `0x2a1cc0` | `objects_detach` | when neither is none and a1's parent (`+0x14`) is a0: `0xb9a90(; ebx a1)` |
//! | `0x2a1f40` | `object_damage_damage_section` | `0xd8a40(a2; eax a1, ebx a0)` |
//! | `0x2a2870` | `objects_distance_to_flag` | `0x29fc00(; ax a1 short, ecx a0)`, answers `xmm0` |
//! | `0x2a2f80` | `render_lights_enable_cinematic_shadow` | `0x30e30(a3; bl a0, esi a1, edi a2)` |
//! | `0x2a3320`, `0x2a3390` | `unit_kill`, `unit_kill_silent` | unless none: body byte `+0x10a` bit `0x20` (`0x40`), then `0xb7360(; eax a0)` |
//! | `0x2a3450` | `unit_get_custom_animation_time` | `0x11b6b0(; eax a0)`, answers `max(fistp(xmm0 * [0x45dcfc]) - 2, 0)` as a short |
//! | `0x2a3740` | `unit_custom_animation_at_frame` | `0x11b4a0(a1, a4 word; edx a0, ecx a2, eax a1 with a3's byte in al)`, answers `al` |
//! | `0x2a3f60` | `unit_set_maximum_vitality` | unless none or the body byte `+0x10a` bit 2: `0xd5c90(; ecx a0, ebx &a2, edi &a1)` over two locals |
//! | `0x2a5080` | `ai_place_in_vehicle` | `0x2735c0(; eax a1, ebx a0)` |
//! | `0x2a54a0` | `ai_migrate` | unless `a1 & 0xc0000000`: `0x274140(a1 short; eax a0, ecx a1 short)` |
//! | `0x2a5cf0` | `ai_trigger_test` | `0x275d10(; eax a1, ecx a0)`, answers `al` |
//! | `0x2a5f10` | `ai_vehicle_enter` | `0x274a50(-1, 0; eax a1, ecx a0)` |
//! | `0x2a5f60` | `ai_vehicle_enter_immediate` | `0x274a50(a2, 1; eax a1, ecx a0)` |
//! | `0x2a63e0` | `ai_play_line` | `0x276160(; ecx a0, edi a1)`, answers the short `ax` as a real |
//! | `0x2a6440` | `ai_play_line_at_player` | `0x2761d0(; eax a1, ecx a0)`, answers the short as a real |
//! | `0x2a64a0` | `ai_play_line_on_object` | none a1 answers 0.0; else `0x292080(a0, &local; ebx a1)`, answers the local's seconds as a tick short, as a real |
//! | `0x2a6530` | `ai_scene` | a0 none answers 0; else `0x291b40(a1 sword, a2, -1, -1; eax a0)`, answers `al` |
//! | `0x2a65a0` | `ai_scene` | as above: `0x291b40(a1 sword, a2, a3, -1; eax a0)` |
//! | `0x2aa520` | `biped_ragdoll` | for a live biped (`0xbadc0`, type mask 1): body byte `+0x10a` bit `0x40`, long `+0x134` bit `0x8000000`, then `0xb7360(; eax a0)` |
//! | `0x2ab8c0` | `play_credits` | `0x223aa8(0x4575ec; eax &buf)` over a `0x100`-byte local; when its `al` is set, `0x156090(&buf, 0x40c)` |
//! | `0x2ac2f0` | `set_global_sound_environment` | the six cells stored at sound globals `+0x228`, then `0x220fd0(; eax globals + 0x228)` |
//!
//! `0x2ab270` (`cinematic_screen_effect_set_crossfade`) is Rust over the
//! screen effect block ([`super::world`]). `0x2a8370` (`cs_approach_stop`)
//! stays on the guest: after its call and answer it stores -3 in the calling
//! thread's wait word, which a body does not reach (docs/formats/hs/hs_vm.md,
//! "Builtins in Rust").
use super::object::{Access, Width, set_bits};
use super::sound::{Place, SoundCall, SoundThen};
use super::{Body, Host, HostResult, NONE, Spec, VOID};
use hs::vm::Cell;

/// The sound globals pointer (`[0x004ed288]`); the environment block is at `+0x228`.
const SOUND_GLOBALS: u32 = 0x004e_d288;
const ENVIRONMENT: u32 = 0x228;
/// The object body's damage flags byte (`+0x10a`): `0x20` set by `unit_kill`,
/// `0x40` by `unit_kill_silent` and `biped_ragdoll`, bit 2 by the cannot-die
/// setters.
const DAMAGE_FLAGS: u32 = 0x10a;
/// The long `biped_ragdoll` sets bit `0x8000000` of.
const RAGDOLL_WORD: u32 = 0x134;
/// 1.0, `[0x45dbc0]` and the stack word `unit_set_emotion` pushes.
const ONE: u32 = 0x3f80_0000;
/// The type mask `biped_ragdoll`'s checked read pushes (bipeds).
const BIPED: u32 = 1;

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_1120, "effect_new", effect_new as Body),
    Spec::new(0x002a_1cc0, "objects_detach", objects_detach),
    Spec::new(0x002a_1f40, "object_damage_damage_section", damage_section),
    Spec::new(0x002a_2530, "object_set_facing", set_facing),
    Spec::new(0x002a_2870, "objects_distance_to_flag", distance_to_flag),
    Spec::new(0x002a_2f80, "render_lights_enable_cinematic_shadow", cinematic_shadow),
    Spec::new(0x002a_3320, "unit_kill", unit_kill),
    Spec::new(0x002a_3390, "unit_kill_silent", unit_kill_silent),
    Spec::new(0x002a_3b70, "unit_set_emotion", unit_set_emotion),
    Spec::new(0x002a_3450, "unit_get_custom_animation_time", animation_time),
    Spec::new(0x002a_3740, "unit_custom_animation_at_frame", animation_at_frame),
    Spec::new(0x002a_3f60, "unit_set_maximum_vitality", set_maximum_vitality),
    Spec::new(0x002a_4230, "vehicle_riders", vehicle_riders),
    Spec::new(0x002a_4570, "unit_suspended", unit_suspended),
    Spec::new(0x002a_5080, "ai_place_in_vehicle", place_in_vehicle),
    Spec::new(0x002a_54a0, "ai_migrate", ai_migrate),
    Spec::new(0x002a_5cf0, "ai_trigger_test", trigger_test),
    Spec::new(0x002a_5f10, "ai_vehicle_enter", vehicle_enter),
    Spec::new(0x002a_5f60, "ai_vehicle_enter_immediate", vehicle_enter_immediate),
    Spec::new(0x002a_63e0, "ai_play_line", play_line),
    Spec::new(0x002a_6440, "ai_play_line_at_player", play_line_at_player),
    Spec::new(0x002a_64a0, "ai_play_line_on_object", play_line_on_object),
    Spec::new(0x002a_6530, "ai_scene", scene_three),
    Spec::new(0x002a_65a0, "ai_scene_4", scene_four),
    Spec::new(0x002a_8e30, "object_pvs_set_camera", pvs_set_camera),
    Spec::new(0x002a_a520, "biped_ragdoll", biped_ragdoll),
    Spec::new(0x002a_ae20, "hud_clear_messages", hud_clear_messages),
    Spec::new(0x002a_b8c0, "play_credits", play_credits),
    Spec::new(0x002a_c2f0, "set_global_sound_environment", sound_environment),
];

fn run(h: &mut dyn Host, call: SoundCall) -> HostResult<Cell> {
    h.sound_call(call)?;
    Ok(VOID)
}

fn void(entry: u32) -> SoundCall {
    SoundCall::new(entry, SoundThen::Void)
}

/// `0x2a1120`: `mov ax,[ecx+4]` (a short) and `mov edx,[ecx]`.
fn effect_new(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x002a_05f0);
    (c.eax, c.edx) = (a[1].0 & 0xffff, a[0].0);
    run(h, c)
}

/// `0x2a2530`: `object_teleport`'s leaf with the last two stack words 0 and
/// 1 (the cutscene flag's facing is taken, not its position); the flag is the
/// word `mov cx,[eax+4]` zero-extends.
fn set_facing(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0029_ffb0);
    c.stack = vec![a[0].0, a[1].0 & 0xffff, 0, 1];
    run(h, c)
}

/// `0x2a3b70`: a none unit is skipped; else `0x10e9f0` takes the unit in
/// `eax`, the emotion index in `si`, 1.0 on the stack and in `xmm0`
/// (`[0x45dbc0]`).
fn unit_set_emotion(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    if a[0].0 == NONE {
        return Ok(VOID);
    }
    let mut c = void(0x0010_e9f0);
    (c.eax, c.esi, c.stack) = (a[0].0, a[1].0 & 0xffff, vec![ONE]);
    c.xmm = vec![(0, ONE)];
    run(h, c)
}

/// `0x2a4230`: `0x11b040(ecx unit)`, whose `eax` is the rider list.
fn vehicle_riders(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0011_b040, SoundThen::Eax);
    c.ecx = Some(a[0].0);
    run(h, c)
}

/// `0x2a4570`: `xor ecx,ecx; mov cl,[eax+4]` pushed, the unit in `eax`:
/// `0x11a770` sets or clears body bit `0x100000` of the unit's word `+0x134`
/// and does nothing for a none unit itself.
fn unit_suspended(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0011_a770);
    (c.eax, c.stack) = (a[0].0, vec![a[1].0 & 0xff]);
    run(h, c)
}

/// `0x2a8e30`: `mov ax,[eax]`, the only register `0x138a40` reads (`0xffff`
/// clears the PVS camera hold).
fn pvs_set_camera(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0013_8a40);
    c.eax = a[0].0 & 0xffff;
    run(h, c)
}

/// `0x2aae20`: `0x24cdaf()` frees the HUD messages; no arguments.
fn hud_clear_messages(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    run(h, void(0x0024_cdaf))
}

/// `0x2a1cc0`: neither handle is none and the second's parent word is the
/// first (`cmp [edx+14h],ecx` over the second's unchecked body).
fn objects_detach(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let (parent, child) = (a[0].0, a[1].0);
    if parent == NONE || child == NONE || h.object_parent(child)? != parent {
        return Ok(VOID);
    }
    let mut c = void(0x000b_9a90);
    c.ebx = child;
    run(h, c)
}

/// `0x2a1f40`: the third cell is the stack word.
fn damage_section(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x000d_8a40);
    (c.eax, c.ebx, c.stack) = (a[1].0, a[0].0, vec![a[2].0]);
    run(h, c)
}

/// `0x2a2870`: `mov ax,[ecx+4]; mov ecx,[ecx]`; the leaf answers a real in
/// `xmm0`, which the evaluator stores whole.
fn distance_to_flag(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0029_fc00, SoundThen::Xmm0);
    (c.eax, c.ecx) = (a[1].0 & 0xffff, Some(a[0].0));
    run(h, c)
}

/// `0x2a2f80`: `mov bl,[eax]`, `esi`, `edi`, and `push [eax+0xc]`.
fn cinematic_shadow(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0003_0e30);
    (c.ebx, c.esi, c.edi, c.stack) = (a[0].0 & 0xff, a[1].0, a[2].0, vec![a[3].0]);
    run(h, c)
}

/// The kill pair: a none unit is skipped; the bit is set in its unchecked
/// body before the call that wakes it (`0xb7360`, `eax` the handle).
fn kill(h: &mut dyn Host, a: &[Cell], bit: u32) -> HostResult<Cell> {
    let unit = a[0].0;
    if unit == NONE {
        return Ok(VOID);
    }
    set_bits(h, unit, Access::Unchecked, DAMAGE_FLAGS, bit, true, Width::Byte)?;
    let mut c = void(0x000b_7360);
    c.eax = unit;
    run(h, c)
}

/// `0x2a3320`.
fn unit_kill(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    kill(h, a, 0x20)
}

/// `0x2a3390`.
fn unit_kill_silent(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    kill(h, a, 0x40)
}

/// `0x2a3450`: the leaf's seconds, in `xmm0`, become a tick short
/// ([`SoundThen::AnimationFrames`]).
fn animation_time(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0011_b6b0, SoundThen::AnimationFrames);
    c.eax = a[0].0;
    run(h, c)
}

/// `0x2a3740`: `mov eax,[edx+4]; xor ecx,ecx; mov cx,[edx+0x10]; push ecx;
/// mov ecx,[edx+8]; push eax; mov al,[edx+0xc]; mov edx,[edx]`. The graph is
/// the first stack word and, with the boolean's byte over its `al`, `eax`;
/// the frame word is the second. The leaf starts the animation (`0x11b520`)
/// and on success sets its frame (`0x1c6560`); the evaluator stores its `al`
/// over a zeroed slot.
fn animation_at_frame(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0011_b4a0, SoundThen::EaxMask { mask: 0xff });
    c.eax = (a[1].0 & !0xff) | (a[3].0 & 0xff);
    (c.ecx, c.edx) = (Some(a[2].0), a[0].0);
    c.stack = vec![a[1].0, a[4].0 & 0xffff];
    run(h, c)
}

/// `0x2a3f60`: the two reals are copied to the evaluator's frame and the leaf
/// takes their addresses (`ebx` the third cell's, `edi` the second's); it is
/// skipped for a none unit or one whose body byte `+0x10a` has bit 2.
fn set_maximum_vitality(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let unit = a[0].0;
    if unit == NONE {
        return Ok(VOID);
    }
    let flags = h.body_read(unit, Access::Unchecked, DAMAGE_FLAGS, Width::Byte)?.unwrap_or(0);
    if (flags >> 2) & 1 != 0 {
        return Ok(VOID);
    }
    let mut c = void(0x000d_5c90);
    c.ecx = Some(unit);
    c.locals = vec![a[2].0, a[1].0];
    c.refs = vec![(Place::Ebx, 0), (Place::Edi, 1)];
    run(h, c)
}

/// `0x2a5080`.
fn place_in_vehicle(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0027_35c0);
    (c.eax, c.ebx) = (a[1].0, a[0].0);
    run(h, c)
}

/// `0x2a54a0`: a second cell with either of its top two bits set is skipped;
/// the low word is pushed and left in `ecx`.
fn ai_migrate(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    if a[1].0 & 0xc000_0000 != 0 {
        return Ok(VOID);
    }
    let word = a[1].0 & 0xffff;
    let mut c = void(0x0027_4140);
    (c.eax, c.ecx, c.stack) = (a[0].0, Some(word), vec![word]);
    run(h, c)
}

/// `0x2a5cf0`: the answer is the leaf's `al`.
fn trigger_test(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0027_5d10, SoundThen::EaxMask { mask: 0xff });
    (c.eax, c.ecx) = (a[1].0, Some(a[0].0));
    run(h, c)
}

/// `0x2a5f10`: `push 0; push -1`.
fn vehicle_enter(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0027_4a50);
    (c.eax, c.ecx, c.stack) = (a[1].0, Some(a[0].0), vec![u32::MAX, 0]);
    run(h, c)
}

/// `0x2a5f60`: `push 1; push [eax+8]`.
fn vehicle_enter_immediate(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = void(0x0027_4a50);
    (c.eax, c.ecx, c.stack) = (a[1].0, Some(a[0].0), vec![a[2].0, 1]);
    run(h, c)
}

/// `0x2a63e0`.
fn play_line(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0027_6160, SoundThen::ShortReal);
    (c.ecx, c.edi) = (Some(a[0].0), a[1].0);
    run(h, c)
}

/// `0x2a6440`.
fn play_line_at_player(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0027_61d0, SoundThen::ShortReal);
    (c.eax, c.ecx) = (a[1].0, Some(a[0].0));
    run(h, c)
}

/// `0x2a64a0`: the seconds start at 0.0 and the leaf (`0x292080(a0, &seconds)`)
/// writes them unless the second cell is none, in which case the answer is
/// 0.0 times the scale, 0.0.
fn play_line_on_object(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    if a[1].0 == NONE {
        return Ok(VOID);
    }
    let mut c = SoundCall::new(0x0029_2080, SoundThen::LineTime { local: 0 });
    c.ebx = a[1].0;
    c.stack = vec![a[0].0, 0];
    c.locals = vec![0];
    c.refs = vec![(Place::Stack(1), 0)];
    run(h, c)
}

/// `0x2a6530`: `0x291b40` takes its first cell in `eax` and a short sign
/// extended; a none first cell answers 0 and calls nothing.
fn scene_three(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    if a[0].0 == NONE {
        return Ok(VOID);
    }
    let mut c = SoundCall::new(0x0029_1b40, SoundThen::EaxMask { mask: 0xff });
    (c.eax, c.stack) = (a[0].0, vec![sword(a[1]), a[2].0, u32::MAX, u32::MAX]);
    run(h, c)
}

/// `0x2a65a0`.
fn scene_four(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    if a[0].0 == NONE {
        return Ok(VOID);
    }
    let mut c = SoundCall::new(0x0029_1b40, SoundThen::EaxMask { mask: 0xff });
    (c.eax, c.stack) = (a[0].0, vec![sword(a[1]), a[2].0, a[3].0, u32::MAX]);
    run(h, c)
}

/// A short cell sign-extended (`movsx esi,word ptr [eax+4]`).
fn sword(c: Cell) -> u32 {
    i32::from(c.0 as u16 as i16) as u32
}

/// `0x2aa520`: a none handle, or one that is not a live biped
/// (`0xbadc0(handle, 1)` finds no body), does nothing.
fn biped_ragdoll(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let unit = a[0].0;
    if unit == NONE {
        return Ok(VOID);
    }
    let access = Access::Checked(BIPED);
    let Some(flags) = h.body_read(unit, access, DAMAGE_FLAGS, Width::Byte)? else {
        return Ok(VOID);
    };
    h.body_write(unit, access, DAMAGE_FLAGS, Width::Byte, flags | 0x40)?;
    set_bits(h, unit, access, RAGDOLL_WORD, 0x0800_0000, true, Width::Long)?;
    let mut c = void(0x000b_7360);
    c.eax = unit;
    run(h, c)
}

/// `0x2ab8c0`: the leaf fills a `0x100`-byte buffer (its first byte cleared
/// first) from the string at `0x4575ec`; when its `al` is set the second
/// leaf plays it.
fn play_credits(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    let then = SoundThen::ThenIfSet { entry: 0x0015_6090, first: 0, second: 0x40c, first_local: true };
    let mut c = SoundCall::new(0x0022_3aa8, then);
    c.stack = vec![0x0045_75ec];
    c.locals = vec![0; 0x40];
    c.refs = vec![(Place::Eax, 0)];
    run(h, c)
}

/// `0x2ac2f0`: the six cells go to the sound globals' environment block,
/// whose address is the leaf's `eax`.
fn sound_environment(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let block = h.sound_word(SOUND_GLOBALS)?.wrapping_add(ENVIRONMENT);
    h.set_sound_environment([a[0].0, a[1].0, a[2].0, a[3].0, a[4].0, a[5].0])?;
    let mut c = void(0x0022_0fd0);
    c.eax = block;
    run(h, c)
}

/// Every retail function this module's bodies hand the host: the lift keeps
/// these (see [`super::calls::GUEST_CALLS`]).
pub const GUEST_CALLS: &[u32] = &[
    0x0029_fc00,
    0x0011_b6b0,
    0x0011_b4a0,
    0x0027_5d10,
    0x0027_6160,
    0x0027_61d0,
    0x0029_2080,
    0x0029_1b40,
    0x0022_3aa8,
    0x002a_05f0,
    0x000b_9a90,
    0x000d_8a40,
    0x0003_0e30,
    0x000b_7360,
    0x000d_5c90,
    0x0027_35c0,
    0x0027_4140,
    0x0027_4a50,
    0x0022_0fd0,
    0x0015_6090,
    0x0010_e9f0,
    0x0011_b040,
    0x0011_a770,
    0x0013_8a40,
    0x0024_cdaf,
];
