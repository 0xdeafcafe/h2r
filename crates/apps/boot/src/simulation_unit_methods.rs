//! Lifecycle, description and event application methods of the unit and
//! projectile simulation entities as native Rust. Registers, flags, the guest
//! stack and memory follow the guest ABI. The dispatcher selects each
//! object, player and event callee at the original call site.
//! See docs/recompiler/emit/lift-pruning.md.
//!
//! The shared simulation ABI delivers floating-point exceptions at the
//! faulting SIMD or waiting x87 instruction.

use crate::callback_abi::{fnv64, imul, pop, push};
use crate::simulation_abi::{
    Step, above, add, clear_low, cmp, cmp8, cmp16, dec, describe, describe_creation, finish, inc,
    load, local, logic, logic8, release, reserve, set_low, set_low_word, set_word, shl, shr, store,
    succeed, word, x87,
};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:simulation-unit-methods";
pub(crate) const NAME: &str = "Simulation unit methods";

/// The object header table: 12-byte entries from the pointer at `+0x44`, the
/// type byte at `+3` and the object at `+8`.
const OBJECTS: u32 = 0x4e_0300;
/// The loaded tags: 16-byte entries, the definition at `+8`.
const TAGS: u32 = 0x4e_3b44;
const PLAYERS: u32 = 0x4e_8c24;
/// The root of the pool whose 32-byte records `create_projectile` follows.
const ATTACHMENTS: u32 = 0x4c_f77c;
const TAG_PROJECTILE: u32 = 0x7072_6f6a;
const NONE: u32 = u32::MAX;

/// Each retained callee with the bytes of arguments it pops.
const CALLEES: [(u32, u32); 30] = [
    (0x07_efa0, 0),
    (0x09_9640, 0),
    (0x0a_58d0, 0),
    (0x0a_5bd0, 0),
    (0x0a_5d90, 4),
    (0x0a_6430, 4),
    (0x0a_6810, 0),
    (0x0a_6900, 0),
    (0x0a_73b0, 4),
    (0x0a_a4d0, 0x14),
    (0x0a_a7c0, 0),
    (0x0b_7930, 0xc),
    (0x0b_7b40, 4),
    (0x0b_9b90, 4),
    (0x0c_92c0, 0x14),
    (0x0c_cff0, 4),
    (0x0e_68c0, 4),
    (0x0e_6900, 0),
    (0x0f_47d0, 0),
    (0x0f_8db0, 0),
    (0x0f_cbc0, 8),
    (0x0f_cdd0, 4),
    (0x0f_cea0, 0x14),
    (0x0f_d0e0, 0x28),
    (0x0f_d560, 0x10),
    (0x11_c9c0, 0),
    (0x12_2c10, 0),
    (0x15_f330, 0),
    (0x19_57d0, 0),
    (0x19_59c0, 4),
];

/// A body, entered at its entry or at one of its resumes.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Step;

#[derive(Clone, Copy)]
enum Body {
    Code(Run),
    /// The event description around virtual method `+0x1c`, with its format.
    Describe(u32),
    /// The creation description of an effect, with its format.
    Creation(u32),
}

struct Site {
    entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    len: usize,
    hash: u64,
    body: Body,
    resumes: &'static [u32],
}

impl Site {
    fn run(&self, pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
        match self.body {
            Body::Code(run) => run(pc, cpu, mem),
            Body::Describe(format) => describe(pc - self.entry, self.entry, format, cpu, mem),
            Body::Creation(format) => {
                describe_creation(pc - self.entry, self.entry, format, cpu, mem)
            }
        }
    }
}

const fn site(entry: u32, len: usize, hash: u64, body: Body, resumes: &'static [u32]) -> Site {
    Site {
        entry,
        len,
        hash,
        body,
        resumes,
    }
}

use Body::{Code, Creation, Describe};

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x09_d250, 43, 0xf58a_d32a_a903_8fe4, Code(required_to_join), &[]),
    site(0x09_d280, 211, 0xf321_363f_3628_d0b1, Code(unit_creation_data), &[]),
    site(0x09_d360, 228, 0x9daa_8532_3ce7_c372, Code(unit_baseline), &[0x09_d384]),
    site(0x09_d890, 190, 0x2972_a515_6309_5947, Code(create_unit), &[
        0x09_d8b5, 0x09_d8cb, 0x09_d8db, 0x09_d909, 0x09_d915, 0x09_d940,
    ]),
    site(0x09_dc90, 58, 0x38e2_3a94_92b0_f464, Code(promote), &[]),
    site(0x09_dd00, 105, 0xea43_f248_bfb0_a3f5, Creation(0x45_1f40), &[0x09_dd3e, 0x09_dd60]),
    site(0x09_de20, 115, 0x0cb6_966d_6d85_c378, Code(decode_unit_creation), &[
        0x09_de3a, 0x09_de46, 0x09_de4f, 0x09_de5a,
    ]),
    site(0x09_dea0, 98, 0x34dd_0e84_7509_0a1c, Code(rotate_unit), &[]),
    site(0x09_df10, 174, 0x5018_aac3_09c0_e75d, Code(unit_update_bits), &[0x09_df24]),
    site(0x09_ebf0, 54, 0xe8b8_9741_93e8_f5c1, Describe(0x45_1e58), &[0x09_ec06, 0x09_ec1e]),
    site(0x09_ec50, 356, 0x24ee_0e44_de50_f7b2, Code(enter_seat), &[
        0x09_ec67, 0x09_ec71, 0x09_ed53, 0x09_ed98,
    ]),
    site(0x09_ede0, 54, 0x38df_1f56_0e57_e91f, Describe(0x45_1e20), &[0x09_edf6, 0x09_ee0e]),
    site(0x09_ee20, 197, 0x5486_65d9_f96e_cc1a, Code(exit_seat), &[
        0x09_ee35, 0x09_ee3f, 0x09_eecb,
    ]),
    site(0x09_ef10, 54, 0xb124_c0a3_40f0_a04f, Describe(0x45_1de8), &[0x09_ef26, 0x09_ef3e]),
    site(0x09_f1b0, 54, 0x6019_a9a6_40fa_d1bc, Describe(0x45_1da8), &[0x09_f1c6, 0x09_f1de]),
    site(0x09_f270, 185, 0xcd9e_086b_3eb6_a9a2, Code(apply_unit_word), &[0x09_f281, 0x09_f30b]),
    site(0x09_f360, 54, 0x5828_0e71_08af_4bdb, Describe(0x45_1d68), &[0x09_f376, 0x09_f38e]),
    site(0x09_f460, 239, 0xcadc_5256_59c5_509b, Code(apply_unit_vectors), &[0x09_f471, 0x09_f531]),
    site(0x09_f580, 54, 0x24fc_91d1_1e95_61e9, Describe(0x45_1d30), &[0x09_f596, 0x09_f5ae]),
    site(0x09_fa00, 54, 0xb6c3_e594_1eb0_6a41, Describe(0x45_1cf4), &[0x09_fa16, 0x09_fa2e]),
    site(0x09_fac0, 204, 0x0d30_7d79_d276_3e02, Code(apply_unit_source), &[
        0x09_fad0, 0x09_fada, 0x09_fb82,
    ]),
    site(0x09_fbb0, 54, 0xc54a_e253_b423_04ab, Describe(0x45_1cc4), &[0x09_fbc6, 0x09_fbde]),
    site(0x09_fbf0, 230, 0x271d_9844_7d78_6f72, Code(apply_unit_pair), &[
        0x09_fc03, 0x09_fc0d, 0x09_fca9,
    ]),
    site(0x09_fd00, 54, 0x49b7_8fec_e806_9adc, Describe(0x45_1c94), &[0x09_fd16, 0x09_fd2e]),
    site(0x09_fdb0, 111, 0xc8de_22ca_92c4_c33d, Code(apply_unit_count), &[0x09_fdbe, 0x09_fe15]),
    site(0x09_fe40, 41, 0x6738_68d4_40f8_defa, Code(event_bits_by_kind), &[]),
    site(0x09_fe70, 54, 0x6e4e_9c23_dfea_5369, Describe(0x45_1c68), &[0x09_fe86, 0x09_fe9e]),
    site(0x0a_0b00, 210, 0x47dd_a9de_ccd0_a338, Code(projectile_creation_data), &[]),
    site(0x0a_0c50, 372, 0x102c_6a69_4469_d768, Code(create_projectile), &[
        0x0a_0c7c, 0x0a_0cf0, 0x0a_0cfc, 0x0a_0d96,
    ]),
    site(0x0a_0dd0, 51, 0x7d20_0d02_4cdc_bec5, Code(delete_projectile), &[]),
    site(0x0a_0e10, 59, 0x2259_8bc4_abdd_19e6, Code(update_projectile), &[0x0a_0e33, 0x0a_0e44]),
    site(0x0a_0e50, 54, 0x43d8_6316_cbee_7d77, Code(can_create_projectile), &[0x0a_0e77]),
    site(0x0a_0e90, 75, 0x85da_36c8_37c3_0c59, Code(creation_bits), &[]),
    site(0x0a_0ee0, 105, 0x05d8_cad6_1763_6aa4, Creation(0x45_2410), &[0x0a_0f1e, 0x0a_0f40]),
    site(0x0a_11f0, 92, 0x669e_582d_5521_c237, Code(rotate_projectile), &[]),
    site(0x0a_13d0, 54, 0xfb4b_25dd_25f4_3ad4, Describe(0x45_23d4), &[0x0a_13e6, 0x0a_13fe]),
    site(0x0a_1520, 147, 0x029d_908f_a85d_e03c, Code(apply_attach), &[
        0x0a_1530, 0x0a_153a, 0x0a_15ab,
    ]),
    site(0x0a_15e0, 32, 0x9f53_2b33_fe71_d7a9, Code(event_bits_by_flag), &[]),
    site(0x0a_1600, 40, 0xa88e_62ad_73e7_23a6, Code(relevance), &[0x0a_161a]),
    site(0x0a_1630, 54, 0x3db3_bad0_e797_b6a6, Describe(0x45_239c), &[0x0a_1646, 0x0a_165e]),
    site(0x0a_17d0, 135, 0x95e2_0c36_e89a_e20c, Code(apply_projectile_parts), &[
        0x0a_17ef, 0x0a_1816, 0x0a_182d, 0x0a_1851,
    ]),
    site(0x0a_1880, 54, 0xc0bf_7f15_a475_a520, Describe(0x45_2354), &[0x0a_1896, 0x0a_18ae]),
    site(0x0a_1a80, 119, 0x7590_5112_6a48_7d7f, Code(apply_detonation), &[0x0a_1a97, 0x0a_1af1]),
    site(0x0a_1b60, 54, 0xf93b_733f_5c5a_ed65, Describe(0x45_2300), &[0x0a_1b76, 0x0a_1b8e]),
    site(0x0a_1df0, 144, 0xdfdc_0db2_2064_ec2e, Code(apply_impact), &[
        0x0a_1dfc, 0x0a_1e1a, 0x0a_1e79,
    ]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The direct callees the lift must keep. Virtual calls take their targets
/// from guest memory.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES.iter().map(|&(target, _)| target)
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown simulation unit method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate simulation unit method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected simulation unit method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            let step = site.run(entry, cpu, &mut ctx.memory());
            finish(cpu, ctx, step)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                let step = site.run(pc, cpu, &mut ctx.memory());
                finish(cpu, ctx, step)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

fn event_bits_by_kind(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.ecx = mem.u32(local(cpu, 4))?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x18))?;
    let kind = word(mem, cpu.edx)?;
    cmp16(cpu, kind, 1);
    cpu.eax = 0xc;
    let out = mem.u32(local(cpu, 0xc))?;
    if kind == 1 {
        (cpu.ecx, cpu.eax) = (out, 0x1c);
    } else {
        cpu.edx = out;
    }
    mem.set_u32(out, cpu.eax)?;
    mem.ret(cpu, 0xc)
}

fn event_bits_by_flag(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(local(cpu, 4))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x18))?;
    cpu.ecx = mem.u32(local(cpu, 0xc))?;
    mem.set_u32(cpu.ecx, 0x3e)?;
    let flags = mem.u8(cpu.eax.wrapping_add(0x1c))?;
    logic8(cpu, flags & 4);
    if flags & 4 != 0 {
        mem.set_u32(cpu.ecx, 0x5b)?;
    }
    mem.ret(cpu, 0xc)
}

// Lifecycle.

fn required_to_join(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(local(cpu, 4))?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    object_in_edx(cpu, mem)?;
    let byte = mem.u8(cpu.eax.wrapping_add(0x10a))?;
    cpu.eax = u32::from(!(byte >> 2));
    cpu.eax = logic(cpu, cpu.eax & 1);
    mem.ret(cpu, 4)
}

/// `and eax, 0xffff; lea eax, [eax+eax*2]; mov eax, [edx+eax*4+8]`: the
/// object of the handle in EAX, from the headers in EDX.
fn object_in_edx(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    cpu.eax = cpu.eax.wrapping_mul(3);
    cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.eax * 4 + 8))?;
    Ok(())
}

/// The creation fields both entity kinds share, from the object in ECX to
/// the record in EAX.
fn common_creation_data(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.edx = mem.u32(cpu.ecx)?;
    mem.set_u32(cpu.eax.wrapping_add(4), cpu.edx)?;
    cpu.edx = word(mem, cpu.ecx.wrapping_add(0x1a))? as i16 as u32;
    mem.set_u32(cpu.eax, cpu.edx)?;
    let byte = mem.u8(cpu.ecx.wrapping_add(0xaf))?;
    set_low(&mut cpu.edx, byte);
    mem.set_u8(cpu.eax.wrapping_add(8), byte)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x24))?;
    mem.set_u32(cpu.eax.wrapping_add(0xc), cpu.ecx)
}

fn unit_creation_data(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(local(cpu, 4))?;
    cpu.edx = mem.u32(OBJECTS)?;
    push(cpu, mem, cpu.ebx)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    cpu.ecx = cpu.eax.wrapping_mul(3);
    cpu.eax = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = shl(cpu, cpu.ecx, 2);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
    cpu.eax = mem.u32(local(cpu, 0x14))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = logic(cpu, 0);
    cpu.ebx = cpu.eax;
    for offset in (0..=0x20).step_by(4) {
        mem.set_u32(cpu.ebx.wrapping_add(offset), 0)?;
    }
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.ecx).wrapping_add(8))?;
    common_creation_data(cpu, mem)?;
    cpu.ecx = logic(cpu, 0);
    cpu.edx = cpu.eax.wrapping_add(0x10);
    cpu.edi = cpu.edx;
    for offset in [0, 4, 8, 0xc] {
        mem.set_u32(cpu.edi.wrapping_add(offset), cpu.ecx)?;
    }
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x13c))?;
    cmp(cpu, cpu.ecx, NONE);
    if cpu.ecx != NONE {
        cpu.edi = mem.u32(PLAYERS)?;
        cpu.edi = mem.u32(cpu.edi.wrapping_add(0x44))?;
        cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
        cpu.ecx = imul(cpu, cpu.ecx, 0x21c);
        cpu.ecx = cpu.ecx.wrapping_add(cpu.edi).wrapping_add(0x84);
        for offset in [0, 4, 8] {
            cpu.edi = mem.u32(cpu.ecx.wrapping_add(offset))?;
            mem.set_u32(cpu.edx.wrapping_add(offset), cpu.edi)?;
        }
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0xc))?;
        cpu.edi = pop(cpu, mem)?;
        mem.set_u32(cpu.edx.wrapping_add(0xc), cpu.ecx)?;
        let team = word(mem, cpu.esi.wrapping_add(0x138))?;
        set_low_word(&mut cpu.edx, team);
        cpu.esi = pop(cpu, mem)?;
        set_word(mem, cpu.eax.wrapping_add(0x20), team)?;
    } else {
        let team = word(mem, cpu.esi.wrapping_add(0x138))?;
        set_low_word(&mut cpu.ecx, team);
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        set_word(mem, cpu.eax.wrapping_add(0x20), team)?;
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

fn dword_step(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    }
}

fn unit_baseline(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_d360 {
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.ebx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(local(cpu, 0x1c))?;
        push(cpu, mem, cpu.edi)?;
        mem.set_u32(local(cpu, 0xc), cpu.ecx)?;
        cpu.eax = logic(cpu, 0);
        cpu.ecx = 0x3e;
        cpu.edi = cpu.esi;
        let step = dword_step(cpu);
        while cpu.ecx != 0 {
            mem.set_u32(cpu.edi, cpu.eax)?;
            cpu.edi = cpu.edi.wrapping_add(step);
            cpu.ecx -= 1;
        }
        cpu.edi = mem.u32(local(cpu, 0x18))?;
        cpu.eax = cpu.edi;
        clear_low(cpu, |c| &mut c.ebx);
        return mem.call(cpu, 0x0a_5bd0, 0x09_d384);
    }
    logic8(cpu, cpu.eax as u8);
    if cpu.eax as u8 == 0 {
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        set_low(&mut cpu.eax, cpu.ebx as u8);
    } else {
        fill_unit_baseline(cpu, mem)?;
        cpu.edi = pop(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
        set_low(&mut cpu.eax, 1);
    }
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

/// The baseline at ESI for the creation data at EDI.
fn fill_unit_baseline(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let state = cpu.esi;
    cpu.eax = state.wrapping_add(0xc);
    cpu.ebx = mem.u32(cpu.eax)?;
    cpu.edx = state.wrapping_add(0x9c);
    mem.set_u32(cpu.edx, cpu.ebx)?;
    cpu.ebx = mem.u32(cpu.eax.wrapping_add(4))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    cpu.ecx = logic(cpu, NONE);
    mem.set_u32(cpu.edx.wrapping_add(4), cpu.ebx)?;
    mem.set_u32(cpu.edx.wrapping_add(8), cpu.eax)?;
    set_word(mem, state.wrapping_add(0x90), 0xffff)?;
    set_word(mem, state.wrapping_add(0x92), 0xffff)?;
    mem.set_u32(state.wrapping_add(0x94), NONE)?;
    set_word(mem, state.wrapping_add(0x98), 0xffff)?;
    set_word(mem, state.wrapping_add(0xa8), 0xffff)?;
    mem.set_u8(state.wrapping_add(0xaa), 0xff)?;
    mem.set_u8(state.wrapping_add(0xab), 0xff)?;
    cpu.eax = state.wrapping_add(0xb0);
    cpu.edx = 4;
    while cpu.edx != 0 {
        mem.set_u32(cpu.eax.wrapping_sub(4), cpu.ecx)?;
        set_word(mem, cpu.eax, cpu.ecx as u16)?;
        cpu.eax = add(cpu, cpu.eax, 0x10);
        cpu.edx = dec(cpu, cpu.edx);
    }
    cpu.eax = mem.u32(cpu.edi.wrapping_add(4))?;
    cmp(cpu, cpu.eax, cpu.ecx);
    if cpu.eax == cpu.ecx {
        return Ok(());
    }
    cpu.ecx = mem.u32(TAGS)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    cpu.eax = shl(cpu, cpu.eax, 4);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
    let count = word(mem, cpu.eax.wrapping_add(0x1b4))?;
    set_low_word(&mut cpu.ecx, count);
    logic(cpu, count as i16 as u32);
    if (count as i16) < 0 {
        return Ok(());
    }
    cmp16(cpu, count, 2);
    if count as i16 >= 2 {
        return Ok(());
    }
    let value = word(mem, cpu.eax.wrapping_add(0x1b6))?;
    cmp16(cpu, value, 0);
    if (value as i16) < 0 {
        return Ok(());
    }
    let byte = mem.u8(cpu.eax.wrapping_add(0x1b6))?;
    set_low(&mut cpu.eax, byte);
    cpu.edx = count as i16 as u32;
    mem.set_u8(cpu.edx.wrapping_add(state).wrapping_add(0xec), byte)
}

fn create_unit(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_d890 => {
            reserve(cpu, 0xf8);
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(local(cpu, 0x104))?;
            cpu.eax = mem.u32(cpu.ebx.wrapping_add(4))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            push(cpu, mem, 0)?;
            push(cpu, mem, NONE)?;
            push(cpu, mem, cpu.eax)?;
            cpu.esi = local(cpu, 0x4c);
            mem.set_u32(local(cpu, 0x18), cpu.ecx)?;
            mem.call(cpu, 0x0b_7930, 0x09_d8b5)
        }
        0x09_d8b5 => {
            cpu.ecx = mem.u32(local(cpu, 0x118))?;
            cpu.edi = mem.u32(local(cpu, 0x110))?;
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = cpu.esi;
            mem.call(cpu, 0x0a_5d90, 0x09_d8cb)
        }
        0x09_d8cb => {
            let value = word(mem, cpu.ebx.wrapping_add(0x20))?;
            set_low_word(&mut cpu.ecx, value);
            cpu.eax = cpu.ebx.wrapping_add(0x10);
            cpu.esi = local(cpu, 0x10);
            mem.call(cpu, 0x15_f330, 0x09_d8db)
        }
        0x09_d8db => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                cpu.eax = mem.u32(local(cpu, 0xb4))?;
                cpu.eax = logic(cpu, cpu.eax | 0xf);
                cpu.ecx = 0xc;
                cpu.edi = local(cpu, 0xb8);
                mem.set_u32(local(cpu, 0xb4), cpu.eax)?;
                let step = dword_step(cpu);
                while cpu.ecx != 0 {
                    let value = mem.u32(cpu.esi)?;
                    mem.set_u32(cpu.edi, value)?;
                    cpu.esi = cpu.esi.wrapping_add(step);
                    cpu.edi = cpu.edi.wrapping_add(step);
                    cpu.ecx -= 1;
                }
            }
            let named = mem.u32(cpu.ebx)?;
            cmp(cpu, named, NONE);
            if named != NONE {
                push(cpu, mem, cpu.ebx)?;
                mem.call(cpu, 0x0a_73b0, 0x09_d909)
            } else {
                cpu.edx = local(cpu, 0x40);
                push(cpu, mem, cpu.edx)?;
                mem.call(cpu, 0x0b_7b40, 0x09_d915)
            }
        }
        0x09_d909 | 0x09_d915 => {
            cpu.esi = cpu.eax;
            cmp(cpu, cpu.esi, NONE);
            if cpu.esi == NONE {
                return leave_create_unit(cpu, mem);
            }
            cpu.ecx = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
            let byte = mem.u8(cpu.ebx.wrapping_add(8))?;
            set_low(&mut cpu.ecx, byte);
            object_in_edx(cpu, mem)?;
            push(cpu, mem, cpu.esi)?;
            mem.set_u8(cpu.eax.wrapping_add(0xaf), byte)?;
            mem.call(cpu, 0x0c_cff0, 0x09_d940)
        }
        _ => {
            cpu.eax = cpu.esi;
            leave_create_unit(cpu, mem)
        }
    }
}

fn leave_create_unit(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0xf8);
    mem.ret(cpu, 0x14)
}

fn promote(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(local(cpu, 4))?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    object_in_edx(cpu, mem)?;
    cpu.ecx = logic(cpu, NONE);
    mem.set_u32(cpu.eax.wrapping_add(0x2a0), cpu.ecx)?;
    set_word(mem, cpu.eax.wrapping_add(0x2a4), 0xffff)?;
    mem.set_u32(cpu.eax.wrapping_add(0x2a8), cpu.ecx)?;
    mem.set_u32(cpu.eax.wrapping_add(0x2ac), cpu.ecx)?;
    succeed(cpu, mem, 4)
}

fn decode_unit_creation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_de20 => {
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(local(cpu, 0x14))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(local(cpu, 0x20))?;
            cpu.eax = cpu.edi;
            cpu.esi = cpu.ebp;
            mem.set_u32(local(cpu, 0x10), cpu.ecx)?;
            mem.call(cpu, 0x0a_6810, 0x09_de3a)
        }
        0x09_de3a => {
            set_low(&mut cpu.ebx, cpu.eax as u8);
            cpu.esi = cpu.ebp.wrapping_add(0x10);
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x07_efa0, 0x09_de46)
        }
        0x09_de46 => {
            mem.set_u8(local(cpu, 0x20), cpu.eax as u8)?;
            mem.call(cpu, 0x19_57d0, 0x09_de4f)
        }
        0x09_de4f => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 != 0 {
                push(cpu, mem, 4)?;
                return mem.call(cpu, 0x19_59c0, 0x09_de5a);
            }
            set_word(mem, cpu.ebp.wrapping_add(0x20), 0xffff)?;
            finish_decode(cpu, mem)
        }
        _ => {
            set_word(mem, cpu.ebp.wrapping_add(0x20), cpu.eax as u16)?;
            finish_decode(cpu, mem)
        }
    }
}

/// Succeeds when the stream in EDI was not overrun and both halves decoded.
fn finish_decode(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x10))?;
    cpu.eax = shl(cpu, cpu.eax, 3);
    cmp(cpu, cpu.ecx, cpu.eax);
    let mut good = cpu.ecx as i32 <= cpu.eax as i32;
    if good {
        logic8(cpu, cpu.ebx as u8);
        good = cpu.ebx as u8 != 0;
    }
    if good {
        let byte = mem.u8(local(cpu, 0x20))?;
        set_low(&mut cpu.eax, byte);
        logic8(cpu, byte);
        good = byte != 0;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    if good {
        set_low(&mut cpu.eax, 1);
    } else {
        clear_low(cpu, |c| &mut c.eax);
    }
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

/// Gives the object in the record its owner, and steps the salt of the
/// handle at `[record + table] + field`.
fn rotate(cpu: &mut CpuAbi, mem: &mut Guest, table: u32, field: u32) -> Step {
    cpu.ecx = mem.u32(local(cpu, 4))?;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(8))?;
    cmp(cpu, cpu.eax, NONE);
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(table))?;
    if cpu.eax != NONE {
        cpu.ecx = mem.u32(cpu.ecx)?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(OBJECTS)?;
        cpu.esi = mem.u32(cpu.esi.wrapping_add(0x44))?;
        cpu.eax = logic(cpu, cpu.eax & 0xffff);
        cpu.eax = cpu.eax.wrapping_mul(3);
        cpu.eax = mem.u32(cpu.esi.wrapping_add(cpu.eax * 4 + 8))?;
        mem.set_u32(cpu.eax.wrapping_add(0xd4), cpu.ecx)?;
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.eax = mem.u32(cpu.edx.wrapping_add(field))?;
    cmp(cpu, cpu.eax, NONE);
    if cpu.eax != NONE {
        cpu.ecx = cpu.eax;
        cpu.ecx = shr(cpu, cpu.ecx, 28);
        cpu.ecx = inc(cpu, cpu.ecx);
        cpu.ecx = logic(cpu, cpu.ecx & 0x8000_000f);
        if (cpu.ecx as i32) < 0 {
            cpu.ecx = dec(cpu, cpu.ecx);
            cpu.ecx = logic(cpu, cpu.ecx | 0xffff_fff0);
            cpu.ecx = inc(cpu, cpu.ecx);
        }
        cpu.ecx &= 0xff;
        cpu.ecx = shl(cpu, cpu.ecx, 28);
        cpu.eax = logic(cpu, cpu.eax & 0x3ff);
        cpu.ecx = logic(cpu, cpu.ecx | cpu.eax);
        mem.set_u32(cpu.edx.wrapping_add(field), cpu.ecx)?;
    }
    mem.ret(cpu, 4)
}

fn rotate_unit(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    rotate(cpu, mem, 0x1c, 0x94)
}

fn rotate_projectile(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    rotate(cpu, mem, 0x14, 0x14)
}

/// Raises the fixed update size to what each group of changed fields may
/// add, capped by the smallest field present.
fn unit_update_bits(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x09_df10 {
        push(cpu, mem, cpu.ecx)?;
        mem.set_u32(cpu.esp, cpu.ecx)?;
        cpu.ecx = mem.u32(local(cpu, 0xc))?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = mem.u32(cpu.ecx)?;
        cpu.edx = local(cpu, 0x10);
        return mem.call(cpu, 0x0a_6900, 0x09_df24);
    }
    cpu.eax = mem.u32(local(cpu, 0x10))?;
    cpu.eax = add(cpu, cpu.eax, 0xe);
    let bits = cpu.ebx;
    for (mask, byte, limit) in [
        (0x400, true, 0x22),
        (0x800, true, 0x2c),
        (0x1000, true, 0x29),
        (0x2000, true, 0x23),
        (0x3_c000, false, 0x27),
        (0x3c_0000, false, 0x32),
        (0x16, true, 0x28),
    ] {
        if byte {
            let shift = if mask > 0xff { 8 } else { 0 };
            logic8(cpu, ((bits & mask) >> shift) as u8);
        } else {
            logic(cpu, bits & mask);
        }
        if bits & mask != 0 {
            cmp(cpu, cpu.eax, limit);
            if cpu.eax as i32 > limit as i32 {
                cpu.eax = limit;
            }
        }
    }
    logic8(cpu, bits as u8 & 0x17);
    cpu.ebx = pop(cpu, mem)?;
    let mut kept = false;
    if bits & 0x17 != 0 {
        cmp(cpu, cpu.eax, 0x1f);
        kept = cpu.eax as i32 <= 0x1f;
        if !kept {
            cpu.eax = 0x1f;
        }
    }
    let out = mem.u32(local(cpu, 0x10))?;
    if kept {
        cpu.edx = out;
    } else {
        cpu.ecx = out;
    }
    mem.set_u32(out, cpu.eax)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

fn projectile_creation_data(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(local(cpu, 4))?;
    push(cpu, mem, cpu.ebx)?;
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    cpu.edx = logic(cpu, 0);
    push(cpu, mem, cpu.esi)?;
    cpu.ecx = cpu.eax.wrapping_mul(3);
    cpu.ecx = shl(cpu, cpu.ecx, 2);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(OBJECTS)?;
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0x44))?;
    cpu.esi = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
    cpu.eax = mem.u32(local(cpu, 0x18))?;
    cpu.ebx = cpu.eax;
    for offset in (0..0x20).step_by(4) {
        mem.set_u32(cpu.ebx.wrapping_add(offset), 0)?;
    }
    cpu.edx = mem.u32(cpu.edi.wrapping_add(0x44))?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(cpu.ecx).wrapping_add(8))?;
    common_creation_data(cpu, mem)?;
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0xc4))?;
    cpu.edx = NONE;
    cmp(cpu, cpu.ecx, cpu.edx);
    if cpu.ecx != NONE {
        cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
        mem.set_u32(cpu.eax.wrapping_add(0x10), cpu.ecx)?;
    } else {
        mem.set_u32(cpu.eax.wrapping_add(0x10), cpu.edx)?;
    }
    mem.set_u32(cpu.eax.wrapping_add(0x14), cpu.edx)?;
    mem.set_u32(cpu.eax.wrapping_add(0x18), cpu.edx)?;
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x144))?;
    cmp(cpu, cpu.ecx, cpu.edx);
    if cpu.ecx != NONE {
        cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
        cpu.edx = cpu.ecx.wrapping_mul(3);
        cpu.ecx = mem.u32(cpu.edi.wrapping_add(0x44))?;
        cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.edx * 4 + 8))?;
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0xd4))?;
        mem.set_u32(cpu.eax.wrapping_add(0x14), cpu.ecx)?;
        cpu.edx = word(mem, cpu.esi.wrapping_add(0x148))? as i16 as u32;
        mem.set_u32(cpu.eax.wrapping_add(0x18), cpu.edx)?;
    }
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(0x12c))?;
    cpu.ecx = shr(cpu, cpu.ecx, 1);
    let low = cpu.ecx as u8 & 1;
    set_low(&mut cpu.ecx, low);
    logic8(cpu, low);
    mem.set_u8(cpu.eax.wrapping_add(0x1c), low)?;
    cpu.edx = mem.u32(cpu.esi.wrapping_add(0x12c))?;
    cpu.edi = pop(cpu, mem)?;
    cpu.edx = shr(cpu, cpu.edx, 8);
    let low = cpu.edx as u8 & 1;
    set_low(&mut cpu.edx, low);
    logic8(cpu, low);
    cpu.esi = pop(cpu, mem)?;
    mem.set_u8(cpu.eax.wrapping_add(0x1d), low)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

fn create_projectile(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_0c50 => {
            reserve(cpu, 0xcc);
            cpu.eax = mem.u32(local(cpu, 0xe0))?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = mem.u32(local(cpu, 0xd8))?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(local(cpu, 0xe4))?;
            push(cpu, mem, cpu.eax)?;
            cpu.eax = local(cpu, 0x18);
            mem.set_u32(local(cpu, 0x10), cpu.ecx)?;
            mem.call(cpu, 0x0a_5d90, 0x0a_0c7c)
        }
        0x0a_0c7c => {
            owner_of_projectile(cpu, mem)?;
            let named = mem.u32(cpu.ebx)?;
            cmp(cpu, named, NONE);
            if named != NONE {
                push(cpu, mem, cpu.ebx)?;
                mem.call(cpu, 0x0a_73b0, 0x0a_0cf0)
            } else {
                cpu.ecx = local(cpu, 0x14);
                push(cpu, mem, cpu.ecx)?;
                mem.call(cpu, 0x0b_7b40, 0x0a_0cfc)
            }
        }
        0x0a_0cf0 | 0x0a_0cfc => {
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, NONE);
            if cpu.edi == NONE {
                return leave_create_projectile(cpu, mem);
            }
            let byte = mem.u8(cpu.ebx.wrapping_add(8))?;
            set_low(&mut cpu.ecx, byte);
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            cpu.esi = cpu.eax.wrapping_mul(3);
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(OBJECTS)?;
            cpu.edx = mem.u32(cpu.ebp.wrapping_add(0x44))?;
            cpu.esi = shl(cpu, cpu.esi, 2);
            cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.esi).wrapping_add(8))?;
            mem.set_u8(cpu.eax.wrapping_add(0xaf), byte)?;
            let armed = mem.u8(cpu.ebx.wrapping_add(0x1d))?;
            set_low(&mut cpu.eax, armed);
            logic8(cpu, armed);
            if armed != 0 {
                cpu.edx = mem.u32(cpu.ebp.wrapping_add(0x44))?;
                cpu.eax = mem.u32(cpu.edx.wrapping_add(cpu.esi).wrapping_add(8))?;
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x12c))?;
                cpu.eax = add(cpu, cpu.eax, 0x12c);
                cpu.ecx = logic(cpu, cpu.ecx | 0x100);
                mem.set_u32(cpu.eax, cpu.ecx)?;
            }
            if attach_projectile(cpu, mem)? {
                return mem.call(cpu, 0x0f_8db0, 0x0a_0d96);
            }
            settle_projectile(cpu, mem)
        }
        _ => settle_projectile(cpu, mem),
    }
}

/// Copies the owning player's fields into the placement, when the creation
/// data names a live player.
fn owner_of_projectile(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.edx = mem.u32(cpu.ebx.wrapping_add(0x10))?;
    cmp(cpu, cpu.edx, NONE);
    if cpu.edx == NONE {
        return Ok(());
    }
    logic(cpu, cpu.edx);
    if (cpu.edx as i32) < 0 {
        return Ok(());
    }
    cpu.eax = mem.u32(PLAYERS)?;
    let count = mem.u32(cpu.eax.wrapping_add(0x38))?;
    cmp(cpu, cpu.edx, count);
    if cpu.edx as i32 >= count as i32 {
        return Ok(());
    }
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(0x24))?;
    cpu.esi = mem.u32(cpu.eax.wrapping_add(0x44))?;
    cpu.eax = cpu.ecx;
    cpu.eax = imul(cpu, cpu.eax, cpu.edx);
    cpu.eax = add(cpu, cpu.eax, cpu.esi);
    let salt = word(mem, cpu.eax)?;
    cmp16(cpu, salt, 0);
    if salt == 0 {
        return Ok(());
    }
    cpu.ecx = imul(cpu, cpu.ecx, cpu.edx);
    cpu.ecx = word(mem, cpu.ecx.wrapping_add(cpu.esi))? as i16 as u32;
    cpu.ecx = shl(cpu, cpu.ecx, 16);
    cpu.ecx = logic(cpu, cpu.ecx | cpu.edx);
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x2c))?;
    mem.set_u32(local(cpu, 0x74), cpu.edx)?;
    mem.set_u32(local(cpu, 0x70), cpu.ecx)?;
    cpu.edx = mem.u8(cpu.eax.wrapping_add(0xc0))? as i8 as u32;
    mem.set_u32(local(cpu, 0x78), cpu.edx)?;
    cpu.edx = mem.u32(cpu.eax.wrapping_add(0x2c))?;
    mem.set_u32(local(cpu, 0x80), cpu.edx)?;
    mem.set_u32(local(cpu, 0x7c), cpu.ecx)?;
    let team = mem.u8(cpu.eax.wrapping_add(0xc0))? as i8 as u16;
    set_low_word(&mut cpu.eax, team);
    set_word(mem, local(cpu, 0x84), team)
}

/// Sets up the call that attaches the new projectile in EDI to the object
/// its creation data names, when that attachment is live.
fn attach_projectile(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.ecx = mem.u32(cpu.ebx.wrapping_add(0x14))?;
    cmp(cpu, cpu.ecx, NONE);
    if cpu.ecx == NONE {
        return Ok(false);
    }
    cpu.eax = mem.u32(ATTACHMENTS)?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
    cpu.edx = cpu.ecx;
    cpu.edx = logic(cpu, cpu.edx & 0x3ff);
    cpu.edx = shl(cpu, cpu.edx, 5);
    cpu.eax = add(cpu, cpu.eax, 0x2098);
    cpu.eax = cpu.edx.wrapping_add(cpu.eax).wrapping_add(0x14);
    let held = mem.u32(cpu.eax)?;
    cmp(cpu, held, cpu.ecx);
    if held != cpu.ecx {
        return Ok(false);
    }
    logic(cpu, cpu.eax);
    if cpu.eax == 0 {
        return Ok(false);
    }
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    cmp(cpu, cpu.eax, NONE);
    if cpu.eax == NONE {
        return Ok(false);
    }
    mem.set_u32(local(cpu, 0x10), cpu.eax)?;
    let marker = word(mem, cpu.ebx.wrapping_add(0x18))?;
    set_low_word(&mut cpu.eax, marker);
    set_word(mem, local(cpu, 0x14), marker)?;
    cpu.ecx = local(cpu, 0x10);
    cpu.eax = cpu.edi;
    Ok(true)
}

fn settle_projectile(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let moving = mem.u8(cpu.ebx.wrapping_add(0x1c))?;
    set_low(&mut cpu.eax, moving);
    logic8(cpu, moving);
    if moving == 0 {
        cpu.ecx = mem.u32(cpu.ebp.wrapping_add(0x44))?;
        cpu.esi = mem.u32(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(8))?;
        cpu.eax = mem.u32(cpu.esi.wrapping_add(0x12c))?;
        cpu.esi = add(cpu, cpu.esi, 0x12c);
        cpu.eax = logic(cpu, cpu.eax & 0xffff_fffd);
        mem.set_u32(cpu.esi, cpu.eax)?;
    }
    cpu.eax = cpu.edi;
    cpu.ebp = pop(cpu, mem)?;
    leave_create_projectile(cpu, mem)
}

fn leave_create_projectile(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0xcc);
    mem.ret(cpu, 0x14)
}

fn delete_projectile(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(local(cpu, 4))?;
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    object_in_edx(cpu, mem)?;
    cpu.ecx = 2;
    let state = word(mem, cpu.eax.wrapping_add(0x130))?;
    cmp16(cpu, state, 2);
    if (state as i16) < 2 {
        set_word(mem, cpu.eax.wrapping_add(0x130), 2)?;
    }
    clear_low(cpu, |c| &mut c.eax);
    mem.ret(cpu, 4)
}

fn update_projectile(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a_0e10 {
        push(cpu, mem, cpu.ecx)?;
        push(cpu, mem, cpu.ebx)?;
        cpu.ebx = mem.u32(local(cpu, 0x10))?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(local(cpu, 0x10))?;
        cpu.eax = cpu.ebx;
        cpu.eax = logic(cpu, cpu.eax & 0x3ff);
        push(cpu, mem, cpu.edi)?;
        cpu.edi = mem.u32(local(cpu, 0x20))?;
        mem.set_u32(local(cpu, 0xc), cpu.ecx)?;
        if cpu.eax != 0 {
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, 0x0a_6430, 0x0a_0e33);
        }
    }
    if pc != 0x0a_0e44 {
        let flags = (cpu.ebx >> 8) as u8 & 4;
        logic8(cpu, flags);
        if flags != 0 {
            let byte = mem.u8(cpu.edi.wrapping_add(0x90))?;
            set_low(&mut cpu.edx, byte);
            push(cpu, mem, cpu.esi)?;
            return mem.call(cpu, 0x0b_9b90, 0x0a_0e44);
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

fn can_create_projectile(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a_0e50 {
        cpu.eax = mem.u32(local(cpu, 4))?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x14))?;
        cpu.edx = mem.u32(cpu.eax.wrapping_add(0x14))?;
        cmp(cpu, cpu.edx, NONE);
        push(cpu, mem, cpu.ebx)?;
        set_low(&mut cpu.ebx, 1);
        if cpu.edx != NONE {
            cpu.ecx = mem.u32(local(cpu, 0xc))?;
            cpu.eax = mem.u32(cpu.ecx)?;
            cpu.ecx = mem.u32(cpu.eax.wrapping_add(4))?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(cpu.ecx.wrapping_add(8))?;
            cpu.edi = add(cpu, cpu.edi, 0x30);
            return mem.call(cpu, 0x09_9640, 0x0a_0e77);
        }
        set_low(&mut cpu.eax, 1);
    } else {
        logic8(cpu, cpu.eax as u8);
        cpu.edi = pop(cpu, mem)?;
        if cpu.eax as u8 != 0 {
            set_low(&mut cpu.eax, cpu.ebx as u8);
        }
    }
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn creation_bits(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.eax = mem.u32(local(cpu, 4))?;
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x14))?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = mem.u32(cpu.eax.wrapping_add(0x14))?;
    cpu.ecx = logic(cpu, 0);
    cmp(cpu, cpu.esi, NONE);
    push(cpu, mem, cpu.edi)?;
    if cpu.esi != NONE {
        let other = mem.u32(cpu.eax.wrapping_add(0x18))?;
        cmp(cpu, other, NONE);
        set_low(&mut cpu.ecx, u8::from(other == NONE));
        cpu.ecx = dec(cpu, cpu.ecx);
        cpu.ecx = logic(cpu, cpu.ecx & 5);
        cpu.ecx = inc(cpu, cpu.ecx);
    }
    cpu.edi = mem.u32(cpu.eax.wrapping_add(0x10))?;
    cpu.edx = logic(cpu, 0);
    cmp(cpu, cpu.edi, NONE);
    set_low(&mut cpu.edx, u8::from(cpu.edi == NONE));
    cpu.eax = logic(cpu, 0);
    cpu.edi = pop(cpu, mem)?;
    cpu.edx = dec(cpu, cpu.edx);
    cpu.edx = logic(cpu, cpu.edx & 4);
    cmp(cpu, cpu.esi, NONE);
    set_low(&mut cpu.eax, u8::from(cpu.esi == NONE));
    cpu.edx = add(cpu, cpu.edx, cpu.ecx);
    cpu.esi = pop(cpu, mem)?;
    cpu.eax = dec(cpu, cpu.eax);
    cpu.eax = logic(cpu, cpu.eax & 0xe);
    cpu.ecx = cpu.eax.wrapping_add(cpu.edx).wrapping_add(0x69);
    cpu.edx = mem.u32(local(cpu, 0xc))?;
    mem.set_u32(cpu.edx, cpu.ecx)?;
    mem.ret(cpu, 0xc)
}

fn relevance(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    if pc == 0x0a_1600 {
        cpu.eax = mem.u32(local(cpu, 4))?;
        load(cpu, mem, 6, local(cpu, 0xc))?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = mem.u32(cpu.eax.wrapping_add(0x18))?;
        cpu.eax = mem.u32(local(cpu, 0xc))?;
        cpu.esi = add(cpu, cpu.esi, 4);
        return mem.call(cpu, 0x0a_a7c0, 0x0a_161a);
    }
    store(cpu, mem, local(cpu, 8), 0)?;
    x87(
        cpu,
        mem,
        0x0a_1620,
        &[0xd9, 0x44, 0x24, 0x08],
        local(cpu, 8),
    )?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0xc)
}

// Events.

/// `call 0xa58d0` for the handle at `[register]`.
fn resolve(cpu: &mut CpuAbi, mem: &mut Guest, register: u32, resume: u32) -> Step {
    cpu.ecx = mem.u32(register)?;
    mem.call(cpu, 0x0a_58d0, resume)
}

/// The header type byte of the object index in `entry` (already scaled by
/// 12) from the headers in EDI, then `1 << type` in EBX or EDX.
fn type_bit(
    cpu: &mut CpuAbi,
    mem: &Guest,
    entry: u32,
    register: impl FnOnce(&mut CpuAbi) -> &mut u32,
) -> Result<u32, GuestFault> {
    let kind = mem.u8(entry.wrapping_add(3))?;
    set_low(&mut cpu.ecx, kind);
    let bit = shl(cpu, 1, kind.into());
    *register(cpu) = bit;
    Ok(bit)
}

fn enter_seat(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_ec50 => {
            reserve(cpu, 0x24);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 0x38))?;
            cpu.ecx = mem.u32(cpu.esi)?;
            clear_low(cpu, |c| &mut c.ebx);
            mem.set_u8(local(cpu, 0xf), 0)?;
            mem.call(cpu, 0x0a_58d0, 0x09_ec67)
        }
        0x09_ec67 => {
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
            cpu.ebp = cpu.eax;
            mem.call(cpu, 0x0a_58d0, 0x09_ec71)
        }
        0x09_ec71 => {
            cmp(cpu, cpu.ebp, NONE);
            mem.set_u32(local(cpu, 0x38), cpu.eax)?;
            if cpu.ebp == NONE {
                return leave_enter_seat(cpu, mem);
            }
            cmp(cpu, cpu.eax, NONE);
            if cpu.eax == NONE {
                return leave_enter_seat(cpu, mem);
            }
            if check_seat(cpu, mem)? {
                return mem.call(cpu, 0x0c_92c0, 0x09_ed53);
            }
            refuse_seat(cpu, mem)
        }
        0x09_ed53 => {
            logic8(cpu, cpu.eax as u8);
            if cpu.eax as u8 == 0 {
                return refuse_seat(cpu, mem);
            }
            let seat = word(mem, cpu.esi)?;
            set_low_word(&mut cpu.eax, seat);
            cpu.edx = logic(cpu, 0);
            for offset in (0x14..=0x2c).step_by(4) {
                mem.set_u32(local(cpu, offset), 0)?;
            }
            mem.set_u32(local(cpu, 0x18), cpu.edi)?;
            set_word(mem, local(cpu, 0x1c), seat)?;
            cpu.edi = local(cpu, 0x14);
            cpu.eax = cpu.ebp;
            mem.set_u32(local(cpu, 0x30), 0)?;
            mem.set_u32(local(cpu, 0x14), 0x1c)?;
            mem.call(cpu, 0x0e_6900, 0x09_ed98)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            set_low(&mut cpu.ebx, cpu.eax as u8);
            cpu.ebx = pop(cpu, mem)?;
            release(cpu, 0x24);
            mem.ret(cpu, 0x10)
        }
    }
}

/// Whether the unit in EBP may take the named seat of the unit in EAX; if
/// so, leaves the seat test's arguments pushed.
fn check_seat(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.eax = cpu.ebp;
    cpu.eax = logic(cpu, cpu.eax & 0xffff);
    cpu.eax = cpu.eax.wrapping_mul(3);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.eax = shl(cpu, cpu.eax, 2);
    let bit = type_bit(cpu, mem, cpu.eax.wrapping_add(cpu.edi), |c| &mut c.ebx)?;
    logic8(cpu, bit as u8 & 3);
    if bit & 3 == 0 {
        return Ok(false);
    }
    cpu.ecx = mem.u32(local(cpu, 0x3c))?;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.esi = cpu.ecx.wrapping_mul(3);
    cpu.esi = shl(cpu, cpu.esi, 2);
    let bit = type_bit(cpu, mem, cpu.esi.wrapping_add(cpu.edi), |c| &mut c.ebx)?;
    logic8(cpu, bit as u8 & 3);
    if bit & 3 == 0 {
        return Ok(false);
    }
    cpu.ecx = cpu.edi;
    cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.eax).wrapping_add(8))?;
    let flags = mem.u8(cpu.eax.wrapping_add(0x10a))?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(8))?;
    set_low(&mut cpu.edx, flags >> 2);
    logic8(cpu, (flags >> 2) & 1);
    if flags & 4 != 0 {
        return Ok(false);
    }
    let parent = mem.u32(cpu.eax.wrapping_add(0x14))?;
    cmp(cpu, parent, NONE);
    if parent != NONE {
        return Ok(false);
    }
    let flags = mem.u8(cpu.ecx.wrapping_add(0x10a))?;
    set_low(&mut cpu.eax, flags >> 2);
    logic8(cpu, (flags >> 2) & 1);
    if flags & 4 != 0 {
        return Ok(false);
    }
    cpu.esi = mem.u32(local(cpu, 0x44))?;
    cpu.eax = mem.u32(cpu.esi)?;
    logic(cpu, cpu.eax);
    if (cpu.eax as i32) < 0 {
        return Ok(false);
    }
    cpu.ecx = mem.u32(cpu.ecx)?;
    cpu.edx = mem.u32(TAGS)?;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.ecx = shl(cpu, cpu.ecx, 4);
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(8))?;
    let seats = mem.u32(cpu.ecx.wrapping_add(0x1c8))?;
    cmp(cpu, cpu.eax, seats);
    if cpu.eax as i32 >= seats as i32 {
        return Ok(false);
    }
    cpu.edi = mem.u32(local(cpu, 0x3c))?;
    cpu.ecx = logic(cpu, 0);
    let seat = word(mem, cpu.esi)?;
    set_low_word(&mut cpu.ecx, seat);
    cpu.edx = local(cpu, 0x3c);
    push(cpu, mem, cpu.edx)?;
    cpu.eax = local(cpu, 0x48);
    for value in [cpu.eax, cpu.ecx, cpu.edi, cpu.ebp] {
        push(cpu, mem, value)?;
    }
    Ok(true)
}

fn refuse_seat(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let answer = mem.u8(local(cpu, 0x13))?;
    set_low(&mut cpu.ebx, answer);
    cpu.edi = pop(cpu, mem)?;
    leave_enter_seat(cpu, mem)
}

fn leave_enter_seat(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    set_low(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0x24);
    mem.ret(cpu, 0x10)
}

fn exit_seat(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_ee20 => {
            push(cpu, mem, cpu.ecx)?;
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 0x14))?;
            cpu.ecx = mem.u32(cpu.esi)?;
            clear_low(cpu, |c| &mut c.ebx);
            push(cpu, mem, cpu.edi)?;
            mem.set_u8(local(cpu, 0xf), 0)?;
            mem.call(cpu, 0x0a_58d0, 0x09_ee35)
        }
        0x09_ee35 => {
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
            cpu.edi = cpu.eax;
            mem.call(cpu, 0x0a_58d0, 0x09_ee3f)
        }
        0x09_ee3f => {
            cmp(cpu, cpu.edi, NONE);
            if cpu.edi == NONE {
                return leave_exit_seat(cpu, mem);
            }
            cmp(cpu, cpu.eax, NONE);
            if cpu.eax == NONE {
                return leave_exit_seat(cpu, mem);
            }
            if seated(cpu, mem)? {
                push(cpu, mem, cpu.edi)?;
                cpu.ecx = 0x1d;
                return mem.call(cpu, 0x0e_68c0, 0x09_eecb);
            }
            let answer = mem.u8(local(cpu, 0x13))?;
            set_low(&mut cpu.ebx, answer);
            cpu.ebp = pop(cpu, mem)?;
            leave_exit_seat(cpu, mem)
        }
        _ => {
            cpu.ebp = pop(cpu, mem)?;
            cpu.edi = pop(cpu, mem)?;
            set_low(&mut cpu.ebx, 1);
            cpu.esi = pop(cpu, mem)?;
            set_low(&mut cpu.eax, cpu.ebx as u8);
            cpu.ebx = pop(cpu, mem)?;
            cpu.ecx = pop(cpu, mem)?;
            mem.ret(cpu, 0x10)
        }
    }
}

fn leave_exit_seat(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    set_low(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    cpu.ecx = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

/// Whether the unit in EDI sits in the named seat of the unit in EAX. Pushes
/// EBP.
fn seated(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.ecx = cpu.edi;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = mem.u32(OBJECTS)?;
    cpu.esi = mem.u32(cpu.ebp.wrapping_add(0x44))?;
    cpu.edx = cpu.ecx.wrapping_mul(3);
    cpu.edx = shl(cpu, cpu.edx, 2);
    let bit = type_bit(cpu, mem, cpu.edx.wrapping_add(cpu.esi), |c| &mut c.ebx)?;
    logic8(cpu, bit as u8 & 3);
    if bit & 3 == 0 {
        return Ok(false);
    }
    cpu.ecx = cpu.eax;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.ecx = cpu.ecx.wrapping_mul(3);
    let entry = cpu.esi.wrapping_add(cpu.ecx.wrapping_mul(4));
    let bit = type_bit(cpu, mem, entry, |c| &mut c.ebx)?;
    logic8(cpu, bit as u8 & 3);
    if bit & 3 == 0 {
        return Ok(false);
    }
    cpu.ecx = cpu.esi;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(8))?;
    cpu.ecx = mem.u32(cpu.edx.wrapping_add(0x14))?;
    cmp(cpu, cpu.ecx, NONE);
    if cpu.ecx == NONE {
        return Ok(false);
    }
    cmp(cpu, cpu.ecx, cpu.eax);
    if cpu.ecx != cpu.eax {
        return Ok(false);
    }
    let seat = word(mem, cpu.edx.wrapping_add(0x1fc))?;
    set_low_word(&mut cpu.edx, seat);
    cmp16(cpu, seat, 0xffff);
    if seat == 0xffff {
        return Ok(false);
    }
    cpu.eax = mem.u32(local(cpu, 0x24))?;
    cpu.ecx = mem.u32(cpu.eax)?;
    cpu.edx = seat as i16 as u32;
    cmp(cpu, cpu.edx, cpu.ecx);
    Ok(cpu.edx == cpu.ecx)
}

/// Clears the 4-byte words at `[esp + offset]` for each offset in `range`.
fn clear_frame(cpu: &CpuAbi, mem: &mut Guest, from: u32, to: u32) -> Result<(), GuestFault> {
    for offset in (from..=to).step_by(4) {
        mem.set_u32(local(cpu, offset), 0)?;
    }
    Ok(())
}

/// The first half of the two single-unit events: resolves the unit, keeps
/// only an idle living one, and leaves `[esi]` naming its header slot.
fn single_unit(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Step {
    cpu.eax = mem.u32(local(cpu, 8))?;
    cpu.ecx = mem.u32(cpu.eax)?;
    reserve(cpu, 0x20);
    push(cpu, mem, cpu.ebx)?;
    clear_low(cpu, |c| &mut c.ebx);
    mem.call(cpu, 0x0a_58d0, resume)
}

/// `add esp, 0x20` after `al = bl` and `pop ebx`.
fn leave_single_unit(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    set_low(&mut cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0x20);
    mem.ret(cpu, 0x10)
}

fn finish_single_unit(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    set_low(&mut cpu.eax, 1);
    cpu.ebx = pop(cpu, mem)?;
    release(cpu, 0x20);
    mem.ret(cpu, 0x10)
}

/// The header slot of the object in EAX, `headers + index * 12 + 8`, in the
/// terms both bodies compute it.
fn slot_of_unit(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = cpu.eax;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.ecx = cpu.ecx.wrapping_mul(3);
    Ok(())
}

fn apply_unit_word(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_f270 => single_unit(cpu, mem, 0x09_f281),
        0x09_f281 => {
            cmp(cpu, cpu.eax, NONE);
            if cpu.eax == NONE {
                return leave_single_unit(cpu, mem);
            }
            slot_of_unit(cpu, mem)?;
            cpu.edx = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4) + 8);
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.edx)?;
            let kind = mem.u8(cpu.esi.wrapping_add(0xaa))?;
            set_low(&mut cpu.ecx, kind);
            logic8(cpu, kind);
            let mut fits = kind == 0;
            if fits {
                let flags = mem.u8(cpu.esi.wrapping_add(0x10a))?;
                set_low(&mut cpu.ecx, flags >> 2);
                logic8(cpu, (flags >> 2) & 1);
                fits = flags & 4 == 0;
            }
            if !fits {
                cpu.esi = pop(cpu, mem)?;
                return leave_single_unit(cpu, mem);
            }
            cpu.ecx = mem.u32(local(cpu, 0x38))?;
            let value = word(mem, cpu.ecx)?;
            set_low_word(&mut cpu.ecx, value);
            cpu.edx = cpu.esi;
            mem.set_u8(cpu.edx.wrapping_add(0x23d), value as u8)?;
            mem.set_u8(cpu.edx.wrapping_add(0x23c), value as u8)?;
            cpu.edx = logic(cpu, 0);
            clear_frame(cpu, mem, 8, 0x1c)?;
            push(cpu, mem, cpu.edi)?;
            mem.set_u32(local(cpu, 0x24), 0)?;
            cpu.edi = local(cpu, 0xc);
            mem.set_u32(local(cpu, 0x28), 0)?;
            mem.set_u32(local(cpu, 0xc), 0x16)?;
            mem.set_u8(local(cpu, 0x10), 1)?;
            mem.call(cpu, 0x0e_6900, 0x09_f30b)
        }
        _ => finish_single_unit(cpu, mem),
    }
}

fn apply_unit_vectors(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_f460 => single_unit(cpu, mem, 0x09_f471),
        0x09_f471 => {
            cmp(cpu, cpu.eax, NONE);
            if cpu.eax == NONE {
                return leave_single_unit(cpu, mem);
            }
            slot_of_unit(cpu, mem)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4) + 8);
            cpu.ecx = mem.u32(cpu.esi)?;
            let kind = mem.u8(cpu.ecx.wrapping_add(0xaa))?;
            set_low(&mut cpu.edx, kind);
            logic8(cpu, kind);
            let mut fits = kind == 0;
            if fits {
                let flags = mem.u8(cpu.ecx.wrapping_add(0x10a))?;
                set_low(&mut cpu.ecx, flags >> 2);
                logic8(cpu, (flags >> 2) & 1);
                fits = flags & 4 == 0;
            }
            if !fits {
                cpu.esi = pop(cpu, mem)?;
                return leave_single_unit(cpu, mem);
            }
            raise_vectors(cpu, mem)?;
            mem.call(cpu, 0x0e_6900, 0x09_f531)
        }
        _ => finish_single_unit(cpu, mem),
    }
}

/// Builds the two-vector action on the stack for the unit slot in ESI.
fn raise_vectors(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.esi = mem.u32(cpu.esi)?;
    cpu.ecx = mem.u32(local(cpu, 0x38))?;
    let value = word(mem, cpu.ecx)?;
    set_low_word(&mut cpu.edx, value);
    mem.set_u8(cpu.esi.wrapping_add(0x23d), value as u8)?;
    mem.set_u8(cpu.esi.wrapping_add(0x23c), value as u8)?;
    cpu.edx = logic(cpu, 0);
    clear_frame(cpu, mem, 8, 0x24)?;
    cpu.edx = cpu.ecx.wrapping_add(4);
    cpu.esi = mem.u32(cpu.edx)?;
    mem.set_u32(local(cpu, 0x10), cpu.esi)?;
    cpu.esi = mem.u32(cpu.edx.wrapping_add(4))?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(8))?;
    cpu.ecx = add(cpu, cpu.ecx, 0x10);
    mem.set_u32(local(cpu, 0x18), cpu.edx)?;
    cpu.edx = mem.u32(cpu.ecx)?;
    mem.set_u32(local(cpu, 0x1c), cpu.edx)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(4))?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = local(cpu, 0xc);
    mem.set_u32(local(cpu, 0xc), 0x16)?;
    mem.set_u8(local(cpu, 0x11), 1)?;
    mem.set_u32(local(cpu, 0x18), cpu.esi)?;
    mem.set_u32(local(cpu, 0x24), cpu.edx)?;
    mem.set_u32(local(cpu, 0x28), cpu.ecx)
}

fn apply_unit_source(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_fac0 => {
            reserve(cpu, 0x20);
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(local(cpu, 0x30))?;
            resolve(cpu, mem, cpu.edi, 0x09_fad0)
        }
        0x09_fad0 => {
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))?;
            cpu.esi = cpu.eax;
            mem.call(cpu, 0x0a_58d0, 0x09_fada)
        }
        0x09_fada => {
            cmp(cpu, cpu.esi, NONE);
            if cpu.esi != NONE && sourced(cpu, mem)? {
                return mem.call(cpu, 0x0e_6900, 0x09_fb82);
            }
            leave_unit_source(cpu, mem)
        }
        _ => leave_unit_source(cpu, mem),
    }
}

fn leave_unit_source(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    cpu.edi = pop(cpu, mem)?;
    clear_low(cpu, |c| &mut c.eax);
    cpu.esi = pop(cpu, mem)?;
    release(cpu, 0x20);
    mem.ret(cpu, 0x10)
}

/// Builds the action for the living unit in ESI, keeping the source in EAX
/// only when it is a unit.
fn sourced(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.ecx = cpu.esi;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cmp(cpu, cpu.eax, NONE);
    cpu.ecx = cpu.ecx.wrapping_mul(3);
    cpu.edi = mem.u32(cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4) + 8))?;
    if cpu.eax != NONE {
        cpu.ecx = cpu.eax;
        cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
        push(cpu, mem, cpu.ebx)?;
        cpu.ecx = cpu.ecx.wrapping_mul(3);
        let entry = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
        let bit = type_bit(cpu, mem, entry, |c| &mut c.ebx)?;
        logic8(cpu, bit as u8 & 3);
        cpu.ebx = pop(cpu, mem)?;
        if bit & 3 == 0 {
            cpu.eax = logic(cpu, NONE);
        }
    }
    let kind = mem.u8(cpu.edi.wrapping_add(0xaa))?;
    set_low(&mut cpu.ecx, kind);
    logic8(cpu, kind);
    if kind != 0 {
        return Ok(false);
    }
    let flags = mem.u8(cpu.edi.wrapping_add(0x10a))?;
    set_low(&mut cpu.edx, flags >> 2);
    logic8(cpu, (flags >> 2) & 1);
    if flags & 4 != 0 {
        return Ok(false);
    }
    cpu.edx = mem.u32(local(cpu, 0x38))?;
    cpu.ecx = logic(cpu, 0);
    clear_frame(cpu, mem, 8, 0x24)?;
    let value = word(mem, cpu.edx)?;
    set_low_word(&mut cpu.ecx, value);
    mem.set_u32(local(cpu, 0x10), cpu.eax)?;
    cpu.edi = local(cpu, 8);
    cpu.eax = cpu.esi;
    mem.set_u32(local(cpu, 8), 0x1b)?;
    set_word(mem, local(cpu, 0xc), value)?;
    mem.set_u8(local(cpu, 0xe), 1)?;
    Ok(true)
}

fn apply_unit_pair(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_fbf0 => {
            reserve(cpu, 0x20);
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.ebp)?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 0x34))?;
            cpu.ecx = mem.u32(cpu.esi)?;
            clear_low(cpu, |c| &mut c.ebx);
            mem.call(cpu, 0x0a_58d0, 0x09_fc03)
        }
        0x09_fc03 => {
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
            cpu.ebp = cpu.eax;
            mem.call(cpu, 0x0a_58d0, 0x09_fc0d)
        }
        0x09_fc0d => {
            cmp(cpu, cpu.ebp, NONE);
            let mut both = cpu.ebp != NONE;
            if both {
                cmp(cpu, cpu.eax, NONE);
                both = cpu.eax != NONE;
            }
            if !both {
                cpu.esi = pop(cpu, mem)?;
                cpu.ebp = pop(cpu, mem)?;
                return leave_single_unit(cpu, mem);
            }
            match paired(cpu, mem)? {
                Pair::Action => mem.call(cpu, 0x0e_6900, 0x09_fca9),
                refused => {
                    cpu.edi = pop(cpu, mem)?;
                    cpu.esi = pop(cpu, mem)?;
                    cpu.ebp = pop(cpu, mem)?;
                    if matches!(refused, Pair::Unfit) {
                        return leave_single_unit(cpu, mem);
                    }
                    clear_low(cpu, |c| &mut c.eax);
                    cpu.ebx = pop(cpu, mem)?;
                    release(cpu, 0x20);
                    mem.ret(cpu, 0x10)
                }
            }
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebp = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            release(cpu, 0x20);
            mem.ret(cpu, 0x10)
        }
    }
}

enum Pair {
    Action,
    /// The first is not a biped: answers BL.
    Unfit,
    /// The second is not a live unit, or either is dead.
    Gone,
}

fn paired(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<Pair, GuestFault> {
    cpu.ecx = mem.u32(OBJECTS)?;
    push(cpu, mem, cpu.edi)?;
    cpu.edi = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.ecx = cpu.ebp;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.esi = cpu.ecx.wrapping_mul(3);
    cpu.esi = shl(cpu, cpu.esi, 2);
    let bit = type_bit(cpu, mem, cpu.esi.wrapping_add(cpu.edi), |c| &mut c.edx)?;
    logic8(cpu, bit as u8 & 2);
    if bit & 2 == 0 {
        return Ok(Pair::Unfit);
    }
    cpu.ecx = cpu.eax;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.edx = cpu.ecx.wrapping_mul(3);
    cpu.edx = shl(cpu, cpu.edx, 2);
    let bit = type_bit(cpu, mem, cpu.edx.wrapping_add(cpu.edi), |c| &mut c.ebx)?;
    logic8(cpu, bit as u8 & 3);
    if bit & 3 == 0 {
        return Ok(Pair::Gone);
    }
    cpu.ecx = mem.u32(OBJECTS)?;
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x44))?;
    cpu.edx = mem.u32(cpu.ecx.wrapping_add(cpu.edx).wrapping_add(8))?;
    let flags = mem.u8(cpu.edx.wrapping_add(0x10a))?;
    set_low(&mut cpu.edx, flags >> 2);
    logic8(cpu, (flags >> 2) & 1);
    if flags & 4 != 0 {
        return Ok(Pair::Gone);
    }
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(cpu.esi).wrapping_add(8))?;
    let flags = mem.u8(cpu.ecx.wrapping_add(0x10a))?;
    set_low(&mut cpu.edx, flags >> 2);
    logic8(cpu, (flags >> 2) & 1);
    if flags & 4 != 0 {
        return Ok(Pair::Gone);
    }
    mem.set_u32(local(cpu, 0x14), cpu.eax)?;
    cpu.edi = local(cpu, 0x10);
    cpu.eax = cpu.ebp;
    mem.set_u32(local(cpu, 0x10), 0x21)?;
    Ok(Pair::Action)
}

fn apply_unit_count(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x09_fdb0 => {
            cpu.eax = mem.u32(local(cpu, 8))?;
            cpu.ecx = mem.u32(cpu.eax)?;
            push(cpu, mem, cpu.ebx)?;
            clear_low(cpu, |c| &mut c.ebx);
            mem.call(cpu, 0x0a_58d0, 0x09_fdbe)
        }
        0x09_fdbe => {
            cmp(cpu, cpu.eax, NONE);
            if cpu.eax != NONE && counted(cpu, mem)? {
                cpu.edx = cpu.eax;
                return mem.call(cpu, 0x0f_47d0, 0x09_fe15);
            }
            set_low(&mut cpu.eax, cpu.ebx as u8);
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0x10)
        }
        _ => {
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0x10)
        }
    }
}

/// Whether the object in EAX is a biped and the count is 0 to 3.
fn counted(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = cpu.eax;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    mem.set_u32(local(cpu, 0xc), cpu.eax)?;
    cpu.ecx = cpu.ecx.wrapping_mul(3);
    let entry = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
    let bit = type_bit(cpu, mem, entry, |c| &mut c.eax)?;
    logic8(cpu, bit as u8 & 2);
    cpu.eax = mem.u32(local(cpu, 0xc))?;
    if bit & 2 == 0 {
        return Ok(false);
    }
    cpu.ecx = mem.u32(local(cpu, 0x14))?;
    cpu.ecx = mem.u32(cpu.ecx)?;
    logic(cpu, cpu.ecx);
    push(cpu, mem, cpu.esi)?;
    if (cpu.ecx as i32) < 0 {
        cpu.esi = logic(cpu, 0);
    } else {
        cmp(cpu, cpu.ecx, 3);
        cpu.esi = 3;
        if cpu.ecx as i32 <= 3 {
            cpu.esi = cpu.ecx;
        }
    }
    cmp(cpu, cpu.esi, cpu.ecx);
    let kept = cpu.esi == cpu.ecx;
    cpu.esi = pop(cpu, mem)?;
    Ok(kept)
}

fn apply_attach(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_1520 => {
            push(cpu, mem, cpu.ebx)?;
            push(cpu, mem, cpu.esi)?;
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(local(cpu, 0x14))?;
            cpu.ecx = mem.u32(cpu.edi)?;
            clear_low(cpu, |c| &mut c.ebx);
            mem.call(cpu, 0x0a_58d0, 0x0a_1530)
        }
        0x0a_1530 => {
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))?;
            cpu.esi = cpu.eax;
            mem.call(cpu, 0x0a_58d0, 0x0a_153a)
        }
        0x0a_153a => {
            cmp(cpu, cpu.esi, NONE);
            if cpu.esi != NONE && attaches(cpu, mem)? {
                return mem.call(cpu, 0x0f_d560, 0x0a_15ab);
            }
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            set_low(&mut cpu.eax, cpu.ebx as u8);
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0x10)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            set_low(&mut cpu.eax, 1);
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0x10)
        }
    }
}

/// Whether the loose projectile in ESI may attach; if so, leaves the
/// arguments pushed.
fn attaches(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<bool, GuestFault> {
    cpu.edx = mem.u32(OBJECTS)?;
    cpu.edx = mem.u32(cpu.edx.wrapping_add(0x44))?;
    cpu.ecx = cpu.esi;
    cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
    cpu.ecx = cpu.ecx.wrapping_mul(3);
    cpu.ecx = cpu.edx.wrapping_add(cpu.ecx.wrapping_mul(4));
    let kind = mem.u8(cpu.ecx.wrapping_add(3))?;
    cmp8(cpu, kind, 5);
    if kind != 5 {
        return Ok(false);
    }
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(8))?;
    let parent = mem.u32(cpu.ecx.wrapping_add(0x14))?;
    cmp(cpu, parent, NONE);
    if parent != NONE {
        return Ok(false);
    }
    cpu.edx = mem.u32(local(cpu, 0x1c))?;
    let node = word(mem, cpu.edx.wrapping_add(0x14))?;
    cmp16(cpu, node, 0xffff);
    cpu.edi = cpu.edx.wrapping_add(0x10);
    if node == 0xffff {
        let region = mem.u32(cpu.edi)?;
        cmp(cpu, region, NONE);
        if region == NONE {
            cpu.edi = logic(cpu, 0);
        }
    }
    let kind = mem.u8(cpu.edx)?;
    cmp8(cpu, kind, 0);
    if kind == 0 {
        cpu.ecx = logic(cpu, 0);
    }
    let marker = word(mem, cpu.edx.wrapping_add(2))?;
    set_low_word(&mut cpu.ecx, marker);
    cmp16(cpu, marker, 0xffff);
    // A typed attachment needs a marker, an untyped one must have none.
    if (kind == 0) != (marker == 0xffff) {
        return Ok(false);
    }
    push(cpu, mem, cpu.edi)?;
    cpu.edx = add(cpu, cpu.edx, 4);
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = cpu.esi;
    Ok(true)
}

fn apply_projectile_parts(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_17d0 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = mem.u32(local(cpu, 0x14))?;
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(0x1c))?;
            logic(cpu, cpu.eax);
            if cpu.eax != 0 {
                cpu.ecx = mem.u32(cpu.ebp)?;
                cmp(cpu, cpu.ecx, NONE);
                if cpu.ecx != NONE {
                    push(cpu, mem, cpu.ebx)?;
                    cpu.ebx = TAG_PROJECTILE;
                    return mem.call(cpu, 0x12_2c10, 0x0a_17ef);
                }
            }
            leave_projectile_parts(cpu, mem)
        }
        0x0a_17ef => {
            logic(cpu, cpu.eax);
            cpu.ebx = pop(cpu, mem)?;
            if cpu.eax == 0 {
                return leave_projectile_parts(cpu, mem);
            }
            cpu.eax = mem.u32(cpu.ebp.wrapping_add(0x1c))?;
            logic8(cpu, cpu.eax as u8 & 3);
            if cpu.eax & 3 != 0 {
                cpu.edx = mem.u32(cpu.ebp)?;
                push(cpu, mem, cpu.esi)?;
                cpu.eax = shr(cpu, cpu.eax, 1);
                cpu.eax = logic(cpu, cpu.eax & 0xffff_ff01);
                push(cpu, mem, 0)?;
                push(cpu, mem, cpu.eax)?;
                cpu.ecx = cpu.ebp.wrapping_add(0x10);
                cpu.eax = cpu.ebp.wrapping_add(4);
                cpu.esi = logic(cpu, 0);
                return mem.call(cpu, 0x0f_cbc0, 0x0a_1816);
            }
            second_part(cpu, mem)
        }
        0x0a_1816 => {
            cpu.esi = pop(cpu, mem)?;
            second_part(cpu, mem)
        }
        0x0a_182d => {
            cpu.edi = pop(cpu, mem)?;
            third_part(cpu, mem)
        }
        _ => leave_projectile_parts(cpu, mem),
    }
}

fn second_part(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let flags = mem.u8(cpu.ebp.wrapping_add(0x1c))?;
    logic8(cpu, flags & 8);
    if flags & 8 == 0 {
        return third_part(cpu, mem);
    }
    push(cpu, mem, cpu.edi)?;
    cpu.eax = cpu.ebp.wrapping_add(0x10);
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(cpu.ebp)?;
    cpu.edi = cpu.ebp.wrapping_add(4);
    mem.call(cpu, 0x0f_cdd0, 0x0a_182d)
}

fn third_part(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    let flags = mem.u8(cpu.ebp.wrapping_add(0x1c))?;
    logic8(cpu, flags & 4);
    if flags & 4 == 0 {
        return leave_projectile_parts(cpu, mem);
    }
    cpu.edx = logic(cpu, 0);
    let value = word(mem, cpu.ebp.wrapping_add(0x2c))?;
    set_low_word(&mut cpu.edx, value);
    cpu.ecx = cpu.ebp.wrapping_add(0x20);
    push(cpu, mem, cpu.ecx)?;
    cpu.eax = cpu.ebp.wrapping_add(0x10);
    cpu.ecx = cpu.ebp.wrapping_add(4);
    push(cpu, mem, cpu.edx)?;
    push(cpu, mem, 0)?;
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(cpu.ebp)?;
    push(cpu, mem, cpu.ecx)?;
    mem.call(cpu, 0x0f_cea0, 0x0a_1851)
}

fn leave_projectile_parts(cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    set_low(&mut cpu.eax, 1);
    cpu.ebp = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

/// Whether both fractions at `[esi + 4]` and `[esi + 8]` are in 0 to 1.
fn fractions_in_range(cpu: &mut CpuAbi, mem: &Guest, pc: u32) -> Result<bool, GuestFault> {
    cpu.xmm[1] = [0; 16];
    let first = cpu.esi.wrapping_add(4);
    if above(cpu, pc, 1, mem.u32(first)?)? {
        return Ok(false);
    }
    load(cpu, mem, 2, first)?;
    load(cpu, mem, 0, 0x45_dbc0)?;
    let one = u128::from_le_bytes(cpu.xmm[0]) as u32;
    if above(cpu, pc + 0x13, 2, one)? {
        return Ok(false);
    }
    let second = cpu.esi.wrapping_add(8);
    if above(cpu, pc + 0x18, 1, mem.u32(second)?)? {
        return Ok(false);
    }
    load(cpu, mem, 1, second)?;
    Ok(!above(cpu, pc + 0x23, 1, one)?)
}

/// The nine arguments both effect calls share, above the four each passes
/// first.
fn push_effect(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    cpu.ecx = cpu.esi.wrapping_add(0x24);
    push(cpu, mem, cpu.ecx)?;
    cpu.ecx = mem.u32(cpu.esi.wrapping_add(8))?;
    cpu.edx = cpu.esi.wrapping_add(0x18);
    push(cpu, mem, cpu.edx)?;
    cpu.edx = mem.u32(cpu.esi.wrapping_add(4))?;
    cpu.eax = cpu.esi.wrapping_add(0xc);
    push(cpu, mem, cpu.eax)?;
    cpu.eax = mem.u32(cpu.esi)?;
    push(cpu, mem, cpu.ecx)?;
    push(cpu, mem, cpu.edx)
}

fn apply_detonation(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_1a80 => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(local(cpu, 0x14))?;
            cpu.ecx = mem.u32(cpu.esi)?;
            cmp(cpu, cpu.ecx, NONE);
            if cpu.ecx != NONE {
                push(cpu, mem, cpu.ebx)?;
                cpu.ebx = TAG_PROJECTILE;
                return mem.call(cpu, 0x12_2c10, 0x0a_1a97);
            }
        }
        0x0a_1a97 => {
            logic(cpu, cpu.eax);
            cpu.ebx = pop(cpu, mem)?;
            if cpu.eax != 0 && fractions_in_range(cpu, mem, 0x0a_1a9f)? {
                push(cpu, mem, 0)?;
                push(cpu, mem, NONE)?;
                cpu.eax = logic(cpu, 0);
                let value = word(mem, cpu.esi.wrapping_add(0x30))?;
                set_low_word(&mut cpu.eax, value);
                push(cpu, mem, NONE)?;
                push(cpu, mem, 0)?;
                cpu.ecx = cpu.esi.wrapping_add(0x24);
                cpu.edx = cpu.esi.wrapping_add(0x18);
                push(cpu, mem, cpu.eax)?;
                push_effect(cpu, mem)?;
                return mem.call(cpu, 0x0f_d0e0, 0x0a_1af1);
            }
        }
        _ => {}
    }
    set_low(&mut cpu.eax, 1);
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

fn apply_impact(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Step {
    match pc {
        0x0a_1df0 => {
            cpu.eax = mem.u32(local(cpu, 8))?;
            cpu.ecx = mem.u32(cpu.eax)?;
            push(cpu, mem, cpu.edi)?;
            return mem.call(cpu, 0x0a_58d0, 0x0a_1dfc);
        }
        0x0a_1dfc => {
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, NONE);
            if cpu.edi != NONE {
                push(cpu, mem, cpu.esi)?;
                cpu.esi = mem.u32(local(cpu, 0x18))?;
                cpu.ecx = mem.u32(cpu.esi)?;
                cmp(cpu, cpu.ecx, NONE);
                if cpu.ecx != NONE {
                    push(cpu, mem, cpu.ebx)?;
                    cpu.ebx = TAG_PROJECTILE;
                    return mem.call(cpu, 0x12_2c10, 0x0a_1e1a);
                }
                cpu.esi = pop(cpu, mem)?;
            }
        }
        0x0a_1e1a => {
            logic(cpu, cpu.eax);
            cpu.ebx = pop(cpu, mem)?;
            if cpu.eax != 0 && fractions_in_range(cpu, mem, 0x0a_1e22)? {
                cpu.edx = mem.u32(cpu.esi.wrapping_add(0x38))?;
                cpu.ecx = logic(cpu, 0);
                let byte = mem.u8(cpu.esi.wrapping_add(0x34))?;
                set_low(&mut cpu.ecx, byte);
                cpu.eax = logic(cpu, 0);
                let value = word(mem, cpu.esi.wrapping_add(0x30))?;
                set_low_word(&mut cpu.eax, value);
                for value in [cpu.ecx, cpu.edx, cpu.edi, 1, cpu.eax] {
                    push(cpu, mem, value)?;
                }
                push_effect(cpu, mem)?;
                return mem.call(cpu, 0x0f_d0e0, 0x0a_1e79);
            }
            cpu.esi = pop(cpu, mem)?;
        }
        _ => cpu.esi = pop(cpu, mem)?,
    }
    set_low(&mut cpu.eax, 1);
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0x10)
}

#[cfg(test)]
mod tests;
