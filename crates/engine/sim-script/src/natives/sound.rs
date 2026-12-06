//! Sound builtins (`0x2a9d70`..`0x2aa3f0`, `0x2ac9f0`). Each body is checked
//! against its evaluator's disassembly (`h2 disasm`). An evaluator's arguments
//! `p[0..]` are the cells `0x209d50` hands back; it answers through `0x209ae0`.
//!
//! The impulse and looping starts, the line queries and the class calls make
//! one call into the sound system. A body names it as a [`SoundCall`] (the
//! entry, its registers and stack words, and what to do with the answer); the
//! host runs it, because the call makes guest calls itself and so runs between
//! segments (`engine::hs_runtime::sound`). The class gain targets
//! (`0x221980`) are Rust over the class rows: [`SoundHost::class_target`].
//!
//! | Evaluator | Builtin | Call |
//! |---|---|---|
//! | `0x2a9d70` | `sound_impulse_predict` | `0x125f10`: `edx` p0 (the cache request: the host reads the sound ahead) |
//! | `0x2a9db0` | `sound_impulse_start` | `0x189a50`: `edi` p0, `esi` p1, `eax` p3, stack p2 |
//! | `0x2a9e00` | `sound_impulse_start_effect` | `0x189cd0(p0, p1, p2, C, C, -1, 0)`, `C` = `[0x444ae0]` |
//! | `0x2a9e60` | `sound_impulse_start_3d` | `0x189cd0(p0, p1, p2, dB(p3), dB(p4), -1, 0)` |
//! | `0x2a9ed0` | `sound_impulse_start_loop` | `0x189cd0(p0, p1, p2, C, C, p3, 0)` |
//! | `0x2a9f30` | `sound_impulse_length` | `0x18a1c0`: `eax` p0; answers its `eax` |
//! | `0x2a9f70` | `sound_impulse_time` | `0x18a2f0`: `edi` p0, stack p1; answers `round(eax * [[0x510c54] + 4] * [0x45dcfc])` |
//! | `0x2a9fe0` | `sound_impulse_language_time` | `0x18a240`: `eax` p0; answers its `eax` (builtin 602, `(sound) -> long`) |
//! | `0x2aa020` | `sound_impulse_mark_as_outro` | `0x18a380`: `edx` p0 |
//! | `0x2aa060` | `sound_looping_start` | `0x189b20`: `edi` p0, stack p1, p2 |
//! | `0x2aa0b0` | `sound_looping_stop` | `0x18a3e0`: `eax` p0 |
//! | `0x2aa0f0` | `sound_looping_set_alternate` | `0x18a430(p0, p1, p2)` |
//! | `0x2aa140` | `sound_impulse_predict_lipsync` | `0x18a4d0`: `edi` p0 |
//! | `0x2aa180` | `sound_looping_predict` | `0x18a530`: `ebx` p0 |
//! | `0x2aa1c0` | `sound_looping_set_scale` | `0x18d1c0(p0)`, then the loop row's `+8` clamped to `[0, [0x45dbc0]]` |
//! | `0x2aa240` | `sound_looping_set_flag` | `0x18d1c0(p0)`, then the loop row's `+4` bit `0x10` by p1 |
//! | `0x2aa2c0` | `sound_class_set_gain` | `0x221980(p0, dB(p1), f32(i16 p2) * [0x45dc6c])` |
//! | `0x2aa330` | `sound_class_set_gain_db` | `0x221980(p0, p1, f32(i16 p2) * [0x45dc6c])` |
//! | `0x2aa3a0` | `sound_class_set_ducking` | `0x221a20(p0)`, `ebx` p1 byte |
//! | `0x2aa3f0` | `sound_class_reset` | `0x225ef0`: `ebx` p0 |
//!
//! The builtin names of the rows between `0x2a9e00` and `0x2aa3f0` are the
//! evaluators' roles, not catalog names (a name exists only in map tokens).
use super::{Body, Host, HostResult, Spec, VOID};
use hs::vm::Cell;

/// What a [`SoundCall`] does with the entry's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundThen {
    /// The builtin answers void.
    Void,
    /// The builtin answers the entry's `eax`.
    Eax,
    /// The builtin answers the entry's `al` or `ax`, zero-extended: `eax & mask`
    /// (an evaluator that stores `al` over a zeroed slot, `0x2a9bb0`).
    EaxMask { mask: u32 },
    /// The builtin answers `fistp(f32(eax) * tick_seconds * [0x45dcfc])`
    /// (`0x2a9f70`).
    Time,
    /// The entry's `eax` is a loop index (`0x18d1c0`): the loop row's scale
    /// (`+8`) is set to the clamp of `scale` (an `f32`'s bits) to
    /// `[0, [0x45dbc0]]`.
    LoopScale { scale: u32 },
    /// The same index: the loop row's `+4` bit `0x10` is set or cleared.
    LoopFlag { on: bool },
    /// The entry's `al` is a test (`0xbeb30`): when it is zero, `entry` runs
    /// with the one stack word `arg` (`0xb8540`, `0x2a14d0`); void.
    ThenIfZero { entry: u32, arg: u32 },
    /// The entry's `al` is a test: when it is not zero, `entry` runs with the
    /// stack words `first` and `second` (`first` is the address of local 0
    /// when `first_local`); void (`0x2ab8c0`, `play_credits`).
    ThenIfSet { entry: u32, first: u32, second: u32, first_local: bool },
    /// The builtin answers the low single of the entry's `xmm0`
    /// (`0x2a2870`, `objects_distance_to_flag`).
    Xmm0,
    /// The entry's `ax` is a short, answered as a real: `cvtsi2ss` of its
    /// sign extension (`ai_play_line*`, `0x2a63e0`, `0x2a6440`).
    ShortReal,
    /// The entry's `xmm0` is seconds, answered as a tick count short:
    /// `fistp(xmm0 * [0x45dcfc])` less 2, none below 0 (`0x2a3450`,
    /// `unit_get_custom_animation_time`).
    AnimationFrames,
    /// The entry wrote a real (seconds) to local `local`; it is answered as a
    /// real of the short `fistp(seconds * [0x45dcfc])` (`0x2a64a0`,
    /// `ai_play_line_on_object`).
    LineTime { local: usize },
    /// The builtin answers void; after the call, `len` bytes of 1 are stored
    /// at `at` in the current command script's record (`[0x00502408]`'s data
    /// at `[0x00502410] * 0xd4`): the `cs_face*` builtins' `+0x50` and
    /// `+0x51` flags (`mov al,1; mov [esi+50h],al; mov [esi+51h],al`).
    ScriptBytes { at: u32, len: u8 },
}

/// Where a call's address of a local goes: a register, or a stack word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Eax,
    Ecx,
    Ebx,
    Edx,
    Esi,
    Edi,
    Stack(usize),
}

/// One call into a guest function: the sound system's, and the cache and
/// object entries the builtins in [`super::calls`] make the same way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundCall {
    pub entry: u32,
    pub eax: u32,
    /// Set only by a call whose entry reads `ecx` (`None` leaves it as it is).
    pub ecx: Option<u32>,
    pub ebx: u32,
    pub edx: u32,
    pub esi: u32,
    pub edi: u32,
    /// The stack words, the first the one nearest the return address.
    pub stack: Vec<u32>,
    /// XMM registers the entry reads, as (register 0-7, the low single's
    /// bits); the rest of the register is zero.
    pub xmm: Vec<(usize, u32)>,
    /// Words of scratch the evaluator keeps in its own frame, set before the
    /// call (a buffer, or reals the callee reads through a pointer); the
    /// driver puts them below its own stack, out of the callee's reach.
    pub locals: Vec<u32>,
    /// The places that hold the address of local `n` (a pointer the callee
    /// is given), set after the registers and stack words above.
    pub refs: Vec<(Place, usize)>,
    pub then: SoundThen,
}

impl SoundCall {
    pub fn new(entry: u32, then: SoundThen) -> Self {
        Self { entry, eax: 0, ecx: None, ebx: 0, edx: 0, esi: 0, edi: 0, stack: Vec::new(), xmm: Vec::new(), locals: Vec::new(), refs: Vec::new(), then }
    }
}

/// `[0x444ae0]`: the word the effect starts push twice.
pub const START_WORD: u32 = 0x0044_4ae0;
/// `[0x45dc6c]`: seconds a tick of the class fades' length argument.
pub const CLASS_SECONDS: u32 = 0x0045_dc6c;

/// Sound state the builtins reach.
pub trait SoundHost {
    /// The sound globals' suppress byte (`[0x004ed288] + 0x241`) set: the
    /// ambience update is skipped once after a revert.
    fn suppress_ambience_update_on_revert(&mut self) -> HostResult<()>;
    /// A call into the sound system, run between segments; the builtin's
    /// value is [`SoundCall::then`]'s.
    fn sound_call(&mut self, call: SoundCall) -> HostResult<()>;
    /// `0x221980(word, decibels, seconds)`: the class rows' targets, over the
    /// class rows in guest memory (`engine::tick_phases::sound_classes`).
    fn class_target(&mut self, word: u32, decibels: u32, seconds: u32) -> HostResult<()>;
    /// `0x2197f0`: a linear gain (an `f32`'s bits) to dB, as bits.
    fn gain_decibels(&mut self, gain: u32) -> u32;
    /// A word of the image's constants, read as the evaluator reads it.
    fn sound_word(&mut self, at: u32) -> HostResult<u32>;
}

/// Every sound system entry the bodies hand the host to run; the lift keeps
/// them (see [`super::calls::GUEST_CALLS`]).
pub const GUEST_CALLS: &[u32] = &[
    0x0018_9a50, 0x0018_9cd0, 0x0018_a1c0, 0x0018_a2f0, 0x0018_a240, 0x0018_a380, 0x0018_9b20,
    0x0012_5f10, 0x0018_a3e0, 0x0018_a430, 0x0018_a4d0, 0x0018_a530, 0x0018_d1c0, 0x0022_1a20,
    0x0022_5ef0,
];

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_9d70, "sound_impulse_predict", impulse_predict as Body),
    Spec::new(0x002a_9db0, "sound_impulse_start", impulse_start as Body),
    Spec::new(0x002a_9e00, "sound_impulse_start_effect", impulse_start_effect as Body),
    Spec::new(0x002a_9e60, "sound_impulse_start_3d", impulse_start_3d as Body),
    Spec::new(0x002a_9ed0, "sound_impulse_start_loop", impulse_start_loop as Body),
    Spec::new(0x002a_9f30, "sound_impulse_length", impulse_length as Body),
    Spec::new(0x002a_9f70, "sound_impulse_time", impulse_time as Body),
    Spec::new(0x002a_9fe0, "sound_impulse_language_time", impulse_language_time as Body),
    Spec::new(0x002a_a020, "sound_impulse_mark_as_outro", impulse_outro as Body),
    Spec::new(0x002a_a060, "sound_looping_start", looping_start as Body),
    Spec::new(0x002a_a0b0, "sound_looping_stop", looping_stop as Body),
    Spec::new(0x002a_a0f0, "sound_looping_set_alternate", looping_alternate as Body),
    Spec::new(0x002a_a140, "sound_impulse_predict_lipsync", impulse_predict_lipsync as Body),
    Spec::new(0x002a_a180, "sound_looping_predict", looping_predict as Body),
    Spec::new(0x002a_a1c0, "sound_looping_set_scale", looping_scale as Body),
    Spec::new(0x002a_a240, "sound_looping_set_flag", looping_flag as Body),
    Spec::new(0x002a_a2c0, "sound_class_set_gain", class_gain as Body),
    Spec::new(0x002a_a330, "sound_class_set_gain_db", class_gain_db as Body),
    Spec::new(0x002a_a3a0, "sound_class_set_ducking", class_ducking as Body),
    Spec::new(0x002a_a3f0, "sound_class_reset", class_reset as Body),
    Spec::new(0x002a_c9f0, "sound_suppress_ambience_update_on_revert", suppress_ambience_update as Body),
];

/// `0x002ac9f0` (`sound_suppress_ambience_update_on_revert`).
fn suppress_ambience_update(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.suppress_ambience_update_on_revert()?;
    Ok(VOID)
}

/// Hands `call` to the host; its driver answers the builtin's value.
fn run(h: &mut dyn Host, call: SoundCall) -> HostResult<Cell> {
    h.sound_call(call)?;
    Ok(VOID)
}

/// `0x2a9d70`: `0x125f10(; edx p0)`, the cache request.
fn impulse_predict(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0012_5f10, SoundThen::Void);
    c.edx = a[0].0;
    run(h, c)
}

/// `0x2a9db0`.
fn impulse_start(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0018_9a50, SoundThen::Void);
    (c.edi, c.esi, c.eax, c.stack) = (a[0].0, a[1].0, a[3].0, vec![a[2].0]);
    run(h, c)
}

fn start_words(a: &[Cell], tail: [u32; 4]) -> SoundCall {
    let mut c = SoundCall::new(0x0018_9cd0, SoundThen::Void);
    c.stack = vec![a[0].0, a[1].0, a[2].0, tail[0], tail[1], tail[2], tail[3]];
    c
}

/// `0x2a9e00`.
fn impulse_start_effect(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let w = h.sound_word(START_WORD)?;
    run(h, start_words(a, [w, w, u32::MAX, 0]))
}

/// `0x2a9e60`: `p4` converts first, then `p3`.
fn impulse_start_3d(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let far = h.gain_decibels(a[4].0);
    let near = h.gain_decibels(a[3].0);
    run(h, start_words(a, [near, far, u32::MAX, 0]))
}

/// `0x2a9ed0`.
fn impulse_start_loop(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let w = h.sound_word(START_WORD)?;
    run(h, start_words(a, [w, w, a[3].0, 0]))
}

/// `0x2a9f30`: answers `0x18a1c0`'s `eax`.
fn impulse_length(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0018_a1c0, SoundThen::Eax);
    c.eax = a[0].0;
    run(h, c)
}

/// `0x2a9f70`.
fn impulse_time(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0018_a2f0, SoundThen::Time);
    (c.edi, c.stack) = (a[0].0, vec![a[1].0]);
    run(h, c)
}

fn eax_call(h: &mut dyn Host, entry: u32, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(entry, SoundThen::Void);
    c.eax = a[0].0;
    run(h, c)
}

/// `0x2a9fe0`: the ticks the playing line has left (`0x18a240`), answered
/// as the evaluator's `eax` (`(sound) -> long`). A void answer ended every
/// `(sleep (sound_impulse_language_time ..))` at once.
fn impulse_language_time(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0018_a240, SoundThen::Eax);
    c.eax = a[0].0;
    run(h, c)
}

/// `0x2aa020`.
fn impulse_outro(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0018_a380, SoundThen::Void);
    c.edx = a[0].0;
    run(h, c)
}

/// `0x2aa060`.
fn looping_start(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0018_9b20, SoundThen::Void);
    (c.edi, c.stack) = (a[0].0, vec![a[1].0, a[2].0]);
    run(h, c)
}

/// `0x2aa0b0`.
fn looping_stop(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    eax_call(h, 0x0018_a3e0, a)
}

/// `0x2aa0f0`.
fn looping_alternate(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0018_a430, SoundThen::Void);
    c.stack = vec![a[0].0, a[1].0, a[2].0];
    run(h, c)
}

/// `0x2aa140`.
fn impulse_predict_lipsync(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0018_a4d0, SoundThen::Void);
    c.edi = a[0].0;
    run(h, c)
}

/// `0x2aa180`.
fn looping_predict(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0018_a530, SoundThen::Void);
    c.ebx = a[0].0;
    run(h, c)
}

/// The loop's index (`0x18d1c0(tag)`): the evaluators skip the call and the
/// write for a none tag.
fn loop_call(h: &mut dyn Host, tag: u32, then: SoundThen) -> HostResult<Cell> {
    if tag == u32::MAX {
        return Ok(VOID);
    }
    let mut c = SoundCall::new(0x0018_d1c0, then);
    c.stack = vec![tag];
    run(h, c)
}

/// `0x2aa1c0`.
fn looping_scale(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    loop_call(h, a[0].0, SoundThen::LoopScale { scale: a[1].0 })
}

/// `0x2aa240`.
fn looping_flag(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    loop_call(h, a[0].0, SoundThen::LoopFlag { on: a[1].0 as u8 != 0 })
}

/// The fade's seconds: `f32(i16) * [0x45dc6c]`, as bits.
fn class_seconds(h: &mut dyn Host, ticks: Cell) -> HostResult<u32> {
    let k = f32::from_bits(h.sound_word(CLASS_SECONDS)?);
    Ok((f32::from(ticks.0 as u16 as i16) * k).to_bits())
}

/// `0x2aa2c0`.
fn class_gain(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let db = h.gain_decibels(a[1].0);
    let seconds = class_seconds(h, a[2])?;
    h.class_target(a[0].0, db, seconds)?;
    Ok(VOID)
}

/// `0x2aa330`.
fn class_gain_db(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let seconds = class_seconds(h, a[2])?;
    h.class_target(a[0].0, a[1].0, seconds)?;
    Ok(VOID)
}

/// `0x2aa3a0`.
fn class_ducking(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0022_1a20, SoundThen::Void);
    (c.ebx, c.stack) = (a[1].0 & 0xff, vec![a[0].0]);
    run(h, c)
}

/// `0x2aa3f0`.
fn class_reset(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0022_5ef0, SoundThen::Void);
    c.ebx = a[0].0;
    run(h, c)
}
