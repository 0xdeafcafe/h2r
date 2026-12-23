//! The combiner set `0x0001ccf0`, the vertex program block's load
//! `0x0001c590` and its commit `0x0001c710` in Rust
//! (docs/engine/engine/render-loop.md, "One frame"), for every caller outside
//! the cut frame. The scene pass's setup `0x00043a40` that also made them is
//! cut with the guest render loop (`crate::one_frame`).
//!
//! No guest body that reaches the device runs: the commit's declaration
//! build `0x0001c330` is the guest call. The commit's EAX is the program
//! address it selected, or 0 (its callers do not read it). A call this
//! cannot make panics, named `combiner_set`, `vertex_program_load` or
//! `vertex_program_commit` (`host`, `unread`, `unwritable`, `device`,
//! `state`). Counted `combiner_set_calls`, `vertex_program_load_calls`
//! and `vertex_program_commit_calls`.

use std::sync::Arc;

use guest_layout::entry::{Cx, EntryError, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::tags::tag_data_raw;
use sim_tags::generated::layout::{Vrtx, VrtxPrograms};

use crate::device_state;
use crate::native_targets::{self, Arm, Host, unhandled};

pub const GUEST_CALLS: &[u32] = &[guest_layout::points::VERTEX_DECLARATION_BUILD.base];

/// The combiner block (`D3DPIXELSHADERDEF`, 60 words; `native_render::hud::COMBINER`).
pub const COMBINER: u32 = 0x0048_4f68;
/// Halo's render-state cache, a word per state (`0x000222d0`).
pub const HALO_STATES: u32 = 0x004b_81fc;
/// The states below this are simple pushes (`0x000222d0`'s first branch).
pub const SIMPLE_STATES: u32 = 0x5c;
/// The vertex program block (ESI of the load, the commit's argument).
pub const BLOCK: u32 = 0x0051_f0f0;
/// The built-in programs' table for program -1 (20 bytes a kind, the
/// function at `+0`).
pub const BUILT_IN: u32 = 0x0046_70ec;
const BUILT_IN_STRIDE: u32 = 20;

pub static COMBINER_SET: Arm = Arm::new("combiner_set");
pub static PROGRAM_LOAD: Arm = Arm::new("vertex_program_load");
pub static PROGRAM_COMMIT: Arm = Arm::new("vertex_program_commit");

type Cause = &'static str;

fn unread(_: MemFault) -> Cause {
    "unread"
}

fn unwritable(_: MemFault) -> Cause {
    "unwritable"
}

pub(crate) fn word(mem: &dyn GuestMemory, at: u32) -> Result<u32, Cause> {
    mem.u32(at).map_err(unread)
}

pub(crate) fn put(mem: &mut dyn GuestMemory, at: u32, value: u32) -> Result<(), Cause> {
    mem.set_u32(at, value).map_err(unwritable)
}

pub(crate) fn device(made: bool) -> Result<(), Cause> {
    if made { Ok(()) } else { Err("device") }
}

/// `0x0001ccf0` with EDX `definition`: the combiner set (0: none).
pub fn combiner(mem: &mut dyn GuestMemory, host: &dyn Host, definition: u32) -> Result<(), Cause> {
    device(host.pixel_shader(mem, definition))
}

/// `0x000222d0(esi state, edi value)` for a simple state: Halo's cache,
/// the push (`SetRenderState_Simple` with the state's header) and D3D's
/// shadow. The states from `0x5c` up are not reached from here: `state`.
pub fn render_state(
    mem: &mut dyn GuestMemory,
    host: &dyn Host,
    state: u32,
    value: u32,
) -> Result<(), Cause> {
    if state >= SIMPLE_STATES {
        return Err("state");
    }
    put(mem, HALO_STATES + 4 * state, value)?;
    let header = word(mem, engine::render_loop::states::HEADERS + 4 * state)?;
    device(host.simple_state(mem, header, value))?;
    put(mem, device_state::render_state(state), value)
}

/// `0x0001c2e0`'s function word for `program` of `kind`. The guest
/// indexes the live array without checking the group, salt or count.
pub fn program_function(mem: &dyn GuestMemory, program: u32, kind: u32) -> Result<u32, Cause> {
    if program == u32::MAX {
        return word(mem, BUILT_IN.wrapping_add(BUILT_IN_STRIDE.wrapping_mul(kind)));
    }
    let shader = Vrtx::at(tag_data_raw(mem, program).map_err(unread)?);
    let programs = word(mem, shader.addr_of(Vrtx::PROGRAMS))?;
    let entry = VrtxPrograms::at(programs.wrapping_add(VrtxPrograms::SIZE.wrapping_mul(kind)));
    word(mem, entry.addr_of(VrtxPrograms::COMPILED_SHADER))
}

/// `0x0001c590(eax program, esi block, kind)`: unless the block holds
/// `program` of `kind` already, the program loaded and the block reset.
/// Returns the body's EAX. (The body also writes the program's size into
/// its own argument slot, which `ret 4` drops.)
pub fn load(
    mem: &mut dyn GuestMemory,
    host: &dyn Host,
    block: u32,
    program: u32,
    kind: u32,
) -> Result<u32, Cause> {
    let function = program_function(&*mem, program, kind)?;
    put(mem, block + 0x80, 0)?;
    if word(mem, block + 4)? == program && word(mem, block + 8)? == kind {
        return Ok(function);
    }
    for (at, value) in [(0, 0), (4, program), (8, kind), (0xc, 0)] {
        put(mem, block + at, value)?;
    }
    device(host.vertex_program(mem, function, 0))?;
    put(mem, block + 0x84, 0)?;
    mem.set_u8(block + 0x88, 1).map_err(unwritable)?;
    for i in 0..16 {
        put(mem, block + 0xcc + 4 * i, 0)?;
    }
    mem.set_u8(block + 0x20c, 1).map_err(unwritable)?;
    for i in 0..16 * 3 {
        put(mem, block + 0x210 + 4 * i, 0)?;
    }
    mem.set_u8(block + 0x2d4, 1).map_err(unwritable)?;
    put(mem, block + 0x2d0, 0)?;
    Ok(block + 0x2d4)
}

/// `0x0001c620(eax register, ecx block, edi data; a, b)`: stream slot
/// `[block + 0x2d0]` set to `(register, a, data)` (marking the inputs when
/// it changes), the slot's constant word to `b` (marking the declaration
/// when it changes), the slot count up one.
pub fn constants(
    mem: &mut dyn GuestMemory,
    block: u32,
    register: u32,
    data: u32,
    a: u32,
    b: u32,
) -> Result<(), Cause> {
    let n = word(mem, block + 0x2d0)?;
    let slot = block.wrapping_add(12u32.wrapping_mul(n));
    if word(mem, slot + 0x214)? != register
        || word(mem, slot + 0x210)? != data
        || word(mem, slot + 0x218)? != a
    {
        put(mem, slot + 0x218, a)?;
        put(mem, slot + 0x214, register)?;
        put(mem, slot + 0x210, data)?;
        mem.set_u8(block + 0x2d4, 1).map_err(unwritable)?;
    }
    let old = word(mem, block.wrapping_add(4 * n) + 0xcc)?;
    put(mem, block.wrapping_add(4 * n) + 0x8c, b)?;
    if old != b {
        mem.set_u8(block + 0x20c, 1).map_err(unwritable)?;
    }
    put(mem, block + 0x2d0, n.wrapping_add(1))
}

/// Whether the commit builds the declaration first (`[block + 0x20c]`).
pub fn needs_declaration(mem: &dyn GuestMemory, block: u32) -> Result<bool, Cause> {
    Ok(mem.u8(block + 0x20c).map_err(unread)? != 0)
}

/// `0x0001c710(block)` after its declaration build: the inputs (the
/// declaration at `+0x10c` and the `[+0x2d0]` streams at `+0x210`) and the
/// program (`[+0x84]`) when marked. Returns the EAX this port gives: the
/// selected program's address, or 0.
pub fn commit_rest(mem: &mut dyn GuestMemory, host: &dyn Host, block: u32) -> Result<u32, Cause> {
    let flag = |mem: &dyn GuestMemory, at: u32| mem.u8(block + at).map(|b| b != 0).map_err(unread);
    let mut made = false;
    let mut eax = 0;
    let declaration = flag(&*mem, 0x20c)?;
    if declaration || flag(&*mem, 0x2d4)? {
        let n = word(mem, block + 0x2d0)?;
        let (streams, inputs) = if n as i32 > 0 {
            (block + 0x210, block + 0x10c)
        } else {
            (0, 0)
        };
        device(host.vertex_input(mem, inputs, n, streams))?;
        mem.set_u8(block + 0x2d4, 0).map_err(unwritable)?;
        made = true;
    }
    if flag(&*mem, 0x88)? || flag(&*mem, 0x20c)? {
        eax = word(mem, block + 0x84)?;
        device(host.select_vertex_program(mem, block + 0x10c, eax))?;
        mem.set_u8(block + 0x88, 0).map_err(unwritable)?;
        made = true;
    }
    put(mem, block + 0x2d0, 0)?;
    if made {
        mem.set_u8(block + 0x20c, 0).map_err(unwritable)?;
    }
    Ok(eax)
}

fn fault(cause: Cause, call: &str) -> ! {
    unhandled(call, cause)
}

/// The commit, the declaration build a guest call.
pub(crate) async fn commit(cx: &Cx, host: &dyn Host, block: u32) -> Result<u32, EntryError> {
    let call = "vertex_program_commit";
    if cx
        .read(|m| needs_declaration(m, block))
        .unwrap_or_else(|c| fault(c, call))
    {
        cx.call(
            GuestCall::new(guest_layout::points::VERTEX_DECLARATION_BUILD.base)
                .args([block, block + 0x10c]),
        )
        .await?;
    }
    Ok(cx
        .write(|m| commit_rest(m, host, block))
        .unwrap_or_else(|c| fault(c, call)))
}

async fn commit_entry(cx: Cx) -> EntryResult {
    PROGRAM_COMMIT.call();
    let host = native_targets::installed("vertex_program_commit");
    let block = cx.arg(0)?;
    let eax = commit(&cx, &*host, block).await?;
    Ok(Ret::new(eax, 4))
}

fn combiner_call(
    cpu: &mut runtime::CpuAbi,
    ctx: &mut runtime::ExecCtx,
    _addr: u32,
) -> Result<runtime::TransferAbi, runtime::GuestFault> {
    COMBINER_SET.call();
    let host = native_targets::installed("combiner_set");
    let rt = Arc::clone(ctx.runtime());
    {
        let mut mem = rt.memory();
        combiner(&mut *mem, &*host, cpu.edx)
            .unwrap_or_else(|cause| unhandled("combiner_set", cause));
    }
    cpu.eax = cpu.eax & !0xff | 1;
    ctx.memory().ret(cpu, 0)
}

fn load_call(
    cpu: &mut runtime::CpuAbi,
    ctx: &mut runtime::ExecCtx,
    _addr: u32,
) -> Result<runtime::TransferAbi, runtime::GuestFault> {
    PROGRAM_LOAD.call();
    let host = native_targets::installed("vertex_program_load");
    let rt = Arc::clone(ctx.runtime());
    {
        let mut mem = rt.memory();
        let kind = mem
            .u32(cpu.esp.wrapping_add(4))
            .unwrap_or_else(|_| unhandled("vertex_program_load", "unread"));
        cpu.eax = load(&mut *mem, &*host, cpu.esi, cpu.eax, kind)
            .unwrap_or_else(|cause| unhandled("vertex_program_load", cause));
    }
    ctx.memory().ret(cpu, 4)
}

/// The counters `render.scene` reports.
pub fn counters() -> Vec<(String, u64)> {
    [&COMBINER_SET, &PROGRAM_LOAD, &PROGRAM_COMMIT]
        .into_iter()
        .flat_map(Arm::counters)
        .collect()
}

/// Places the combiner set's, the load's and the commit's
/// implementations (`native_targets`' build).
pub fn place(b: &mut hooks::Builder<'_>) {
    use guest_layout::points;
    b.raw()
        .implement_async(
            &points::VERTEX_PROGRAM_COMMIT,
            "native_vertex_program_commit",
            |cx| -> EntryFuture { Box::pin(commit_entry(cx)) },
        )
        .replaces_guest();
    b.raw()
        .implement(
            &points::PIXEL_COMBINER_SET,
            "native_combiner_set",
            combiner_call,
        )
        .context_only().replaces_guest();
    b.raw()
        .implement(
            &points::VERTEX_PROGRAM_LOAD,
            "native_vertex_program_load",
            load_call,
        )
        .context_only().replaces_guest();
    b.calls_guest_slice(GUEST_CALLS);
}

#[cfg(test)]
mod retail;

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use guest_layout::memory::FlatMemory;
    use guest_layout::tags::TAG_ENTRIES_GLOBAL as TAGS;

    use super::*;
    use crate::native_targets::Bind;

    #[derive(Default)]
    struct Device {
        shaders: Mutex<Vec<u32>>,
        simple: Mutex<Vec<(u32, u32)>>,
        states: Mutex<Vec<(u32, u32)>>,
        programs: Mutex<Vec<u32>>,
        inputs: Mutex<Vec<(u32, u32, u32)>>,
        selects: Mutex<Vec<(u32, u32)>>,
    }

    impl Host for Device {
        fn bind(&self, _: &mut dyn GuestMemory, _: Bind, _: u32, _: u32) -> bool {
            true
        }
        fn clear(&self, _: &mut dyn GuestMemory, _: u32, _: u32, _: u32, _: u32) -> bool {
            true
        }
        fn bound(&self) -> Option<[u32; 8]> {
            Some([0; 8])
        }
        fn pixel_shader(&self, _: &mut dyn GuestMemory, handle: u32) -> bool {
            self.shaders.lock().unwrap().push(handle);
            true
        }
        fn simple_state(&self, _: &mut dyn GuestMemory, header: u32, value: u32) -> bool {
            self.simple.lock().unwrap().push((header, value));
            true
        }
        fn render_state(&self, _: &mut dyn GuestMemory, slot: u32, value: u32) -> bool {
            self.states.lock().unwrap().push((slot, value));
            true
        }
        fn vertex_program(&self, _: &mut dyn GuestMemory, function: u32, _: u32) -> bool {
            self.programs.lock().unwrap().push(function);
            true
        }
        fn vertex_input(
            &self,
            _: &mut dyn GuestMemory,
            handle: u32,
            count: u32,
            streams: u32,
        ) -> bool {
            self.inputs.lock().unwrap().push((handle, count, streams));
            true
        }
        fn select_vertex_program(&self, _: &mut dyn GuestMemory, vaf: u32, address: u32) -> bool {
            self.selects.lock().unwrap().push((vaf, address));
            true
        }
    }

    pub(super) fn bitmap_element(mem: &dyn GuestMemory, tag: u32, index: i16) -> Result<u32, Cause> {
        scene_extract::tags::bitmap_element(&|at| mem.u32(at).ok(), tag, index).ok_or("unread")
    }

    fn mem() -> FlatMemory {
        let mut m = FlatMemory::new(0x0040_0000, 0x0030_0000);
        // Headers for the simple states, the tag table with tag 2's data.
        for s in 0..SIMPLE_STATES {
            m.set_u32(
                engine::render_loop::states::HEADERS + 4 * s,
                0x0004_0000 | (4 * s),
            )
            .unwrap();
        }
        m.set_u32(TAGS, 0x0060_0000).unwrap();
        m.set_u32(0x0060_0000 + 2 * 16 + 8, 0x0061_0000).unwrap();
        m
    }

    #[test]
    fn the_bitmap_element_is_bounded_by_the_count() {
        let mut m = mem();
        m.set_u32(0x0061_0044, 2).unwrap();
        m.set_u32(0x0061_0048, 0x0062_0000).unwrap();
        assert_eq!(bitmap_element(&m, 2, 1).unwrap(), 0x0062_0074);
        assert_eq!(bitmap_element(&m, 2, 2).unwrap(), 0);
        assert_eq!(bitmap_element(&m, 2, -1).unwrap(), 0);
    }

    #[test]
    fn bitmap_rejects_an_element_only_after_reading_the_slot() {
        let mut m = mem();
        let slot = 0x0060_0028;
        let end = m.base + m.bytes.len() as u32;
        // A null root or negative element skips even the count read.
        m.set_u32(slot, 0).unwrap();
        assert_eq!(bitmap_element(&m, 2, 0), Ok(0));
        m.set_u32(slot, end - 0x44).unwrap();
        assert_eq!(bitmap_element(&m, 2, -1), Ok(0));
        assert_eq!(bitmap_element(&m, 2, 0), Err("unread"));

        // The signed count is the last readable word before the array pointer.
        m.set_u32(slot, end - 0x48).unwrap();
        m.set_u32(end - 4, (-2i32) as u32).unwrap();
        assert_eq!(bitmap_element(&m, 2, 0), Ok(0));
        m.set_u32(end - 4, 1).unwrap();
        assert_eq!(bitmap_element(&m, 2, 0), Err("unread"));
        m.set_u32(0x004e_3b44, end).unwrap();
        assert_eq!(bitmap_element(&m, 2, -1), Err("unread"));
    }

    #[test]
    fn only_a_program_treats_the_all_ones_datum_as_built_in() {
        let mut m = mem();
        m.set_u32(0x006f_fff8, 0x0061_0000).unwrap(); // unsigned slot 0xffff
        m.set_u32(0x0061_0044, 1).unwrap();
        m.set_u32(0x0061_0048, 0x0062_0000).unwrap();
        assert_eq!(bitmap_element(&m, u32::MAX, 0), Ok(0x0062_0000));

        m.set_u32(0x0061_0008, 0x0063_0000).unwrap();
        m.set_u32(0x0062_fff4, 0xabc).unwrap(); // kind -1, stride 0x1c, function +0x10
        assert_eq!(program_function(&m, 0x1234_ffff, u32::MAX), Ok(0xabc));
        let mut builtin = FlatMemory::new(0x0046_70d8, 4); // kind -1, stride 0x14
        builtin.set_u32(0x0046_70d8, 0xdef).unwrap();
        assert_eq!(program_function(&builtin, u32::MAX, u32::MAX), Ok(0xdef));
        assert_eq!(program_function(&builtin, 0x1234_ffff, u32::MAX), Err("unread"));
    }

    #[test]
    fn tag_slot_fields_and_elements_wrap_in_the_guest_address_space() {
        let mut m = FlatMemory::new(0, 0x004e_3b48);
        m.set_u32(0x004e_3b44, 0xffff_fff0).unwrap();
        m.set_u32(0x18, 0xffff_fffc).unwrap(); // slot 2, data at +8
        m.set_u32(0x40, 2).unwrap();
        m.set_u32(0x44, 0xffff_fff0).unwrap();
        assert_eq!(bitmap_element(&m, 0xabcd_0002, 1), Ok(0x64));
        m.set_u32(4, 0xffff_fff0).unwrap();
        m.set_u32(0x1c, 0xfee).unwrap();
        assert_eq!(program_function(&m, 0xabcd_0002, 1), Ok(0xfee));
    }

    #[test]
    fn a_simple_state_goes_through_halos_cache_and_the_shadow() {
        let (mut m, d) = (mem(), Device::default());
        render_state(&mut m, &d, 0x3b, 7).unwrap();
        assert_eq!(m.u32(HALO_STATES + 4 * 0x3b).unwrap(), 7);
        assert_eq!(m.u32(device_state::render_state(0x3b)).unwrap(), 7);
        assert_eq!(*d.simple.lock().unwrap(), vec![(0x0004_0000 | (4 * 0x3b), 7)]);
        assert_eq!(render_state(&mut m, &d, 0x88, 0), Err("state"));
    }

    #[test]
    fn the_load_resets_the_block_once_per_program() {
        let (mut m, d) = (mem(), Device::default());
        m.set_u32(0x0061_0008, 0x0063_0000).unwrap();
        m.set_u32(0x0063_0010, 0xabc).unwrap();
        m.set_u32(BLOCK + 4, 9).unwrap();
        load(&mut m, &d, BLOCK, 2, 0).unwrap();
        assert_eq!(*d.programs.lock().unwrap(), vec![0xabc]);
        assert_eq!(
            (
                m.u32(BLOCK + 4).unwrap(),
                m.u8(BLOCK + 0x88).unwrap(),
                m.u8(BLOCK + 0x20c).unwrap()
            ),
            (2, 1, 1)
        );
        load(&mut m, &d, BLOCK, 2, 0).unwrap();
        assert_eq!(
            d.programs.lock().unwrap().len(),
            1,
            "the same program loads once"
        );
        m.set_u32(BUILT_IN + 20, 0xdef).unwrap();
        assert_eq!(program_function(&m, u32::MAX, 1).unwrap(), 0xdef);
    }

    #[test]
    fn constants_then_commit_select_the_program() {
        let (mut m, d) = (mem(), Device::default());
        m.set_u32(BLOCK + 0x84, 0x77).unwrap();
        m.set_u8(BLOCK + 0x88, 1).unwrap();
        constants(&mut m, BLOCK, 0x10, 0x1234, 0, 0x0043_f7b9).unwrap();
        assert_eq!(
            (
                m.u32(BLOCK + 0x2d0).unwrap(),
                m.u32(BLOCK + 0x210).unwrap(),
                m.u32(BLOCK + 0x8c).unwrap()
            ),
            (1, 0x1234, 0x0043_f7b9)
        );
        assert!(needs_declaration(&m, BLOCK).unwrap());
        assert_eq!(commit_rest(&mut m, &d, BLOCK).unwrap(), 0x77);
        assert_eq!(
            *d.inputs.lock().unwrap(),
            vec![(BLOCK + 0x10c, 1, BLOCK + 0x210)]
        );
        assert_eq!(*d.selects.lock().unwrap(), vec![(BLOCK + 0x10c, 0x77)]);
        assert_eq!(
            (
                m.u32(BLOCK + 0x2d0).unwrap(),
                m.u8(BLOCK + 0x20c).unwrap(),
                m.u8(BLOCK + 0x88).unwrap()
            ),
            (0, 0, 0)
        );
    }
}
