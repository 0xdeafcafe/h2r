//! Builtins whose whole body is one guest call: object creation by name,
//! the permutation and emotion setters, the scenery animation start, the
//! field of view, and the cache predictions. Each body is checked against its
//! evaluator's disassembly (`h2 disasm`); `a[i]` are the cells `0x209d50`
//! hands back, and each answers void through `0x209ae0`.
//!
//! The callee makes guest calls itself, so a body names it as a
//! [`SoundCall`] (the same one-call record the sound builtins use: entry,
//! registers, stack words) and the host runs it between segments
//! (`engine::hs_runtime::sound`). A word the evaluator reads before the call
//! (a tag's data) comes through [`super::sound::SoundHost::sound_word`].
//!
//! | Evaluator | Builtin | Call |
//! |---|---|---|
//! | `0x2a12f0` | `object_create` | `0xbb670(name, 0)` unless the name is -1 |
//! | `0x2a26c0` | `object_set_permutation` | `0xba410(a0, a1, a2)` unless the object is none |
//! | `0x2a2400` | `object_type_predict` | `0x16e5e0(tag data + 0xb4; edi 2)` unless the tag is none |
//! | `0x2ac4b0` | `predict_model_section` | `0x16e330(a0; eax a1)` |
//! | `0x2ac500` | `predict_structure_section` | `0x16e510(a2 byte; cx a0, eax a1)` |
//! | `0x2a8c20` | `camera_set_field_of_view` | `0x16c740(a0, a1 short)` |
//! | `0x2a3c30` | `unit_set_emotional_state` | `0x10e9a0(a2, f32(i16 a3) * [0x45dc6c]; eax a0, ecx a1)` unless the unit is none |
//! | `0x2a3070` | `scenery_animation_start_relative` | `0x10a660(a0, a2, 0, a3, 1, 0; eax a1)` |
use super::sound::{CLASS_SECONDS, SoundCall, SoundThen};
use super::{Body, Host, HostResult, NONE, Spec, VOID};
use hs::vm::Cell;

/// The tag instance table pointer: `+8` of a 16-byte entry is the tag's data.
pub(super) const TAG_ENTRIES: u32 = 0x004e_3b44;
/// The tag data's offset of the block `object_type_predict` hands the
/// resource interpreter `0x16e5e0`.
const PREDICTED_BLOCK: u32 = 0xb4;

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_12f0, "object_create", object_create as Body),
    Spec::new(0x002a_26c0, "object_set_permutation", set_permutation),
    Spec::new(0x002a_2400, "object_type_predict", type_predict),
    Spec::new(0x002a_c4b0, "predict_model_section", predict_model_section),
    Spec::new(0x002a_c500, "predict_structure_section", predict_structure_section),
    Spec::new(0x002a_8c20, "camera_set_field_of_view", field_of_view),
    Spec::new(0x002a_3c30, "unit_set_emotional_state", emotional_state),
    Spec::new(0x002a_3070, "scenery_animation_start_relative", scenery_start_relative),
];

fn run(h: &mut dyn Host, call: SoundCall) -> HostResult<Cell> {
    h.sound_call(call)?;
    Ok(VOID)
}

/// `0x2a12f0`: the name is a short (`movsx`), -1 for none; the stack word is
/// its sign extension.
fn object_create(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let name = a[0].0 as u16;
    if name == 0xffff {
        return Ok(VOID);
    }
    let mut c = SoundCall::new(0x000b_b670, SoundThen::Void);
    c.stack = vec![i32::from(name as i16) as u32, 0];
    run(h, c)
}

/// `0x2a26c0`.
fn set_permutation(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    if a[0].0 == NONE {
        return Ok(VOID);
    }
    let mut c = SoundCall::new(0x000b_a410, SoundThen::Void);
    c.stack = vec![a[0].0, a[1].0, a[2].0];
    run(h, c)
}

/// `0x2a2400`: the tag's data is `[[0x4e3b44] + (tag & 0xffff) * 16 + 8]`.
fn type_predict(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let tag = a[0].0;
    if tag == NONE {
        return Ok(VOID);
    }
    let entries = h.sound_word(TAG_ENTRIES)?;
    let data = h.sound_word(entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))?;
    let mut c = SoundCall::new(0x0016_e5e0, SoundThen::Void);
    c.edi = 2;
    c.stack = vec![data.wrapping_add(PREDICTED_BLOCK)];
    run(h, c)
}

/// `0x2ac4b0`.
fn predict_model_section(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0016_e330, SoundThen::Void);
    (c.eax, c.stack) = (a[1].0, vec![a[0].0]);
    run(h, c)
}

/// `0x2ac500`: `cx` is the BSP's short (`mov cx,[ecx]`), the stack word the
/// boolean's byte.
fn predict_structure_section(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0016_e510, SoundThen::Void);
    (c.ecx, c.eax, c.stack) = (Some(a[0].0 & 0xffff), a[1].0, vec![a[2].0 & 0xff]);
    run(h, c)
}

/// `0x2a8c20`: the short is zero-extended (`mov cx,[eax+4]` after `xor ecx,ecx`).
fn field_of_view(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0016_c740, SoundThen::Void);
    c.stack = vec![a[0].0, a[1].0 & 0xffff];
    run(h, c)
}

/// `0x2a3c30`: the short `a3` is sign-extended and scaled to seconds by
/// `[0x45dc6c]` in single precision; it replaces the stack word the evaluator
/// pushed for it.
fn emotional_state(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    if a[0].0 == NONE {
        return Ok(VOID);
    }
    let k = f32::from_bits(h.sound_word(CLASS_SECONDS)?);
    let seconds = (f32::from(a[3].0 as u16 as i16) * k).to_bits();
    let mut c = SoundCall::new(0x0010_e9a0, SoundThen::Void);
    (c.eax, c.ecx, c.stack) = (a[0].0, Some(a[1].0), vec![a[2].0, seconds]);
    run(h, c)
}

/// `0x2a3070`.
fn scenery_start_relative(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0010_a660, SoundThen::Void);
    (c.eax, c.stack) = (a[1].0, vec![a[0].0, a[2].0, 0, a[3].0, 1, 0]);
    run(h, c)
}
