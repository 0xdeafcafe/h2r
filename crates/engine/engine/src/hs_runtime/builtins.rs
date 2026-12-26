//! Engine-facing HaloScript builtins with a Rust body
//! (docs/formats/hs/hs_vm.md, "Builtins in Rust"). The VM asks
//! [`GuestEngine`]'s `call` first; an evaluator with a `sim_script::natives`
//! body runs here, inside the same `Cx::write` segment, with no parked pass
//! and no guest call. A retail builtin with no body here is a named panic
//! ([`gap`]); only an evaluator a feature hooks or the Halo 1 campaign
//! rebinds ([`runs_in_guest`]) still parks and runs in the guest
//! ([`crate::hs_guest`]).
//!
//! A body gets the evaluated arguments of the call and answers the value
//! the lifted evaluator passes to its return cast `0x00209ae0`, at the
//! descriptor's return type; the VM casts it to the node's type, as the
//! guest does. A narrow return (boolean, short, enum) answers its
//! zero-extended value; the lifted evaluators leave the bytes above the
//! width as whatever their stack slot held, which nothing reads.
//!
//! A body is a `sim_script::natives` function, run over
//! [`super::host::GuestHost`] by [`run`], or one in `evaluator_methods`, which
//! follows its evaluator over guest memory. The guest-pool walks the host
//! traits need that no store has a typed API for yet (trigger volumes and
//! object positions here, the AI walks in [`super::ai`]) live beside the
//! host. Each body is checked against its lifted evaluator in
//! `sim_bridge::sim_native::hs_differential::builtins`.
mod evaluator_methods;
mod unit_commands;

use super::host::{GuestHost, unchecked_body};
use super::{EngineCall, OBJECT_NAME_LIMIT, OBJECT_NAMES};
use crate::fog_layers;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hs::vm::{Cell, HsType, StringRef};
use std::sync::atomic::{AtomicU32, Ordering};

/// Every evaluator with a Rust body, with its first builtin's name:
/// `sim_script::natives`, then `evaluator_methods` and
/// `unit_commands`.
pub fn evaluators() -> impl Iterator<Item = (u32, &'static str)> {
    sim_script::natives::specs()
        .map(|s| (s.evaluate, s.name))
        .chain(evaluator_methods::evaluators())
        .chain(unit_commands::evaluators())
}

/// What a Rust body came to.
#[derive(Debug)]
pub enum Outcome {
    /// The body ran: its value, or the memory fault that stopped it.
    Done(Result<Cell, MemFault>),
    /// The body needs the object delete `0xb8540`, which makes guest calls
    /// and so runs between segments ([`super::delete`]); the driver deletes
    /// the object and runs the body again.
    Delete(u32),
    /// The body starts or stops a custom animation, which makes guest
    /// calls too ([`super::animation`]): the driver runs it and resumes the
    /// pass with its value.
    Animate(super::animation::Animation),
    /// The body calls into the sound system, which makes guest calls too
    /// ([`super::sound`]): the driver runs the call and resumes the pass
    /// with the value its answer names.
    Sound(sim_script::natives::sound::SoundCall),
    /// The body unhid a unit whose attachment refresh links lights, which
    /// makes guest calls too ([`super::light_link`]): the driver links them,
    /// records the unit's prediction and resumes the pass.
    Relink(super::light_link::Relink),
    /// The body's device group walk reached a trigger that starts an effect
    /// or a sound, which makes guest calls too ([`super::device_steps`]): the
    /// driver runs the rest of the walk and resumes the pass with the
    /// builtin's answer.
    Device(super::device_steps::Pending),
}

impl Outcome {
    /// The value of a body that ran to its end.
    pub fn done(self) -> Result<Cell, MemFault> {
        match self {
            Outcome::Done(r) => r,
            Outcome::Delete(o) => panic!("hs builtin: the body asks for the delete of {o:#010x}; the driver runs it"),
            Outcome::Animate(a) => panic!("hs builtin: the body asks for {a:?}; the driver runs it"),
            Outcome::Sound(c) => panic!("hs builtin: the body asks for {c:?}; the driver runs it"),
            Outcome::Relink(r) => panic!("hs builtin: the body asks for {r:?}; the driver runs it"),
            Outcome::Device(d) => panic!("hs builtin: the body asks for {d:?}; the driver runs it"),
        }
    }
}

/// The thread a body parked (`+1`, 0 none): the VM stores -3 in its wake
/// word once the call has answered ([`take_park`], `hs::vm::Engine::thread_wake`).
static PARKED: AtomicU32 = AtomicU32::new(0);

/// Whether `thread`'s call asked to park it, once.
pub fn take_park(thread: u16) -> bool {
    PARKED.compare_exchange(u32::from(thread) + 1, 0, Ordering::Relaxed, Ordering::Relaxed).is_ok()
}

/// Run the Rust body of the call's evaluator, `None` when it has none. A
/// body runs over [`GuestHost`]; its host fault comes back as the memory
/// fault that caused it.
pub fn run(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Option<Outcome> {
    run_from(m, call, 0)
}

/// Resume cinematic_start's object iterator even when the previous header
/// stays allocated until the end of this tick.
pub fn after_delete(m: &mut dyn GuestMemory, call: &EngineCall<'_>, object: u32) -> Option<Outcome> {
    run_from(m, call, (object as u16).wrapping_add(1))
}

fn run_from(m: &mut dyn GuestMemory, call: &EngineCall<'_>, cursor: u16) -> Option<Outcome> {
    if let Some(outcome) = evaluator_methods::run(m, call) {
        // These never park; drop what a faulted call left, as below.
        take_park(call.thread);
        return Some(outcome);
    }
    if let Some(outcome) = unit_commands::run(m, call) {
        // These never park; drop what a faulted call left, as below.
        take_park(call.thread);
        return Some(outcome);
    }
    let spec = sim_script::natives::lookup(call.evaluate)?;
    let arguments = match guest_strings(m, call) {
        Ok(arguments) => arguments,
        Err(fault) => return Some(Outcome::Done(Err(fault))),
    };
    let mut host = GuestHost::new(m);
    host.object_cursor = cursor;
    // A park left by a call that faulted before the VM took it is stale.
    take_park(call.thread);
    let answer = (spec.body)(&mut host, &arguments);
    if host.parked {
        PARKED.store(u32::from(call.thread) + 1, Ordering::Relaxed);
    }
    if let Some(object) = host.deleting.take() {
        return Some(Outcome::Delete(object));
    }
    if let Some(animation) = super::animation::take() {
        return Some(Outcome::Animate(animation));
    }
    if let Some(call) = super::sound::take() {
        return Some(Outcome::Sound(call));
    }
    if let Some(relink) = super::light_link::take() {
        return Some(Outcome::Relink(relink));
    }
    if let Some(pending) = super::device_steps::take() {
        return Some(Outcome::Device(pending));
    }
    Some(Outcome::Done(match (answer, host.fault.take()) {
        (_, Some(fault)) => Err(fault),
        (Ok(value), None) => Ok(value),
        (Err(fault), None) => Err(MemFault { addr: fault.at, len: 1, write: fault.write }),
    }))
}

/// The evaluator of `switch_bsp_by_name`/`switch_bsp`.
const SWITCH_BSP: u32 = 0x002a_9580;

/// HaloScript's `switch_bsp` for structure BSP `bsp`, by the script's own
/// body (`sim_script::natives::game`) over [`GuestHost`]: a bad index is
/// dropped, the current BSP cancels a pending switch, any other is stored
/// as the request, and in the campaign the notice follows. The game loads
/// the BSP at its own next switch point. `sim.bsp.switch` calls it
/// (docs/extensions/agent/agent-api-sim.md, "The game's own functions").
pub fn request_bsp_switch(m: &mut dyn GuestMemory, bsp: u16) -> Result<(), MemFault> {
    let spec = sim_script::natives::lookup(SWITCH_BSP).expect("switch_bsp has a Rust body");
    let mut host = GuestHost::new(m);
    let answer = (spec.body)(&mut host, &[Cell(u32::from(bsp))]);
    match (answer, host.fault.take()) {
        (_, Some(fault)) => Err(fault),
        (Ok(_), None) => Ok(()),
        (Err(fault), None) => Err(MemFault { addr: fault.at, len: 1, write: fault.write }),
    }
}

/// The scenario header's string-data address (`+0x1b4`).
const STRING_DATA: u32 = 0x1b4;

/// The call's arguments as the retail evaluator holds them: a string
/// argument (a script literal, held by the VM as its offset in the string
/// blob) is the address the load fixup `0x002a0a28` gives it, scenario
/// string data plus offset, which a body hands on to the guest or reads the
/// text at. Text the engine made (a host index) stays as the VM holds it.
fn guest_strings(m: &dyn GuestMemory, call: &EngineCall<'_>) -> Result<Vec<Cell>, MemFault> {
    let mut arguments = call.arguments.to_vec();
    if !call.parameters.contains(&HsType::STRING.0) {
        return Ok(arguments);
    }
    let strings = m.u32(m.u32(points::SCENARIO.base)?.wrapping_add(STRING_DATA))?;
    for (cell, ty) in arguments.iter_mut().zip(call.parameters) {
        if *ty == HsType::STRING.0 {
            if let StringRef::Script(offset) = StringRef::from_cell(*cell) {
                *cell = Cell(strings.wrapping_add(offset));
            }
        }
    }
    Ok(arguments)
}

/// The retail builtin evaluators (`0x0029ed00` to `0x002ae000`).
const RETAIL_EVALUATORS: std::ops::Range<u32> = 0x0029_ed00..0x002a_e000;

/// Retail evaluators a feature hooks or the Halo 1 campaign rebinds to its
/// own meaning (docs/formats/hs/hs_vm.md, "Builtins in Rust"): the VM reaches
/// a Rust body before the evaluator, so a body here would bypass the hook.
/// These run in the guest, where the hook is.
const HOOKED: &[u32] = &[
    0x002a_3200, 0x002a_3a10, 0x002a_4310, 0x002a_4d00, 0x002a_4d40, 0x002a_4d70, 0x002a_4f20, 0x002a_4fd0,
    0x002a_5010, 0x002a_5210, 0x002a_53b0, 0x002a_5540, 0x002a_55f0, 0x002a_5760, 0x002a_57b0, 0x002a_5850,
    0x002a_59a0, 0x002a_5b70, 0x002a_5c10, 0x002a_5d50, 0x002a_5ec0, 0x002a_9340, 0x002a_9370, 0x002a_b130,
    0x002a_b6c0, 0x002a_b760, 0x002a_c600,
];

/// Whether the guest evaluates `evaluate` (a hooked retail evaluator, or one
/// outside the retail range that a feature bound to a descriptor). Every
/// other evaluator with no Rust body is a gap.
pub fn runs_in_guest(evaluate: u32) -> bool {
    !RETAIL_EVALUATORS.contains(&evaluate) || HOOKED.contains(&evaluate)
}

/// A retail builtin with no Rust body: a named gap ([`logging::gap!`]). It
/// logs once and answers none for an object type, zero for any other, so
/// the script runs on; the call never falls back to the lifted evaluator.
/// `H2_GAPS=panic` makes it a panic, and a crash drives the next port.
pub fn gap(call: &EngineCall<'_>) -> Cell {
    let none = if call.return_type.is_object() { Cell::NONE } else { Cell::ZERO };
    logging::gap!(
        none,
        "hs builtin gap: `{}` (index {}, evaluator {:#010x}) has no Rust body; port it in sim_script::natives",
        call.name.unwrap_or("unnamed"),
        call.index,
        call.evaluate
    )
}

const NONE: u32 = u32::MAX;

/// The scenario's trigger-volume block (`+0x10c`) and a record's stride.
const VOLUMES: u32 = 0x10c;
const VOLUME: u32 = 0x44;
/// The tag-instance table: `+8` of a 16-byte entry is the tag's data.
const TAG_ENTRIES: u32 = 0x004e_3b44;
/// A trigger volume record: the object-name index (`+4`, -1 none), the
/// marker id (`+8`), the two axes (`+0xc` first, `+0x18` third), the
/// position (`+0x24`) and the extents (`+0x30`, `+0x34`, `+0x38`).
const AXIS_FIRST: u32 = 0xc;
const AXIS_THIRD: u32 = 0x18;
const CENTER: u32 = 0x24;
const EXTENTS: u32 = 0x30;
/// An object body's node-matrix array offset (signed), a matrix's stride,
/// and the model tag's marker-record count, array and stride.
const NODE_MATRICES: u32 = 0x116;
const NODE_MATRIX: u32 = 0x34;
const MARKER_COUNT: u32 = 0x78;
const MARKERS: u32 = 0x7c;
const MARKER: u32 = 0x5c;

/// The volume's marker names a node in the object's model.
pub(crate) fn volume_marker(m: &dyn GuestMemory, datum: u32, id: u32) -> Result<i32, MemFault> {
    struct Names<'a> {
        memory: &'a dyn GuestMemory,
        array: u32,
    }

    impl sim_anim::model_nodes::NodeNames for Names<'_> {
        type Error = MemFault;

        fn count(&mut self, index: u16) -> Result<i32, MemFault> {
            let entries = self.memory.u32(TAG_ENTRIES)?;
            let tag = self.memory.u32(guest_layout::tags::entry_layout::data_field(entries, index.into()))?;
            let count = self.memory.i32(tag.wrapping_add(MARKER_COUNT))?;
            // The script reader validates both block fields even for an empty list.
            self.array = self.memory.u32(tag.wrapping_add(MARKERS))?;
            Ok(count)
        }

        fn open(&mut self) -> Result<(), MemFault> {
            Ok(())
        }

        fn name(&mut self, index: u32) -> Result<u32, MemFault> {
            self.memory.u32(self.array.wrapping_add(index.wrapping_mul(MARKER)))
        }
    }

    let mut names = Names { memory: m, array: 0 };
    Ok(sim_anim::model_nodes::find_node(&mut names, datum, id)?.index())
}

/// `0x0011c380`: the volume's world transform, or none when its
/// attachment is missing. A volume that names no object builds its own
/// axes (`0x1420f0`); one that does resolves the name to an object, finds
/// the marker its `+8` word names in the object's model (`0x16da90`), and
/// composes the marker's node matrix over the volume's own transform
/// (`0x142a60`).
fn volume_matrix(m: &dyn GuestMemory, record: u32) -> Result<Option<[u32; 13]>, MemFault> {
    let axes = |m: &dyn GuestMemory| -> Result<[u32; 13], MemFault> {
        let word = |at: u32| -> Result<[u32; 3], MemFault> {
            Ok([m.u32(at)?, m.u32(at + 4)?, m.u32(at + 8)?])
        };
        Ok(sim_players::system::volumes::axes(
            word(record + AXIS_THIRD)?,
            word(record + AXIS_FIRST)?,
            word(record + CENTER)?,
            1.0f32.to_bits(),
        ))
    };
    let name = m.u16(record.wrapping_add(4))? as i16;
    if name == -1 {
        return Ok(Some(axes(m)?));
    }
    if !(0..OBJECT_NAME_LIMIT).contains(&name) {
        return Ok(None);
    }
    let object = m.u32(m.u32(OBJECT_NAMES)?.wrapping_add(name as u32 * 4))?;
    if object == NONE {
        return Ok(None);
    }
    let body = unchecked_body(m, object)?;
    let entries = m.u32(TAG_ENTRIES)?;
    let definition = m.u32(
        entries
            .wrapping_add((m.u32(body)? & 0xffff).wrapping_mul(0x10))
            .wrapping_add(8),
    )?;
    let marker = volume_marker(
        m,
        m.u32(definition.wrapping_add(0x38))?,
        m.u32(record.wrapping_add(8))?,
    )?;
    if marker == -1 {
        return Ok(None);
    }
    let out = axes(m)?;
    let at = body
        .wrapping_add(m.u16(body.wrapping_add(NODE_MATRICES))? as i16 as i32 as u32)
        .wrapping_add((marker as u16 as i32 as u32).wrapping_mul(NODE_MATRIX));
    let mut node = [0u32; 13];
    for (i, word) in node.iter_mut().enumerate() {
        *word = m.u32(at.wrapping_add(i as u32 * 4))?;
    }
    Ok(Some(fog_layers::compose(&node, &out)))
}

/// `0x0011c470`: the position (three floats in memory) is inside the
/// volume `volume`. A zero scale answers false; a scale other than 1
/// divides the offset by it, and each axis coordinate of the offset must
/// be strictly between 0 and the volume's extent.
pub(super) fn volume_contains(m: &dyn GuestMemory, volume: i32, position: u32) -> Result<bool, MemFault> {
    let scenario = m.u32(points::SCENARIO.base)?;
    let record = m
        .u32(scenario.wrapping_add(VOLUMES))?
        .wrapping_add((volume as u32).wrapping_mul(VOLUME));
    let Some(t) = volume_matrix(m, record)? else {
        return Ok(false);
    };
    if f32::from_bits(t[0]) == 0.0 {
        return Ok(false);
    }
    let v3 = |at: u32| -> Result<[f32; 3], MemFault> {
        Ok([m.f32(at)?, m.f32(at.wrapping_add(4))?, m.f32(at.wrapping_add(8))?])
    };
    Ok(sim_players::system::volumes::contains(
        t, v3(record.wrapping_add(EXTENTS))?, v3(position)?, 1.0,
    ))
}

/// An object's own position (no parent) and its local one (with).
const OWN_POSITION: u32 = 0x64;
/// The parent handle and the node the object occupies in it (a signed
/// byte).
const PARENT: u32 = 0x14;
const PARENT_NODE: u32 = 0x18;

/// `0x000b9dd0`: the object's world position into `out`. An object with
/// no parent copies its own `+0x64`; one with a parent scales its local
/// position by the parent node matrix's scale (unless it is 1) and takes
/// it through the matrix — the node the byte `+0x18` names, in the
/// parent's array at `+0x116`.
pub(super) fn object_position(m: &dyn GuestMemory, object: u32, out: &mut [u32; 3]) -> Result<(), MemFault> {
    let body = unchecked_body(m, object)?;
    let parent = m.u32(body.wrapping_add(PARENT))?;
    if parent == NONE {
        for (i, word) in out.iter_mut().enumerate() {
            *word = m.u32(body.wrapping_add(OWN_POSITION + i as u32 * 4))?;
        }
        return Ok(());
    }
    let local = [
        m.u32(body.wrapping_add(OWN_POSITION))?,
        m.u32(body.wrapping_add(OWN_POSITION + 4))?,
        m.u32(body.wrapping_add(OWN_POSITION + 8))?,
    ];
    let node = m.u8(body.wrapping_add(PARENT_NODE))? as i8 as i32 as u32;
    let parent_body = unchecked_body(m, parent)?;
    let at = parent_body
        .wrapping_add(m.u16(parent_body.wrapping_add(NODE_MATRICES))? as i16 as i32 as u32)
        .wrapping_add(node.wrapping_mul(NODE_MATRIX));
    let mut matrix = [0f32; 13];
    for (i, v) in matrix.iter_mut().enumerate() {
        *v = f32::from_bits(m.u32(at.wrapping_add(i as u32 * 4))?);
    }
    let t = |i: usize| matrix[i];
    let scale = t(0);
    let f = |i: usize| f32::from_bits(local[i]);
    // The components take the scale unless it is exactly 1.
    let mut d = [f(0), f(1), f(2)];
    if scale != 1.0 {
        d = [d[0] * scale, d[1] * scale, d[2] * scale];
    }
    for (i, word) in out.iter_mut().enumerate() {
        *word = (((t(7 + i) * d[2] + t(4 + i) * d[1]) + t(1 + i) * d[0]) + t(10 + i)).to_bits();
    }
    Ok(())
}

#[cfg(test)]
mod hooked_tests {
    use super::*;

    /// A hooked or rebound evaluator has no Rust body: [`run`] answers a body
    /// before the evaluator, so it would bypass the hook, and
    /// `replaces_guest_at` lets the lift prune the entry the hook's feature
    /// needs, which turns the feature off at install. Halo 1 b30's
    /// `h1-ai-control` (`0x2ab6c0`) and `h1-conversations` and
    /// `h1-script-builtins` (`0x2ab130`) were off for it.
    #[test]
    fn no_hooked_evaluator_has_a_rust_body() {
        for (evaluator, name) in evaluators() {
            assert!(
                !HOOKED.contains(&evaluator),
                "{name} ({evaluator:#010x}) runs in the guest; give it no sim_script::natives body"
            );
        }
    }
}
