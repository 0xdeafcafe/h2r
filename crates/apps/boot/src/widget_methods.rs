//! `user_interface_widget`'s tree, focus and animation methods and the
//! player widget's construction and update. Retained calls stay guest
//! calls, so every callee and virtual method runs as the lift left it.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::SseOp;
use runtime::events::ShimEvent;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, TransferAbi, abi};
use xbe::Xbe;

use crate::callback_abi::{fnv64, pop, push};

pub(crate) const FEATURE: &str = "host:widget_methods";
pub(crate) const NAME: &str = "UI widget method";

type Outcome = Result<TransferAbi, GuestFault>;
/// One method: `pc` is its entry, or the call of its own it resumes after.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Outcome;

struct Site {
    entry: u32,
    /// The retail body's length and fingerprint.
    len: usize,
    hash: u64,
    run: Run,
    resumes: &'static [u32],
}

const fn site(entry: u32, len: usize, hash: u64, run: Run, resumes: &'static [u32]) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
    }
}

/// Why an arithmetic helper stopped short.
enum Trap {
    Memory(GuestFault),
    /// The guest exception the instruction at `pc` raises, by its
    /// `ShimEvent` code.
    Raised {
        pc: u32,
        code: u32,
    },
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

/// Leaves the CPU at the faulting instruction and hands the exception's code
/// to [`finish`], which records it.
fn trapped(cpu: &mut CpuAbi, trap: Trap) -> Outcome {
    match trap {
        Trap::Memory(fault) => Err(fault),
        Trap::Raised { pc, code } => {
            cpu.eip = pc;
            Ok(if code == ShimEvent::UNMODELLED {
                TransferAbi::stop(code)
            } else {
                TransferAbi::fault(code)
            })
        }
    }
}

/// Records the exception a body trapped on as generated code does. No body
/// otherwise returns a fault.
fn finish(cpu: &CpuAbi, ctx: &mut ExecCtx, outcome: Outcome) -> Outcome {
    let Ok(transfer) = outcome else {
        return outcome;
    };
    if !matches!(transfer.kind, abi::FAULT | abi::STOP) {
        return outcome;
    }
    let arg = if transfer.event_id == ShimEvent::FP_ERROR {
        u32::from(cpu.x87.status)
    } else {
        0
    };
    let pc = cpu.eip;
    let backtrace = ctx.backtrace(pc);
    Ok(match ShimEvent::decode(transfer.event_id, arg) {
        ShimEvent::Exception(exception) => TransferAbi::fault(ctx.emit(Event::GuestException {
            pc,
            saved_eip: pc,
            exception,
            backtrace,
        })),
        ShimEvent::Stop(reason) => TransferAbi::stop(ctx.emit(Event::GeneratedStop {
            pc,
            saved_eip: pc,
            reason,
            backtrace,
        })),
        ShimEvent::Unknown { .. } => transfer,
    })
}

// In address order.
static SITES: &[Site] = &[
    site(0x22e27b, 154, 0x7b71740537858130, construct, &[0x22e30f]),
    site(0x22e37f, 18, 0x6bfc6357fd8514c6, can_handle_events, &[]),
    site(0x22e3b4, 25, 0xe933ea0822dca82c, should_render, &[]),
    site(
        0x22e3cd,
        657,
        0xfa837fa79eb71a90,
        animate,
        &[0x22e608, 0x22e64b, 0x22e65c],
    ),
    site(
        0x22e65e,
        574,
        0x2dbb0852b06669be,
        get_animation,
        &[0x22e66c, 0x22e680, 0x22e6c9, 0x22e716, 0x22e77e, 0x22e78f],
    ),
    site(0x22e89c, 148, 0x335ac589dc6e4bce, set_animation, &[]),
    site(
        0x22e930,
        39,
        0x0a13a5dae9709f7e,
        set_animation_recursive,
        &[0x22e93c, 0x22e94c],
    ),
    site(0x22e9aa, 28, 0x1f2f495d7a374fa2, rendered_depth, &[]),
    site(0x22e9ff, 130, 0x4f1542c0f9761d83, unprojected_bounds, &[]),
    site(
        0x22ea81,
        151,
        0xb83f370dd578f523,
        projected_bounds,
        &[0x22eb10],
    ),
    site(0x22eb43, 73, 0xe0d0179706584856, remove_child, &[]),
    site(
        0x22eb8c,
        55,
        0x562a673b43d78e8e,
        focus_child,
        &[0x22eb9e, 0x22ebaa, 0x22ebbf],
    ),
    site(
        0x22ebc3,
        88,
        0x95602c512257de74,
        focus_next,
        &[0x22ebe4, 0x22ec10, 0x22ec19],
    ),
    site(
        0x22ec1b,
        88,
        0x1dddd598cf8a8c94,
        focus_previous,
        &[0x22ec3c, 0x22ec68, 0x22ec71],
    ),
    site(
        0x22ec84,
        12,
        0xefb8778feaa235ac,
        determines_channel,
        &[0x22ec89],
    ),
    site(0x22ec90, 14, 0x3b78b93e23dd10cd, channel, &[0x22ec97]),
    site(0x22ec9e, 22, 0xbdf04c1f7f530b54, render_window, &[0x22eca5]),
    site(
        0x22ecb4,
        198,
        0xb2985863ec0d5185,
        set_focus,
        &[
            0x22ecc9, 0x22ecd2, 0x22ecdb, 0x22ece4, 0x22eced, 0x22ecf8, 0x22ecff, 0x22ed06,
            0x22ed11, 0x22ed1a, 0x22ed23, 0x22ed2f, 0x22ed3d, 0x22ed4d, 0x22ed58, 0x22ed61,
            0x22ed6c,
        ],
    ),
    site(
        0x22ed7a,
        62,
        0x2a5076f570734a19,
        has_focus,
        &[0x22ed84, 0x22ed90, 0x22ed99, 0x22eda2],
    ),
    site(
        0x22ee17,
        16,
        0xbd14c5f495866f9b,
        nth_text_widget,
        &[0x22ee24],
    ),
    site(
        0x22ee27,
        16,
        0xc397725e3c12b8bd,
        nth_bitmap_widget,
        &[0x22ee34],
    ),
    site(
        0x22ee37,
        16,
        0xa5bc4b64a55b7497,
        nth_player_widget,
        &[0x22ee44],
    ),
    site(
        0x22ee47,
        29,
        0x5d5778a6ea2f16f2,
        set_nth_visible,
        &[0x22ee56],
    ),
    site(
        0x22ee64,
        46,
        0xc65cb96a35c50061,
        by_serialization_id,
        &[0x22ee82],
    ),
    site(
        0x22eeb5,
        57,
        0xc1092ac77567eaef,
        deepest_focused_child,
        &[0x22eec2, 0x22eecb],
    ),
    site(
        0x22ef0f,
        12,
        0xf3b81ee84d1f1741,
        new_serialization_id,
        &[0x22ef14],
    ),
    site(
        0x22ef1b,
        295,
        0x71b2487ead1b4e19,
        overlayed,
        &[
            0x22ef22, 0x22ef2b, 0x22ef34, 0x22ef79, 0x22efa5, 0x22efbb, 0x22efdb, 0x22efed,
            0x22f00c, 0x22f01a,
        ],
    ),
    site(
        0x22f042,
        80,
        0x9e47cccd874b1137,
        update_player_widgets,
        &[0x22f05a, 0x22f066, 0x22f086],
    ),
    site(
        0x2afd97,
        37,
        0x1dd9c15a1ab8874f,
        player_construct,
        &[0x2afda3],
    ),
    site(
        0x2afdbc,
        228,
        0xec539516bf881aa4,
        player_setup,
        &[0x2afe83, 0x2afe8d],
    ),
    site(
        0x2afea0,
        14,
        0xa2023ac1789ee5a1,
        player_initialize,
        &[0x2afea8],
    ),
    site(
        0x2afeae,
        667,
        0xcac34f44e6ecd348,
        player_information,
        &[
            0x2afee4, 0x2afeee, 0x2aff0e, 0x2aff2a, 0x2aff34, 0x2aff3e, 0x2aff4c, 0x2aff58,
            0x2aff83, 0x2affcf, 0x2b0044, 0x2b0059, 0x2b00bc, 0x2b00c6, 0x2b00e2, 0x2b00eb,
            0x2b0101, 0x2b0120,
        ],
    ),
    site(0x2b0149, 6, 0x7d29fba481cb58df, clear_first, &[]),
    site(
        0x2b01a2,
        19,
        0x425f2d3174531edd,
        player_skill,
        &[0x2b01a7, 0x2b01b2],
    ),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees outside this module that the lift must keep. Virtual calls
/// take their targets from guest memory.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

/// Each with the bytes of arguments it pops.
const CALLEES: [(u32, u32); 31] = [
    (0x7f720, 4),
    (0x7f790, 8),
    (0x1318d0, 0),
    (0x131a00, 0),
    (0x148119, 0),
    (0x148350, 0),
    (0x148d91, 0),
    (0x148dfc, 0),
    (0x1490ec, 0),
    (0x149ead, 0),
    (0x22e315, 0),
    (0x22e957, 4),
    (0x22edb8, 0xc),
    (0x22eeee, 0),
    (0x234d9e, 4),
    (0x23618e, 8),
    (0x24bd3b, 4),
    (0x253b1a, 4),
    (0x2b014f, 0),
    (0x2b015b, 0),
    (0x2b016d, 0),
    (0x2b0180, 0),
    (0x2b0191, 0),
    (0x2b01b5, 0),
    (0x2b01c7, 0),
    (0x2b01da, 0),
    (0x2b0a14, 0),
    (0x2b12ca, 4),
    (0x2bac82, 4),
    (0x2bacbc, 8),
    (0x2bafa4, 0),
];

// Widget construction.

fn construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc != 0x22e27b {
        cpu.edi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        leave(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    frame(cpu, mem)?;
    reserve(cpu, 0x34);
    let widget = cpu.esi;
    let field = |offset: u32| widget.wrapping_add(offset);
    or_word(cpu, mem, field(0xa), 0xffff)?;
    or_dword(cpu, mem, field(0xc), u32::MAX)?;
    mem.set_u32(field(4), cpu.eax)?;
    let kind: [u8; 2] = mem.read(local(cpu, 8))?;
    cpu.eax = cpu.eax & 0xffff_0000 | u32::from(u16::from_le_bytes(kind));
    mem.write(field(8), kind)?;
    let one = mem.u32(0x45_dbc0)?;
    load_ss(cpu, 0, one);
    cpu.edx = logic(cpu, 0);
    cpu.eax = logic(cpu, 0);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.edi)?;
    mem.set_u32(field(0), 0x45_8788)?;
    for offset in [0x10, 0x14, 0x18, 0x1c] {
        mem.set_u32(field(offset), 0)?;
    }
    cpu.ebx = field(0x20);
    cpu.edi = cpu.ebx;
    stosd(cpu, mem)?;
    stosd(cpu, mem)?;
    cpu.eax = logic(cpu, 0);
    cpu.ecx = field(0x28);
    cpu.edi = cpu.ecx;
    for _ in 0..3 {
        stosd(cpu, mem)?;
    }
    or_word(cpu, mem, field(0x68), 0xffff)?;
    cpu.eax = logic(cpu, 0);
    mem.write(field(0x6a), [0, 0])?;
    mem.set_u8(field(0x6c), 0)?;
    mem.set_u8(field(0x6d), 1)?;
    mem.set_u8(field(0x6e), 1)?;
    cpu.edi = cpu.ebx;
    stosd(cpu, mem)?;
    stosd(cpu, mem)?;
    store_ss(cpu, mem, 0, cpu.ecx)?;
    push(cpu, mem, 0xd)?;
    cpu.eax = logic(cpu, 0);
    cpu.ecx = pop(cpu, mem)?;
    cpu.edi = local(cpu, -0x34);
    while cpu.ecx != 0 {
        stosd(cpu, mem)?;
        cpu.ecx -= 1;
    }
    or_dword(cpu, mem, local(cpu, -0x34), u32::MAX)?;
    cpu.ecx = local(cpu, -0x34);
    cpu.eax = cpu.esi;
    store_ss(cpu, mem, 0, field(0x30))?;
    store_ss(cpu, mem, 0, field(0x2c))?;
    mem.write(local(cpu, -0x28), [1, 0])?;
    mem.set_u32(local(cpu, -0x20), cpu.edx)?;
    mem.call(cpu, 0x22e89c, 0x22e30f)
}

// Predicates and draw state.

fn can_handle_events(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
    logic(cpu, cpu.eax);
    let mut handles = false;
    if cpu.eax as i32 >= 0 {
        cmp(cpu, cpu.eax, 5);
        handles = cpu.eax as i32 <= 5;
    }
    if handles {
        cpu.eax = set_low(cpu.eax, 1);
    } else {
        logic(cpu, 0);
        cpu.eax = set_low(cpu.eax, 0);
    }
    mem.ret(cpu, 0)
}

fn should_render(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = logic(cpu, 0);
    for offset in [0x6d, 0x6e] {
        let flag = mem.u8(cpu.ecx.wrapping_add(offset))?;
        cmp8(cpu, flag.into(), 0);
        if flag == 0 {
            return mem.ret(cpu, 0);
        }
    }
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x50))?;
    let now = mem.u32(CLOCK)?;
    cmp(cpu, cpu.ecx, now);
    if cpu.ecx <= now {
        cpu.eax = inc(cpu, cpu.eax);
    }
    mem.ret(cpu, 0)
}

/// The interface clock, in milliseconds.
const CLOCK: u32 = 0x54_d5b8;

// Animation.

/// EAX the widget, ECX the 36-byte animation state to adopt.
fn set_animation(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let (source, widget) = (cpu.ecx, cpu.eax);
    let from = |offset: u32| source.wrapping_add(offset);
    let to = |offset: u32| widget.wrapping_add(offset);
    cpu.edx = mem.u32(from(0))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(CLOCK)?;
    mem.set_u32(to(0x34), cpu.edx)?;
    cpu.edx = mem.u32(from(4))?;
    mem.set_u32(to(0x38), cpu.edx)?;
    move_dx(cpu, mem, from(8))?;
    mem.write(to(0x3c), (cpu.edx as u16).to_le_bytes())?;
    move_dx(cpu, mem, from(0xa))?;
    push(cpu, mem, cpu.edi)?;
    mem.write(to(0x3e), (cpu.edx as u16).to_le_bytes())?;
    let direction = read_word(mem, from(0xc))?;
    cpu.edi = cpu.edi & 0xffff_0000 | u32::from(direction);
    zero16(cpu, direction);
    cpu.edi = if direction != 0 {
        cpu.edx = logic(cpu, 0);
        zero16(cpu, direction);
        cpu.edx = u32::from(direction as i16 >= 0);
        cpu.edx.wrapping_mul(2).wrapping_sub(1)
    } else {
        logic(cpu, 0)
    };
    cpu.edx = logic(cpu, 0);
    cpu.xmm[0] = [0; 16];
    logic(cpu, cpu.edi);
    cpu.edx = u32::from(cpu.edi as i32 >= 0);
    cpu.edi = pop(cpu, mem)?;
    cpu.edx = cpu.edx.wrapping_mul(2).wrapping_sub(1);
    mem.write(to(0x40), (cpu.edx as u16).to_le_bytes())?;
    move_dx(cpu, mem, from(0xe))?;
    mem.write(to(0x42), (cpu.edx as u16).to_le_bytes())?;
    for (at, field) in [(0x10, 0x44), (0x14, 0x48)] {
        cpu.edx = mem.u32(from(at))?;
        mem.set_u32(to(field), cpu.edx)?;
    }
    mem.set_u32(to(0x4c), cpu.esi)?;
    cpu.edx = mem.u32(from(0x10))?;
    cpu.edx = add(cpu, cpu.edx, cpu.esi);
    mem.set_u32(to(0x50), cpu.edx)?;
    cpu.ecx = mem.u32(from(0x20))?;
    for field in [0x60, 0x5c, 0x58] {
        store_ss(cpu, mem, 0, to(field))?;
    }
    let one = mem.u32(0x45_dbc0)?;
    load_ss(cpu, 0, one);
    mem.set_u32(to(0x54), cpu.ecx)?;
    store_ss(cpu, mem, 0, to(0x64))?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn set_animation_recursive(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22e930 => {
            cpu.eax = cpu.ecx;
            cpu.ecx = stack(cpu, mem, 4)?;
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, 0x22e89c, 0x22e93c);
        }
        0x22e93c => cpu.esi = mem.u32(cpu.eax.wrapping_add(0x14))?,
        _ => cpu.esi = mem.u32(cpu.esi.wrapping_add(0x18))?,
    }
    if logic(cpu, cpu.esi) == 0 {
        cpu.esi = pop(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    let state = stack(cpu, mem, 8)?;
    push(cpu, mem, state)?;
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.ecx = cpu.esi;
    virtual_call(cpu, mem, cpu.eax, 0x14, 0x22e94c)
}

/// ESI the widget, `[esp+4]` the clock to step its animation to.
fn animate(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22e3cd => step_animation(cpu, mem),
        0x22e64b => {
            cmp(cpu, cpu.eax, cpu.esi);
            if cpu.eax != cpu.esi {
                cpu.ebx = set_low(cpu.ebx, 0);
                logic(cpu, 0);
            }
            if zero8(cpu, cpu.ebx) {
                notify_animation(cpu, mem)
            } else {
                cpu.ecx = cpu.esi;
                mem.call(cpu, 0x148119, 0x22e65c)
            }
        }
        // `0x22e65c` and `0x22e608` both end the method.
        _ => animated(cpu, mem),
    }
}

fn animated(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `0x22e5f9`: applies the tag animation when the frame says to.
fn notify_animation(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let pending = mem.u8(local(cpu, -1))?;
    cmp8(cpu, pending.into(), 0);
    if pending == 0 {
        return animated(cpu, mem);
    }
    push(cpu, mem, 4)?;
    cpu.ecx = cpu.esi;
    mem.call(cpu, 0x22e957, 0x22e608)
}

fn deactivate_screen(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = cpu.esi;
    mem.call(cpu, 0x22eeee, 0x22e64b)
}

fn step_animation(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    frame(cpu, mem)?;
    reserve(cpu, 0x10);
    let widget = cpu.esi;
    let field = |offset: u32| widget.wrapping_add(offset);
    let frames = read_word(mem, field(0x3c))?;
    cpu.edx = cpu.edx & 0xffff_0000 | u32::from(frames);
    zero16(cpu, frames);
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.edi)?;
    mem.set_u8(local(cpu, -1), 0)?;
    if frames as i16 <= 0 {
        return stop_animation(cpu, mem);
    }
    cpu.eax = mem.u32(field(0x54))?;
    if logic(cpu, cpu.eax) as i32 <= 0 {
        return stop_animation(cpu, mem);
    }
    cpu.ecx = mem.u32(field(0x50))?;
    let clock = mem.u32(CLOCK)?;
    cmp(cpu, cpu.ecx, clock);
    if cpu.ecx > clock {
        return stop_animation(cpu, mem);
    }
    cpu.edi = frames as i16 as u32;
    cpu.edx = (cpu.eax as i32 >> 31) as u32;
    cpu.edi = dec(cpu, cpu.edi);
    // EAX is positive here, so only a one-frame animation can raise #DE.
    let Some(period) = (cpu.eax as i32).checked_div(cpu.edi as i32) else {
        let code = ShimEvent::DIVIDE_ERROR;
        return trapped(
            cpu,
            Trap::Raised {
                pc: 0x22_e405,
                code,
            },
        );
    };
    cpu.eax = period as u32;
    cpu.edx = mem.u32(local(cpu, 8))?;
    cpu.edx = sub(cpu, cpu.edx, cpu.ecx);
    mem.set_u32(local(cpu, -8), cpu.edx)?;
    mem.set_u32(local(cpu, -0x10), cpu.eax)?;
    cpu.eax = add(cpu, cpu.eax, cpu.ecx);
    let now = mem.u32(local(cpu, 8))?;
    cmp(cpu, now, cpu.eax);
    mem.set_u32(local(cpu, -0xc), cpu.eax)?;
    if now >= cpu.eax && advance_frames(cpu, mem)? {
        // `0x22e528`: the last frame of an animation that closes.
        cpu.ebx = set_low(cpu.ebx, 1);
        return deactivate_screen(cpu, mem);
    }
    interpolate(cpu, mem)
}

/// Steps one frame per elapsed period; true when the screen must close.
fn advance_frames(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    let widget = cpu.esi;
    let field = |offset: u32| widget.wrapping_add(offset);
    loop {
        cpu.ecx = logic(cpu, 0);
        cpu.ecx = read_word(mem, field(0x40))?.into();
        cpu.edi = logic(cpu, 0);
        cpu.edi = read_word(mem, field(0x3e))?.into();
        cpu.ebx = logic(cpu, 0);
        cpu.edx = cpu.edi.wrapping_add(cpu.ecx);
        sub_flags(cpu, cpu.edx & 0xffff, 0, 16);
        let under = (cpu.edx as u16 as i16) < 0;
        let mut at_end = false;
        if !under {
            let frames = read_word(mem, field(0x3c))?;
            sub_flags(cpu, cpu.edx & 0xffff, frames.into(), 16);
            at_end = cpu.edx as u16 == frames;
        }
        if under || at_end {
            cpu.edx = logic(cpu, 0);
            cpu.edx = read_word(mem, field(0x42))?.into();
            cpu.eax = cpu.edx;
            cpu.eax = logic(cpu, cpu.eax & 2);
            if cpu.eax != 0 {
                let owner = mem.u32(field(4))?;
                cmp(cpu, owner, cpu.ebx);
                if owner == cpu.ebx {
                    return Ok(true);
                }
            }
            let owner = mem.u32(field(4))?;
            cmp(cpu, owner, cpu.ebx);
            let mut follow = false;
            if owner == cpu.ebx {
                follow = !zero8(cpu, cpu.edx & 1);
                if !follow {
                    sub_flags(cpu, cpu.eax & 0xffff, cpu.ebx & 0xffff, 16);
                    follow = cpu.eax as u16 != cpu.ebx as u16;
                }
            }
            mem.set_u8(local(cpu, -1), u8::from(follow))?;
            cpu.edx = mem.u32(field(0x48))?;
            cpu.edx = sub(cpu, cpu.edx, cpu.ebx);
            if cpu.edx == 0 {
                cpu.edx = cpu.edi;
            } else {
                cpu.edx = dec(cpu, cpu.edx);
                if cpu.edx == 0 {
                    if under {
                        cpu.edx = logic(cpu, 0);
                        cpu.edx = read_word(mem, field(0x3c))?.into();
                        cpu.edx = dec(cpu, cpu.edx);
                    } else {
                        cpu.edx = logic(cpu, 0);
                    }
                } else if under {
                    cpu.edx = dec(cpu, cpu.edx);
                    let ping_pong = cpu.edx == 0;
                    cpu.edx = cpu.edi;
                    if !ping_pong {
                        reverse(cpu, mem)?;
                    }
                } else {
                    reverse(cpu, mem)?;
                    cpu.edx = dec(cpu, cpu.edx);
                    cpu.edx = cpu.edi;
                }
            }
        }
        let pending = mem.u8(local(cpu, -1))?;
        cmp8(cpu, pending.into(), 0);
        if pending != 0 {
            return Ok(false);
        }
        let flags = mem.u8(field(0x42))?;
        if zero8(cpu, u32::from(flags & 8)) {
            mem.write(field(0x3e), (cpu.edx as u16).to_le_bytes())?;
        }
        cpu.ecx = mem.u32(local(cpu, -0x10))?;
        cpu.eax = mem.u32(local(cpu, 8))?;
        let next = local(cpu, -0xc);
        let value = mem.u32(next)?;
        let value = add(cpu, value, cpu.ecx);
        mem.set_u32(next, value)?;
        let remaining = local(cpu, -8);
        let value = mem.u32(remaining)?;
        let value = sub(cpu, value, cpu.ecx);
        mem.set_u32(remaining, value)?;
        let due = mem.u32(next)?;
        cmp(cpu, cpu.eax, due);
        mem.set_u32(field(0x50), cpu.eax)?;
        if cpu.eax < due {
            return Ok(false);
        }
    }
}

/// `neg ecx; mov [esi+0x40], cx`.
fn reverse(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    sub_flags(cpu, 0, cpu.ecx, 32);
    cpu.ecx = cpu.ecx.wrapping_neg();
    mem.write(cpu.esi.wrapping_add(0x40), (cpu.ecx as u16).to_le_bytes())
}

/// Blends the current frame toward the next into the widget.
fn interpolate(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let widget = cpu.esi;
    let field = |offset: u32| widget.wrapping_add(offset);
    cpu.edi = logic(cpu, 0);
    cpu.edi = read_word(mem, field(0x40))?.into();
    cpu.edx = logic(cpu, 0);
    cpu.edx = read_word(mem, field(0x3e))?.into();
    cpu.eax = logic(cpu, 0);
    cpu.ecx = cpu.edx.wrapping_add(cpu.edi);
    sub_flags(cpu, cpu.ecx & 0xffff, 0, 16);
    if (cpu.ecx as u16 as i16) < 0 {
        cpu.ecx = mem.u32(field(0x48))?;
        cpu.ecx = sub(cpu, cpu.ecx, cpu.eax);
        if cpu.ecx == 0 {
            cpu.ecx = cpu.edx;
        } else {
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                cpu.ecx = logic(cpu, 0);
                cpu.ecx = read_word(mem, field(0x3c))?.into();
                cpu.ecx = dec(cpu, cpu.ecx);
                mem.write(field(0x3e), (cpu.ecx as u16).to_le_bytes())?;
                cpu.ecx = dec(cpu, cpu.ecx);
            } else {
                cpu.ecx = dec(cpu, cpu.ecx);
                if cpu.ecx == 0 {
                    cpu.ecx = cpu.edx;
                } else {
                    turn(cpu, mem)?;
                }
            }
        }
    } else {
        let frames = read_word(mem, field(0x3c))?;
        sub_flags(cpu, cpu.ecx & 0xffff, frames.into(), 16);
        if cpu.ecx as u16 == frames {
            cpu.ecx = mem.u32(field(0x48))?;
            cpu.ecx = sub(cpu, cpu.ecx, cpu.eax);
            if cpu.ecx == 0 {
                cpu.ecx = cpu.edx;
            } else {
                cpu.ecx = dec(cpu, cpu.ecx);
                if cpu.ecx == 0 {
                    cpu.ecx = logic(cpu, 0);
                    mem.write(field(0x3e), (cpu.eax as u16).to_le_bytes())?;
                    cpu.ecx = inc(cpu, cpu.ecx);
                } else {
                    cpu.ecx = dec(cpu, cpu.ecx);
                    turn(cpu, mem)?;
                }
            }
        }
    }
    cpu.eax = logic(cpu, 0);
    cpu.eax = inc(cpu, cpu.eax);
    let remaining = mem.u32(local(cpu, -8))?;
    cmp(cpu, remaining, cpu.eax);
    if (remaining as i32) < cpu.eax as i32 {
        mem.set_u32(local(cpu, -8), cpu.eax)?;
    }
    if let Err(trap) = blend(cpu, mem) {
        return trapped(cpu, trap);
    }
    notify_animation(cpu, mem)
}

/// `0x22e518`: reverses, and steps back from the current frame.
fn turn(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ecx = cpu.edi;
    reverse(cpu, mem)?;
    cpu.ecx = add(cpu, cpu.ecx, cpu.edx);
    Ok(())
}

fn blend(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), Trap> {
    let widget = cpu.esi;
    let field = |offset: u32| widget.wrapping_add(offset);
    cpu.edi = read_word(mem, field(0x3e))? as i16 as u32;
    let period = mem.u32(local(cpu, -0x10))?;
    sse(cpu, 0x22_e56a, SseOp::Cvtsi2ss, 0, period)?;
    let remaining = mem.u32(local(cpu, -8))?;
    sse(cpu, 0x22_e56f, SseOp::Cvtsi2ss, 3, remaining)?;
    cpu.eax = cpu.ecx as i16 as u32;
    let divisor = low_ss(cpu, 0);
    sse(cpu, 0x22_e577, SseOp::DivSs, 3, divisor)?;
    cpu.ecx = cpu.eax.wrapping_mul(5);
    cpu.eax = mem.u32(field(0x38))?;
    cpu.ecx = shl(cpu, cpu.ecx, 2);
    cpu.edx = cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8);
    for i in 0..3 {
        let next = mem.u32(cpu.edx.wrapping_add(4 * i))?;
        load_ss(cpu, i as usize, next);
    }
    cpu.edi = cpu.edi.wrapping_mul(5);
    cpu.eax = cpu
        .eax
        .wrapping_add(cpu.edi.wrapping_mul(4))
        .wrapping_add(8);
    for (i, pc) in (0..).zip([0x22_e59d, 0x22_e5a1, 0x22_e5a6]) {
        let from = mem.u32(cpu.eax.wrapping_add(4 * i))?;
        sse(cpu, pc, SseOp::SubSs, i as usize, from)?;
    }
    let fraction = low_ss(cpu, 3);
    let pcs = [
        (0x22_e5ab, 0x22_e5af),
        (0x22_e5b8, 0x22_e5bc),
        (0x22_e5c6, 0x22_e5ca),
    ];
    for (i, (multiply, add)) in (0..).zip(pcs) {
        sse(cpu, multiply, SseOp::MulSs, i as usize, fraction)?;
        let from = mem.u32(cpu.eax.wrapping_add(4 * i))?;
        sse(cpu, add, SseOp::AddSs, i as usize, from)?;
        store_ss(cpu, mem, i as usize, field(0x58 + 4 * i))?;
    }
    cpu.edx = read_word(mem, field(0x3e))? as i16 as u32;
    cpu.eax = mem.u32(field(0x38))?;
    let next = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(4))?;
    load_ss(cpu, 0, next);
    cpu.edx = cpu.edx.wrapping_mul(5);
    cpu.edx = cpu
        .eax
        .wrapping_add(cpu.edx.wrapping_mul(4))
        .wrapping_add(4);
    let from = mem.u32(cpu.edx)?;
    sse(cpu, 0x22_e5e8, SseOp::SubSs, 0, from)?;
    sse(cpu, 0x22_e5ec, SseOp::MulSs, 0, fraction)?;
    let from = mem.u32(cpu.edx)?;
    sse(cpu, 0x22_e5f0, SseOp::AddSs, 0, from)?;
    Ok(store_ss(cpu, mem, 0, field(0x64))?)
}

/// `0x22e60e`: an animation that does not advance this time.
fn stop_animation(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let widget = cpu.esi;
    let field = |offset: u32| widget.wrapping_add(offset);
    cpu.eax = logic(cpu, 0);
    let mode = read_word(mem, field(0x42))?;
    cpu.eax = mode.into();
    cpu.ecx = cpu.eax;
    cpu.ecx = logic(cpu, cpu.ecx & 2);
    let mut closes = false;
    if cpu.ecx != 0 {
        let owner = mem.u32(field(4))?;
        cmp(cpu, owner, 0);
        closes = owner == 0;
    }
    if closes {
        cpu.ebx = set_low(cpu.ebx, 1);
    } else {
        cpu.ebx = set_low(cpu.ebx, 0);
        logic(cpu, 0);
    }
    let owner = mem.u32(field(4))?;
    cmp(cpu, owner, 0);
    let mut follow = false;
    if owner == 0 {
        follow = !zero8(cpu, cpu.eax & 1);
        if !follow {
            zero16(cpu, cpu.ecx as u16);
            follow = cpu.ecx as u16 != 0;
        }
    }
    mem.set_u8(local(cpu, -1), u8::from(follow))?;
    if zero8(cpu, cpu.ebx) {
        notify_animation(cpu, mem)
    } else {
        deactivate_screen(cpu, mem)
    }
}

/// EAX the widget, EBX the 0x34-byte state to fill, `[esp+4]` the tag
/// animation's index and `[esp+8]` which of its five forms.
fn get_animation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22e65e => {
            frame(cpu, mem)?;
            for value in [cpu.ecx, cpu.ecx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.esi = cpu.eax;
            mem.call(cpu, 0x148350, 0x22e66c)
        }
        0x22e66c => {
            cpu.edi = logic(cpu, 0);
            cmp(cpu, cpu.eax, cpu.edi);
            mem.set_u32(local(cpu, -8), cpu.eax)?;
            if cpu.eax == cpu.edi {
                return got_animation(cpu, mem);
            }
            cpu.edx = cpu.esi;
            mem.call(cpu, 0x22eeee, 0x22e680)
        }
        0x22e680 => {
            let kind = mem.u32(cpu.eax.wrapping_add(0x70))?;
            cmp(cpu, kind, 5);
            cpu.edx = mem.u32(local(cpu, 0xc))?;
            mem.set_u8(local(cpu, -1), u8::from(kind == 5))?;
            cmp(cpu, cpu.edx, 1);
            let out = |offset: u32| cpu.ebx.wrapping_add(offset);
            mem.set_u32(out(0), cpu.edx)?;
            mem.set_u32(out(4), cpu.edi)?;
            let low = (cpu.edi as u16).to_le_bytes();
            mem.write(out(8), low)?;
            mem.write(out(0xa), low)?;
            mem.write(out(0xc), [1, 0])?;
            mem.write(out(0xe), low)?;
            mem.set_u32(out(0x10), cpu.edi)?;
            if cpu.edx as i32 > 1 {
                cpu.eax = logic(cpu, 0);
                cmp(cpu, cpu.edx, 3);
                cpu.eax = u32::from(cpu.edx as i32 > 3);
                cpu.eax = cpu.eax.wrapping_mul(2).wrapping_add(2);
                mem.write(cpu.ebx.wrapping_add(0xe), (cpu.eax as u16).to_le_bytes())?;
                animation_defaults(cpu, mem)
            } else {
                mem.write(cpu.ebx.wrapping_add(0xe), [1, 0])?;
                cpu.eax = mem.u32(cpu.esi)?;
                cpu.ecx = cpu.esi;
                virtual_call(cpu, mem, cpu.eax, 0x18, 0x22e6c9)
            }
        }
        0x22e6c9 => {
            cpu.edx = mem.u32(local(cpu, 0xc))?;
            mem.set_u32(cpu.ebx.wrapping_add(0x10), cpu.eax)?;
            animation_defaults(cpu, mem)
        }
        0x22e716 => screen_animation(cpu, mem),
        0x22e77e => {
            // `neg al; sbb eax, eax; and eax, -2; inc eax; inc eax`.
            let focused = cpu.eax as u8 != 0;
            cpu.eax = if focused { u32::MAX } else { 0 };
            cpu.eax = logic(cpu, cpu.eax & 0xffff_fffe);
            cpu.eax = inc(cpu, cpu.eax);
            cpu.eax = inc(cpu, cpu.eax);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x24bd3b, 0x22e78f)
        }
        _ => {
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(0xc))?;
            mem.set_u32(cpu.ebx.wrapping_add(4), cpu.ecx)?;
            move_cx(cpu, mem, cpu.eax.wrapping_add(8))?;
            animation_tail(cpu, mem)
        }
    }
}

/// `0x22e88c`: the frame count in CX, then the frames at `[eax+4]`.
fn animation_tail(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    mem.write(cpu.ebx.wrapping_add(8), (cpu.ecx as u16).to_le_bytes())?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
    mem.set_u32(cpu.ebx.wrapping_add(0x20), cpu.eax)?;
    got_animation(cpu, mem)
}

fn got_animation(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn animation_defaults(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let screen = mem.u8(local(cpu, -1))?;
    cmp8(cpu, screen.into(), 0);
    cpu.xmm[0] = [0; 16];
    let base = cpu.ebx;
    let out = |offset: u32| base.wrapping_add(offset);
    for offset in [0x2c, 0x28, 0x24] {
        store_ss(cpu, mem, 0, out(offset))?;
    }
    let one = mem.u32(0x45_dbc0)?;
    load_ss(cpu, 0, one);
    for offset in [0x14, 0x18, 0x1c, 0x20] {
        mem.set_u32(out(offset), cpu.edi)?;
    }
    store_ss(cpu, mem, 0, out(0x30))?;
    if screen != 0 {
        let index = mem.u32(local(cpu, 8))?;
        push(cpu, mem, index)?;
        cpu.edx = local(cpu, 0xe);
        cpu.esi = local(cpu, 0xa);
        cpu.edi = local(cpu, -8);
        cpu.ecx = 0x54_d5c4;
        return mem.call(cpu, 0x234d9e, 0x22e716);
    }
    let kind = mem.u32(cpu.esi.wrapping_add(4))?;
    cmp(cpu, kind, 2);
    if kind == 2 {
        cmp(cpu, cpu.edx, 4);
        if cpu.edx == 4 {
            cpu.edi = mem.u32(cpu.esi.wrapping_add(0x10))?;
            return mem.call(cpu, 0x22ed7a, 0x22e77e);
        }
    }
    tag_animation(cpu, mem)
}

/// `0x22e716`: the screen transition `0x234d9e` chose.
fn screen_animation(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let direction = read_word(mem, local(cpu, 0xa))?;
    cpu.ecx = cpu.ecx & 0xffff_0000 | u32::from(direction);
    cpu.edx = logic(cpu, 0);
    zero16(cpu, direction);
    cpu.edx = u32::from(direction as i16 >= 0);
    cpu.ecx = cpu.ecx & 0xffff_0000 | u32::from(direction.wrapping_neg());
    push(cpu, mem, 0)?;
    cpu.edx = cpu.edx.wrapping_mul(2).wrapping_sub(1);
    cpu.ecx = if direction != 0 { u32::MAX } else { 0 };
    let sign = logic(cpu, cpu.edx & cpu.ecx);
    cpu.ecx = pop(cpu, mem)?;
    cpu.ecx = u32::from(sign as i32 >= 0);
    cpu.ecx = cpu.ecx.wrapping_mul(2).wrapping_sub(1);
    zero16(cpu, cpu.ecx as u16);
    let base = cpu.ebx;
    let out = |offset: u32| base.wrapping_add(offset);
    mem.write(out(0xc), (cpu.ecx as u16).to_le_bytes())?;
    cpu.edx = mem.u32(CLOCK)?;
    mem.set_u32(out(0x1c), cpu.edx)?;
    cpu.edx = mem.u32(local(cpu, -8))?;
    mem.set_u32(out(0x20), cpu.edx)?;
    move_dx(cpu, mem, local(cpu, 0xe))?;
    mem.write(out(8), (cpu.edx as u16).to_le_bytes())?;
    mem.set_u32(out(4), cpu.eax)?;
    if cpu.ecx as u16 as i16 >= 0 {
        cpu.eax = logic(cpu, 0);
    } else {
        cpu.eax = cpu.edx as u16 as i16 as u32;
        cpu.eax = dec(cpu, cpu.eax);
    }
    mem.write(out(0xa), (cpu.eax as u16).to_le_bytes())?;
    got_animation(cpu, mem)
}

/// `0x22e79e`: form EDX of the shared globals' animation `[ebp+8]`.
fn tag_animation(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let index = read_word(mem, local(cpu, 8))?;
    sub_flags(cpu, index.into(), cpu.edi & 0xffff, 16);
    if (index as i16) < cpu.edi as u16 as i16 {
        return got_animation(cpu, mem);
    }
    cpu.eax = read_word(mem, local(cpu, 8))? as i16 as u32;
    cpu.ecx = mem.u32(local(cpu, -8))?;
    let count = mem.u32(cpu.ecx.wrapping_add(0x120))?;
    cmp(cpu, cpu.eax, count);
    if cpu.eax as i32 >= count as i32 {
        return got_animation(cpu, mem);
    }
    cpu.eax = imul(cpu, cpu.eax, 0x2c);
    let elements = mem.u32(cpu.ecx.wrapping_add(0x124))?;
    cpu.eax = add(cpu, cpu.eax, elements);
    cpu.edx = sub(cpu, cpu.edx, cpu.edi);
    let mut form = 0;
    while cpu.edx != 0 {
        if form == 4 {
            return got_animation(cpu, mem);
        }
        cpu.edx = dec(cpu, cpu.edx);
        form += 1;
    }
    let (record, state) = (cpu.eax, cpu.ebx);
    let element = |offset: u32| record.wrapping_add(offset);
    let out = |offset: u32| state.wrapping_add(offset);
    match form {
        0 => {
            cpu.ecx = mem.u32(element(0xc))?;
            mem.set_u32(out(4), cpu.ecx)?;
            move_cx(cpu, mem, cpu.eax.wrapping_add(8))?;
            mem.write(cpu.ebx.wrapping_add(0xc), [1, 0])?;
            animation_tail(cpu, mem)
        }
        1 | 2 => {
            let (from, frames) = if form == 1 { (0x18, 0x14) } else { (0xc, 8) };
            cpu.ecx = mem.u32(element(from))?;
            mem.set_u32(out(4), cpu.ecx)?;
            move_cx(cpu, mem, cpu.eax.wrapping_add(frames))?;
            let frames = cpu.ecx as u16;
            sub_flags(cpu, frames.into(), cpu.edi & 0xffff, 16);
            mem.write(cpu.ebx.wrapping_add(8), frames.to_le_bytes())?;
            if frames as i16 > cpu.edi as u16 as i16 {
                cpu.edi = frames as i16 as u32;
                cpu.edi = dec(cpu, cpu.edi);
            }
            or_word(cpu, mem, cpu.ebx.wrapping_add(0xc), 0xffff)?;
            mem.write(cpu.ebx.wrapping_add(0xa), (cpu.edi as u16).to_le_bytes())?;
            if form == 1 {
                reverse_frames(cpu, mem)
            } else {
                cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
                mem.set_u32(cpu.ebx.wrapping_add(0x20), cpu.eax)?;
                got_animation(cpu, mem)
            }
        }
        3 => {
            cpu.ecx = mem.u32(element(0x18))?;
            mem.set_u32(out(4), cpu.ecx)?;
            move_cx(cpu, mem, cpu.eax.wrapping_add(0x14))?;
            mem.write(cpu.ebx.wrapping_add(8), (cpu.ecx as u16).to_le_bytes())?;
            mem.write(cpu.ebx.wrapping_add(0xc), [1, 0])?;
            reverse_frames(cpu, mem)
        }
        _ => {
            cpu.ecx = mem.u32(element(0x28))?;
            mem.set_u32(out(4), cpu.ecx)?;
            move_cx(cpu, mem, cpu.eax.wrapping_add(0x24))?;
            cpu.edx = logic(cpu, 0);
            cpu.edx = inc(cpu, cpu.edx);
            mem.write(cpu.ebx.wrapping_add(8), (cpu.ecx as u16).to_le_bytes())?;
            mem.write(cpu.ebx.wrapping_add(0xc), (cpu.edx as u16).to_le_bytes())?;
            loop_mode(cpu, mem)
        }
    }
}

/// `0x22e877`: the frames at `[eax+0x10]`.
fn reverse_frames(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x10))?;
    mem.set_u32(cpu.ebx.wrapping_add(0x20), cpu.eax)?;
    got_animation(cpu, mem)
}

/// The looping form's own direction and frames.
fn loop_mode(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = read_word(mem, cpu.eax.wrapping_add(0x20))? as i16 as u32;
    cpu.ecx = sub(cpu, cpu.ecx, cpu.edi);
    let mut kind = None;
    if cpu.ecx == 0 {
        kind = Some(cpu.edi);
    } else {
        cpu.ecx = dec(cpu, cpu.ecx);
        if cpu.ecx == 0 {
            kind = Some(3);
        } else {
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                kind = Some(cpu.edx);
            } else {
                cpu.ecx = dec(cpu, cpu.ecx);
                if cpu.ecx == 0 {
                    kind = Some(cpu.edi);
                }
            }
        }
    }
    if let Some(kind) = kind {
        mem.set_u32(cpu.ebx.wrapping_add(0x14), kind)?;
    }
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x1c))?;
    mem.set_u32(cpu.ebx.wrapping_add(0x20), cpu.eax)?;
    got_animation(cpu, mem)
}

// Geometry.

fn rendered_depth(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    frame(cpu, mem)?;
    reserve(cpu, 0xc);
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.esi = cpu.eax;
    cpu.esi = add(cpu, cpu.esi, 0x58);
    cpu.edi = local(cpu, -0xc);
    for _ in 0..3 {
        movsd(cpu, mem)?;
    }
    let depth = mem.u32(local(cpu, -4))?;
    load_ss(cpu, 0, depth);
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `cvtsi2ss xmm0` of a sign-extended word, which is exact.
fn convert_word(cpu: &mut CpuAbi, value: u32) {
    let bits = (value as i32 as f32).to_bits();
    cpu.xmm[0][..4].copy_from_slice(&bits.to_le_bytes());
}

/// Adds the animated offset at `[ebp-0xc]` to the four edges at `at`.
/// XMM0 holds the first on entry and is left holding the last, unstored.
fn offset_bounds(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, pcs: [u32; 4]) -> Result<(), Trap> {
    let edges = [(0, -0xc), (8, -8), (4, -0xc), (0xc, -8)];
    for ((edge, by), pc) in edges.into_iter().zip(pcs) {
        if edge != 0 {
            let value = mem.u32(at.wrapping_add(edge))?;
            load_ss(cpu, 0, value);
        }
        let by = mem.u32(local(cpu, by))?;
        sse(cpu, pc, SseOp::AddSs, 0, by)?;
        if edge != 0xc {
            store_ss(cpu, mem, 0, at.wrapping_add(edge))?;
        }
    }
    Ok(())
}

/// EAX the four floats to fill from ECX's rectangle.
fn unprojected_bounds(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    frame(cpu, mem)?;
    reserve(cpu, 0xc);
    for (i, edge) in (0..).zip([0x22, 0x26, 0x20, 0x24]) {
        cpu.edx = read_word(mem, cpu.ecx.wrapping_add(edge))? as i16 as u32;
        match edge {
            0x20 => push(cpu, mem, cpu.esi)?,
            0x24 => push(cpu, mem, cpu.edi)?,
            _ => {}
        }
        convert_word(cpu, cpu.edx);
        store_ss(cpu, mem, 0, cpu.eax.wrapping_add(4 * i))?;
    }
    let left = mem.u32(cpu.eax)?;
    load_ss(cpu, 0, left);
    cpu.esi = cpu.ecx.wrapping_add(0x58);
    cpu.edi = local(cpu, -0xc);
    for _ in 0..3 {
        movsd(cpu, mem)?;
    }
    let pcs = [0x22_ea47, 0x22_ea55, 0x22_ea64, 0x22_ea73];
    if let Err(trap) = offset_bounds(cpu, mem, cpu.eax, pcs) {
        return trapped(cpu, trap);
    }
    cpu.edi = pop(cpu, mem)?;
    store_ss(cpu, mem, 0, cpu.eax.wrapping_add(0xc))?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// EBX the four floats to fill from EAX's rectangle, `[esp+4]` passed on.
fn projected_bounds(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc != 0x22ea81 {
        cpu.edi = pop(cpu, mem)?;
        cpu.eax = cpu.ebx;
        cpu.esi = pop(cpu, mem)?;
        leave(cpu, mem)?;
        return mem.ret(cpu, 4);
    }
    frame(cpu, mem)?;
    reserve(cpu, 0xc);
    for (edge, to) in [(0x22, 0), (0x20, 8), (0x26, 4), (0x24, 0xc)] {
        cpu.ecx = read_word(mem, cpu.eax.wrapping_add(edge))? as i16 as u32;
        match edge {
            0x26 => push(cpu, mem, cpu.esi)?,
            0x24 => {
                push(cpu, mem, cpu.edi)?;
                let argument = mem.u32(local(cpu, 8))?;
                push(cpu, mem, argument)?;
            }
            _ => {}
        }
        convert_word(cpu, cpu.ecx);
        store_ss(cpu, mem, 0, cpu.ebx.wrapping_add(to))?;
    }
    let left = mem.u32(cpu.ebx)?;
    load_ss(cpu, 0, left);
    cpu.esi = cpu.eax.wrapping_add(0x58);
    cpu.edi = local(cpu, -0xc);
    for _ in 0..3 {
        movsd(cpu, mem)?;
    }
    if let Err(trap) = depth_access(cpu, mem, 0x22_eacc) {
        return trapped(cpu, trap);
    }
    let pcs = [0x22_eacf, 0x22_eadd, 0x22_eaec, 0x22_eafb];
    if let Err(trap) = offset_bounds(cpu, mem, cpu.ebx, pcs) {
        return trapped(cpu, trap);
    }
    push(cpu, mem, cpu.ecx)?;
    cpu.esi = cpu.ebx;
    if let Err(trap) = depth_access(cpu, mem, 0x22_eb03) {
        return trapped(cpu, trap);
    }
    store_ss(cpu, mem, 0, cpu.ebx.wrapping_add(0xc))?;
    mem.call(cpu, 0x23618e, 0x22eb10)
}

// The tree.

/// Unlinks child EAX from parent EDX, if it is one of its children.
fn remove_child(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x14))?;
    loop {
        if logic(cpu, cpu.ecx) == 0 {
            return mem.ret(cpu, 0);
        }
        cmp(cpu, cpu.ecx, cpu.eax);
        if cpu.ecx == cpu.eax {
            break;
        }
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x18))?;
    }
    let child = cpu.eax;
    let [previous, next, parent, id] = [0x1c, 0x18, 0x10, 0xc].map(|at| child.wrapping_add(at));
    cpu.ecx = mem.u32(previous)?;
    logic(cpu, cpu.ecx);
    push(cpu, mem, cpu.edi)?;
    if cpu.ecx != 0 {
        cpu.edi = mem.u32(next)?;
        mem.set_u32(cpu.ecx.wrapping_add(0x18), cpu.edi)?;
    }
    cpu.ecx = mem.u32(next)?;
    if logic(cpu, cpu.ecx) != 0 {
        cpu.edi = mem.u32(previous)?;
        mem.set_u32(cpu.ecx.wrapping_add(0x1c), cpu.edi)?;
    }
    let first = mem.u32(cpu.edx.wrapping_add(0x14))?;
    cmp(cpu, cpu.eax, first);
    cpu.edi = pop(cpu, mem)?;
    if cpu.eax == first {
        cpu.ecx = mem.u32(next)?;
        mem.set_u32(cpu.edx.wrapping_add(0x14), cpu.ecx)?;
    }
    for at in [parent, next, previous] {
        mem.u32(at)?;
        mem.set_u32(at, logic(cpu, 0))?;
    }
    or_dword(cpu, mem, id, u32::MAX)?;
    mem.ret(cpu, 0)
}

fn focus_child(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let done = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.esi = pop(cpu, mem)?;
        mem.ret(cpu, 4)
    };
    match pc {
        0x22eb8c => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = stack(cpu, mem, 8)?;
            if logic(cpu, cpu.esi) == 0 {
                return done(cpu, mem);
            }
            push(cpu, mem, 1)?;
            cpu.eax = cpu.esi;
            return mem.call(cpu, 0x22ecb4, 0x22eb9e);
        }
        0x22eb9e => cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x14))?,
        0x22ebaa => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = mem.u32(cpu.esi)?;
                push(cpu, mem, cpu.ecx)?;
                cpu.ecx = cpu.esi;
                return virtual_call(cpu, mem, cpu.eax, 0x1c, 0x22ebbf);
            }
            cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x18))?;
        }
        _ => return done(cpu, mem),
    }
    if logic(cpu, cpu.ecx) == 0 {
        return done(cpu, mem);
    }
    cpu.eax = cpu.ecx;
    mem.call(cpu, 0x22e37f, 0x22ebaa)
}

fn focus_next(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let links = Siblings {
        entry: 0x22ebc3,
        forward: 0x18,
        back: 0x1c,
        resumes: [0x22ebe4, 0x22ec10, 0x22ec19],
    };
    links.focus(pc, cpu, mem)
}

fn focus_previous(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let links = Siblings {
        entry: 0x22ec1b,
        forward: 0x1c,
        back: 0x18,
        resumes: [0x22ec3c, 0x22ec68, 0x22ec71],
    };
    links.focus(pc, cpu, mem)
}

/// Moves focus to the next sibling one way that takes events, wrapping.
struct Siblings {
    entry: u32,
    forward: u32,
    back: u32,
    resumes: [u32; 3],
}

impl Siblings {
    fn focus(&self, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        let [asked, unfocused, focused] = self.resumes;
        if pc == self.entry {
            cpu.eax = mem.u32(cpu.ecx.wrapping_add(self.forward))?;
            if logic(cpu, cpu.eax) == 0 {
                cpu.edx = mem.u32(cpu.ecx.wrapping_add(self.back))?;
                cpu.eax = cpu.ecx;
                self.rewind(cpu, mem)?;
            }
            push(cpu, mem, cpu.esi)?;
            self.ask(cpu, mem)
        } else if pc == asked {
            if !zero8(cpu, cpu.eax) {
                push(cpu, mem, 0)?;
                cpu.eax = cpu.ecx;
                return mem.call(cpu, 0x22ecb4, unfocused);
            }
            cpu.eax = mem.u32(cpu.esi.wrapping_add(self.forward))?;
            if logic(cpu, cpu.eax) == 0 {
                cpu.edx = mem.u32(cpu.esi.wrapping_add(self.back))?;
                cpu.eax = cpu.esi;
                self.rewind(cpu, mem)?;
            }
            self.ask(cpu, mem)
        } else if pc == unfocused {
            push(cpu, mem, 1)?;
            cpu.eax = cpu.esi;
            mem.call(cpu, 0x22ecb4, focused)
        } else {
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }

    /// Walks back from EAX to the first sibling.
    fn rewind(&self, cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
        while logic(cpu, cpu.edx) != 0 {
            cpu.eax = cpu.edx;
            cpu.edx = mem.u32(cpu.eax.wrapping_add(self.back))?;
        }
        Ok(())
    }

    fn ask(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        cpu.esi = cpu.eax;
        if logic(cpu, cpu.esi) == 0 {
            cpu.esi = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
        cpu.eax = cpu.esi;
        mem.call(cpu, 0x22e37f, self.resumes[0])
    }
}

/// EDI the id, ECX the root: the widget with that id, or none.
fn by_serialization_id(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x22ee64 {
        push(cpu, mem, cpu.edi)?;
        cpu.edi = stack(cpu, mem, 8)?;
        let id = mem.u32(cpu.ecx.wrapping_add(0xc))?;
        cmp(cpu, id, cpu.edi);
        if id == cpu.edi {
            cpu.eax = cpu.ecx;
            return found_id(cpu, mem);
        }
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(0x14))?;
        cpu.eax = logic(cpu, 0);
    } else {
        if logic(cpu, cpu.eax) != 0 {
            cpu.esi = pop(cpu, mem)?;
            return found_id(cpu, mem);
        }
        cpu.esi = mem.u32(cpu.esi.wrapping_add(0x18))?;
    }
    if logic(cpu, cpu.esi) == 0 {
        cpu.esi = pop(cpu, mem)?;
        return found_id(cpu, mem);
    }
    push(cpu, mem, cpu.edi)?;
    cpu.ecx = cpu.esi;
    mem.call(cpu, 0x22ee64, 0x22ee82)
}

fn found_id(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn nth_text_widget(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    nth_of_type(pc, cpu, mem, (0x22ee17, 6))
}

fn nth_bitmap_widget(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    nth_of_type(pc, cpu, mem, (0x22ee27, 8))
}

fn nth_player_widget(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    nth_of_type(pc, cpu, mem, (0x22ee37, 0xa))
}

/// `0x22edb8(type, n, 0)`.
fn nth_of_type(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest, (entry, kind): (u32, u32)) -> Outcome {
    if pc != entry {
        return mem.ret(cpu, 4);
    }
    push(cpu, mem, 0)?;
    let n = stack(cpu, mem, 8)?;
    push(cpu, mem, n)?;
    push(cpu, mem, kind)?;
    mem.call(cpu, 0x22edb8, entry + 0xd)
}

fn set_nth_visible(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x22ee47 {
        push(cpu, mem, 0)?;
        for _ in 0..2 {
            let argument = stack(cpu, mem, 0xc)?;
            push(cpu, mem, argument)?;
        }
        return mem.call(cpu, 0x22edb8, 0x22ee56);
    }
    if logic(cpu, cpu.eax) != 0 {
        let visible = mem.u8(cpu.esp.wrapping_add(0xc))?;
        cpu.ecx = set_low(cpu.ecx, visible);
        mem.set_u8(cpu.eax.wrapping_add(0x6e), visible)?;
    }
    mem.ret(cpu, 0xc)
}

/// EAX the cells, ECX the widget, `[esp+4]` kept for `0x22ee37`,
/// `[esp+8]` how many cells are filled.
fn update_player_widgets(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22f042 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = logic(cpu, 0);
            let filled = mem.u32(local(cpu, 0xc))?;
            cmp(cpu, filled, cpu.edi);
            if filled as i32 <= cpu.edi as i32 {
                return hide_cells(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = cpu.eax;
            find_cell(cpu, mem)
        }
        0x22f05a => {
            cpu.esi = cpu.eax;
            if logic(cpu, cpu.esi) == 0 {
                return next_cell(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x2afeae, 0x22f066)
        }
        0x22f066 => {
            mem.set_u8(cpu.esi.wrapping_add(0x6e), 1)?;
            next_cell(cpu, mem)
        }
        _ => {
            cpu.esi = inc(cpu, cpu.esi);
            hide_from(cpu, mem)
        }
    }
}

fn find_cell(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(local(cpu, 8))?;
    push(cpu, mem, cpu.edi)?;
    mem.call(cpu, 0x22ee37, 0x22f05a)
}

fn next_cell(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = inc(cpu, cpu.edi);
    cpu.ebx = add(cpu, cpu.ebx, 0x74);
    let filled = mem.u32(local(cpu, 0xc))?;
    cmp(cpu, cpu.edi, filled);
    if (cpu.edi as i32) < filled as i32 {
        return find_cell(cpu, mem);
    }
    cpu.ebx = pop(cpu, mem)?;
    hide_cells(cpu, mem)
}

fn hide_cells(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = mem.u32(local(cpu, 0xc))?;
    hide_from(cpu, mem)
}

fn hide_from(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.esi, 0x10);
    if (cpu.esi as i32) < 0x10 {
        cpu.ecx = mem.u32(local(cpu, 8))?;
        for value in [0, cpu.esi, 0xa] {
            push(cpu, mem, value)?;
        }
        return mem.call(cpu, 0x22ee47, 0x22f086);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

// Focus and screens.

fn determines_channel(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x22ec84 {
        return mem.call(cpu, 0x22eeee, 0x22ec89);
    }
    // `neg eax; sbb eax, eax; neg eax`.
    let found = if cpu.eax != 0 { u32::MAX } else { 0 };
    sub_flags(cpu, 0, found, 32);
    cpu.eax = found.wrapping_neg();
    mem.ret(cpu, 0)
}

fn channel(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x22ec90 {
        cpu.edx = cpu.ecx;
        return mem.call(cpu, 0x22eeee, 0x22ec97);
    }
    cpu.edx = mem.u32(cpu.eax)?;
    cpu.ecx = cpu.eax;
    Ok(TransferAbi::jump(mem.u32(cpu.edx.wrapping_add(0x50))?))
}

fn render_window(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x22ec9e {
        cpu.edx = cpu.ecx;
        return mem.call(cpu, 0x22eeee, 0x22eca5);
    }
    if logic(cpu, cpu.eax) == 0 {
        push(cpu, mem, 4)?;
        cpu.eax = pop(cpu, mem)?;
        return mem.ret(cpu, 0);
    }
    cpu.edx = mem.u32(cpu.eax)?;
    cpu.ecx = cpu.eax;
    Ok(TransferAbi::jump(mem.u32(cpu.edx.wrapping_add(0x54))?))
}

/// `mov eax, [object]; mov ecx, object; call [eax + slot]`.
fn method(cpu: &mut CpuAbi, mem: &mut Guest, object: u32, slot: u32, resume: u32) -> Outcome {
    cpu.eax = mem.u32(object)?;
    cpu.ecx = object;
    virtual_call(cpu, mem, cpu.eax, slot, resume)
}

/// EAX the widget, `[esp+4]` whether to focus it outright.
fn set_focus(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22ecb4 => {
            frame(cpu, mem)?;
            let outright = mem.u8(local(cpu, 8))?;
            cmp8(cpu, outright.into(), 0);
            for value in [cpu.ebx, cpu.esi, cpu.edi] {
                push(cpu, mem, value)?;
            }
            cpu.esi = cpu.eax;
            if outright != 0 {
                method(cpu, mem, cpu.esi, 0x30, 0x22ecc9)
            } else {
                mem.call(cpu, 0x22ed7a, 0x22ed06)
            }
        }
        0x22ecc9 => {
            cpu.edi = cpu.eax;
            method(cpu, mem, cpu.esi, 0x2c, 0x22ecd2)
        }
        0x22ecd2 => {
            cpu.ecx = cpu.eax;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x148d91, 0x22ecdb)
        }
        0x22ecdb => {
            cpu.edi = cpu.eax;
            method(cpu, mem, cpu.esi, 0x30, 0x22ece4)
        }
        0x22ece4 => {
            cpu.ebx = cpu.eax;
            method(cpu, mem, cpu.esi, 0x2c, 0x22eced)
        }
        0x22eced => {
            cpu.ecx = cpu.eax;
            cpu.edx = cpu.esi;
            cpu.eax = cpu.ebx;
            mem.call(cpu, 0x148dfc, 0x22ecf8)
        }
        0x22ecf8 => method(cpu, mem, cpu.esi, 0x34, 0x22ecff),
        0x22ed06 => {
            if zero8(cpu, cpu.eax) {
                focus_done(cpu, mem)
            } else {
                method(cpu, mem, cpu.esi, 0x30, 0x22ed11)
            }
        }
        0x22ed11 => {
            cpu.edi = cpu.eax;
            method(cpu, mem, cpu.esi, 0x2c, 0x22ed1a)
        }
        0x22ed1a => {
            cpu.ecx = cpu.eax;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x148d91, 0x22ed23)
        }
        0x22ed23 => {
            cpu.ebx = mem.u32(cpu.esi.wrapping_add(0x10))?;
            cpu.edi = cpu.eax;
            method(cpu, mem, cpu.esi, 0x30, 0x22ed2f)
        }
        0x22ed2f => {
            logic(cpu, cpu.ebx);
            cpu.ecx = cpu.esi;
            if cpu.ebx != 0 {
                cpu.edx = mem.u32(cpu.esi)?;
                mem.set_u32(local(cpu, 8), cpu.eax)?;
                virtual_call(cpu, mem, cpu.edx, 0x2c, 0x22ed3d)
            } else {
                cpu.ebx = cpu.eax;
                cpu.eax = mem.u32(cpu.esi)?;
                virtual_call(cpu, mem, cpu.eax, 0x2c, 0x22ed4d)
            }
        }
        0x22ed3d => {
            cpu.ecx = cpu.eax;
            cpu.eax = mem.u32(local(cpu, 8))?;
            cpu.edx = cpu.ebx;
            mem.call(cpu, 0x148dfc, 0x22ed58)
        }
        0x22ed4d => {
            cpu.ecx = cpu.eax;
            cpu.edx = logic(cpu, 0);
            cpu.eax = cpu.ebx;
            mem.call(cpu, 0x148dfc, 0x22ed58)
        }
        0x22ed61 => {
            if !zero8(cpu, cpu.eax) {
                return focus_done(cpu, mem);
            }
            method(cpu, mem, cpu.edi, 0x38, 0x22ed6c)
        }
        0x22ed6c => {
            cpu.edi = mem.u32(cpu.edi.wrapping_add(0x10))?;
            refocus(cpu, mem)
        }
        // `0x22ecff` and `0x22ed58` join the walk up the old focus chain.
        _ => refocus(cpu, mem),
    }
}

fn refocus(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if logic(cpu, cpu.edi) == 0 {
        return focus_done(cpu, mem);
    }
    cpu.esi = cpu.edi;
    mem.call(cpu, 0x22ed7a, 0x22ed61)
}

fn focus_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// ESI the widget: AL whether it is on its screen's focus chain.
fn has_focus(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let answer = |cpu: &mut CpuAbi, mem: &mut Guest| -> Outcome {
        cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
        cpu.ebx = pop(cpu, mem)?;
        mem.ret(cpu, 0)
    };
    match pc {
        0x22ed7a => {
            push(cpu, mem, cpu.ebx)?;
            cpu.edx = cpu.esi;
            cpu.ebx = set_low(cpu.ebx, 0);
            logic(cpu, 0);
            mem.call(cpu, 0x22ec84, 0x22ed84)
        }
        0x22ed84 => {
            if zero8(cpu, cpu.eax) {
                return answer(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, cpu.eax, 0x30, 0x22ed90)
        }
        0x22ed90 => {
            cpu.edi = cpu.eax;
            method(cpu, mem, cpu.esi, 0x2c, 0x22ed99)
        }
        0x22ed99 => {
            cpu.ecx = cpu.eax;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x148d91, 0x22eda2)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            while logic(cpu, cpu.eax) != 0 {
                cmp(cpu, cpu.esi, cpu.eax);
                if cpu.esi == cpu.eax {
                    cpu.ebx = set_low(cpu.ebx, 1);
                    break;
                }
                cpu.eax = mem.u32(cpu.eax.wrapping_add(0x10))?;
            }
            answer(cpu, mem)
        }
    }
}

/// ESI the widget: EAX the focused widget of the channel holding it.
fn deepest_focused_child(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22eeb5 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.edi)?;
            cpu.ebx = logic(cpu, 0);
            cpu.edi = logic(cpu, 0);
            method(cpu, mem, cpu.esi, 0x2c, 0x22eec2)
        }
        0x22eec2 => {
            cpu.ecx = cpu.eax;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x148d91, 0x22eecb)
        }
        _ => {
            if logic(cpu, cpu.eax) != 0 {
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x10))?;
                while logic(cpu, cpu.ecx) != 0 {
                    cmp(cpu, cpu.esi, cpu.ecx);
                    if cpu.esi == cpu.ecx {
                        cpu.ebx = cpu.eax;
                        return focused_child(cpu, mem);
                    }
                    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x10))?;
                }
            }
            cpu.edi = inc(cpu, cpu.edi);
            cmp(cpu, cpu.edi, 5);
            if (cpu.edi as i32) < 5 {
                method(cpu, mem, cpu.esi, 0x2c, 0x22eec2)
            } else {
                focused_child(cpu, mem)
            }
        }
    }
}

fn focused_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.eax = cpu.ebx;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn new_serialization_id(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x22ef0f {
        return mem.call(cpu, 0x22eeee, 0x22ef14);
    }
    let counter = cpu.eax.wrapping_add(0x7c);
    let next = inc(cpu, mem.u32(counter)?);
    mem.set_u32(counter, next)?;
    cpu.eax = mem.u32(counter)?;
    mem.ret(cpu, 0)
}

/// Whether another channel's screen covers the widget's.
fn overlayed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x22ef1b => {
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            mem.call(cpu, 0x22eeee, 0x22ef22)
        }
        0x22ef22 => {
            cpu.esi = cpu.eax;
            method(cpu, mem, cpu.esi, 0x54, 0x22ef2b)
        }
        0x22ef2b => {
            cpu.edi = cpu.eax;
            method(cpu, mem, cpu.esi, 0x50, 0x22ef34)
        }
        0x22ef34 => overlayed_by_channel(cpu, mem),
        0x22ef79 => {
            if !zero8(cpu, cpu.eax) || held(cpu, mem, 0)? {
                return covered(cpu, mem, true);
            }
            push(cpu, mem, 3)?;
            cpu.eax = cpu.edi;
            cpu.ecx = pop(cpu, mem)?;
            mem.call(cpu, 0x1490ec, 0x22efa5)
        }
        0x22efa5 => {
            if !zero8(cpu, cpu.eax) {
                return covered(cpu, mem, true);
            }
            cpu.ecx = cpu.esi;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x1490ec, 0x22efdb)
        }
        0x22efbb => {
            if !zero8(cpu, cpu.eax) || held(cpu, mem, 0)? {
                return covered(cpu, mem, true);
            }
            push(cpu, mem, 3)?;
            cpu.ecx = pop(cpu, mem)?;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x1490ec, 0x22efdb)
        }
        0x22efdb => {
            if !zero8(cpu, cpu.eax) {
                return covered(cpu, mem, true);
            }
            cpu.eax = cpu.esi;
            ask_window(cpu, mem)
        }
        0x22efed => {
            if !zero8(cpu, cpu.eax) || held(cpu, mem, cpu.esi)? {
                return covered(cpu, mem, true);
            }
            push(cpu, mem, 4)?;
            cpu.eax = pop(cpu, mem)?;
            ask_window(cpu, mem)
        }
        0x22f00c => {
            let found = !zero8(cpu, cpu.eax);
            covered(cpu, mem, found)
        }
        _ => {
            let found = !zero8(cpu, cpu.eax) || held(cpu, mem, cpu.esi)?;
            covered(cpu, mem, found)
        }
    }
}

fn overlayed_by_channel(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = logic(cpu, 0);
    cmp(cpu, cpu.eax, cpu.esi);
    let mut resume = None;
    if cpu.eax != 0 {
        cmp(cpu, cpu.eax, 1);
        if cpu.eax == 1 {
            cpu.eax = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
            cpu.ecx = logic(cpu, 0);
            cpu.esi = pop(cpu, mem)?;
            return Ok(TransferAbi::jump(0x1490ec));
        }
        cmp(cpu, cpu.eax, 2);
        if cpu.eax == 2 {
            resume = Some(0x22f01a);
        } else {
            cmp(cpu, cpu.eax, 3);
            if cpu.eax == 3 {
                resume = Some(0x22efed);
            } else {
                push(cpu, mem, 4)?;
                cpu.esi = pop(cpu, mem)?;
                cmp(cpu, cpu.eax, cpu.esi);
                if cpu.eax == cpu.esi {
                    resume = Some(0x22efbb);
                } else if cpu.eax as i32 > cpu.esi as i32 {
                    cmp(cpu, cpu.eax, 6);
                    if cpu.eax as i32 <= 6 {
                        resume = Some(0x22ef79);
                    }
                }
            }
        }
    }
    match resume {
        Some(resume) => {
            cpu.ecx = logic(cpu, 0);
            cpu.eax = cpu.edi;
            cpu.ecx = inc(cpu, cpu.ecx);
            mem.call(cpu, 0x1490ec, resume)
        }
        None => covered(cpu, mem, false),
    }
}

/// `push 2; pop ecx; call 0x1490ec`.
fn ask_window(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, 2)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.call(cpu, 0x1490ec, 0x22f00c)
}

/// Whether channel 0 holds a screen, against `zero`.
fn held(cpu: &mut CpuAbi, mem: &Guest, zero: u32) -> Result<bool, GuestFault> {
    for at in [0x54_d9a4, 0x54_d9a8] {
        let screen = mem.u32(at)?;
        cmp(cpu, screen, zero);
        if screen != zero {
            return Ok(true);
        }
    }
    Ok(false)
}

fn covered(cpu: &mut CpuAbi, mem: &mut Guest, covered: bool) -> Outcome {
    if covered {
        cpu.eax = set_low(cpu.eax, 1);
    } else {
        logic(cpu, 0);
        cpu.eax = set_low(cpu.eax, 0);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

// The player widget.

fn player_construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x2afd97 {
        push(cpu, mem, 0)?;
        push(cpu, mem, 0xa)?;
        cpu.eax = pop(cpu, mem)?;
        cpu.ecx = cpu.esi;
        return mem.call(cpu, 0x2bac82, 0x2afda3);
    }
    for (argument, field) in [(4, 0x70), (8, 0x74)] {
        cpu.eax = stack(cpu, mem, argument)?;
        mem.set_u32(cpu.esi.wrapping_add(field), cpu.eax)?;
    }
    mem.set_u32(cpu.esi, 0x45_ad18)?;
    cpu.eax = cpu.esi;
    mem.ret(cpu, 8)
}

fn player_initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x2afea0 {
        push(cpu, mem, cpu.esi)?;
        cpu.esi = cpu.ecx;
        return mem.call(cpu, 0x22e315, 0x2afea8);
    }
    mem.set_u8(cpu.esi.wrapping_add(0x6e), 0)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn player_skill(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x2b01a2 => mem.call(cpu, 0x149ead, 0x2b01a7),
        0x2b01a7 => {
            cpu.ecx = cpu.eax;
            cpu.eax = stack(cpu, mem, 4)?;
            mem.call(cpu, 0x2b01b5, 0x2b01b2)
        }
        _ => mem.ret(cpu, 4),
    }
}

fn clear_first(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.ecx;
    mem.u32(cpu.eax)?;
    mem.set_u32(cpu.eax, logic(cpu, 0))?;
    mem.ret(cpu, 0)
}

/// ECX the widget, `[esp+4]` passed to the text setters: places cell
/// `[widget+0x70]` in its list's grid.
fn player_setup(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x2afdbc => place_cell(cpu, mem),
        0x2afe83 => {
            cpu.ecx = local(cpu, -0xc);
            cpu.eax = cpu.esi;
            mem.call(cpu, 0x2bafa4, 0x2afe8d)
        }
        _ => {
            for (from, field) in [(-0xc, 0x20), (-8, 0x24)] {
                cpu.eax = mem.u32(local(cpu, from))?;
                mem.set_u32(cpu.esi.wrapping_add(field), cpu.eax)?;
            }
            placed(cpu, mem)
        }
    }
}

fn placed(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    unplaced(cpu, mem)
}

fn unplaced(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn place_cell(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    frame(cpu, mem)?;
    reserve(cpu, 0xc);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.ecx;
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x74))?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(8))?;
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        return unplaced(cpu, mem);
    }
    tag_data(cpu, mem)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = logic(cpu, 0);
    mem.set_u32(local(cpu, -8), cpu.eax)?;
    let grid = |mem: &Guest, cpu: &CpuAbi, offset: u32| mem.u8(cpu.ecx.wrapping_add(offset));
    cpu.eax = set_low(cpu.eax, grid(mem, cpu, 0x12)?);
    cpu.ebx = inc(cpu, cpu.ebx);
    cmp8(cpu, cpu.eax, cpu.ebx);
    // Both grid sizes are at least one, so neither division below can raise.
    let mut rows = 1;
    if cpu.eax as u8 as i8 > 1 {
        cpu.eax = cpu.eax as u8 as i8 as u32;
        rows = cpu.eax as i32;
    }
    mem.set_u32(local(cpu, -4), rows as u32)?;
    cpu.eax = set_low(cpu.eax, grid(mem, cpu, 0x13)?);
    cmp8(cpu, cpu.eax, cpu.ebx);
    if cpu.eax as u8 as i8 > 1 {
        cpu.ebx = cpu.eax as u8 as i8 as u32;
    }
    cpu.eax = grid(mem, cpu, 0x10)? as i8 as u32;
    sub_flags(cpu, cpu.eax, 0, 32);
    let by_rows = cpu.eax == 0;
    cpu.eax = mem.u32(cpu.esi.wrapping_add(0x70))?;
    push(cpu, mem, cpu.edi)?;
    let index = cpu.eax as i32;
    // EDI the column, EAX the row.
    if by_rows {
        let columns = cpu.ebx as i32;
        cpu.eax = (index / columns) as u32;
        cpu.edi = (index % columns) as u32;
        cpu.edx = cpu.edi;
    } else {
        cpu.edi = (index / rows) as u32;
        cpu.eax = (index % rows) as u32;
        cpu.edx = cpu.eax;
    }
    logic(cpu, cpu.edi);
    if cpu.edi as i32 >= 0 {
        cpu.edx = cpu.ebx.wrapping_sub(1);
        cmp(cpu, cpu.edx, cpu.edi);
        if (cpu.edx as i32) < cpu.edi as i32 {
            return placed(cpu, mem);
        }
        cpu.edx = cpu.edi;
    } else {
        cpu.edx = logic(cpu, 0);
    }
    cmp(cpu, cpu.edx, cpu.edi);
    if cpu.edx != cpu.edi {
        return placed(cpu, mem);
    }
    logic(cpu, cpu.eax);
    if cpu.eax as i32 >= 0 {
        cpu.edx = mem.u32(local(cpu, -4))?;
        cpu.edx = dec(cpu, cpu.edx);
        cmp(cpu, cpu.edx, cpu.eax);
        if (cpu.edx as i32) < cpu.eax as i32 {
            return placed(cpu, mem);
        }
        cpu.edx = cpu.eax;
    } else {
        cpu.edx = logic(cpu, 0);
    }
    cmp(cpu, cpu.edx, cpu.eax);
    if cpu.edx != cpu.eax {
        return placed(cpu, mem);
    }
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0xc))?;
    mem.set_u32(local(cpu, -4), cpu.edx)?;
    // The cell's position: the origin and spacing, plus the offset passed.
    let spacing_x = read_word(mem, cpu.ecx.wrapping_add(0x16))?;
    cpu.edx = mem.u32(local(cpu, 8))?;
    let x = spacing_x.wrapping_mul(cpu.edi as u16);
    let x = x.wrapping_add(read_word(mem, cpu.edx)?);
    cpu.ebx = cpu.ebx & 0xffff_0000 | u32::from(x);
    let data = mem.u32(local(cpu, -8))?;
    push(cpu, mem, data)?;
    add_word(cpu, mem, local(cpu, -4), x)?;
    let spacing_y = read_word(mem, cpu.ecx.wrapping_add(0x14))?;
    let y = spacing_y.wrapping_mul(cpu.eax as u16);
    let y = y.wrapping_add(read_word(mem, cpu.edx.wrapping_add(2))?);
    cpu.ecx = cpu.ecx & 0xffff_0000 | u32::from(y);
    push(cpu, mem, cpu.esi)?;
    add_word(cpu, mem, local(cpu, -2), y)?;
    cpu.edi = local(cpu, -4);
    mem.call(cpu, 0x2bacbc, 0x2afe83)
}

/// `[0x4e3b44][tag & 0xffff].data` for the datum in EAX.
fn tag_data(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.edx = mem.u32(0x4e_3b44)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    cpu.eax = shl(cpu, cpu.eax, 4);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(8))?;
    Ok(())
}

/// EBX the player cell, `[esp+4]` its widget: shows the cell's name,
/// emblem, score and rank in the widget's children.
fn player_information(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x2afeae => {
            frame(cpu, mem)?;
            reserve(cpu, 0x6c);
            cpu.eax = mem.u32(local(cpu, 8))?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x74))?;
            cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                leave(cpu, mem)?;
                return mem.ret(cpu, 4);
            }
            cpu.ecx = mem.u32(0x4e_3b44)?;
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            cpu.eax = shl(cpu, cpu.eax, 4);
            cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
            push(cpu, mem, cpu.esi)?;
            mem.set_u32(local(cpu, -0x14), cpu.eax)?;
            push(cpu, mem, cpu.edi)?;
            cell_field(cpu, mem, 0x2b016d, 0x2afee4)
        }
        0x2afee4 => {
            mem.set_u32(local(cpu, -8), cpu.eax)?;
            cell_field(cpu, mem, 0x2b014f, 0x2afeee)
        }
        0x2afeee => {
            cpu.edx = mem.u32(cpu.ebx)?;
            mem.set_u32(local(cpu, -0x20), cpu.eax)?;
            cpu.eax = cpu.edx;
            let emblem = cpu.eax & 2 != 0;
            cpu.ecx = cpu.ebx.wrapping_add(0x48);
            cpu.eax = if emblem { u32::MAX } else { 0 };
            cpu.eax = logic(cpu, cpu.eax & cpu.ecx);
            cpu.edi = cpu.eax;
            cpu.eax = cpu.ebx;
            mem.set_u32(local(cpu, -0xc), cpu.edi)?;
            mem.call(cpu, 0x2b015b, 0x2aff0e)
        }
        0x2aff0e => {
            // `shr edx, 4; and dl, 1; neg dl; sbb edx, edx`.
            let named = cpu.edx & 0x10 != 0;
            cpu.edx = if named { u32::MAX } else { 0 };
            mem.set_u32(local(cpu, -0x18), cpu.eax)?;
            cpu.eax = cpu.ebx.wrapping_add(8);
            cpu.edx = logic(cpu, cpu.edx & cpu.eax);
            cpu.eax = cpu.ebx;
            mem.set_u32(local(cpu, -0x1c), cpu.edx)?;
            mem.call(cpu, 0x2b0191, 0x2aff2a)
        }
        0x2aff2a => {
            mem.set_u8(local(cpu, -1), cpu.eax as u8)?;
            cell_field(cpu, mem, 0x2b01c7, 0x2aff34)
        }
        0x2aff34 => {
            mem.set_u32(local(cpu, -0x10), cpu.eax)?;
            cell_field(cpu, mem, 0x2b01da, 0x2aff3e)
        }
        0x2aff3e => {
            logic(cpu, cpu.edi);
            mem.set_u32(local(cpu, -0x24), cpu.eax)?;
            if cpu.edi != 0 {
                cell_field(cpu, mem, 0x2b0180, 0x2aff4c)
            } else {
                team_colour(cpu, mem)
            }
        }
        0x2aff4c => {
            cpu.esi = local(cpu, -0x6c);
            push(cpu, mem, cpu.eax)?;
            let team = mem.u32(local(cpu, -8))?;
            push(cpu, mem, team)?;
            mem.call(cpu, 0x7f790, 0x2aff58)
        }
        0x2aff83 => {
            cpu.esi = cpu.eax;
            cpu.edi = local(cpu, -0x6c);
            for _ in 0..3 {
                movsd(cpu, mem)?;
            }
            first_child(cpu, mem)
        }
        0x2aff58 => first_child(cpu, mem),
        0x2b0059 => {
            mem.set_u8(cpu.edi.wrapping_add(0x6e), 1)?;
            next_child(cpu, mem)
        }
        0x2b00bc => {
            let name = mem.u32(local(cpu, -0x20))?;
            set_text(cpu, mem, name)
        }
        0x2b00eb => {
            let name = mem.u32(local(cpu, -0x1c))?;
            set_text(cpu, mem, name)
        }
        0x2b00c6 | 0x2b00e2 => colour_child(cpu, mem),
        0x2b0101 => {
            for (from, to) in [(0x45_e19c, -0x38), (0x45_e198, -0x34)] {
                let value = mem.u32(from)?;
                load_ss(cpu, 0, value);
                store_ss(cpu, mem, 0, local(cpu, to))?;
            }
            mem.call(cpu, 0x131a00, 0x2b0120)
        }
        0x2b0120 => apply_colour(cpu, mem),
        // `0x2affcf` and `0x2b0044` finish a child.
        0x2b0044 => reload_child(cpu, mem),
        _ => next_child(cpu, mem),
    }
}

/// `mov eax, ebx; call` one of the cell's getters.
fn cell_field(cpu: &mut CpuAbi, mem: &mut Guest, getter: u32, resume: u32) -> Outcome {
    cpu.eax = cpu.ebx;
    mem.call(cpu, getter, resume)
}

/// The colour from the default at `[0x468710]`, or the team's.
fn team_colour(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, 4)?;
    cpu.eax = local(cpu, -0x6c);
    cpu.ecx = pop(cpu, mem)?;
    loop {
        cpu.esi = mem.u32(0x46_8710)?;
        cpu.edi = cpu.eax;
        movsd(cpu, mem)?;
        movsd(cpu, mem)?;
        cpu.eax = add(cpu, cpu.eax, 0xc);
        cpu.ecx = dec(cpu, cpu.ecx);
        movsd(cpu, mem)?;
        if cpu.ecx == 0 {
            break;
        }
    }
    let team = read_word(mem, local(cpu, -8))?;
    sub_flags(cpu, team.into(), 0xffff, 16);
    if team != 0xffff {
        let team = mem.u32(local(cpu, -8))?;
        push(cpu, mem, team)?;
        cpu.eax = local(cpu, -0x3c);
        return mem.call(cpu, 0x7f720, 0x2aff83);
    }
    first_child(cpu, mem)
}

fn first_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(local(cpu, 8))?;
    cpu.edi = mem.u32(cpu.eax.wrapping_add(0x14))?;
    cpu.edx = logic(cpu, 0);
    cmp(cpu, cpu.edi, cpu.edx);
    mem.set_u32(local(cpu, 8), cpu.edi)?;
    if cpu.edi == 0 {
        return information_done(cpu, mem);
    }
    child(cpu, mem)
}

fn information_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn reload_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = mem.u32(local(cpu, 8))?;
    next_child(cpu, mem)
}

fn next_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = mem.u32(cpu.edi.wrapping_add(0x18))?;
    cpu.edx = logic(cpu, 0);
    cmp(cpu, cpu.edi, cpu.edx);
    mem.set_u32(local(cpu, 8), cpu.edi)?;
    if cpu.edi == 0 {
        return information_done(cpu, mem);
    }
    cpu.edi = mem.u32(local(cpu, 8))?;
    child(cpu, mem)
}

/// Child EDI by its type: a bitmap, a text or a skill display.
fn child(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.eax = sub(cpu, cpu.eax, 6);
    if cpu.eax == 0 {
        return text_child(cpu, mem);
    }
    cpu.eax = dec(cpu, cpu.eax);
    cpu.eax = dec(cpu, cpu.eax);
    if cpu.eax == 0 {
        return bitmap_child(cpu, mem);
    }
    cpu.eax = dec(cpu, cpu.eax);
    if cpu.eax != 0 {
        return next_child(cpu, mem);
    }
    let emblem = mem.u32(local(cpu, -0xc))?;
    cmp(cpu, emblem, cpu.edx);
    if emblem == cpu.edx {
        return hide_child(cpu, mem);
    }
    push(cpu, mem, emblem)?;
    cpu.ecx = mem.u32(local(cpu, -0x10))?;
    cpu.edx = mem.u32(local(cpu, -8))?;
    cpu.eax = cpu.edi;
    mem.call(cpu, 0x2b12ca, 0x2affcf)
}

fn hide_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    mem.set_u8(cpu.edi.wrapping_add(0x6e), 0)?;
    next_child(cpu, mem)
}

/// The child's block in the widget tag, and the id it names; `None` when
/// the child has no block.
fn child_name(
    cpu: &mut CpuAbi,
    mem: &Guest,
    (blocks, size, name): (u32, u32, u32),
) -> Result<bool, GuestFault> {
    let index = read_word(mem, cpu.edi.wrapping_add(0xa))?;
    cpu.eax = cpu.eax & 0xffff_0000 | u32::from(index);
    sub_flags(cpu, index.into(), 0xffff, 16);
    if index == 0xffff {
        return Ok(false);
    }
    cpu.ecx = mem.u32(local(cpu, -0x14))?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(blocks))?;
    cpu.eax = index as i16 as u32;
    cpu.eax = imul(cpu, cpu.eax, size);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(name))?;
    Ok(true)
}

fn bitmap_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if !child_name(cpu, mem, (0x28, 0x38, 0x2c))? {
        return next_child(cpu, mem);
    }
    cmp(cpu, cpu.eax, 0x0900_069c);
    if cpu.eax == 0x0900_069c {
        cpu.edx = mem.u32(local(cpu, -0x10))?;
        sub_flags(cpu, cpu.edx & 0xffff, 0xffff, 16);
        if cpu.edx as u16 == 0xffff {
            return hide_child(cpu, mem);
        }
        cpu.ecx = cpu.edi;
        return mem.call(cpu, 0x2b0a14, 0x2b0059);
    }
    cmp(cpu, cpu.eax, 0x0e00_069b);
    if cpu.eax == 0x0e00_069b {
        return show_fake(cpu, mem);
    }
    cmp(cpu, cpu.eax, 0x1400_069a);
    if cpu.eax != 0x1400_069a {
        return next_child(cpu, mem);
    }
    let emblem = mem.u32(local(cpu, -0xc))?;
    cmp(cpu, emblem, cpu.edx);
    if emblem == cpu.edx {
        let team = read_word(mem, local(cpu, -8))?;
        sub_flags(cpu, team.into(), 0xffff, 16);
        if team == 0xffff {
            return hide_child(cpu, mem);
        }
    }
    cpu.eax = mem.u32(local(cpu, -0x24))?;
    cmp(cpu, cpu.eax, 1);
    if cpu.eax as i32 > 1 {
        cpu.edx = cpu.eax.wrapping_sub(1);
    }
    cpu.ecx = mem.u32(local(cpu, 8))?;
    cpu.edi = add(cpu, cpu.edi, 0x28);
    cpu.esi = local(cpu, -0x6c);
    for _ in 0..3 {
        movsd(cpu, mem)?;
    }
    mem.set_u8(cpu.ecx.wrapping_add(0x6e), 1)?;
    mem.call(cpu, 0x2b0a14, 0x2b0044)
}

/// Shows the child only for a fake player.
fn show_fake(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let fake = mem.u8(local(cpu, -1))?;
    cmp8(cpu, fake.into(), 0);
    cpu.eax = set_low(cpu.eax, u8::from(fake != 0));
    mem.set_u8(cpu.edi.wrapping_add(0x6e), cpu.eax as u8)?;
    next_child(cpu, mem)
}

fn text_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if !child_name(cpu, mem, (0x20, 0x2c, 0x24))? {
        return next_child(cpu, mem);
    }
    cmp(cpu, cpu.eax, 0x0b00_0698);
    if cpu.eax != 0x0b00_0698 {
        cmp(cpu, cpu.eax, 0x0e00_069b);
        return if cpu.eax == 0x0e00_069b {
            show_fake(cpu, mem)
        } else {
            next_child(cpu, mem)
        };
    }
    let string = mem.u32(local(cpu, -0x18))?;
    cmp(cpu, string, u32::MAX);
    if string != u32::MAX {
        push(cpu, mem, string)?;
        return mem.call(cpu, 0x253b1a, 0x2b00e2);
    }
    let gamertag = mem.u32(local(cpu, -0x1c))?;
    cmp(cpu, gamertag, cpu.edx);
    if gamertag != cpu.edx {
        return method(cpu, mem, cpu.edi, 0x3c, 0x2b00eb);
    }
    let name = mem.u32(local(cpu, -0x20))?;
    cmp(cpu, name, cpu.edx);
    if name == cpu.edx {
        return hide_child(cpu, mem);
    }
    method(cpu, mem, cpu.edi, 0x3c, 0x2b00bc)
}

/// `push name; call [eax->vtable + 4]` on the text object returned.
fn set_text(cpu: &mut CpuAbi, mem: &mut Guest, name: u32) -> Outcome {
    push(cpu, mem, name)?;
    cpu.edx = mem.u32(cpu.eax)?;
    cpu.ecx = cpu.eax;
    virtual_call(cpu, mem, cpu.edx, 4, 0x2b00c6)
}

/// The text colour: the cell's own, or a tint of the team's.
fn colour_child(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.ebx)?;
    cpu.eax = shr(cpu, cpu.eax, 9);
    let own = !zero8(cpu, cpu.eax & 1);
    cpu.edi = local(cpu, -0x30);
    if own {
        cpu.esi = cpu.ebx.wrapping_add(0x68);
        for _ in 0..3 {
            movsd(cpu, mem)?;
        }
        return apply_colour(cpu, mem);
    }
    cpu.esi = local(cpu, -0x6c);
    movsd(cpu, mem)?;
    movsd(cpu, mem)?;
    cpu.edx = local(cpu, -0x3c);
    cpu.ecx = local(cpu, -0x30);
    movsd(cpu, mem)?;
    mem.call(cpu, 0x1318d0, 0x2b0101)
}

fn apply_colour(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(local(cpu, 8))?;
    cpu.edi = cpu.eax.wrapping_add(0x28);
    cpu.esi = local(cpu, -0x30);
    for _ in 0..3 {
        movsd(cpu, mem)?;
    }
    mem.set_u8(cpu.eax.wrapping_add(0x6e), 1)?;
    reload_child(cpu, mem)
}

// Instruction helpers. Each leaves the flags its x86 form leaves.

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

fn set_flags(cpu: &mut CpuAbi, mask: u32, value: u32, defined: u32) {
    cpu.eflags = (cpu.eflags & !mask) | value;
    cpu.eflags_defined = (cpu.eflags_defined & !mask) | defined;
}

fn result_flags(result: u32, sign: u32) -> u32 {
    u32::from(result == 0) * ZF
        + u32::from(result & sign != 0) * SF
        + u32::from((result as u8).count_ones() % 2 == 0) * PF
}

/// `inc`/`dec`: every status flag but CF, which keeps its value.
fn step_flags(cpu: &mut CpuAbi, a: u32, result: u32, overflow: bool) {
    let flags = result_flags(result, 1 << 31) | ((a ^ 1 ^ result) & AF) | u32::from(overflow) * OF;
    set_flags(cpu, STATUS & !CF, flags, STATUS & !CF);
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_add(1);
    step_flags(cpu, a, result, a == 0x7fff_ffff);
    result
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_sub(1);
    step_flags(cpu, a, result, a == 0x8000_0000);
    result
}

/// `imul r, imm`: CF and OF say whether the signed product was cut; the
/// other status flags are undefined, and zero.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    set_flags(cpu, STATUS, u32::from(cut) * (CF | OF), CF | OF);
    product as u32
}

/// `shl r, count` by 2 to 31: OF and AF are undefined, and zero.
fn shl(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let result = a << count;
    let carry = (a >> (32 - count)) & 1;
    let flags = result_flags(result, 1 << 31) | carry * CF;
    set_flags(cpu, STATUS, flags, CF | PF | ZF | SF);
    result
}

/// `shr r, count` by 2 to 31: OF and AF are undefined, and zero.
fn shr(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let result = a >> count;
    let carry = (a >> (count - 1)) & 1;
    let flags = result_flags(result, 1 << 31) | carry * CF;
    set_flags(cpu, STATUS, flags, CF | PF | ZF | SF);
    result
}

fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn sub(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    sub_flags(cpu, a, b, 32);
    a.wrapping_sub(b)
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// `cmp al, bl` and the like.
fn cmp8(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a & 0xff, b & 0xff, 8);
}

/// `test r8, r8` of the low byte: whether it is zero, sign from bit 7.
fn zero8(cpu: &mut CpuAbi, value: u32) -> bool {
    logic_flags(cpu, value as u8 as i8 as u32);
    value as u8 == 0
}

/// `test r16, r16`.
fn zero16(cpu: &mut CpuAbi, value: u16) {
    logic_flags(cpu, value as i16 as u32);
}

fn set_low(value: u32, byte: u8) -> u32 {
    (value & !0xff) | u32::from(byte)
}

fn read_word(mem: &Guest, at: u32) -> Result<u16, GuestFault> {
    Ok(u16::from_le_bytes(mem.read(at)?))
}

fn move_cx(cpu: &mut CpuAbi, mem: &Guest, at: u32) -> Result<(), GuestFault> {
    cpu.ecx = cpu.ecx & 0xffff_0000 | u32::from(read_word(mem, at)?);
    Ok(())
}

fn move_dx(cpu: &mut CpuAbi, mem: &Guest, at: u32) -> Result<(), GuestFault> {
    cpu.edx = cpu.edx & 0xffff_0000 | u32::from(read_word(mem, at)?);
    Ok(())
}

/// `or dword [at], value`.
fn or_dword(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, value: u32) -> Result<(), GuestFault> {
    let result = mem.u32(at)? | value;
    mem.set_u32(at, result)?;
    logic_flags(cpu, result);
    Ok(())
}

/// `or word [at], value`.
fn or_word(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, value: u16) -> Result<(), GuestFault> {
    let result = read_word(mem, at)? | value;
    mem.write(at, result.to_le_bytes())?;
    zero16(cpu, result);
    Ok(())
}

/// `add word [at], value`.
fn add_word(cpu: &mut CpuAbi, mem: &mut Guest, at: u32, value: u16) -> Result<(), GuestFault> {
    let a = read_word(mem, at)?;
    let (result, carry) = a.overflowing_add(value);
    mem.write(at, result.to_le_bytes())?;
    let overflow = (a ^ result) & (value ^ result) & 0x8000 != 0;
    let flags = result_flags(result.into(), 1 << 15)
        | u32::from((a ^ value ^ result) & 0x10)
        | u32::from(carry) * CF
        | u32::from(overflow) * OF;
    set_flags(cpu, STATUS, flags, STATUS);
    Ok(())
}

/// `push ebp; mov ebp, esp`.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    Ok(())
}

/// `sub esp, size`.
fn reserve(cpu: &mut CpuAbi, size: u32) {
    cpu.esp = sub(cpu, cpu.esp, size);
}

fn leave(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    Ok(())
}

/// The stack slot `offset` bytes from EBP.
fn local(cpu: &CpuAbi, offset: i32) -> u32 {
    cpu.ebp.wrapping_add_signed(offset)
}

/// The argument or other dword `offset` bytes above ESP.
fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(offset))
}

/// `call [table + slot]`.
fn virtual_call(cpu: &mut CpuAbi, mem: &mut Guest, table: u32, slot: u32, resume: u32) -> Outcome {
    let target = mem.u32(table.wrapping_add(slot))?;
    mem.call(cpu, target, resume)
}

/// The step the direction flag gives a dword string instruction.
fn step(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & (1 << 10) != 0 {
        4u32.wrapping_neg()
    } else {
        4
    }
}

fn stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.set_u32(cpu.edi, cpu.eax)?;
    cpu.edi = cpu.edi.wrapping_add(step(cpu));
    Ok(())
}

fn movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let value = mem.u32(cpu.esi)?;
    mem.set_u32(cpu.edi, value)?;
    cpu.esi = cpu.esi.wrapping_add(step(cpu));
    cpu.edi = cpu.edi.wrapping_add(step(cpu));
    Ok(())
}

fn low_ss(cpu: &CpuAbi, register: usize) -> u32 {
    let [a, b, c, d, ..] = cpu.xmm[register];
    u32::from_le_bytes([a, b, c, d])
}

/// `movss` from memory: the upper lanes are cleared.
fn load_ss(cpu: &mut CpuAbi, register: usize, value: u32) {
    cpu.xmm[register] = u128::from(value).to_le_bytes();
}

/// `movss` to memory.
fn store_ss(cpu: &CpuAbi, mem: &mut Guest, register: usize, at: u32) -> Result<(), GuestFault> {
    mem.set_u32(at, low_ss(cpu, register))
}

/// A scalar SSE instruction at `pc`, with the results, MXCSR flags and
/// #XM of the reference semantics.
fn sse(cpu: &mut CpuAbi, pc: u32, op: SseOp, register: usize, source: u32) -> Result<(), Trap> {
    let args = [u128::from_le_bytes(cpu.xmm[register]), source.into()];
    let code = ShimEvent::SIMD_EXCEPTION;
    let result =
        ir::interp::sse_op(&mut cpu.mxcsr, op, &args).map_err(|_| Trap::Raised { pc, code })?;
    cpu.xmm[register] = result.to_le_bytes();
    Ok(())
}

/// Guest operands of the two x87 instructions in projected_bounds.
struct DepthMemory<'a>(&'a mut Guest, Option<GuestFault>);

impl recomp::x87::Mem for DepthMemory<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.0.read_bytes(addr, buf, 1).map_err(|fault| {
            self.1 = Some(fault);
            addr
        })
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), u32> {
        self.0.write_bytes(addr, data, 1).map_err(|fault| {
            self.1 = Some(fault);
            addr
        })
    }
}

/// `FLD [EBP-4]` and `FSTP [ESP]` straddle the four SSE additions. Each commits
/// independently, including its last-instruction record.
fn depth_access(cpu: &mut CpuAbi, mem: &mut Guest, pc: u32) -> Result<(), Trap> {
    let (bytes, addr) = match pc {
        0x22_eacc => ([0xd9, 0x45, 0xfc], local(cpu, -4)),
        0x22_eb03 => ([0xd9, 0x1c, 0x24], cpu.esp),
        _ => unreachable!(),
    };
    // A pending #MF precedes even a fault reading the depth.
    if cpu.x87.status & ir::x87::SW_ES != 0 {
        return Err(Trap::Raised {
            pc,
            code: ShimEvent::FP_ERROR,
        });
    }
    let ins = Decoder::with_ip(32, &bytes, pc.into(), DecoderOptions::NONE).decode();
    let mut state = lifted::cpu::to_interp(cpu);
    let mut io = DepthMemory(mem, None);
    if recomp::x87::exec(&mut state, &mut io, &ins).is_err() {
        return Err(match io.1 {
            Some(fault) => Trap::Memory(fault),
            None => Trap::Raised {
                pc,
                code: ShimEvent::UNMODELLED,
            },
        });
    }
    cpu.x87 = lifted::cpu::from_interp(&state).x87;
    cpu.x87.instruction_pointer = pc;
    cpu.x87.instruction_selector = ir::x87::GUEST_CS;
    cpu.x87.opcode = 0x100 | u16::from(bytes[1]);
    cpu.x87.data_pointer = addr;
    cpu.x87.data_selector = ir::x87::GUEST_DS;
    Ok(())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown UI widget method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate UI widget method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected UI widget method at {entry:#x}"
        );
        register(dispatch, site);
    }
    Ok(())
}

fn register(dispatch: &mut Dispatch, site: &'static Site) {
    let (entry, run) = (site.entry, site.run);
    dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
        let outcome = run(entry, cpu, &mut ctx.memory());
        finish(cpu, ctx, outcome)
    });
    if !site.resumes.is_empty() {
        dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
            let outcome = run(pc, cpu, &mut ctx.memory());
            finish(cpu, ctx, outcome)
        });
    }
    dispatch.mark_context_only(entry);
}

#[cfg(test)]
mod tests;
