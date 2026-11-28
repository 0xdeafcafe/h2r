//! A scene pass's setup `0x00043a40` in Rust (docs/graphics/render-loop.md,
//! "Pass setup"), and the three helpers under it that wrote the device:
//! the pixel combiner set `0x0001ccf0`, the vertex program block's load
//! `0x0001c590` and its commit `0x0001c710`. `0x0002c370` calls the setup
//! before the decal callbacks of every scene pass, stdcall `(mode)`,
//! `ret 4`.
//!
//! The setup's body (Code, `0x00043a40..0x0004401e`):
//!
//! 1. The mode to `[0x004c8790]`, the decal cache words reset
//!    ([`CACHE`]), the bytes `[0x004c8780]` and `[0x004670bc]` set; the
//!    shader-draw cache cleared (`0x00016b10`: the open shader's restore
//!    list, then `frame_step::layer::clear_cache`).
//! 2. The view's target `[0x004858b8]` bound, depth kept
//!    ([`crate::target_bind::bind`]).
//! 3. The context's bitmap (`[[0x00485a80] + 0x64]`, element 1,
//!    [`bitmap_element`]) at stage 0 through `0x00014390`, a guest call:
//!    the texture cache's request, memory only.
//! 4. Stage 0's texture states, three simple states, then by mode: cull,
//!    depth and the depth bias ([`states`]). Mode 6 turns depth off with
//!    the inline `SET_DEPTH_TEST_ENABLE` and depth clip pushes, made here
//!    as two simple states.
//! 5. The combiner block [`COMBINER`] written for the mode and set
//!    ([`combiner`]), Halo's render states through its cache
//!    (`0x000222d0`, [`render_state`]).
//! 6. The decal vertex program: entry 3 of the context's table loaded
//!    (`0x0001cc30` → [`load`]), its constants recorded (`0x0001c620`,
//!    [`constants`]) and the block committed ([`commit`]).
//!
//! No guest body that reaches the device runs: the setup, the combiner
//! set, the load and the commit are implemented for every caller, and
//! the commit's declaration build `0x0001c330` and the bitmap request
//! `0x00014390` (memory only) are the guest calls. The commit's EAX is
//! the program address it selected, or 0 (its callers do not read it).
//! A call this cannot make panics, named `pass_setup: <cause>`,
//! `combiner_set`, `vertex_program_load` or `vertex_program_commit`
//! (`host`, `unread`, `unwritable`, `device`, `state`). Counted
//! `pass_setup_calls`, `combiner_set_calls`, `vertex_program_load_calls`
//! and `vertex_program_commit_calls`.

use std::sync::Arc;

use guest_layout::entry::{Cx, EntryError, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};

use crate::device_state;
use crate::native_targets::{self, Arm, Host, unhandled};

/// Image entries this module calls.
pub const GUEST_CALLS: &[u32] = &[
    guest_layout::points::BITMAP_STAGE_SET.base,
    guest_layout::points::VERTEX_DECLARATION_BUILD.base,
];

/// The setup's mode word and the decal cache it resets: the last bitmap
/// (-1), two words (0) and the dirty byte (1).
pub const MODE: u32 = 0x004c_8790;
pub const CACHE: [u32; 3] = [0x004c_878c, 0x004c_8788, 0x004c_8784];
pub const CACHE_DIRTY: u32 = 0x004c_8780;
/// A byte the setup sets.
pub const SETUP_BYTE: u32 = 0x0046_70bc;
/// The view's target id (`view_setup::TARGET`).
pub const TARGET: u32 = 0x0048_58b8;
/// The render context: its bitmap tag (`+0x64`) and its vertex program
/// table (`+0x5c`, 8 bytes an entry, the program at `+4`).
pub const CONTEXT: u32 = 0x0048_5a80;
pub const CONTEXT_BITMAP: u32 = 0x64;
pub const CONTEXT_PROGRAMS: u32 = 0x5c;
/// The tag table (16 bytes an entry, the data at `+8`).
pub const TAGS: u32 = 0x004e_3b44;
/// The combiner block (`D3DPIXELSHADERDEF`, 60 words; `native_render::hud::COMBINER`).
pub const COMBINER: u32 = 0x0048_4f68;
pub const COMBINER_WORDS: u32 = 60;
/// Halo's render-state cache, a word per state (`0x000222d0`).
pub const HALO_STATES: u32 = 0x004b_81fc;
/// The states below this are simple pushes (`0x000222d0`'s first branch).
pub const SIMPLE_STATES: u32 = 0x5c;
/// The vertex program block (ESI of the load, the commit's argument).
pub const BLOCK: u32 = 0x0051_f0f0;
/// The built-in programs' table for program -1 (20 bytes a kind, the
/// function at `+0`).
pub const BUILT_IN: u32 = 0x0046_70ec;
/// The constants the setup records: register 0x10, the word at
/// [`DECAL_CONSTANTS`], and its two stack words.
pub const DECAL_CONSTANTS: u32 = 0x0050_9444;
pub const DECAL_TAG: u32 = 0x0043_f7b9;
/// The float mode 0..5 put in Halo state `0x4e`.
pub const STATE_4E: u32 = 0x0045_e48c;
/// The depth clip control's word (`scene_begin::DEPTH_CLIP`'s value).
pub const DEPTH_CLIP_VALUE: u32 = 0x0040_75e0;
/// The NV2A's depth test enable and depth clip control push headers.
pub const DEPTH_TEST: u32 = 0x0004_030c;

/// Render-state slots the setup's setters store.
const CULL_MODE: u32 = 147;
const Z_ENABLE: u32 = 143;

pub static PASS_SETUP: Arm = Arm::new("pass_setup");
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

/// Tag `index`'s data (`[[TAGS] + (index & 0xffff) * 16 + 8]`).
fn tag_data(mem: &dyn GuestMemory, index: u32) -> Result<u32, Cause> {
    word(
        mem,
        word(mem, TAGS)?
            .wrapping_add((index & 0xffff) << 4)
            .wrapping_add(8),
    )
}

/// `0x00137550(eax tag, cx element)`: the bitmap tag's element (`+0x48`,
/// `0x74` bytes each, `+0x44` of them), 0 when out of range or no tag.
pub fn bitmap_element(mem: &dyn GuestMemory, tag: u32, element: i16) -> Result<u32, Cause> {
    let data = tag_data(mem, tag)?;
    if data == 0 || element < 0 || i32::from(element) >= word(mem, data.wrapping_add(0x44))? as i32
    {
        return Ok(0);
    }
    Ok(word(mem, data.wrapping_add(0x48))?.wrapping_add(0x74 * element as u32))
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

/// A `SetRenderState_*` setter: the host's, then the slot.
pub(crate) fn setter(mem: &mut dyn GuestMemory, host: &dyn Host, slot: u32, value: u32) -> Result<(), Cause> {
    device(host.render_state(mem, slot, value))?;
    put(mem, device_state::render_state(slot), value)
}

/// `SetRenderState_Simple(header, value)`, its slot stored as the body
/// does.
pub(crate) fn simple(
    mem: &mut dyn GuestMemory,
    host: &dyn Host,
    cache: u32,
    header: u32,
    slot: u32,
    value: u32,
) -> Result<(), Cause> {
    put(mem, cache, value)?;
    device(host.simple_state(mem, header, value))?;
    put(mem, slot, value)
}

/// `SetRenderState_ZBias(0)` and Halo's cache word for it.
pub(crate) fn no_bias(mem: &mut dyn GuestMemory, host: &dyn Host) -> Result<(), Cause> {
    put(mem, HALO_STATES + 4 * 0x95, 0)?;
    let floats = device_state::ZBIAS_FLOATS;
    let words = device_state::zbias_words(0, word(mem, floats[0])?, word(mem, floats[1])?);
    device(host.render_state(mem, 149, 0))?;
    for (slot, value) in words {
        put(mem, device_state::render_state(slot), value)?;
    }
    Ok(())
}

/// `[0x004670bc] = 1`, then `0x00016b10` on the shader-draw cache: the
/// open shader's restore list through the host, then the cache cleared
/// (`frame_step::layer::clear_cache`).
pub fn layer_setup(mem: &mut dyn GuestMemory, host: &dyn Host) -> Result<(), Cause> {
    mem.set_u8(SETUP_BYTE, 1).map_err(unwritable)?;
    if let Some(open) = crate::open_shader::read(&*mem).map_err(unread)?
        && !host.restore(mem, &open.writes)
    {
        return Err("device");
    }
    crate::frame_step::layer::clear_cache(mem).map_err(unwritable)
}

/// Steps 1 and 2, and step 3's lookup: the bitmap element `0x00014390`
/// is called with, if any. `esp` is the entry's.
pub fn begin(
    mem: &mut dyn GuestMemory,
    host: &dyn Host,
    mode: u32,
    esp: u32,
) -> Result<Option<u32>, Cause> {
    put(mem, MODE, mode)?;
    put(mem, CACHE[0], u32::MAX)?;
    put(mem, CACHE[1], 0)?;
    put(mem, CACHE[2], 0)?;
    mem.set_u8(CACHE_DIRTY, 1).map_err(unwritable)?;
    layer_setup(mem, host)?;
    let target = mem.u16(TARGET).map_err(unread)? as i16 as i32;
    crate::target_bind::bind(
        mem,
        host,
        target,
        0,
        true,
        esp.wrapping_sub(crate::view_setup::SCRATCH),
    )?;
    let tag = word(mem, word(mem, CONTEXT)?.wrapping_add(CONTEXT_BITMAP))?;
    if tag == u32::MAX {
        return Ok(None);
    }
    let element = bitmap_element(mem, tag, 1)?;
    Ok((element != 0).then_some(element))
}

/// The combiner words a mode writes over the zeroed block, by word index.
pub fn combiner_words(mode: u32) -> Vec<(u32, u32)> {
    match mode {
        0 | 1 => vec![
            (54, 1),
            (53, 0x11001),
            (34, 0x0804_0000),
            (45, 0xc0),
            (0, 0x1814_0000),
            (26, 0xc0),
            (8, 0x0f15_0000),
            (9, 0x0c1c_1c00),
        ],
        2 | 3 => {
            let select = if mode == 2 { 0x081c_a03c } else { 0x081c_203c };
            vec![
                (35, select),
                (54, 1),
                (53, 0x11002),
                (0, 0x1814_0000),
                (26, 0xc0),
                (46, 0xc00),
                (8, 0xc),
                (9, 0),
            ]
        }
        4 => vec![
            (54, 1),
            (53, 0x11001),
            (34, 0x0804_0000),
            (45, 0xc0),
            (0, 0x1814_0000),
            (26, 0xc0),
            (8, 0x0c1c_0000),
            (9, 0),
        ],
        5 => vec![
            (54, 1),
            (53, 0x11002),
            (10, 0xff),
            (34, 0x0804_0501),
            (45, 0xcd),
            (0, 0x3814_0000),
            (26, 0xc0),
            (35, 0x182b_200b),
            (46, 0xd00),
            (1, 0x1c0d_0000),
            (27, 0xc0),
            (8, 0x0f14_0000),
            (9, 0x0c0d_1c00),
        ],
        _ => vec![(54, 0), (53, 0x11001), (43, 0x00ff_0000), (8, 1), (9, 0)],
    }
}

/// Halo's render states a mode sets after its combiner, in order, before
/// the common tail.
pub fn mode_states(mode: u32) -> Vec<(u32, u32)> {
    match mode {
        0 | 1 | 5 => vec![(0x3b, 1), (0x3e, 1), (0x3f, 0x303), (0x4a, 0x8006)],
        2 | 3 => vec![
            (0x3b, 1),
            (0x3e, 0x306),
            (0x3f, if mode == 2 { 0x300 } else { 0 }),
            (0x4a, 0x8006),
        ],
        4 => vec![(0x3b, 1), (0x3e, 1), (0x3f, 1), (0x4a, 0x8008)],
        _ => vec![(0x3b, 0)],
    }
}

/// Steps 4 and 5 (`0x00043abb..0x00043fe8`).
pub fn states(mem: &mut dyn GuestMemory, host: &dyn Host, mode: u32) -> Result<(), Cause> {
    use device_state::{render_state as slot, texture_state as stage0};
    for (state, value) in [
        (0, 3),
        (1, 3),
        (3, 2),
        (4, 2),
        (5, 2),
        (6, 0),
        (7, 0),
        (8, 0),
        (0xb, 0),
        (0xa, 0),
    ] {
        put(mem, stage0(0, state), value)?;
    }
    simple(mem, host, 0x004b_8308, 0x0004_0358, slot(0x43), 0x0001_0101)?;
    simple(mem, host, 0x004b_82ec, 0x0004_0300, slot(0x3c), 0)?;
    if mode == 6 {
        put(mem, HALO_STATES + 4 * CULL_MODE, 0)?;
        setter(mem, host, CULL_MODE, 0)?;
        put(mem, HALO_STATES + 4 * Z_ENABLE, 0)?;
        // The inline depth off: depth test, then the depth clip control
        // (the W-buffer viewport refresh D3D makes when it was 2 has no
        // native reader).
        device(host.simple_state(mem, DEPTH_TEST, 0))?;
        let clip = word(mem, DEPTH_CLIP_VALUE)?;
        device(host.simple_state(mem, crate::scene_begin::DEPTH_CLIP, clip))?;
        put(mem, slot(Z_ENABLE), 0)?;
        render_state(mem, host, 0x39, 0x207)?;
        render_state(mem, host, 0x40, 1)?;
        no_bias(mem, host)?;
    } else {
        put(mem, HALO_STATES + 4 * CULL_MODE, 0x901)?;
        setter(mem, host, CULL_MODE, 0x901)?;
        put(mem, HALO_STATES + 4 * Z_ENABLE, 2)?;
        setter(mem, host, Z_ENABLE, 2)?;
        simple(mem, host, 0x004b_82e0, 0x0004_0354, slot(0x39), 0x203)?;
        simple(mem, host, 0x004b_82fc, 0x0004_035c, slot(0x40), 0)?;
        no_bias(mem, host)?;
    }
    for i in 0..COMBINER_WORDS {
        put(mem, COMBINER + 4 * i, 0)?;
    }
    for (i, value) in combiner_words(mode) {
        put(mem, COMBINER + 4 * i, value)?;
    }
    combiner(mem, host, COMBINER)?;
    for (state, value) in mode_states(mode) {
        render_state(mem, host, state, value)?;
    }
    if mode == 6 {
        return render_state(mem, host, 0x51, 0);
    }
    render_state(mem, host, 0x51, 1)?;
    let float = word(mem, STATE_4E)?;
    render_state(mem, host, 0x4e, float)?;
    render_state(mem, host, 0x4d, 0)
}

/// `0x0001c2e0`'s function word for `program` of `kind`.
pub fn program_function(mem: &dyn GuestMemory, program: u32, kind: u32) -> Result<u32, Cause> {
    if program == u32::MAX {
        return word(mem, BUILT_IN.wrapping_add(20u32.wrapping_mul(kind)));
    }
    let entry = word(mem, tag_data(mem, program)?.wrapping_add(8))?
        .wrapping_add(0x1c_u32.wrapping_mul(kind));
    word(mem, entry.wrapping_add(0x10))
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

/// Step 6's load and constants: `0x0001cc30(edx 3)` (entry 3 of the
/// context's program table, kind 0) and `0x0001c620`.
pub fn decal_program(mem: &mut dyn GuestMemory, host: &dyn Host) -> Result<(), Cause> {
    let table = word(mem, word(mem, CONTEXT)?.wrapping_add(CONTEXT_PROGRAMS))?;
    let program = word(mem, table.wrapping_add(3 * 8 + 4))?;
    load(mem, host, BLOCK, program, 0)?;
    let data = word(mem, DECAL_CONSTANTS)?;
    constants(mem, BLOCK, 0x10, data, 0, DECAL_TAG)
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

async fn setup(cx: Cx) -> EntryResult {
    PASS_SETUP.call();
    let call = "pass_setup";
    let host = native_targets::installed(call);
    let mode = cx.arg(0)?;
    let esp = cx.entry().esp;
    let bitmap = cx
        .write(|m| begin(m, &*host, mode, esp))
        .unwrap_or_else(|c| fault(c, call));
    if let Some(bitmap) = bitmap {
        cx.call(
            GuestCall::new(guest_layout::points::BITMAP_STAGE_SET.base)
                .edi(bitmap)
                .esi(0)
                .xmm2(0),
        )
        .await?;
    }
    cx.write(|m| states(m, &*host, mode))
        .unwrap_or_else(|c| fault(c, call));
    cx.write(|m| decal_program(m, &*host))
        .unwrap_or_else(|c| fault(c, call));
    let eax = commit(&cx, &*host, BLOCK).await?;
    Ok(Ret::new(eax, 4))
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
    [&PASS_SETUP, &COMBINER_SET, &PROGRAM_LOAD, &PROGRAM_COMMIT]
        .into_iter()
        .flat_map(Arm::counters)
        .collect()
}

/// Places the setup's, the combiner set's, the load's and the commit's
/// implementations (`native_targets`' build).
pub fn place(b: &mut hooks::Builder<'_>) {
    use guest_layout::points;
    b.raw()
        .implement_async(
            &points::SCENE_PASS_SETUP,
            "native_pass_setup",
            |cx| -> EntryFuture { Box::pin(setup(cx)) },
        )
        .replaces_guest();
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
        .context_only();
    b.raw()
        .implement(
            &points::VERTEX_PROGRAM_LOAD,
            "native_vertex_program_load",
            load_call,
        )
        .context_only();
    b.calls_guest_slice(GUEST_CALLS);
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use guest_layout::memory::FlatMemory;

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

    fn mem() -> FlatMemory {
        let mut m = FlatMemory::new(0x0040_0000, 0x0030_0000);
        // Headers for the simple states, the tag table with tag 2's data.
        for s in 0..SIMPLE_STATES {
            m.set_u32(
                engine::render_loop::states::HEADERS + 4 * s,
                0x0004_0000 | 4 * s,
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
    fn a_simple_state_goes_through_halos_cache_and_the_shadow() {
        let (mut m, d) = (mem(), Device::default());
        render_state(&mut m, &d, 0x3b, 7).unwrap();
        assert_eq!(m.u32(HALO_STATES + 4 * 0x3b).unwrap(), 7);
        assert_eq!(m.u32(device_state::render_state(0x3b)).unwrap(), 7);
        assert_eq!(*d.simple.lock().unwrap(), vec![(0x0004_0000 | 4 * 0x3b, 7)]);
        assert_eq!(render_state(&mut m, &d, 0x88, 0), Err("state"));
    }

    #[test]
    fn mode_6_turns_depth_off_and_sets_no_halo_tail() {
        let (mut m, d) = (mem(), Device::default());
        m.set_u32(DEPTH_CLIP_VALUE, 5).unwrap();
        m.set_u32(device_state::render_state(Z_ENABLE), 2).unwrap();
        states(&mut m, &d, 6).unwrap();
        assert_eq!(m.u32(device_state::render_state(Z_ENABLE)).unwrap(), 0);
        assert!(d.simple.lock().unwrap().contains(&(DEPTH_TEST, 0)));
        assert!(
            d.simple
                .lock()
                .unwrap()
                .contains(&(crate::scene_begin::DEPTH_CLIP, 5))
        );
        assert_eq!(m.u32(COMBINER + 4 * 53).unwrap(), 0x11001);
        assert_eq!(m.u32(COMBINER + 4 * 43).unwrap(), 0x00ff_0000);
        assert_eq!(*d.shaders.lock().unwrap(), vec![COMBINER]);
        assert_eq!(m.u32(HALO_STATES + 4 * 0x51).unwrap(), 0);
    }

    #[test]
    fn mode_2_selects_its_combiner_and_blend() {
        let (mut m, d) = (mem(), Device::default());
        m.set_u32(STATE_4E, 0.5f32.to_bits()).unwrap();
        m.set_u32(COMBINER + 4 * 43, 9).unwrap();
        states(&mut m, &d, 2).unwrap();
        assert_eq!(m.u32(COMBINER + 4 * 35).unwrap(), 0x081c_a03c);
        assert_eq!(m.u32(COMBINER + 4 * 43).unwrap(), 0, "zeroed first");
        assert_eq!(m.u32(HALO_STATES + 4 * 0x3f).unwrap(), 0x300);
        assert_eq!(m.u32(HALO_STATES + 4 * 0x51).unwrap(), 1);
        assert_eq!(m.u32(HALO_STATES + 4 * 0x4e).unwrap(), 0.5f32.to_bits());
        assert!(d.states.lock().unwrap().contains(&(CULL_MODE, 0x901)));
        assert_eq!(m.u32(device_state::texture_state(0, 3)).unwrap(), 2);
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
        constants(&mut m, BLOCK, 0x10, 0x1234, 0, DECAL_TAG).unwrap();
        assert_eq!(
            (
                m.u32(BLOCK + 0x2d0).unwrap(),
                m.u32(BLOCK + 0x210).unwrap(),
                m.u32(BLOCK + 0x8c).unwrap()
            ),
            (1, 0x1234, DECAL_TAG)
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
