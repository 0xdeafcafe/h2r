//! Builtins whose whole body is one guest call: object creation by name,
//! the permutation and emotion setters, the scenery animation start, the
//! field of view, and the cache predictions. Each body is checked against its
//! evaluator's disassembly (`h2 disasm`); `a[i]` are the cells `0x209d50`
//! hands back, and each answers void through `0x209ae0`.
//!
//! The `*_containing` builtins make the one call `0x29ff60`, which is itself
//! the loop retail runs: over the scenario's object names (`[0x4e0350]`, count
//! `+0x48`, 36-byte rows at `+0x4c`) it calls `strstr`-style `0x3217c0(row,
//! a0)` and, on a hit, the guest callback pushed by the evaluator with the
//! row's index. The loop and the callbacks stay guest code. The names of
//! `0x2a1340` and `0x2a1430` (the flag-1 creates) are the evaluators' roles.
//!
//! The callee makes guest calls itself, so a body names it as a
//! [`SoundCall`] (the same one-call record the sound builtins use: entry,
//! registers, stack words) and the host runs it between segments
//! (`engine::hs_runtime::sound`). A word the evaluator reads before the call
//! (a tag's data) comes through [`super::sound::SoundHost::sound_word`].
//!
//! | Evaluator | Builtin | Call |
//! |---|---|---|
//! | `0x2a1170` | `effect_new_on_object_marker` | `0x2a0650(a0; eax a2, edi a1)` |
//! | `0x2a12f0` | `object_create` | `0xbb670(name, 0)` unless the name is -1 |
//! | `0x2a1340` | `object_create_clone` | `0xbb670(name, 1)` unless the name is -1 |
//! | `0x2a1390` | `object_create_anew` | `0x29fd80(name)`: destroys the named object, then creates it (`0xbb670(name, 0)`) |
//! | `0x2a13e0` | `object_create_containing` | `0x29ff60(callback 0x29fd40; ebx a0)`: `0xbb670(i, 0)` per scenario object whose name contains a0 |
//! | `0x2a1430` | `object_create_clone_containing` | `0x29ff60(callback 0x29fd60; ebx a0)`: `0xbb670(i, 1)` |
//! | `0x2a1480` | `object_create_anew_containing` | `0x29ff60(callback 0x29fd80; ebx a0)` |
//! | `0x2a14d0` | `object_destroy` | unless the object is none: `0xbeb30(o)`, and when its `al` is 0, `0xb8540(o)` |
//! | `0x2a1520` | `object_destroy_containing` | `0x29ff60(callback 0x29fdd0; ebx a0)`: the destroy of the object named `i` |
//! | `0x2a1570` | `object_destroy_all` | `0x29fe10(-1)` |
//! | `0x2a1590` | `object_destroy_type_mask` | `0x29fe10(a0)` |
//! | `0x2a26c0` | `object_set_permutation` | `0xba410(a0, a1, a2)` unless the object is none |
//! | `0x2a2400` | `object_type_predict` | `0x16e5e0(tag data + 0xb4; edi 2)` unless the tag is none |
//! | `0x2ac4b0` | `predict_model_section` | `0x16e330(a0; eax a1)` |
//! | `0x2ac500` | `predict_structure_section` | `0x16e510(a2 byte; cx a0, eax a1)` |
//! | `0x2a8c20` | `camera_set_field_of_view` | `0x16c740(a0, a1 short)` |
//! | `0x2a3c30` | `unit_set_emotional_state` | `0x10e9a0(a2, f32(i16 a3) * [0x45dc6c]; eax a0, ecx a1)` unless the unit is none |
//! | `0x2a3070` | `scenery_animation_start_relative` | `0x10a660(a0, a2, 0, a3, 1, 0; eax a1)` |
//! | `0x2a3110` | `scenery_animation_start_at_frame` | `0x10a660(a0, a2, u16(a3), -1, 1, 0; eax a1)` |
//! | `0x2a54f0` | `ai_allegiance` | `0x2742f0(; ax a1 short, cx a0 short)` |
//! | `0x2a23c0` | `objects_predict_low` | `0x2a03d0(1; ecx a0)` |
//! | `0x2a2470` | `object_type_predict_low` | `0x16e5e0(tag data + 0xb4; edi 1)` unless the tag is none |
//! | `0x2a28c0` | `position_predict` | `0x2a0470(a1, a2; xmm0 a0)` |
//! | `0x2a2910` | `shader_predict` | `0x16e5e0(tag data + 0x2c; edi 0)` unless the tag is none |
//! | `0x2a2970` | `bitmap_predict` | `0x2a04f0(; eax a0)` |
//! | `0x2ac550` | `predict_lightmap_bucket` | `0x16e5a0(; cx a0, eax a1)` |
//!
//! `ai_allegiance_remove` (`0x2a5540`) and `ai_allegiance_broken`
//! (`0x2a5b70`) are not here: the Halo 1 campaign rebinds them, so they stay
//! on the guest (`engine::hs_runtime::builtins::HOOKED`).
//! `0x2742f0` is the allegiance setter: for two teams that are neither none
//! it calls `0x1df6c0`, which in the campaign (`[[0x4e6948] + 8] == 1`)
//! appends the pair to the allegiance list at `[0x4f55ec]` (count word `+0`,
//! at most 8 rows of 20 bytes from `+4`, the rows `0x1df770` removes) and
//! runs `0x1df9c0`, which rebuilds the pair tables `0x1df560` and `0x1df5d0`
//! read. It stays lifted.
use super::sound::{CLASS_SECONDS, SoundCall, SoundThen};
use super::{Body, Host, HostResult, NONE, Spec, VOID};
use hs::vm::Cell;

/// The tag instance table pointer: `+8` of a 16-byte entry is the tag's data.
pub(crate) const TAG_ENTRIES: u32 = 0x004e_3b44;
/// The offsets in an object definition and a shader of the block the
/// predictions hand the resource interpreter `0x16e5e0`.
const PREDICTED_BLOCK: u32 = 0xb4;
const SHADER_PREDICTED_BLOCK: u32 = 0x2c;

/// Every guest function the bodies hand the host to run, and every callback
/// they push for the guest loop to call: the lift keeps these
/// (`engine::hs_runtime` declares them; docs/recompiler/emit/lift-pruning.md,
/// "Reachability"). The evaluators that held them are replaced, so without
/// the declaration the lift leaves them out and the call lands in pruned code.
pub const GUEST_CALLS: &[u32] = &[
    0x0027_42f0, // ai_allegiance: the pending-allegiance append
    0x002a_0650, // effect_new_on_object_marker
    0x000b_b670, // object create by name
    0x0029_fd80, // object create anew; also a containing callback
    0x0029_ff60, // the scenario-name loop of the containing builtins
    0x0029_fd40, // containing callback: create
    0x0029_fd60, // containing callback: create clone
    0x0029_fdd0, // containing callback: destroy
    0x000b_eb30, // object destroy test
    0x000b_8540, // object destroy, run when the test is zero
    0x0029_fe10, // object destroy by type mask
    0x000b_a410, // object set permutation
    0x0016_e5e0, // object type predict
    0x0016_e330, // predict model section
    0x0016_e510, // predict structure section
    0x0016_c740, // camera field of view
    0x0010_e9a0, // unit emotional state
    0x0010_a660, // scenery animation start relative or at a frame
    0x002a_03d0, // object list predict
    0x002a_0470, // position predict
    0x002a_04f0, // bitmap predict
    0x0016_e5a0, // predict lightmap bucket
];

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_1170, "effect_new_on_object_marker", effect_on_marker as Body),
    Spec::new(0x002a_12f0, "object_create", object_create),
    Spec::new(0x002a_1340, "object_create_clone", object_create_clone),
    Spec::new(0x002a_1390, "object_create_anew", object_create_anew),
    Spec::new(0x002a_13e0, "object_create_containing", create_containing),
    Spec::new(0x002a_1430, "object_create_clone_containing", create_clone_containing),
    Spec::new(0x002a_1480, "object_create_anew_containing", create_anew_containing),
    Spec::new(0x002a_14d0, "object_destroy", object_destroy),
    Spec::new(0x002a_1520, "object_destroy_containing", destroy_containing),
    Spec::new(0x002a_1570, "object_destroy_all", destroy_all),
    Spec::new(0x002a_1590, "object_destroy_type_mask", destroy_type_mask),
    Spec::new(0x002a_26c0, "object_set_permutation", set_permutation),
    Spec::new(0x002a_2400, "object_type_predict", type_predict),
    Spec::new(0x002a_c4b0, "predict_model_section", predict_model_section),
    Spec::new(0x002a_c500, "predict_structure_section", predict_structure_section),
    Spec::new(0x002a_8c20, "camera_set_field_of_view", field_of_view),
    Spec::new(0x002a_3c30, "unit_set_emotional_state", emotional_state),
    Spec::new(0x002a_3070, "scenery_animation_start_relative", scenery_start_relative),
    Spec::new(0x002a_3110, "scenery_animation_start_at_frame", scenery_start_at_frame),
    Spec::new(0x002a_54f0, "ai_allegiance", ai_allegiance),
    Spec::new(0x002a_23c0, "objects_predict_low", objects_predict_low),
    Spec::new(0x002a_2470, "object_type_predict_low", type_predict_low),
    Spec::new(0x002a_28c0, "position_predict", position_predict),
    Spec::new(0x002a_2910, "shader_predict", shader_predict),
    Spec::new(0x002a_2970, "bitmap_predict", bitmap_predict),
    Spec::new(0x002a_c550, "predict_lightmap_bucket", predict_lightmap_bucket),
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

/// `0x2a1170`.
fn effect_on_marker(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x002a_0650, SoundThen::Void);
    (c.edi, c.eax, c.stack) = (a[1].0, a[2].0, vec![a[0].0]);
    run(h, c)
}

/// `0x2a1340`: as `0x2a12f0` with the second word 1.
fn object_create_clone(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let name = a[0].0 as u16;
    if name == 0xffff {
        return Ok(VOID);
    }
    let mut c = SoundCall::new(0x000b_b670, SoundThen::Void);
    c.stack = vec![i32::from(name as i16) as u32, 1];
    run(h, c)
}

/// `0x2a1390`: the short is zero-extended (`xor ecx,ecx; mov cx,[eax]`).
fn object_create_anew(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0029_fd80, SoundThen::Void);
    c.stack = vec![a[0].0 & 0xffff];
    run(h, c)
}

/// The `*_containing` evaluators: `ebx` the name string's address, the one
/// stack word the callback they push.
fn containing(h: &mut dyn Host, a: &[Cell], callback: u32) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0029_ff60, SoundThen::Void);
    (c.ebx, c.stack) = (a[0].0, vec![callback]);
    run(h, c)
}

/// `0x2a13e0`.
fn create_containing(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    containing(h, a, 0x0029_fd40)
}

/// `0x2a1430`.
fn create_clone_containing(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    containing(h, a, 0x0029_fd60)
}

/// `0x2a1480`.
fn create_anew_containing(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    containing(h, a, 0x0029_fd80)
}

/// `0x2a1520`.
fn destroy_containing(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    containing(h, a, 0x0029_fdd0)
}

/// `0x2a14d0`: a none object is skipped; `0xbeb30` answers in `al` whether the
/// object is to be left alone.
fn object_destroy(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let object = a[0].0;
    if object == NONE {
        return Ok(VOID);
    }
    let mut c = SoundCall::new(0x000b_eb30, SoundThen::ThenIfZero { entry: 0x000b_8540, arg: object });
    c.stack = vec![object];
    run(h, c)
}

/// `0x2a1570`: every type.
fn destroy_all(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0029_fe10, SoundThen::Void);
    c.stack = vec![u32::MAX];
    run(h, c)
}

/// `0x2a1590`: the mask word is pushed whole; the callee tests its low byte.
fn destroy_type_mask(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0029_fe10, SoundThen::Void);
    c.stack = vec![a[0].0];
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

/// The tag predictions: the tag's data is `[[0x4e3b44] + (tag & 0xffff) * 16 + 8]`,
/// `block` the offset handed over and `priority` `edi`.
fn tag_predict(h: &mut dyn Host, tag: u32, block: u32, priority: u32) -> HostResult<Cell> {
    if tag == NONE {
        return Ok(VOID);
    }
    let entries = h.sound_word(TAG_ENTRIES)?;
    let data = h.sound_word(entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))?;
    let mut c = SoundCall::new(0x0016_e5e0, SoundThen::Void);
    c.edi = priority;
    c.stack = vec![data.wrapping_add(block)];
    run(h, c)
}

/// `0x2a2400`.
fn type_predict(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    tag_predict(h, a[0].0, PREDICTED_BLOCK, 2)
}

/// `0x2a2470`.
fn type_predict_low(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    tag_predict(h, a[0].0, PREDICTED_BLOCK, 1)
}

/// `0x2a2910`.
fn shader_predict(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    tag_predict(h, a[0].0, SHADER_PREDICTED_BLOCK, 0)
}

/// `0x2a23c0`: `objects_predict` with the stack word 1.
fn objects_predict_low(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x002a_03d0, SoundThen::Void);
    (c.ecx, c.stack) = (Some(a[0].0), vec![1]);
    run(h, c)
}

/// `0x2a28c0`: the first real in `xmm0`, the other two cells pushed.
fn position_predict(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x002a_0470, SoundThen::Void);
    (c.xmm, c.stack) = (vec![(0, a[0].0)], vec![a[1].0, a[2].0]);
    run(h, c)
}

/// `0x2a2970`: the callee tests for a none tag.
fn bitmap_predict(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x002a_04f0, SoundThen::Void);
    c.eax = a[0].0;
    run(h, c)
}

/// `0x2ac550`: `cx` is the BSP's short, `eax` the bucket.
fn predict_lightmap_bucket(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0016_e5a0, SoundThen::Void);
    (c.ecx, c.eax) = (Some(a[0].0 & 0xffff), a[1].0);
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
    scenery_start(h, a, 0, a[3].0)
}

/// `0x2a3110` zeroes ecx before loading the frame into cx. There is no
/// relative object for this form.
fn scenery_start_at_frame(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    scenery_start(h, a, a[3].0 & 0xffff, NONE)
}

fn scenery_start(h: &mut dyn Host, a: &[Cell], frame: u32, relative: u32) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0010_a660, SoundThen::Void);
    (c.eax, c.stack) = (a[1].0, vec![a[0].0, a[2].0, frame, relative, 1, 0]);
    run(h, c)
}

/// `0x2a54f0` (`ai_allegiance`): `mov ax,[a+4]; mov cx,[a]` then
/// `0x2742f0`, which reads only the low words (`cmp di,-1`, `cmp bx,-1`).
fn ai_allegiance(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let mut c = SoundCall::new(0x0027_42f0, SoundThen::Void);
    (c.eax, c.ecx) = (a[1].0 & 0xffff, Some(a[0].0 & 0xffff));
    run(h, c)
}
