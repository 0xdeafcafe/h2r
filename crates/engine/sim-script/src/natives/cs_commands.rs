//! The `cs_` builtins that give the running command script its next command
//! (`cs_go_to`, `cs_fly_to`, `cs_look`, `cs_face`, `cs_play_line`, ...):
//! the ones the generator refused (`cargo xtask gen hs-gen`, "hand-port"), because
//! they branch on the script being current, on their arguments, or make
//! several writes. Each body is read against its evaluator's disassembly
//! (`h2 disasm`); `a[i]` are the cells `0x209d50` hands back.
//!
//! The current command script is `[0x00502410]` (-1 none) in the array
//! `[0x00502408]` (`0xd4` bytes a record), its actor `[0x0050240c]`. The
//! command script update `0x258880` sets both around the run of the script's
//! thread (`0x209580`) and clears them after, so the builtins find them set
//! on that thread ([`super::cs::CommandScriptHost::command_script_words`]).
//! Every body skips its record stores when the index is -1.
//!
//! Three shapes, all ending in the answer `0x209ae0` (void):
//!
//! | Shape | Evaluators | Body |
//! |---|---|---|
//! | atom | `0x2a6b30`..`0x2a70d0`, `0x2a7160`, `0x2a7850`, `0x2a78e0`, `0x2a7970`, `0x2a7a00`, `0x2a7d70`, `0x2a7fc0`, `0x2a8040`, `0x2a80c0`, `0x2a8130` | the record's kind word `+4`, then its cells (`+0x28`, `+0x2c`, a real at `+8`, `+0xc`, a word at `+6`), then the park |
//! | guest call | `0x2a6920`, `0x2a71e0`, `0x2a7c60`, `0x2a7cf0`, `0x2a7df0`, `0x2a81b0`, `0x2a8220`, `0x2a8290`, `0x2a8300`, `0x2a8370`, the faces `0x2a74a0`, `0x2a7520`, `0x2a75a0` | the AI's command-script entry as a [`SoundCall`] (the driver runs it between segments), then the park |
//! | field | `0x2a72a0`, `0x2a7350`, `0x2a76f0`, `0x2a77d0`, `0x2a7620`, `0x2a7690` | bytes, words and reals stored in the record; the last two through [`super::cs_motion`], then the park |
//!
//! The park is `[[0x004f9384] + 0x44] + 0x418 * thread + 8 = -3` after the
//! answer: the thread waits for its command. A body asks for it with
//! [`super::cs::CommandScriptHost::park_thread`]; the VM sets the thread's
//! wake after the call returns (`hs::vm::Engine::thread_wake`). Retail parks
//! even when no script is current (`cs_go_to` outside a command script stops
//! its thread), so the park does not depend on the stores.
//!
//! Each leaf's register reads were checked with the generator's `live_in`:
//! the leaf reads no register the evaluator does not load.
use super::cs_motion;
use super::sound::{SoundCall, SoundThen};
use super::{Body, Host, HostResult, NONE, Spec, VOID};
use hs::vm::Cell;

/// The record's fields these builtins store: the kind word, the real, the
/// word the death, behaviour and grenade kinds carry, the two handles.
const KIND: u32 = 0x04;
const WORD: u32 = 0x06;
const REAL: u32 = 0x08;
const REAL_2: u32 = 0x0c;
const HANDLE: u32 = 0x28;
const HANDLE_2: u32 = 0x2c;
/// The look flag and its kind word and handle (`cs_look`, `cs_look_object`).
const LOOK_FLAG: u32 = 0x46;
const LOOK_KIND: u32 = 0x48;
const LOOK_HANDLE: u32 = 0x4c;
/// The `cs_shoot` byte.
const SHOOT: u32 = 0x45;
/// The vehicle speed flag and real.
const SPEED_FLAG: u32 = 0x64;
const SPEED: u32 = 0x68;
/// The two flags the face builtins set when their boolean is on.
const FACE_FLAGS: u32 = 0x50;
/// `[0x0045dbd8]`: the speed `cs_vehicle_speed` compares against.
const SPEED_FLOOR: u32 = 0x0045_dbd8;

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_6920, "cs_switch", switch as Body),
    Spec::new(0x002a_6b30, "cs_fly_to", fly_to),
    Spec::new(0x002a_6bc0, "cs_fly_to", fly_to_real),
    Spec::new(0x002a_6c50, "cs_fly_to_and_face", fly_to_and_face),
    Spec::new(0x002a_6ce0, "cs_fly_to_and_face", fly_to_and_face_real),
    Spec::new(0x002a_6d70, "cs_fly_by", fly_by),
    Spec::new(0x002a_6e00, "cs_fly_by", fly_by_real),
    Spec::new(0x002a_6e90, "cs_go_to", go_to),
    Spec::new(0x002a_6f20, "cs_go_to", go_to_real),
    Spec::new(0x002a_6fb0, "cs_go_by", go_by),
    Spec::new(0x002a_7040, "cs_go_by", go_by_real),
    Spec::new(0x002a_7f60, "cs_command_park", command_park),
    Spec::new(0x002a_70d0, "cs_go_to_and_face", go_to_and_face),
    Spec::new(0x002a_7160, "cs_start_to", start_to),
    Spec::new(0x002a_71e0, "cs_go_to_nearest", go_to_nearest),
    Spec::new(0x002a_72a0, "cs_look", look),
    Spec::new(0x002a_7350, "cs_look_object", look_object),
    Spec::new(0x002a_74a0, "cs_face", face),
    Spec::new(0x002a_7520, "cs_face_player", face_player),
    Spec::new(0x002a_75a0, "cs_face_object", face_object),
    Spec::new(0x002a_7620, "cs_move_in_direction", move_in_direction),
    Spec::new(0x002a_7690, "cs_pause", pause),
    Spec::new(0x002a_76f0, "cs_shoot", shoot),
    Spec::new(0x002a_77d0, "cs_vehicle_speed", vehicle_speed),
    Spec::new(0x002a_7850, "cs_grenade", grenade),
    Spec::new(0x002a_78e0, "cs_jump", jump),
    Spec::new(0x002a_7970, "cs_jump_to_point", jump_to_point),
    Spec::new(0x002a_7a00, "cs_vocalize", vocalize),
    Spec::new(0x002a_7c60, "cs_custom_animation", custom_animation),
    Spec::new(0x002a_7cf0, "cs_play_line", play_line),
    Spec::new(0x002a_7d70, "cs_die", die),
    Spec::new(0x002a_7df0, "cs_teleport", teleport),
    Spec::new(0x002a_7fc0, "cs_go_to_vehicle", go_to_vehicle),
    Spec::new(0x002a_8040, "cs_set_behavior", set_behavior),
    Spec::new(0x002a_80c0, "cs_formation", formation),
    Spec::new(0x002a_8130, "cs_deploy_turret", deploy_turret),
    Spec::new(0x002a_81b0, "cs_approach", approach),
    Spec::new(0x002a_8220, "cs_start_approach", start_approach),
    Spec::new(0x002a_8290, "cs_approach_player", approach_player),
    Spec::new(0x002a_8300, "cs_start_approach_player", start_approach_player),
    Spec::new(0x002a_8370, "cs_approach_stop", approach_stop),
];

/// A cell's low byte, zero-extended.
fn byte(c: Cell) -> u32 {
    c.0 & 0xff
}

/// Whether a command script is current (`[0x00502410]` is not -1).
fn current(h: &mut dyn Host) -> HostResult<bool> {
    Ok(h.command_script_words()?[1] != NONE)
}

/// Stores the kind word, then each field that is given, in the order the
/// evaluators write them (`+4`, `+0x28`, `+0x2c`, `+8`), when a script is
/// current. `real` is the bits stored at `+8` (0 for `xorps xmm0,xmm0`).
fn atom(h: &mut dyn Host, kind: u16, handles: &[u32], real: Option<u32>) -> HostResult<()> {
    if h.command_script_store(KIND, &kind.to_le_bytes())? {
        for (at, handle) in [HANDLE, HANDLE_2].into_iter().zip(handles) {
            h.command_script_store(at, &handle.to_le_bytes())?;
        }
        if let Some(real) = real {
            h.command_script_store(REAL, &real.to_le_bytes())?;
        }
    }
    h.park_thread()
}

/// A body storing an atom: kind, how many cells are handles, and where the
/// real comes from (`None` none stored, `Some(None)` zero, `Some(Some(i))`
/// cell `i`).
macro_rules! atom_body {
    ($(#[$doc:meta])* $name:ident, $kind:expr, $handles:expr, $real:expr) => {
        $(#[$doc])*
        fn $name(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
            let handles: Vec<u32> = a[..$handles].iter().map(|c| c.0).collect();
            let real: Option<Option<usize>> = $real;
            atom(h, $kind, &handles, real.map(|i| i.map_or(0, |i| a[i].0)))?;
            Ok(VOID)
        }
    };
}

atom_body!(
    /// `0x2a6b30` (`cs_fly_to`, point): kind 0xf, the point, a zero real.
    fly_to, 0x0f, 1, Some(None));
atom_body!(
    /// `0x2a6bc0` (`cs_fly_to`, point, real): the real is cell 1.
    fly_to_real, 0x0f, 1, Some(Some(1)));
atom_body!(
    /// `0x2a6c50` (`cs_fly_to_and_face`, two points): kind 0x11, a zero real.
    fly_to_and_face, 0x11, 2, Some(None));
atom_body!(
    /// `0x2a6ce0` (`cs_fly_to_and_face`, two points, real).
    fly_to_and_face_real, 0x11, 2, Some(Some(2)));
atom_body!(
    /// `0x2a6d70` (`cs_fly_by`, point): kind 0x10, a zero real.
    fly_by, 0x10, 1, Some(None));
atom_body!(
    /// `0x2a6e00` (`cs_fly_by`, point, real).
    fly_by_real, 0x10, 1, Some(Some(1)));
atom_body!(
    /// `0x2a6e90` (`cs_go_to`, point): kind 1, a zero real.
    go_to, 0x01, 1, Some(None));
atom_body!(
    /// `0x2a6f20` (`cs_go_to`, point, real).
    go_to_real, 0x01, 1, Some(Some(1)));
atom_body!(
    /// `0x2a6fb0` (`cs_go_by`, two points): kind 2, a zero real.
    go_by, 0x02, 2, Some(None));
atom_body!(
    /// `0x2a7040` (`cs_go_by`, two points, real): kind 2, the real is cell 2.
    go_by_real, 0x02, 2, Some(Some(2)));

/// `0x2a7f60` (builtins 420 and 424): evaluates its arguments, answers void
/// and parks the thread with nothing stored in the record, whether or not a
/// script is current.
fn command_park(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.park_thread()?;
    Ok(VOID)
}

atom_body!(
    /// `0x2a70d0` (`cs_go_to_and_face`, two points): kind 3, no real stored.
    go_to_and_face, 0x03, 2, None);
atom_body!(
    /// `0x2a7160` (`cs_start_to`, point): kind 0x13, no real.
    start_to, 0x13, 1, None);
atom_body!(
    /// `0x2a7fc0` (`cs_go_to_vehicle`, vehicle): kind 6, no real.
    go_to_vehicle, 6, 1, None);
atom_body!(
    /// `0x2a8130` (`cs_deploy_turret`, point): kind 0x15, no real.
    deploy_turret, 0x15, 1, None);

/// `0x2a7850` (`cs_grenade`, point, short): kind 5, the point, and the word
/// `+6` (`mov cx,[eax+4]`).
fn grenade(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    if h.command_script_store(KIND, &5u16.to_le_bytes())? {
        h.command_script_store(HANDLE, &a[0].0.to_le_bytes())?;
        h.command_script_store(WORD, &(a[1].0 as u16).to_le_bytes())?;
    }
    h.park_thread()?;
    Ok(VOID)
}

/// `0x2a80c0` calls `0x277620`. An invalid formation or missing current
/// script skips the record writes. The caller still waits in both cases.
fn formation(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let index = a[0].0 as u16;
    if current(h)? && index < 6 {
        h.command_script_store(WORD, &index.to_le_bytes())?;
        h.command_script_store(REAL, &a[1].0.to_le_bytes())?;
        h.command_script_store(KIND, &0x12u16.to_le_bytes())?;
        h.command_script_store(HANDLE, &a[2].0.to_le_bytes())?;
        h.command_script_store(HANDLE_2, &a[3].0.to_le_bytes())?;
        h.command_script_store(0x5c, &[1])?;
    }
    h.park_thread()?;
    Ok(VOID)
}

/// `0x2a7a00`: vocalization index in the command's short field.
fn vocalize(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    word_atom(h, a, 0x0b)
}

/// The evaluators copy the argument's low word (`mov cx,[eax]`) to `+6`.
fn word_atom(h: &mut dyn Host, a: &[Cell], kind: u16) -> HostResult<Cell> {
    if h.command_script_store(KIND, &kind.to_le_bytes())? {
        h.command_script_store(WORD, &(a[0].0 as u16).to_le_bytes())?;
    }
    h.park_thread()?;
    Ok(VOID)
}

/// `0x2a7d70` (`cs_die`, short). The command interpreter handles the death.
fn die(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    word_atom(h, a, 0x0d)
}

/// `0x2a8040` (`cs_set_behavior`, behaviour).
fn set_behavior(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    word_atom(h, a, 0x0e)
}

/// `cs_jump` and `cs_jump_to_point`: kind `kind`, the two reals at `+8` (the
/// first cell, `xmm1`) and `+0xc` (the second, `xmm0`).
fn jump_kind(h: &mut dyn Host, a: &[Cell], kind: u16) -> HostResult<Cell> {
    if h.command_script_store(KIND, &kind.to_le_bytes())? {
        h.command_script_store(REAL, &a[0].0.to_le_bytes())?;
        h.command_script_store(REAL_2, &a[1].0.to_le_bytes())?;
    }
    h.park_thread()?;
    Ok(VOID)
}

/// `0x2a78e0` (`cs_jump`, real, real): kind 7.
fn jump(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    jump_kind(h, a, 7)
}

/// `0x2a7970` (`cs_jump_to_point`, real, real): kind 8.
fn jump_to_point(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    jump_kind(h, a, 8)
}

/// `0x2a72a0` and `0x2a7350` (`cs_look`, `cs_look_object`): the flag byte
/// `+0x46` is stored whatever it is; when it is not 0 the kind word `+0x48`
/// (2 for a point, 1 for an object) and the handle `+0x4c` follow. No park.
fn look_kind(h: &mut dyn Host, a: &[Cell], kind: u16) -> HostResult<Cell> {
    let on = byte(a[0]) as u8;
    if h.command_script_store(LOOK_FLAG, &[on])? && on != 0 {
        h.command_script_store(LOOK_KIND, &kind.to_le_bytes())?;
        h.command_script_store(LOOK_HANDLE, &a[1].0.to_le_bytes())?;
    }
    Ok(VOID)
}

/// `0x2a72a0` (`cs_look`, boolean, point).
fn look(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    look_kind(h, a, 2)
}

/// `0x2a7350` (`cs_look_object`, boolean, object).
fn look_object(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    look_kind(h, a, 1)
}

/// `0x2a76f0` (`cs_shoot`, boolean): the byte `+0x45`.
fn shoot(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    h.command_script_store(SHOOT, &[byte(a[0]) as u8])?;
    Ok(VOID)
}

/// `0x2a77d0` (`cs_vehicle_speed`, real): a speed above `[0x45dbd8]`
/// (`comiss`, `jbe`: a NaN is not above) sets the flag byte `+0x64` and the
/// real `+0x68`; any other clears the flag and leaves the real.
fn vehicle_speed(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let speed = f32::from_bits(a[0].0);
    let floor = f32::from_bits(h.sound_word(SPEED_FLOOR)?);
    if speed > floor {
        if h.command_script_store(SPEED_FLAG, &[1])? {
            h.command_script_store(SPEED, &a[0].0.to_le_bytes())?;
        }
    } else {
        h.command_script_store(SPEED_FLAG, &[0])?;
    }
    Ok(VOID)
}

fn run(h: &mut dyn Host, call: SoundCall) -> HostResult<Cell> {
    h.sound_call(call)?;
    Ok(VOID)
}

/// A call into the AI's command-script entry, then the park.
fn call_then_park(h: &mut dyn Host, call: SoundCall) -> HostResult<Cell> {
    h.park_thread()?;
    run(h, call)
}

/// `0x2a6920` (`cs_switch`, string_id): `0x2768d0(; ebx a0)`.
fn switch(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0027_68d0, SoundThen::Void);
    c.ebx = a[0].0;
    call_then_park(h, c)
}

/// `0x2a71e0` (`cs_go_to_nearest`, point): `0x2769d0(; ecx a0)`.
fn go_to_nearest(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0027_69d0, SoundThen::Void);
    c.ecx = Some(a[0].0);
    call_then_park(h, c)
}

/// `0x2a7620` (`cs_move_in_direction`, real, real, real): the bearing, the
/// distance and the facing ([`cs_motion::move_in_direction`]).
fn move_in_direction(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    h.park_thread()?;
    cs_motion::move_in_direction(h, a[0].0, a[1].0, a[2].0)?;
    Ok(VOID)
}

/// `0x2a7690` (`cs_pause`, real): the seconds ([`cs_motion::pause`]).
fn pause(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    h.park_thread()?;
    cs_motion::pause(h, a[0].0)?;
    Ok(VOID)
}

/// `0x2a7c60` (`cs_custom_animation`, graph, name, real, boolean):
/// `0x2772b0(a0, a1, a2, byte a3)`.
fn custom_animation(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0027_72b0, SoundThen::Void);
    c.stack = vec![a[0].0, a[1].0, a[2].0, byte(a[3])];
    call_then_park(h, c)
}

/// `0x2a7cf0` (`cs_play_line`, string_id): with a script and an actor both
/// current (neither word -1), `0x291ea0(actor, script, 0; edx a0)`.
fn play_line(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let [actor, script] = h.command_script_words()?;
    h.park_thread()?;
    if script == NONE || actor == NONE {
        return Ok(VOID);
    }
    let mut c = SoundCall::new(0x0029_1ea0, SoundThen::Void);
    c.edx = a[0].0;
    c.stack = vec![actor, script, 0];
    run(h, c)
}

/// `0x2a7df0` (`cs_teleport`, point, point): `0x2773d0(; ecx a0, eax a1)`; no
/// park.
fn teleport(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0027_73d0, SoundThen::Void);
    c.ecx = Some(a[0].0);
    c.eax = a[1].0;
    run(h, c)
}

/// The approaches: `0x276b40(a2, a3; ebx a0, xmm0 a1)`, and the same with
/// `esi` for the start.
fn approach_call(h: &mut dyn Host, a: &[Cell], entry: u32, ebx: bool) -> HostResult<Cell> {
    let mut c = SoundCall::new(entry, SoundThen::Void);
    if ebx {
        c.ebx = a[0].0;
    } else {
        c.esi = a[0].0;
    }
    c.stack = vec![a[2].0, a[3].0];
    c.xmm = vec![(0, a[1].0)];
    call_then_park(h, c)
}

/// `0x2a81b0` (`cs_approach`, object, real, real, real).
fn approach(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    approach_call(h, a, 0x0027_6b40, true)
}

/// `0x2a8220` (`cs_start_approach`, object, real, real, real).
fn start_approach(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    approach_call(h, a, 0x0027_6c00, false)
}

/// `0x2a8290` and `0x2a8300`: `entry(a1, a2; xmm0 a0)`.
fn approach_player_call(h: &mut dyn Host, a: &[Cell], entry: u32) -> HostResult<Cell> {
    let mut c = SoundCall::new(entry, SoundThen::Void);
    c.stack = vec![a[1].0, a[2].0];
    c.xmm = vec![(0, a[0].0)];
    call_then_park(h, c)
}

/// `0x2a8290` (`cs_approach_player`, real, real, real).
fn approach_player(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    approach_player_call(h, a, 0x0027_6cc0)
}

/// `0x2a8300` (`cs_start_approach_player`, real, real, real).
fn start_approach_player(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    approach_player_call(h, a, 0x0027_6d50)
}

/// `0x2a8370` (`cs_approach_stop`, no arguments: no unpack): with a script
/// current, `0x259e70(; eax the script word)`; then the park.
fn approach_stop(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    let script = h.command_script_words()?[1];
    h.park_thread()?;
    if script == NONE {
        return Ok(VOID);
    }
    let mut c = SoundCall::new(0x0025_9e70, SoundThen::Void);
    c.eax = script;
    run(h, c)
}

/// The faces: when a script is current, the leaf, then the flags `+0x50` and
/// `+0x51` set to 1 if the boolean is on. The boolean is `dl`/`bl`, a byte.
fn face_call(h: &mut dyn Host, a: &[Cell], entry: u32, edx_edi: bool) -> HostResult<Cell> {
    if !current(h)? {
        return Ok(VOID);
    }
    let on = byte(a[0]) != 0;
    let then = if on { SoundThen::ScriptBytes { at: FACE_FLAGS, len: 2 } } else { SoundThen::Void };
    let mut c = SoundCall::new(entry, then);
    if edx_edi {
        c.edx = byte(a[0]);
        c.edi = a[1].0;
    } else {
        c.ecx = Some(byte(a[0]));
    }
    run(h, c)
}

/// `0x2a74a0` (`cs_face`, boolean, point): `0x276f80(; edx byte a0, edi a1)`.
fn face(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    face_call(h, a, 0x0027_6f80, true)
}

/// `0x2a7520` (`cs_face_player`, boolean): `0x276fd0(; ecx byte a0)`.
fn face_player(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    face_call(h, a, 0x0027_6fd0, false)
}

/// `0x2a75a0` (`cs_face_object`, boolean, object): `0x277060(; edx byte a0,
/// edi a1)`.
fn face_object(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    face_call(h, a, 0x0027_7060, true)
}

/// Every retail function this module's bodies hand the host: the lift keeps
/// these (see [`super::calls::GUEST_CALLS`]).
pub const GUEST_CALLS: &[u32] = &[
    0x0027_68d0,
    0x0027_69d0,
    0x0027_72b0,
    0x0029_1ea0,
    0x0027_73d0,
    0x0025_9e70,
    0x0027_6b40,
    0x0027_6c00,
    0x0027_6cc0,
    0x0027_6d50,
    0x0027_6f80,
    0x0027_6fd0,
    0x0027_7060,
];
