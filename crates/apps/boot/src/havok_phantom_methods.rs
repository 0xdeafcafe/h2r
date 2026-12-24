//! Havok's phantoms, shape collections, entity listener walks and collision
//! dispatcher methods as native Rust. Guest memory (SEH frames and profiling
//! records included) is read and written in retail order, calls run at their
//! retail sites, and registers, flags, SSE and x87 state are left as the
//! original leaves them. State lives in the guest's registers and stack, so
//! each body takes the address it starts or resumes at.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv64, imul, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use iced_x86::{Decoder, DecoderOptions};
use ir::SseOp;
use ir::x87::{GUEST_CS, GUEST_DS};
use runtime::events::GuestException;
use runtime::{CpuAbi, Dispatch, Event, ExecCtx, Guest, GuestFault, Runtime, TransferAbi};
use std::sync::Arc;
use xbe::Xbe;

mod shape_phantom;
use shape_phantom::*;

pub(crate) const FEATURE: &str = "host:havok-phantom";
pub(crate) const NAME: &str = "Havok phantom method";

/// The Havok memory manager; `+0x14` frees.
const MEMORY: u32 = 0x480118;
/// The profiling stream: its write cursor and end.
const CURSOR: u32 = 0x480154;
const LIMIT: u32 = 0x480158;
const ABS_MASK: u32 = 0x455940;
/// The AABB tolerance, `0.0001`.
const TOLERANCE: u32 = 0x38d1_b717;

const BASE_GET_CINFO: u32 = 0x312430;
const BASE_UPDATE: u32 = 0x3124c0;
const RESERVE_MORE: u32 = 0x2d91d0;
const RELEASE_REFERENCE: u32 = 0x279740;
const RESET_CREATION: u32 = 0x2e5990;
const NO_AGENT: u32 = 0x175f40;
const COLLIDABLE_ADDED: u32 = 0x30af20;
const COLLIDABLE_REMOVED: u32 = 0x30af80;
const UPDATE_BROADPHASE: u32 = 0x315a10;
const SHAPE_PHANTOM_BASE: u32 = 0x30b340;
const PHANTOM_DESTRUCT: u32 = 0x315950;
const WORLD_OBJECT_DESTRUCT: u32 = 0x30b3a0;
const COLLIDABLE_DESTRUCT: u32 = 0xdc370;
const EQUAL_BASE: u32 = 0x2da7f0;
const EQUAL: u32 = 0x312630;
const SET_TRANSFORM: u32 = 0x3126f0;
const HANDLE_BUFFER: u32 = 0x30d870;
const FREE_BUFFER: u32 = 0x30d900;
const PREFETCH: u32 = 0x372b50;
const UPDATE_AABB: u32 = 0x3728c0;
const COMPACT: u32 = 0x3158d0;
const CINFO_BASE: u32 = 0x315b50;

pub(crate) type Step = Result<TransferAbi, Trap>;
pub(crate) type Fault<T = ()> = Result<T, Trap>;

#[derive(Debug)]
pub(crate) enum Trap {
    Memory(GuestFault),
    Exception(u32, GuestException),
    Unmodelled(u32),
}

impl From<GuestFault> for Trap {
    fn from(fault: GuestFault) -> Self {
        Self::Memory(fault)
    }
}

pub(crate) type Body = fn(u32, &mut M) -> Step;

pub(crate) struct Site {
    pub(crate) entry: u32,
    /// The body's length and FNV-1a, so only the retail bytes bind.
    pub(crate) len: usize,
    pub(crate) hash: u64,
    pub(crate) run: Body,
    /// The return addresses of its calls.
    pub(crate) resumes: &'static [u32],
    /// The callees named in the body.
    pub(crate) targets: &'static [u32],
}

pub(crate) const fn site(
    entry: u32,
    len: usize,
    hash: u64,
    run: Body,
    resumes: &'static [u32],
    targets: &'static [u32],
) -> Site {
    Site {
        entry,
        len,
        hash,
        run,
        resumes,
        targets,
    }
}

// In address order.
#[rustfmt::skip]
static SITES: &[Site] = &[
    site(0x2df210, 12, 0x729922b3ed9cebfc, shape_cinfo, &[], &[]),
    site(0x2df220, 197, 0xa4fa0445f61e25ac, shape_projection, &[0x2df269], &[]),
    site(0x2e5990, 115, 0xce790a7702886ed2, reset_creation_functions, &[], &[]),
    site(0x2e5a20, 98, 0xe220f41adf476d7d, register_contact_manager,
        &[0x2e5a57, 0x2e5a70], &[]),
    site(0x2e5fa0, 37, 0xde274a4588da71ec, free_agent_array, &[0x2e5fc3], &[]),
    site(0x2e5fd0, 162, 0x577e94714e491a9f, dispatcher_construct, &[0x2e606a], &[RESET_CREATION]),
    site(0x2e6080, 209, 0x7ba589cb307be3ca, dispatcher_destruct,
        &[0x2e60d7, 0x2e610c, 0x2e6138], &[]),
    site(0x2ed7b0, 22, 0x3703362c2a443079, agent_penetrations, &[0x2ed7c3], &[]),
    site(0x2ed810, 149, 0x8662a6e447007fe4, agent_construct, &[0x2ed883, 0x2ed88d], &[]),
    site(0x2fbb40, 35, 0x04bf7ef5fef45a51, child_count, &[0x2fbb4b, 0x2fbb59], &[]),
    site(0x2fbb70, 335, 0x87cf17c63482eb06, cast_ray,
        &[0x2fbbc2, 0x2fbbdd, 0x2fbbee, 0x2fbc06, 0x2fbc12, 0x2fbc2f, 0x2fbc41, 0x2fbc52,
          0x2fbc6a], &[]),
    site(0x2fbcc0, 245, 0x95aa141596b396e1, get_aabb,
        &[0x2fbd10, 0x2fbd24, 0x2fbd34, 0x2fbd41, 0x2fbd55, 0x2fbd7b], &[]),
    site(0x2fbdc0, 197, 0x1c3384da949d9726, maximum_projection,
        &[0x2fbe0b, 0x2fbe22, 0x2fbe2a, 0x2fbe47], &[]),
    site(0x2fbe90, 314, 0xe5d62635f67c8d21, cast_ray_with_collector,
        &[0x2fbedd, 0x2fbef5, 0x2fbf1c, 0x2fbf24, 0x2fbf32, 0x2fbf4f, 0x2fbf61, 0x2fbf88,
          0x2fbf90], &[]),
    site(0x2fdfb0, 25, 0x055286cdca712d41, callback_aabb, &[], &[]),
    site(0x30af20, 82, 0x06ff0444cba6e616, collidable_added, &[0x30af63], &[]),
    site(0x30af80, 64, 0x05dffc2bab748356, collidable_removed, &[0x30afb5], &[]),
    site(0x30afc0, 35, 0x251f4b5512f06299, aabb_get_cinfo, &[0x30afce], &[BASE_GET_CINFO]),
    site(0x30aff0, 132, 0x2ac3baa505ac027e, aabb_update_from_cinfo,
        &[0x30b006, 0x30b06c], &[BASE_UPDATE, UPDATE_BROADPHASE]),
    site(0x30b080, 30, 0x19ef9375cb9c095f, set_aabb, &[], &[UPDATE_BROADPHASE]),
    site(0x30b0a0, 104, 0x7f772bea83bb03c0, remove_overlapping,
        &[0x30b0e1], &[COLLIDABLE_REMOVED]),
    site(0x30b110, 22, 0x0ac3f1d08b345ec8, calc_aabb, &[], &[]),
    site(0x30b130, 353, 0xeeda7175b5b0d08b, phantom_cast_ray, &[0x30b276], &[]),
    site(0x30b2a0, 146, 0xac61ce8eb694f27f, add_overlapping,
        &[0x30b2f1, 0x30b31d], &[COLLIDABLE_ADDED, RESERVE_MORE]),
    site(0x30b340, 87, 0xdae623198e9dc1ed, shape_phantom_base, &[], &[]),
    site(0x30b3a0, 161, 0x36b8d2364b921c34, world_object_destruct,
        &[0x30b3e4, 0x30b3fb, 0x30b421, 0x30b430], &[RELEASE_REFERENCE, COLLIDABLE_DESTRUCT]),
    site(0x30b480, 135, 0xd64c42c0dbc5f26d, aabb_construct, &[], &[]),
    site(0x30b510, 115, 0x1c618fde0a53e93b, aabb_destruct,
        &[0x30b563, 0x30b573], &[PHANTOM_DESTRUCT]),
    site(0x30b6a0, 12, 0xb4fae8287594ac7d, simple_cinfo, &[0x30b6a8], &[SHAPE_CINFO]),
    site(0x30b6f0, 9, 0x778b27e070dac19e, serialize_cinfo, &[], &[SERIALIZE]),
    site(0x30b710, 97, 0x1b565d2e38c638be, set_path, &[], &[]),
    site(0x30b780, 133, 0xf5ce2bda9f2d19f0, set_shape, &[0x30b79c, 0x30b7b2, 0x30b7c9, 0x30b7f0, 0x30b7fc], &[RELEASE_REFERENCE, UPDATE_BROADPHASE]),
    site(0x30b810, 297, 0x4163e6b6fc0e4379, linear_cast, &[0x30b855, 0x30b895, 0x30b8d3, 0x30b903, 0x30b92a], &[UPDATE_BROADPHASE, SET_PATH]),
    site(0x30b940, 97, 0xef65467b663e5485, closest_points, &[0x30b973, 0x30b993], &[]),
    site(0x30b9b0, 97, 0x6c22b95afdcf7a55, penetrations, &[0x30b9e3, 0x30ba03], &[]),
    site(0x30ba20, 143, 0x0e8ee710e3c6d61b, remove_overlap, &[0x30ba75, 0x30ba8e], &[COLLIDABLE_REMOVED]),
    site(0x30bab0, 150, 0x3b40da11234f4034, add_overlap, &[0x30bb03, 0x30bb2f], &[COLLIDABLE_ADDED, RESERVE_MORE]),
    site(0x312630, 117, 0x03b0932d10df59f5, approximately_equal, &[0x312651], &[EQUAL_BASE]),
    site(0x3126b0, 63, 0xe2f4c84e5fd00e26, shape_get_cinfo, &[0x3126be], &[BASE_GET_CINFO]),
    site(0x3126f0, 106, 0x997c6b38a6d8dc4c, set_transform,
        &[0x312746, 0x312752], &[UPDATE_BROADPHASE]),
    site(0x312760, 39, 0x13e982962931472a, shape_calc_aabb, &[0x312783], &[]),
    site(0x312790, 59, 0x323863ca9cac9ca3, shape_update_from_cinfo,
        &[0x31279e, 0x3127b9, 0x3127c6], &[BASE_UPDATE, EQUAL, SET_TRANSFORM]),
    site(0x312800, 198, 0xc25b969513651efb, shape_construct,
        &[0x312834, 0x312882], &[SHAPE_PHANTOM_BASE]),
    site(0x3158d0, 57, 0x3c23bd2c9e8578b3, compact_listeners, &[], &[]),
    site(0x315910, 49, 0x3065681684e10cdc, add_overlap_listener, &[0x31592b], &[RESERVE_MORE]),
    site(0x315950, 180, 0x8ed88ab4d0c6cd8b, phantom_destruct,
        &[0x315995, 0x3159be, 0x3159e4, 0x3159f3], &[WORLD_OBJECT_DESTRUCT]),
    site(0x315a10, 302, 0x931e160957fad947, update_broadphase,
        &[0x315a46, 0x315a61, 0x315aa2, 0x315abd, 0x315acc, 0x315b05, 0x315b0d, 0x315b1b,
          0x315b2c],
        &[HANDLE_BUFFER, PREFETCH, UPDATE_AABB, COMPACT, FREE_BUFFER]),
    site(0x315b50, 27, 0xd860e44d3d7526c2, world_object_cinfo, &[], &[]),
    site(0x315be0, 22, 0x60dd03d14b8a8a4c, entity_cinfo, &[0x315be8], &[CINFO_BASE]),
    site(0x315c00, 133, 0x19c710f30dbdfd52, entity_deleted,
        &[0x315c20, 0x315c47, 0x315c77], &[]),
    site(0x315c90, 133, 0x2d9bcee729a38e06, entity_removed,
        &[0x315cb0, 0x315cd7, 0x315d07], &[]),
    site(0x315d20, 107, 0x12d390a940e106ec, contact_added, &[0x315d43], &[]),
    site(0x315d90, 107, 0x220b800c2f3e5955, contact_removed, &[0x315db4], &[]),
    site(0x315e00, 107, 0xc995037bac8ab221, contact_process, &[0x315e24], &[]),
    site(0x315e70, 122, 0xf5300eec60879c5f, add_pair, &[0x315ea5, 0x315ed1, 0x315ee6], &[]),
    site(0x315ef0, 97, 0xa49e1130c3c78311, remove_pair, &[0x315f1f], &[]),
];

/// Code whose address the bodies store: the slots of their vtables, the empty
/// creation function and the exception handlers.
const STORED: &[u32] = &[
    0x2ed770, 0x2ed7b0, 0x2ed7f0, 0x2ed800, 0x2f4380, 0x374868, 0x72c70, 0x99810, 0xa9ef0,
    NO_AGENT, 0x2d7210, 0x2d7240, 0x2e6160, 0x30b0a0, 0x30b110, 0x30b2a0, 0x30b450, 0x30b590,
    0x30b5c0, 0x30b5f0, 0x30b600, 0x30b640, 0x30b6b0, 0x30b6f0, 0x3122a0, 0x312760, 0x3127d0,
    0x315b40, 0x315b70, 0x315b90, 0x32131e, 0x374274, 0x3751b3, 0x3751c8, 0x3759c8, 0x375c6e,
    0x375c90,
];

fn site_at(entry: u32) -> Option<&'static Site> {
    let i = SITES.binary_search_by_key(&entry, |s| s.entry).ok()?;
    Some(&SITES[i])
}

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The code the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    SITES
        .iter()
        .flat_map(|s| s.targets.iter().copied())
        .chain(STORED.iter().copied())
        .filter(|&t| site_at(t).is_none())
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let site = site_at(entry)
            .ok_or_else(|| anyhow::anyhow!("unknown Havok phantom method at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate Havok phantom method or resume at {entry:#x}"
        );
        ensure!(
            fnv64(x.bytes_at(entry, site.len)?) == site.hash,
            "unexpected Havok phantom method at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            execute(site, entry, cpu, ctx)
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                execute(site, pc, cpu, ctx)
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

/// Release the memory guard before recording the fault and its backtrace.
pub(crate) fn execute(
    site: &Site,
    pc: u32,
    cpu: &mut CpuAbi,
    ctx: &mut ExecCtx,
) -> Result<TransferAbi, GuestFault> {
    let rt = ctx.runtime().clone();
    let result = (site.run)(
        pc,
        &mut M {
            c: cpu,
            g: &mut ctx.memory(),
            rt: &rt,
        },
    );
    match result {
        Ok(transfer) => Ok(transfer),
        Err(Trap::Memory(fault)) => Err(fault),
        Err(Trap::Exception(pc, exception)) => {
            cpu.eip = pc;
            Ok(TransferAbi::fault(ctx.emit(Event::GuestException {
                pc,
                saved_eip: pc,
                exception,
                backtrace: ctx.backtrace(pc),
            })))
        }
        Err(Trap::Unmodelled(pc)) => {
            cpu.eip = pc;
            Ok(TransferAbi::stop(ctx.emit(Event::GeneratedStop {
                pc,
                saved_eip: pc,
                reason: runtime::events::StopReason::Unmodelled,
                backtrace: ctx.backtrace(pc),
            })))
        }
    }
}

// The guest state the bodies act on, one method per instruction effect.

/// x87 memory operands, keeping the guest's fault.
struct Operands<'a> {
    g: &'a mut Guest,
    fault: Option<GuestFault>,
}

impl recomp::x87::Mem for Operands<'_> {
    fn read(&mut self, addr: u32, buf: &mut [u8]) -> Result<(), u32> {
        self.g.read_bytes(addr, buf, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), u32> {
        self.g.write_bytes(addr, data, 1).map_err(|fault| {
            self.fault = Some(fault);
            addr
        })
    }
}

pub(crate) struct M<'a> {
    pub(crate) c: &'a mut CpuAbi,
    pub(crate) g: &'a mut Guest,
    pub(crate) rt: &'a Arc<Runtime>,
}

impl M<'_> {
    // Memory and stack.

    pub(crate) fn r32(&self, a: u32) -> Fault<u32> {
        Ok(self.g.u32(a)?)
    }

    pub(crate) fn r16(&self, a: u32) -> Fault<u32> {
        Ok(u16::from_le_bytes(self.g.read::<2>(a)?).into())
    }

    pub(crate) fn r8(&self, a: u32) -> Fault<u32> {
        Ok(self.g.read::<1>(a)?[0].into())
    }

    pub(crate) fn w32(&mut self, a: u32, v: u32) -> Fault {
        Ok(self.g.set_u32(a, v)?)
    }

    pub(crate) fn w16(&mut self, a: u32, v: u32) -> Fault {
        Ok(self.g.write(a, (v as u16).to_le_bytes())?)
    }

    pub(crate) fn w8(&mut self, a: u32, v: u32) -> Fault {
        Ok(self.g.write(a, [v as u8])?)
    }

    /// `esp+offset`.
    pub(crate) fn sp(&self, offset: u32) -> u32 {
        self.c.esp.wrapping_add(offset)
    }

    /// `[esp+offset]`.
    pub(crate) fn s(&self, offset: u32) -> Fault<u32> {
        self.r32(self.sp(offset))
    }

    pub(crate) fn set_s(&mut self, offset: u32, v: u32) -> Fault {
        self.w32(self.sp(offset), v)
    }

    /// `[ebp+offset]`.
    pub(crate) fn arg(&self, offset: u32) -> Fault<u32> {
        self.r32(self.c.ebp.wrapping_add(offset))
    }

    pub(crate) fn push(&mut self, v: u32) -> Fault {
        Ok(push(self.c, self.g, v)?)
    }

    pub(crate) fn pop(&mut self) -> Fault<u32> {
        Ok(pop(self.c, self.g)?)
    }

    /// `push ebp; mov ebp,esp; and esp,-16`.
    pub(crate) fn align_frame(&mut self) -> Fault {
        self.push(self.c.ebp)?;
        self.c.ebp = self.c.esp;
        self.c.esp = self.and(self.c.esp, 0xffff_fff0);
        Ok(())
    }

    /// `mov esp,ebp; pop ebp; ret cleanup`.
    pub(crate) fn leave(&mut self, cleanup: u32) -> Step {
        self.c.esp = self.c.ebp;
        self.c.ebp = self.pop()?;
        self.ret(cleanup)
    }

    pub(crate) fn ret(&mut self, cleanup: u32) -> Step {
        Ok(self.g.ret(self.c, cleanup)?)
    }

    pub(crate) fn call(&mut self, target: u32, resume: u32) -> Step {
        Ok(self.g.call(self.c, target, resume)?)
    }

    /// `call dword ptr [a]`.
    pub(crate) fn call_at(&mut self, a: u32, resume: u32) -> Step {
        let target = self.r32(a)?;
        self.call(target, resume)
    }

    /// `push -1; push handler; mov eax,fs:[0]; push eax; mov fs:[0],esp`.
    pub(crate) fn seh(&mut self, handler: u32) -> Fault {
        self.push(u32::MAX)?;
        self.push(handler)?;
        self.c.eax = self.r32(self.c.fs_base)?;
        self.push(self.c.eax)?;
        self.w32(self.c.fs_base, self.c.esp)
    }

    /// Write `name` at the stream record in ECX, pass the time-stamp
    /// counter's low word through `[esp+slot]` and EAX or EDX into the
    /// record, and advance the cursor.
    pub(crate) fn record(&mut self, name: u32, slot: u32, into_edx: bool) -> Fault {
        self.w32(self.c.ecx, name)?;
        let now = self.rt.read_tsc();
        (self.c.eax, self.c.edx) = (now as u32, (now >> 32) as u32);
        self.set_s(slot, self.c.eax)?;
        let low = self.s(slot)?;
        if into_edx {
            self.c.edx = low;
        } else {
            self.c.eax = low;
        }
        Ok(())
    }

    // Integer.

    pub(crate) fn add(&mut self, a: u32, b: u32) -> u32 {
        add_flags(self.c, a, b);
        a.wrapping_add(b)
    }

    pub(crate) fn sub(&mut self, a: u32, b: u32) -> u32 {
        sub_flags(self.c, a, b, 32);
        a.wrapping_sub(b)
    }

    pub(crate) fn cmp(&mut self, a: u32, b: u32) {
        sub_flags(self.c, a, b, 32);
    }

    pub(crate) fn and(&mut self, a: u32, b: u32) -> u32 {
        logic_flags(self.c, a & b);
        a & b
    }

    pub(crate) fn test(&mut self, v: u32) {
        logic_flags(self.c, v);
    }

    pub(crate) fn test8(&mut self, v: u32) {
        logic_flags(self.c, v as u8 as i8 as u32);
    }

    /// `xor r,r`.
    pub(crate) fn zero(&mut self) -> u32 {
        logic_flags(self.c, 0);
        0
    }

    /// `inc` and `dec` keep CF.
    pub(crate) fn keeping_carry(&mut self, f: impl FnOnce(&mut Self)) {
        let (carry, defined) = (self.c.eflags & 1, self.c.eflags_defined & 1);
        f(self);
        self.c.eflags = (self.c.eflags & !1) | carry;
        self.c.eflags_defined = (self.c.eflags_defined & !1) | defined;
    }

    pub(crate) fn inc(&mut self, a: u32) -> u32 {
        self.keeping_carry(|m| {
            m.add(a, 1);
        });
        a.wrapping_add(1)
    }

    pub(crate) fn dec(&mut self, a: u32) -> u32 {
        self.keeping_carry(|m| m.cmp(a, 1));
        a.wrapping_sub(1)
    }

    /// `inc word ptr [a]` or `dec word ptr [a]`.
    pub(crate) fn step_word(&mut self, a: u32, up: bool) -> Fault {
        let old = self.r16(a)?;
        let new = if up { old + 1 } else { old.wrapping_sub(1) } & 0xffff;
        self.w16(a, new)?;
        self.keeping_carry(|m| {
            if up {
                logic_flags(m.c, new as u16 as i16 as u32);
                let auxiliary = (old ^ 1 ^ new) & 0x10;
                let overflow = u32::from(old == 0x7fff) << 11;
                m.c.eflags = (m.c.eflags & !0x810) | auxiliary | overflow;
                m.c.eflags_defined |= 0x810;
            } else {
                sub_flags(m.c, old, 1, 16);
            }
        });
        Ok(())
    }

    /// `shl a,count`. OF is defined only for a count of one; AF never.
    pub(crate) fn shl(&mut self, a: u32, count: u32) -> u32 {
        if count == 0 {
            return a;
        }
        let value = a << count;
        let carry = (a >> (32 - count)) & 1;
        logic_flags(self.c, value);
        self.c.eflags = (self.c.eflags & !0x801) | carry;
        self.c.eflags_defined |= 1;
        if count == 1 {
            self.c.eflags |= ((value >> 31) ^ carry) << 11;
            self.c.eflags_defined |= 0x800;
        } else {
            self.c.eflags_defined &= !0x800;
        }
        value
    }

    pub(crate) fn zf(&self) -> bool {
        self.c.eflags & 0x40 != 0
    }

    pub(crate) fn sf(&self) -> bool {
        self.c.eflags & 0x80 != 0
    }

    /// `jl` taken.
    pub(crate) fn less(&self) -> bool {
        self.sf() != (self.c.eflags & 0x800 != 0)
    }

    /// `jae` not taken: `jb`.
    pub(crate) fn below(&self) -> bool {
        self.c.eflags & 1 != 0
    }

    // SSE. `pc` names the instruction that faults.

    pub(crate) fn aligned(pc: u32, a: u32) -> Fault {
        if a & 0xf != 0 {
            return Err(Trap::Exception(pc, GuestException::GeneralProtection));
        }
        Ok(())
    }

    /// `movaps xmm[r],[a]`.
    pub(crate) fn load(&mut self, pc: u32, r: usize, a: u32) -> Fault {
        Self::aligned(pc, a)?;
        self.c.xmm[r] = self.g.read(a)?;
        Ok(())
    }

    /// `movaps [a],xmm[r]`.
    pub(crate) fn store(&mut self, pc: u32, a: u32, r: usize) -> Fault {
        Self::aligned(pc, a)?;
        Ok(self.g.write(a, self.c.xmm[r])?)
    }

    pub(crate) fn x(&self, r: usize) -> u128 {
        u128::from_le_bytes(self.c.xmm[r])
    }

    pub(crate) fn set_x(&mut self, r: usize, v: u128) {
        self.c.xmm[r] = v.to_le_bytes();
    }

    /// `movss xmm[r],[a]`: the upper lanes clear.
    pub(crate) fn load_ss(&mut self, r: usize, a: u32) -> Fault {
        let v = self.r32(a)?;
        self.set_x(r, v.into());
        Ok(())
    }

    pub(crate) fn mov(&mut self, to: usize, from: usize) {
        self.c.xmm[to] = self.c.xmm[from];
    }

    pub(crate) fn andps(&mut self, r: usize, s: usize) {
        self.set_x(r, self.x(r) & self.x(s));
    }

    /// `shufps xmm[to],xmm[from],order`.
    pub(crate) fn shuf(&mut self, to: usize, from: usize, order: u32) {
        let (a, b) = (self.x(to), self.x(from));
        let pick =
            |v: u128, at: u32| (v >> (32 * (order >> (2 * at) & 3)) & 0xffff_ffff) << (32 * at);
        self.set_x(to, pick(a, 0) | pick(a, 1) | pick(b, 2) | pick(b, 3));
    }

    /// `movaps to,from; shufps to,src,order`.
    pub(crate) fn spread(&mut self, to: usize, from: usize, src: usize, order: u32) {
        self.mov(to, from);
        self.shuf(to, src, order);
    }

    pub(crate) fn sse(&mut self, pc: u32, op: SseOp, r: usize, s: usize) -> Fault {
        // `cmpltps` is predicate 1.
        let args = [self.x(r), self.x(s), 1];
        let v = ir::interp::sse_op(&mut self.c.mxcsr, op, &args)
            .map_err(|_| Trap::Exception(pc, GuestException::SimdException))?;
        self.set_x(r, v);
        Ok(())
    }

    pub(crate) fn movmskps(&self, r: usize) -> u32 {
        let v = self.x(r);
        (0..4).map(|i| ((v >> (32 * i + 31)) as u32 & 1) << i).sum()
    }

    // x87.

    /// One x87 instruction at `pc`, with its memory operand if it has one.
    pub(crate) fn x87(&mut self, pc: u32, code: &[u8], operand: Option<u32>) -> Fault {
        // `fnstsw` does not wait, and leaves the last-instruction record.
        let status_read = code == [0xdf, 0xe0];
        if !status_read && self.c.x87.status & 0x80 != 0 {
            return Err(Trap::Exception(
                pc,
                GuestException::FpError {
                    status: self.c.x87.status,
                },
            ));
        }
        let mut interp = lifted::cpu::to_interp(self.c);
        let mut io = Operands {
            g: self.g,
            fault: None,
        };
        let ins = Decoder::with_ip(32, code, pc.into(), DecoderOptions::NONE).decode();
        if recomp::x87::exec(&mut interp, &mut io, &ins).is_err() {
            return Err(io.fault.map_or(Trap::Unmodelled(pc), Trap::Memory));
        }
        if status_read {
            self.c.eax = lifted::cpu::from_interp(&interp).eax;
            return Ok(());
        }
        interp.x87.instruction_pointer = pc;
        interp.x87.instruction_selector = GUEST_CS;
        interp.x87.opcode = u16::from(code[0] & 7) << 8 | u16::from(code[1]);
        if let Some(at) = operand {
            interp.x87.data_pointer = at;
            interp.x87.data_selector = GUEST_DS;
        }
        self.c.x87 = lifted::cpu::from_interp(&interp).x87;
        Ok(())
    }
}

// The collision dispatcher.

/// `resetCreationFunctions`: every pair of the 32 shape types back to no
/// agent. The outer counter is the slot the first push made.
fn reset_creation_functions(_: u32, m: &mut M) -> Step {
    m.push(m.c.ecx)?;
    m.push(m.c.ebx)?;
    m.push(m.c.ebp)?;
    m.push(m.c.esi)?;
    m.push(m.c.edi)?;
    m.c.eax = m.c.ecx.wrapping_add(0x118c);
    m.c.edx = m.c.ecx.wrapping_add(0x418e);
    m.set_s(0x10, 0x20)?;
    m.c.ebx = NO_AGENT;
    m.c.edi = NO_AGENT;
    loop {
        m.c.esi = 0x20;
        loop {
            m.c.ebp = m.r32(m.c.ecx.wrapping_add(8))?;
            m.w32(m.c.eax.wrapping_sub(0x1000), m.c.ebp)?;
            m.w32(m.c.eax, NO_AGENT)?;
            m.w32(m.c.eax.wrapping_add(0x1000), m.c.ebx)?;
            m.w32(m.c.eax.wrapping_add(0x2000), m.c.edi)?;
            m.w8(m.c.edx, 0x64)?;
            m.c.eax = m.add(m.c.eax, 4);
            m.c.edx = m.add(m.c.edx, 3);
            m.c.esi = m.dec(m.c.esi);
            if m.zf() {
                break;
            }
        }
        let outer = m.s(0x10)?;
        let next = m.dec(outer);
        m.set_s(0x10, next)?;
        if m.zf() {
            break;
        }
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    m.c.ecx = m.pop()?;
    m.ret(0)
}

/// `registerContactMgrFactoryWithAll(factory, type)`: the type's row and
/// column of factories take the new one's reference.
fn register_contact_manager(pc: u32, m: &mut M) -> Step {
    match pc {
        0x2e5a20 => {
            m.c.eax = m.s(8)?;
            m.push(m.c.ebx)?;
            m.push(m.c.ebp)?;
            m.push(m.c.esi)?;
            m.c.esi = m.s(0x10)?;
            m.c.edx = m.c.eax;
            m.c.edx = m.shl(m.c.edx, 5);
            m.push(m.c.edi)?;
            m.c.ebx = m.c.edx.wrapping_add(m.c.ecx).wrapping_add(0x0c);
            m.c.edi =
                m.c.ecx
                    .wrapping_add(m.c.eax.wrapping_mul(4))
                    .wrapping_add(0x0c);
            m.c.ebp = 8;
            replace_row(m)
        }
        0x2e5a57 => replaced_row(m),
        _ => replaced_column(m),
    }
}

/// Drop the reference the factory at `[ecx]` holds, returning its vtable
/// call when that was the last one.
fn release_factory(m: &mut M, slot: u32) -> Fault<bool> {
    m.step_word(m.c.esi.wrapping_add(6), true)?;
    m.c.ecx = m.r32(slot)?;
    m.step_word(m.c.ecx.wrapping_add(6), false)?;
    let left = m.r16(m.c.ecx.wrapping_add(6))?;
    sub_flags(m.c, left, 0, 16);
    Ok(m.zf())
}

fn replace_row(m: &mut M) -> Step {
    if release_factory(m, m.c.edi)? {
        m.c.eax = m.r32(m.c.ecx)?;
        m.push(1)?;
        return m.call_at(m.c.eax, 0x2e5a57);
    }
    replaced_row(m)
}

fn replaced_row(m: &mut M) -> Step {
    m.w32(m.c.edi, m.c.esi)?;
    if release_factory(m, m.c.ebx)? {
        m.c.edx = m.r32(m.c.ecx)?;
        m.push(1)?;
        return m.call_at(m.c.edx, 0x2e5a70);
    }
    replaced_column(m)
}

fn replaced_column(m: &mut M) -> Step {
    m.w32(m.c.ebx, m.c.esi)?;
    m.c.ebx = m.add(m.c.ebx, 4);
    m.c.edi = m.add(m.c.edi, 0x20);
    m.c.ebp = m.dec(m.c.ebp);
    if !m.zf() {
        return replace_row(m);
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    m.ret(8)
}

/// Free the storage of the `hkArray` of 28-byte records at ECX.
fn free_agent_array(pc: u32, m: &mut M) -> Step {
    if pc == 0x2e5fa0 {
        m.c.edx = m.c.ecx;
        m.c.eax = m.r32(m.c.edx.wrapping_add(8))?;
        m.test(m.c.eax);
        if m.sf() {
            return m.ret(0);
        }
        m.c.ecx = m.r32(MEMORY)?;
        m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
        m.c.eax = imul(m.c, m.c.eax, 0x1c);
        m.push(m.c.esi)?;
        m.c.esi = m.r32(m.c.ecx)?;
        m.push(0x12)?;
        m.push(m.c.eax)?;
        m.c.eax = m.r32(m.c.edx)?;
        m.push(m.c.eax)?;
        return m.call_at(m.c.esi.wrapping_add(0x14), 0x2e5fc3);
    }
    m.c.esi = m.pop()?;
    m.ret(0)
}

fn dispatcher_construct(pc: u32, m: &mut M) -> Step {
    if pc != 0x2e5fd0 {
        m.c.edi = m.pop()?;
        m.c.eax = m.c.esi;
        m.c.esi = m.pop()?;
        m.c.ebp = m.pop()?;
        return m.ret(8);
    }
    m.c.eax = m.s(4)?;
    m.c.edx = m.s(8)?;
    m.push(m.c.ebp)?;
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.w32(m.c.esi.wrapping_add(8), m.c.eax)?;
    m.w16(m.c.esi.wrapping_add(6), 1)?;
    m.w32(m.c.esi, 0x41_2704)?;
    m.c.ecx = m.zero();
    m.w32(m.c.esi.wrapping_add(0x4d90), m.c.ecx)?;
    m.w32(m.c.esi.wrapping_add(0x4d94), m.c.ecx)?;
    m.c.eax = 0x8000_0000;
    m.w32(m.c.esi.wrapping_add(0x4d98), m.c.eax)?;
    m.w32(m.c.esi.wrapping_add(0x4da4), m.c.eax)?;
    m.w32(m.c.esi.wrapping_add(0x4d9c), m.c.ecx)?;
    m.w32(m.c.esi.wrapping_add(0x4da0), m.c.ecx)?;
    m.push(m.c.edi)?;
    m.w8(m.c.esi.wrapping_add(0x4d8c), m.c.ecx)?;
    m.w8(m.c.esi.wrapping_add(0x4d8d), 1)?;
    m.c.eax = m.c.esi.wrapping_add(0x0c);
    m.c.ebp = 8;
    loop {
        m.c.edi = 8;
        loop {
            m.cmp(m.c.edx, m.c.ecx);
            m.w32(m.c.eax, m.c.edx)?;
            if !m.zf() {
                m.step_word(m.c.edx.wrapping_add(6), true)?;
            }
            m.c.eax = m.add(m.c.eax, 4);
            m.c.edi = m.dec(m.c.edi);
            if m.zf() {
                break;
            }
        }
        m.c.ebp = m.dec(m.c.ebp);
        if m.zf() {
            break;
        }
    }
    m.c.eax = m.c.esi.wrapping_add(0x10c);
    loop {
        m.c.edx = 1;
        m.c.edx = m.shl(m.c.edx, m.c.ecx & 31);
        m.c.ecx = m.inc(m.c.ecx);
        m.c.eax = m.add(m.c.eax, 4);
        m.cmp(m.c.ecx, 0x20);
        m.w32(m.c.eax.wrapping_sub(4), m.c.edx)?;
        if !m.less() {
            break;
        }
    }
    m.c.ecx = m.c.esi;
    m.call(RESET_CREATION, 0x2e606a)
}

fn dispatcher_destruct(pc: u32, m: &mut M) -> Step {
    match pc {
        0x2e6080 => {
            m.seh(0x37_4274)?;
            m.push(m.c.ecx)?;
            m.push(m.c.ebx)?;
            m.push(m.c.ebp)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.set_s(0x10, m.c.edi)?;
            m.w32(m.c.edi, 0x41_2704)?;
            m.set_s(0x1c, 2)?;
            m.c.esi = m.c.edi.wrapping_add(0x0c);
            m.c.ebp = 8;
            m.c.ebx = 8;
            release_managers(m)
        }
        0x2e60d7 => {
            if next_manager(m)? {
                release_managers(m)
            } else {
                free_dispatcher_arrays(m)
            }
        }
        0x2e610c => free_second_array(m),
        _ => {
            m.c.ecx = m.s(0x14)?;
            m.w32(m.c.edi, 0x45_2c30)?;
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            m.c.ebp = m.pop()?;
            m.c.ebx = m.pop()?;
            m.w32(m.c.fs_base, m.c.ecx)?;
            m.add_esp(0x10);
            m.ret(0)
        }
    }
}

/// Advance over the 8 by 8 contact manager table; false when done.
fn next_manager(m: &mut M) -> Fault<bool> {
    m.c.esi = m.add(m.c.esi, 4);
    m.c.ebx = m.dec(m.c.ebx);
    if !m.zf() {
        return Ok(true);
    }
    m.c.ebp = m.dec(m.c.ebp);
    if !m.zf() {
        m.c.ebx = 8;
        return Ok(true);
    }
    Ok(false)
}

fn release_managers(m: &mut M) -> Step {
    loop {
        m.c.ecx = m.r32(m.c.esi)?;
        m.test(m.c.ecx);
        if !m.zf() {
            m.step_word(m.c.ecx.wrapping_add(6), false)?;
            let left = m.r16(m.c.ecx.wrapping_add(6))?;
            sub_flags(m.c, left, 0, 16);
            if m.zf() {
                m.c.eax = m.r32(m.c.ecx)?;
                m.push(1)?;
                return m.call_at(m.c.eax, 0x2e60d7);
            }
        }
        if !next_manager(m)? {
            return free_dispatcher_arrays(m);
        }
    }
}

fn free_dispatcher_arrays(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.edi.wrapping_add(0x4da4))?;
    m.test(m.c.eax);
    m.w8(m.sp(0x1c), 1)?;
    if m.sf() {
        return free_second_array(m);
    }
    m.c.edx = m.r32(m.c.edi.wrapping_add(0x4d9c))?;
    m.c.ecx = m.r32(MEMORY)?;
    m.c.esi = m.r32(m.c.ecx)?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.c.eax = imul(m.c, m.c.eax, 0x1c);
    m.push(0x12)?;
    m.push(m.c.eax)?;
    m.push(m.c.edx)?;
    m.call_at(m.c.esi.wrapping_add(0x14), 0x2e610c)
}

fn free_second_array(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.edi.wrapping_add(0x4d98))?;
    m.test(m.c.eax);
    m.w8(m.sp(0x1c), 0)?;
    if m.sf() {
        return dispatcher_destruct(0x2e6138, m);
    }
    m.c.ecx = m.r32(MEMORY)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.push(0x12)?;
    m.c.eax = m.shl(m.c.eax, 3);
    m.push(m.c.eax)?;
    m.c.eax = m.r32(m.c.edi.wrapping_add(0x4d90))?;
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(0x14), 0x2e6138)
}

impl M<'_> {
    fn add_esp(&mut self, n: u32) {
        self.c.esp = self.add(self.c.esp, n);
    }

    fn sub_esp(&mut self, n: u32) {
        self.c.esp = self.sub(self.c.esp, n);
    }
}

// Shape collections.

fn child_count(pc: u32, m: &mut M) -> Step {
    if pc == 0x2fbb40 {
        m.push(m.c.esi)?;
        m.c.esi = m.c.ecx;
        m.c.eax = m.r32(m.c.esi)?;
        m.push(m.c.edi)?;
        m.c.edi = m.zero();
        return m.call_at(m.c.eax.wrapping_add(0x2c), 0x2fbb4b);
    }
    // Both returns test the key the same way.
    m.cmp(m.c.eax, u32::MAX);
    if !m.zf() {
        m.c.edx = m.r32(m.c.esi)?;
        m.push(m.c.eax)?;
        m.c.ecx = m.c.esi;
        m.c.edi = m.inc(m.c.edi);
        return m.call_at(m.c.edx.wrapping_add(0x30), 0x2fbb59);
    }
    m.c.eax = m.c.edi;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.ret(0)
}

/// The collection queries' opening: the aligned frame and the profiling
/// record `name`.
fn query_frame(m: &mut M, locals: u32, name: u32, slot: u32) -> Fault {
    m.align_frame()?;
    m.sub_esp(locals);
    m.c.eax = m.r32(LIMIT)?;
    m.push(m.c.ebx)?;
    m.push(m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.c.ecx = m.r32(CURSOR)?;
    m.cmp(m.c.ecx, m.c.eax);
    m.push(m.c.edi)?;
    if m.below() {
        m.record(name, slot, false)?;
        m.w32(m.c.ecx.wrapping_add(4), m.c.eax)?;
        m.c.ecx = m.add(m.c.ecx, 0x0c);
        m.w32(CURSOR, m.c.ecx)?;
    }
    Ok(())
}

/// The record that closes a query.
fn close_record(m: &mut M, slot: u32) -> Fault {
    m.c.ecx = m.r32(CURSOR)?;
    m.cmp(m.c.ecx, m.r32(LIMIT)?);
    if m.below() {
        m.record(0x41_22b4, slot, false)?;
        m.w32(m.c.ecx.wrapping_add(4), m.c.eax)?;
        m.c.ecx = m.add(m.c.ecx, 0x0c);
        m.w32(CURSOR, m.c.ecx)?;
    }
    Ok(())
}

/// `getFirstKey` or `getNextKey`: the key to EDI, or whether it was the end.
fn key(m: &mut M) -> bool {
    m.c.edi = m.c.eax;
    m.cmp(m.c.edi, u32::MAX);
    !m.zf()
}

/// `getNextKey(edi)`.
fn next_key(m: &mut M, resume: u32) -> Step {
    m.push(m.c.edi)?;
    m.c.ecx = m.c.esi;
    m.call_at(m.c.eax.wrapping_add(0x30), resume)
}

/// `getChildShape(edi, buffer)`, the buffer at `[esp+offset]`.
fn child_shape(m: &mut M, table: u32, offset: u32) -> Fault<u32> {
    m.c.ecx = m.sp(offset);
    m.push(m.c.ecx)?;
    m.push(m.c.edi)?;
    m.c.ecx = m.c.esi;
    Ok(table.wrapping_add(0x34))
}

fn cast_ray(pc: u32, m: &mut M) -> Step {
    match pc {
        0x2fbb70 => {
            query_frame(m, 0x114, 0x41_30fc, 0x14)?;
            m.c.ebx = m.arg(0x0c)?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(0x24))?;
            m.test(m.c.eax);
            m.c.edx = m.r32(m.c.esi)?;
            m.w8(m.sp(0x14), 0)?;
            m.c.ecx = m.c.esi;
            let resume = if m.zf() { 0x2fbbc2 } else { 0x2fbc12 };
            m.call_at(m.c.edx.wrapping_add(0x2c), resume)
        }
        0x2fbbc2 => {
            if key(m) {
                cast_child(m)
            } else {
                cast_done(m)
            }
        }
        0x2fbbdd => {
            m.c.ecx = m.arg(0x10)?;
            m.c.edx = m.r32(m.c.eax)?;
            m.push(m.c.ecx)?;
            m.push(m.c.ebx)?;
            m.c.ecx = m.sp(0x1b);
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.eax;
            m.call_at(m.c.edx.wrapping_add(0x20), 0x2fbbee)
        }
        0x2fbbee | 0x2fbc52 => {
            let hit = m.r8(m.c.eax)?;
            sub_flags(m.c, hit, 0, 8);
            if !m.zf() {
                m.c.edx = m.arg(0x10)?;
                m.w8(m.sp(0x14), 1)?;
                m.w32(m.c.edx.wrapping_add(0x10), m.c.edi)?;
            }
            let resume = if pc == 0x2fbbee { 0x2fbc06 } else { 0x2fbc6a };
            m.c.eax = m.r32(m.c.esi)?;
            next_key(m, resume)
        }
        0x2fbc06 => {
            if key(m) {
                cast_child(m)
            } else {
                cast_done(m)
            }
        }
        0x2fbc12 | 0x2fbc6a => {
            if key(m) {
                filter_child(m)
            } else {
                cast_done(m)
            }
        }
        0x2fbc2f => {
            let shown = m.r8(m.c.eax)?;
            sub_flags(m.c, shown, 0, 8);
            if m.zf() {
                m.c.eax = m.r32(m.c.esi)?;
                return next_key(m, 0x2fbc6a);
            }
            m.c.eax = m.r32(m.c.esi)?;
            let slot = child_shape(m, m.c.eax, 0x20)?;
            m.call_at(slot, 0x2fbc41)
        }
        _ => {
            m.c.ecx = m.arg(0x10)?;
            m.c.edx = m.r32(m.c.eax)?;
            m.push(m.c.ecx)?;
            m.push(m.c.ebx)?;
            m.c.ecx = m.sp(0x23);
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.eax;
            m.call_at(m.c.edx.wrapping_add(0x20), 0x2fbc52)
        }
    }
}

fn cast_child(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.esi)?;
    let slot = child_shape(m, m.c.eax, 0x20)?;
    m.call_at(slot, 0x2fbbdd)
}

/// Ask the input's ray shape collection filter about the child.
fn filter_child(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x24))?;
    m.c.eax = m.r32(m.c.ecx)?;
    m.push(m.c.edi)?;
    m.push(m.c.esi)?;
    m.push(m.c.ebx)?;
    m.c.edx = m.sp(0x1f);
    m.push(m.c.edx)?;
    m.call_at(m.c.eax, 0x2fbc2f)
}

fn cast_done(m: &mut M) -> Step {
    m.c.ecx = m.r32(CURSOR)?;
    m.cmp(m.c.ecx, m.r32(LIMIT)?);
    if m.below() {
        m.record(0x41_22b4, 0x1c, true)?;
        m.c.eax = m.arg(8)?;
        m.w32(m.c.ecx.wrapping_add(4), m.c.edx)?;
        m.c.ecx = m.add(m.c.ecx, 0x0c);
        m.w32(CURSOR, m.c.ecx)?;
        let hit = m.r8(m.sp(0x14))?;
        m.c.ecx = (m.c.ecx & !0xff) | hit;
        m.w8(m.c.eax, hit)?;
        m.c.edi = m.pop()?;
        m.c.esi = m.pop()?;
        m.c.ebx = m.pop()?;
    } else {
        m.c.eax = m.arg(8)?;
        let hit = m.r8(m.sp(0x14))?;
        m.c.edx = (m.c.edx & !0xff) | hit;
        m.c.edi = m.pop()?;
        m.c.esi = m.pop()?;
        m.w8(m.c.eax, hit)?;
        m.c.ebx = m.pop()?;
    }
    m.leave(0x0c)
}

fn get_aabb(pc: u32, m: &mut M) -> Step {
    match pc {
        0x2fbcc0 => {
            query_frame(m, 0x124, 0x41_311c, 0x0c)?;
            m.c.ebx = m.arg(0x10)?;
            m.set_x(0, 0);
            m.store(0x2fbd02, m.c.ebx, 0)?;
            m.store(0x2fbd05, m.c.ebx.wrapping_add(0x10), 0)?;
            m.c.edx = m.r32(m.c.esi)?;
            m.c.ecx = m.c.esi;
            m.call_at(m.c.edx.wrapping_add(0x2c), 0x2fbd10)
        }
        0x2fbd10 => {
            if !key(m) {
                return aabb_done(m);
            }
            m.c.eax = m.r32(m.c.esi)?;
            let slot = child_shape(m, m.c.eax, 0x30)?;
            m.call_at(slot, 0x2fbd24)
        }
        0x2fbd24 => {
            m.c.ecx = m.arg(0x0c)?;
            m.c.edx = m.r32(m.c.eax)?;
            m.push(m.c.ebx)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.arg(8)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.eax;
            m.call_at(m.c.edx.wrapping_add(0x18), 0x2fbd34)
        }
        0x2fbd34 => merge_child(m),
        0x2fbd41 => {
            m.c.edx = m.r32(m.c.eax)?;
            m.c.ecx = m.sp(0x10);
            m.push(m.c.ecx)?;
            m.c.ecx = m.arg(0x0c)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.arg(8)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.eax;
            m.call_at(m.c.edx.wrapping_add(0x18), 0x2fbd55)
        }
        0x2fbd55 => {
            m.load(0x2fbd55, 1, m.c.ebx)?;
            m.load(0x2fbd58, 0, m.sp(0x10))?;
            m.sse(0x2fbd5d, SseOp::MinPs, 1, 0)?;
            m.load(0x2fbd60, 0, m.sp(0x20))?;
            m.store(0x2fbd65, m.c.ebx, 1)?;
            m.load(0x2fbd68, 1, m.c.ebx.wrapping_add(0x10))?;
            m.sse(0x2fbd6c, SseOp::MaxPs, 1, 0)?;
            m.store(0x2fbd6f, m.c.ebx.wrapping_add(0x10), 1)?;
            m.c.edx = m.r32(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.call_at(m.c.edx.wrapping_add(0x30), 0x2fbd7b)
        }
        _ => {
            if key(m) {
                merge_child(m)
            } else {
                aabb_done(m)
            }
        }
    }
}

fn merge_child(m: &mut M) -> Step {
    m.c.edx = m.r32(m.c.esi)?;
    m.c.eax = m.sp(0x30);
    m.push(m.c.eax)?;
    m.push(m.c.edi)?;
    m.c.ecx = m.c.esi;
    m.call_at(m.c.edx.wrapping_add(0x34), 0x2fbd41)
}

fn aabb_done(m: &mut M) -> Step {
    close_record(m, 0x0c)?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0x0c)
}

fn maximum_projection(pc: u32, m: &mut M) -> Step {
    match pc {
        0x2fbdc0 => {
            query_frame(m, 0x114, 0x41_313c, 0x18)?;
            m.c.edx = m.r32(m.c.esi)?;
            m.c.ecx = m.c.esi;
            m.set_s(0x18, 0xff7f_ffff)?;
            m.call_at(m.c.edx.wrapping_add(0x2c), 0x2fbe0b)
        }
        0x2fbe0b => {
            if !key(m) {
                return projection_done(m);
            }
            m.c.ebx = m.arg(8)?;
            project_child(m)
        }
        0x2fbe22 => {
            m.c.edx = m.r32(m.c.eax)?;
            m.push(m.c.ebx)?;
            m.c.ecx = m.c.eax;
            m.call_at(m.c.edx.wrapping_add(0x1c), 0x2fbe2a)
        }
        0x2fbe2a => {
            let best = m.sp(0x18);
            m.x87(0x2fbe2a, &[0xd9, 0x44, 0x24, 0x18], Some(best))?;
            m.x87(0x2fbe2e, &[0xd8, 0xd9], None)?;
            m.x87(0x2fbe30, &[0xdf, 0xe0], None)?;
            m.test8((m.c.eax >> 8) & 0x41);
            if m.zf() {
                m.x87(0x2fbe3d, &[0xdd, 0xd8], None)?;
            } else {
                m.x87(0x2fbe37, &[0xd9, 0x5c, 0x24, 0x18], Some(best))?;
            }
            m.c.eax = m.r32(m.c.esi)?;
            next_key(m, 0x2fbe47)
        }
        _ => {
            if key(m) {
                project_child(m)
            } else {
                projection_done(m)
            }
        }
    }
}

fn project_child(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.esi)?;
    let slot = child_shape(m, m.c.eax, 0x20)?;
    m.call_at(slot, 0x2fbe22)
}

fn projection_done(m: &mut M) -> Step {
    m.c.ecx = m.r32(CURSOR)?;
    m.cmp(m.c.ecx, m.r32(LIMIT)?);
    if m.below() {
        m.record(0x41_22b4, 0x1c, true)?;
        m.w32(m.c.ecx.wrapping_add(4), m.c.edx)?;
        m.c.ecx = m.add(m.c.ecx, 0x0c);
        m.w32(CURSOR, m.c.ecx)?;
    }
    let best = m.sp(0x18);
    m.x87(0x2fbe78, &[0xd9, 0x44, 0x24, 0x18], Some(best))?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(4)
}

fn cast_ray_with_collector(pc: u32, m: &mut M) -> Step {
    match pc {
        0x2fbe90 => {
            query_frame(m, 0x124, 0x41_30fc, 0x18)?;
            m.c.ebx = m.arg(8)?;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(0x24))?;
            m.test(m.c.eax);
            m.c.ecx = m.c.esi;
            if m.zf() {
                m.c.edx = m.r32(m.c.esi)?;
                m.call_at(m.c.edx.wrapping_add(0x2c), 0x2fbedd)
            } else {
                m.c.eax = m.r32(m.c.esi)?;
                m.call_at(m.c.eax.wrapping_add(0x2c), 0x2fbf32)
            }
        }
        0x2fbedd | 0x2fbf24 => {
            if key(m) {
                collect_child(m)
            } else {
                collect_done(m)
            }
        }
        0x2fbef5 => {
            m.c.ecx = m.arg(0x0c)?;
            m.c.edx = m.r32(m.c.ecx.wrapping_add(8))?;
            m.set_s(0x2c, m.c.ecx)?;
            m.c.ecx = m.arg(0x10)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.sp(0x24);
            m.push(m.c.ecx)?;
            m.set_s(0x30, m.c.edx)?;
            m.set_s(0x28, m.c.eax)?;
            m.set_s(0x2c, m.c.edi)?;
            m.c.edx = m.r32(m.c.eax)?;
            m.push(m.c.ebx)?;
            m.c.ecx = m.c.eax;
            m.call_at(m.c.edx.wrapping_add(0x24), 0x2fbf1c)
        }
        0x2fbf1c => {
            m.c.edx = m.r32(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.call_at(m.c.edx.wrapping_add(0x30), 0x2fbf24)
        }
        0x2fbf32 | 0x2fbf90 => {
            if key(m) {
                test_child(m)
            } else {
                collect_done(m)
            }
        }
        0x2fbf4f => {
            let shown = m.r8(m.c.eax)?;
            sub_flags(m.c, shown, 0, 8);
            if m.zf() {
                return skip_child(m);
            }
            m.c.edx = m.r32(m.c.esi)?;
            m.c.eax = m.sp(0x30);
            m.push(m.c.eax)?;
            m.push(m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.call_at(m.c.edx.wrapping_add(0x34), 0x2fbf61)
        }
        0x2fbf61 => {
            m.c.ecx = m.arg(0x0c)?;
            m.set_s(0x2c, m.c.ecx)?;
            m.c.ecx = m.r32(m.c.ecx.wrapping_add(8))?;
            m.set_s(0x28, m.c.ecx)?;
            m.c.ecx = m.arg(0x10)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.sp(0x24);
            m.push(m.c.ecx)?;
            m.set_s(0x28, m.c.eax)?;
            m.set_s(0x2c, m.c.edi)?;
            m.c.edx = m.r32(m.c.eax)?;
            m.push(m.c.ebx)?;
            m.c.ecx = m.c.eax;
            m.call_at(m.c.edx.wrapping_add(0x24), 0x2fbf88)
        }
        _ => skip_child(m),
    }
}

fn collect_child(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.esi)?;
    let slot = child_shape(m, m.c.eax, 0x30)?;
    m.call_at(slot, 0x2fbef5)
}

fn test_child(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x24))?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.edi)?;
    m.push(m.c.esi)?;
    m.push(m.c.ebx)?;
    m.c.eax = m.sp(0x2b);
    m.push(m.c.eax)?;
    m.call_at(m.c.edx, 0x2fbf4f)
}

fn skip_child(m: &mut M) -> Step {
    m.c.edx = m.r32(m.c.esi)?;
    m.push(m.c.edi)?;
    m.c.ecx = m.c.esi;
    m.call_at(m.c.edx.wrapping_add(0x30), 0x2fbf90)
}

fn collect_done(m: &mut M) -> Step {
    close_record(m, 0x18)?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(0x0c)
}

// Phantoms.

/// `fireCollidableAdded(collidable, filtered)`, newest listener first.
fn collidable_added(pc: u32, m: &mut M) -> Step {
    if pc == 0x30af20 {
        m.sub_esp(0x10);
        m.c.eax = m.s(0x14)?;
        m.push(m.c.esi)?;
        m.set_s(8, m.c.eax)?;
        m.c.eax = (m.c.eax & !0xff) | m.r8(m.sp(0x1c))?;
        m.push(m.c.edi)?;
        m.c.edi = m.c.ecx;
        m.c.esi = m.r32(m.c.edi.wrapping_add(0x40))?;
        m.c.ecx = m.zero();
        m.test8(m.c.eax);
        m.c.ecx = u32::from(!m.zf());
        m.c.esi = m.dec(m.c.esi);
        m.w8(m.sp(0x10), m.c.eax)?;
        m.set_s(8, m.c.edi)?;
        m.c.eax = m.c.ecx;
        m.set_s(0x14, m.c.eax)?;
        if m.sf() {
            return added_done(m);
        }
    } else if !next_listener(m) {
        m.c.eax = m.s(0x14)?;
        return added_done(m);
    }
    loop {
        m.c.edx = m.r32(m.c.edi.wrapping_add(0x3c))?;
        m.c.ecx = m.r32(m.c.edx.wrapping_add(m.c.esi.wrapping_mul(4)))?;
        m.test(m.c.ecx);
        if !m.zf() {
            m.c.eax = m.r32(m.c.ecx)?;
            m.c.edx = m.sp(8);
            m.push(m.c.edx)?;
            return m.call_at(m.c.eax, 0x30af63);
        }
        if !next_listener(m) {
            m.c.eax = m.s(0x14)?;
            return added_done(m);
        }
    }
}

/// `dec esi; jns`.
fn next_listener(m: &mut M) -> bool {
    m.c.esi = m.dec(m.c.esi);
    !m.sf()
}

fn added_done(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.add_esp(0x10);
    m.ret(8)
}

fn collidable_removed(pc: u32, m: &mut M) -> Step {
    let mut more = if pc == 0x30af80 {
        m.sub_esp(0x0c);
        m.c.eax = m.s(0x10)?;
        m.push(m.c.esi)?;
        m.push(m.c.edi)?;
        m.c.edi = m.c.ecx;
        m.c.esi = m.r32(m.c.edi.wrapping_add(0x40))?;
        m.c.esi = m.dec(m.c.esi);
        m.c.ecx = (m.c.ecx & !0xff) | m.r8(m.sp(0x1c))?;
        m.set_s(0x0c, m.c.eax)?;
        m.set_s(8, m.c.edi)?;
        m.w8(m.sp(0x10), m.c.ecx)?;
        !m.sf()
    } else {
        next_listener(m)
    };
    while more {
        m.c.edx = m.r32(m.c.edi.wrapping_add(0x3c))?;
        m.c.ecx = m.r32(m.c.edx.wrapping_add(m.c.esi.wrapping_mul(4)))?;
        m.test(m.c.ecx);
        if !m.zf() {
            m.c.eax = m.r32(m.c.ecx)?;
            m.c.edx = m.sp(8);
            m.push(m.c.edx)?;
            return m.call_at(m.c.eax.wrapping_add(4), 0x30afb5);
        }
        more = next_listener(m);
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.add_esp(0x0c);
    m.ret(8)
}

/// Call the base's cinfo function on the argument, kept in EDI.
fn base_cinfo(m: &mut M, base: u32, resume: u32) -> Step {
    m.push(m.c.esi)?;
    m.push(m.c.edi)?;
    m.c.edi = m.s(0x0c)?;
    m.push(m.c.edi)?;
    m.c.esi = m.c.ecx;
    m.call(base, resume)
}

/// `movaps xmm0,[esi+from]; movaps [edi+to],xmm0` for each pair.
fn copy_rows(m: &mut M, rows: &[(u32, u32, u32, u32)]) -> Fault {
    for &(load, from, store, to) in rows {
        m.load(load, 0, m.c.esi.wrapping_add(from))?;
        m.store(store, m.c.edi.wrapping_add(to), 0)?;
    }
    Ok(())
}

fn aabb_get_cinfo(pc: u32, m: &mut M) -> Step {
    if pc == 0x30afc0 {
        return base_cinfo(m, BASE_GET_CINFO, 0x30afce);
    }
    copy_rows(
        m,
        &[
            (0x30afce, 0x60, 0x30afd2, 0x20),
            (0x30afd6, 0x70, 0x30afda, 0x30),
        ],
    )?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.ret(4)
}

fn shape_get_cinfo(pc: u32, m: &mut M) -> Step {
    if pc == 0x3126b0 {
        return base_cinfo(m, BASE_GET_CINFO, 0x3126be);
    }
    copy_rows(
        m,
        &[
            (0x3126be, 0x80, 0x3126c5, 0x20),
            (0x3126c9, 0x90, 0x3126d0, 0x30),
            (0x3126d4, 0xa0, 0x3126db, 0x40),
            (0x3126df, 0xb0, 0x3126e6, 0x50),
        ],
    )?;
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.ret(4)
}

fn aabb_update_from_cinfo(pc: u32, m: &mut M) -> Step {
    match pc {
        0x30aff0 => {
            m.align_frame()?;
            m.sub_esp(8);
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.arg(8)?;
            m.push(m.c.edi)?;
            m.c.esi = m.c.ecx;
            m.call(BASE_UPDATE, 0x30b006)
        }
        0x30b006 => {
            m.load(0x30b006, 1, m.c.edi.wrapping_add(0x20))?;
            m.load(0x30b00a, 3, m.c.esi.wrapping_add(0x60))?;
            m.load(0x30b00e, 2, ABS_MASK)?;
            m.c.eax = m.c.esi.wrapping_add(0x60);
            m.set_s(0x0c, TOLERANCE)?;
            m.load_ss(0, m.sp(0x0c))?;
            m.shuf(0, 0, 0);
            m.sse(0x30b02a, SseOp::SubPs, 3, 1)?;
            m.andps(3, 2);
            m.mov(4, 0);
            m.sse(0x30b033, SseOp::CmpPs, 4, 3)?;
            m.c.ecx = m.movmskps(4);
            m.test8(m.c.ecx & 7);
            if m.zf() {
                m.load(0x30b03f, 3, m.c.edi.wrapping_add(0x30))?;
                m.load(0x30b043, 4, m.c.esi.wrapping_add(0x70))?;
                m.sse(0x30b047, SseOp::SubPs, 4, 3)?;
                m.andps(4, 2);
                m.sse(0x30b04d, SseOp::CmpPs, 0, 4)?;
                m.c.edx = m.movmskps(0);
                m.test8(m.c.edx & 7);
                if m.zf() {
                    return update_done(m);
                }
            }
            m.store(0x30b059, m.c.eax, 1)?;
            m.load(0x30b05c, 0, m.c.edi.wrapping_add(0x30))?;
            m.push(m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.store(0x30b063, m.c.esi.wrapping_add(0x70), 0)?;
            m.call(UPDATE_BROADPHASE, 0x30b06c)
        }
        _ => update_done(m),
    }
}

fn update_done(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.leave(4)
}

fn set_aabb(_: u32, m: &mut M) -> Step {
    m.c.edx = m.s(4)?;
    m.load(0x30b084, 0, m.c.edx)?;
    m.c.eax = m.c.ecx.wrapping_add(0x60);
    m.store(0x30b08a, m.c.eax, 0)?;
    m.load(0x30b08d, 0, m.c.edx.wrapping_add(0x10))?;
    m.store(0x30b091, m.c.eax.wrapping_add(0x10), 0)?;
    m.set_s(4, m.c.eax)?;
    Ok(TransferAbi::jump(UPDATE_BROADPHASE))
}

fn calc_aabb(_: u32, m: &mut M) -> Step {
    m.load(0x30b110, 0, m.c.ecx.wrapping_add(0x60))?;
    m.c.eax = m.s(4)?;
    m.store(0x30b118, m.c.eax, 0)?;
    m.load(0x30b11b, 0, m.c.ecx.wrapping_add(0x70))?;
    m.store(0x30b11f, m.c.eax.wrapping_add(0x10), 0)?;
    m.ret(4)
}

fn remove_overlapping(pc: u32, m: &mut M) -> Step {
    if pc == 0x30b0a0 {
        m.push(m.c.ebx)?;
        m.c.ebx = m.s(8)?;
        m.push(m.c.esi)?;
        m.c.esi = m.c.ecx;
        m.c.ecx = m.r32(m.c.esi.wrapping_add(0x84))?;
        m.c.eax = m.zero();
        m.test(m.c.ecx);
        m.push(m.c.edi)?;
        let mut found = false;
        if !(m.zf() || m.less()) {
            m.c.edx = m.r32(m.c.esi.wrapping_add(0x80))?;
            loop {
                m.cmp(m.r32(m.c.edx)?, m.c.ebx);
                if m.zf() {
                    found = true;
                    break;
                }
                m.c.eax = m.inc(m.c.eax);
                m.c.edx = m.add(m.c.edx, 4);
                m.cmp(m.c.eax, m.c.ecx);
                if !m.less() {
                    break;
                }
            }
        }
        if found {
            m.c.edi = m.c.eax;
        } else {
            logic_flags(m.c, u32::MAX);
            m.c.edi = u32::MAX;
        }
        m.push(m.c.ecx)?;
        m.c.eax = m.c.esp;
        m.test(m.c.edi);
        // `setge cl`.
        m.c.ecx = (m.c.ecx & !0xff) | u32::from(!m.less());
        m.w8(m.c.eax, m.c.ecx)?;
        m.push(m.c.ebx)?;
        m.c.ecx = m.c.esi;
        return m.call(COLLIDABLE_REMOVED, 0x30b0e1);
    }
    m.test(m.c.edi);
    if !m.less() {
        m.c.eax = m.r32(m.c.esi.wrapping_add(0x84))?;
        m.c.eax = m.dec(m.c.eax);
        m.w32(m.c.esi.wrapping_add(0x84), m.c.eax)?;
        m.c.esi = m.r32(m.c.esi.wrapping_add(0x80))?;
        m.c.edx = m.r32(m.c.esi.wrapping_add(m.c.eax.wrapping_mul(4)))?;
        m.w32(m.c.esi.wrapping_add(m.c.edi.wrapping_mul(4)), m.c.edx)?;
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.ret(4)
}

fn add_overlapping(pc: u32, m: &mut M) -> Step {
    match pc {
        0x30b2a0 => {
            m.push(m.c.ecx)?;
            m.c.eax = (m.c.eax & !0xff) | m.r8(m.sp(0x0c))?;
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.c.ebx &= !0xff;
            m.zero();
            m.test8(m.c.eax);
            m.push(m.c.edi)?;
            m.c.edi = m.s(0x14)?;
            m.c.esi = m.c.ecx;
            m.w8(m.sp(0x0c), m.c.ebx)?;
            if !m.zf() {
                m.c.edx = m.r32(m.c.esi.wrapping_add(0x84))?;
                m.c.eax = m.zero();
                m.test(m.c.edx);
                if !(m.zf() || m.less()) {
                    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x80))?;
                    loop {
                        m.cmp(m.r32(m.c.ecx)?, m.c.edi);
                        if m.zf() {
                            m.c.ebx = (m.c.ebx & !0xff) | 1;
                            m.w8(m.sp(0x0c), m.c.ebx)?;
                            break;
                        }
                        m.c.eax = m.inc(m.c.eax);
                        m.c.ecx = m.add(m.c.ecx, 4);
                        m.cmp(m.c.eax, m.c.edx);
                        if !m.less() {
                            break;
                        }
                    }
                }
            }
            m.c.eax = m.s(0x0c)?;
            m.push(m.c.eax)?;
            m.push(m.c.edi)?;
            m.c.ecx = m.c.esi;
            m.call(COLLIDABLE_ADDED, 0x30b2f1)
        }
        0x30b2f1 => {
            m.test(m.c.eax);
            if !m.zf() {
                return overlapping_done(m);
            }
            m.test8(m.c.ebx);
            if !m.zf() {
                return overlapping_done(m);
            }
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x88))?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x84))?;
            m.c.esi = m.add(m.c.esi, 0x80);
            m.c.ecx = m.and(m.c.ecx, 0x7fff_ffff);
            m.cmp(m.c.eax, m.c.ecx);
            if !m.zf() {
                return append_overlapping(m);
            }
            m.push(4)?;
            m.push(m.c.esi)?;
            m.call(RESERVE_MORE, 0x30b31d)
        }
        _ => {
            m.add_esp(8);
            append_overlapping(m)
        }
    }
}

/// `inc dword ptr [a]`.
fn inc_at(m: &mut M, a: u32) -> Fault {
    let old = m.r32(a)?;
    m.w32(a, old.wrapping_add(1))?;
    m.inc(old);
    Ok(())
}

fn append_overlapping(m: &mut M) -> Step {
    m.c.edx = m.r32(m.c.esi.wrapping_add(4))?;
    m.c.eax = m.r32(m.c.esi)?;
    m.w32(m.c.eax.wrapping_add(m.c.edx.wrapping_mul(4)), m.c.edi)?;
    inc_at(m, m.c.esi.wrapping_add(4))?;
    overlapping_done(m)
}

fn overlapping_done(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.c.ecx = m.pop()?;
    m.ret(8)
}

fn add_overlap_listener(pc: u32, m: &mut M) -> Step {
    if pc == 0x315910 {
        m.c.eax = m.r32(m.c.ecx.wrapping_add(0x44))?;
        m.push(m.c.esi)?;
        m.c.esi = m.c.ecx.wrapping_add(0x3c);
        m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
        m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
        m.cmp(m.c.ecx, m.c.eax);
        if m.zf() {
            m.push(4)?;
            m.push(m.c.esi)?;
            return m.call(RESERVE_MORE, 0x31592b);
        }
    } else {
        m.add_esp(8);
    }
    m.c.ecx = m.r32(m.c.esi.wrapping_add(4))?;
    m.c.edx = m.r32(m.c.esi)?;
    m.c.eax = m.s(8)?;
    m.w32(m.c.edx.wrapping_add(m.c.ecx.wrapping_mul(4)), m.c.eax)?;
    inc_at(m, m.c.esi.wrapping_add(4))?;
    m.c.esi = m.pop()?;
    m.ret(4)
}

/// Remove the null entries of the array at EAX, keeping the order.
fn compact_listeners(_: u32, m: &mut M) -> Step {
    m.push(m.c.esi)?;
    m.c.esi = m.r32(m.c.eax.wrapping_add(4))?;
    m.c.esi = m.dec(m.c.esi);
    if !m.sf() {
        m.push(m.c.edi)?;
        loop {
            m.c.ecx = m.r32(m.c.eax)?;
            m.cmp(m.r32(m.c.ecx.wrapping_add(m.c.esi.wrapping_mul(4)))?, 0);
            if m.zf() {
                m.c.ecx = m.r32(m.c.eax.wrapping_add(4))?;
                m.c.ecx = m.dec(m.c.ecx);
                m.c.edx = m.c.ecx;
                m.cmp(m.c.esi, m.c.edx);
                m.w32(m.c.eax.wrapping_add(4), m.c.ecx)?;
                m.c.ecx = m.c.esi;
                if m.less() {
                    loop {
                        m.c.edx = m.r32(m.c.eax)?;
                        let slot = m.c.edx.wrapping_add(m.c.ecx.wrapping_mul(4));
                        m.c.edi = m.r32(slot.wrapping_add(4))?;
                        m.c.edx = slot;
                        m.w32(m.c.edx, m.c.edi)?;
                        m.c.edx = m.r32(m.c.eax.wrapping_add(4))?;
                        m.c.ecx = m.inc(m.c.ecx);
                        m.cmp(m.c.ecx, m.c.edx);
                        if !m.less() {
                            break;
                        }
                    }
                }
            }
            if !next_listener(m) {
                break;
            }
        }
        m.c.edi = m.pop()?;
    }
    m.c.esi = m.pop()?;
    m.ret(0)
}

fn shape_phantom_base(_: u32, m: &mut M) -> Step {
    m.c.edx = m.s(4)?;
    m.c.eax = m.c.ecx;
    m.w16(m.c.eax.wrapping_add(6), 1)?;
    m.w32(m.c.eax, 0x41_3790)?;
    m.c.ecx = m.zero();
    m.cmp(m.c.edx, m.c.ecx);
    let this = m.c.eax;
    let field = |offset: u32| this.wrapping_add(offset);
    m.w32(field(8), 0)?;
    m.w32(field(0x0c), m.c.edx)?;
    m.w32(field(0x14), 0)?;
    m.w32(field(0x18), 0)?;
    m.w32(field(0x10), u32::MAX)?;
    m.push(m.c.esi)?;
    m.c.esi = m.s(0x0c)?;
    m.w32(field(0x24), m.c.esi)?;
    for offset in [0x1c, 0x20, 0x28, 0x2c, 0x30, 0x34] {
        m.w32(field(offset), 0)?;
    }
    m.w32(field(0x38), 0x8000_0000)?;
    m.w32(field(0x2c), this)?;
    m.c.esi = m.pop()?;
    if !m.zf() {
        m.step_word(m.c.edx.wrapping_add(6), true)?;
    }
    m.ret(8)
}

fn aabb_construct(_: u32, m: &mut M) -> Step {
    m.c.eax = m.c.ecx;
    let this = m.c.eax;
    let field = |offset: u32| this.wrapping_add(offset);
    m.w16(field(6), 1)?;
    m.c.ecx = m.zero();
    for offset in [8, 0x0c, 0x14, 0x18] {
        m.w32(field(offset), 0)?;
    }
    m.w32(field(0x10), u32::MAX)?;
    for offset in [0x1c, 0x20, 0x28] {
        m.w32(field(offset), 0)?;
    }
    m.w32(field(0x24), 2)?;
    for offset in [0x2c, 0x30, 0x34] {
        m.w32(field(offset), 0)?;
    }
    m.c.edx = 0x8000_0000;
    for (offset, value) in [
        (0x38, m.c.edx),
        (0x3c, 0),
        (0x40, 0),
        (0x44, m.c.edx),
        (0x48, 0),
        (0x4c, 0),
        (0x50, m.c.edx),
        (0x2c, this),
        (0, 0x41_37cc),
        (0x80, 0),
        (0x84, 0),
    ] {
        m.w32(field(offset), value)?;
    }
    m.c.ecx = m.s(4)?;
    m.w32(field(0x88), m.c.edx)?;
    m.load(0x30b4ef, 0, m.c.ecx.wrapping_add(0x20))?;
    m.store(0x30b4f3, field(0x60), 0)?;
    m.load(0x30b4f7, 0, m.c.ecx.wrapping_add(0x30))?;
    m.store(0x30b4fb, field(0x70), 0)?;
    m.c.ecx = m.r32(m.c.ecx)?;
    m.w32(field(0x28), m.c.ecx)?;
    m.ret(4)
}

/// `mov ecx,[esp+chain]`, the two pops, `mov fs:[0],ecx; add esp,0x10; ret`.
fn unwind(m: &mut M, chain: u32, extra: bool) -> Step {
    m.c.ecx = m.s(chain)?;
    if extra {
        m.c.edi = m.pop()?;
    }
    m.c.esi = m.pop()?;
    m.w32(m.c.fs_base, m.c.ecx)?;
    m.add_esp(0x10);
    m.ret(0)
}

fn world_object_destruct(pc: u32, m: &mut M) -> Step {
    match pc {
        0x30b3a0 => {
            m.seh(0x37_51b3)?;
            m.push(m.c.ecx)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.set_s(8, m.c.edi)?;
            m.w32(m.c.edi, 0x41_3790)?;
            m.c.esi = m.r32(m.c.edi.wrapping_add(0x0c))?;
            m.test(m.c.esi);
            m.set_s(0x14, 1)?;
            if !m.zf() {
                m.step_word(m.c.esi.wrapping_add(6), false)?;
                let left = m.r16(m.c.esi.wrapping_add(6))?;
                sub_flags(m.c, left, 0, 16);
                if m.zf() {
                    m.push(m.c.esi)?;
                    return m.call(RELEASE_REFERENCE, 0x30b3e4);
                }
            }
            free_properties(m)
        }
        0x30b3e4 => {
            m.add_esp(4);
            m.test8(m.c.eax);
            if m.zf() {
                m.c.eax = m.r32(m.c.esi)?;
                m.push(1)?;
                m.c.ecx = m.c.esi;
                return m.call_at(m.c.eax, 0x30b3fb);
            }
            m.w16(m.c.esi.wrapping_add(6), 1)?;
            free_properties(m)
        }
        0x30b3fb => free_properties(m),
        0x30b421 => destruct_collidable(m),
        _ => unwind(m, 0x0c, true),
    }
}

/// Free the storage of the property array.
fn free_properties(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.edi.wrapping_add(0x38))?;
    m.test(m.c.eax);
    m.w8(m.sp(0x14), 0)?;
    if m.sf() {
        return destruct_collidable(m);
    }
    m.c.edx = m.r32(m.c.edi.wrapping_add(0x30))?;
    m.c.ecx = m.r32(MEMORY)?;
    m.c.esi = m.r32(m.c.ecx)?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.push(0x12)?;
    m.c.eax = m.shl(m.c.eax, 3);
    m.push(m.c.eax)?;
    m.push(m.c.edx)?;
    m.call_at(m.c.esi.wrapping_add(0x14), 0x30b421)
}

fn destruct_collidable(m: &mut M) -> Step {
    m.c.ecx = m.c.edi;
    m.set_s(0x14, u32::MAX)?;
    m.call(COLLIDABLE_DESTRUCT, 0x30b430)
}

fn aabb_destruct(pc: u32, m: &mut M) -> Step {
    match pc {
        0x30b510 => {
            m.seh(0x37_51c8)?;
            m.push(m.c.ecx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.set_s(4, m.c.esi)?;
            m.w32(m.c.esi, 0x41_37cc)?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x88))?;
            m.test(m.c.eax);
            m.set_s(0x10, 0)?;
            if m.sf() {
                return destruct_phantom(m);
            }
            m.c.edx = m.r32(m.c.esi.wrapping_add(0x80))?;
            m.c.ecx = m.r32(MEMORY)?;
            m.push(m.c.edi)?;
            m.c.edi = m.r32(m.c.ecx)?;
            m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
            m.push(0x12)?;
            m.c.eax = m.shl(m.c.eax, 2);
            m.push(m.c.eax)?;
            m.push(m.c.edx)?;
            m.call_at(m.c.edi.wrapping_add(0x14), 0x30b563)
        }
        0x30b563 => {
            m.c.edi = m.pop()?;
            destruct_phantom(m)
        }
        _ => unwind(m, 8, false),
    }
}

fn destruct_phantom(m: &mut M) -> Step {
    m.c.ecx = m.c.esi;
    m.set_s(0x10, u32::MAX)?;
    m.call(PHANTOM_DESTRUCT, 0x30b573)
}

fn phantom_destruct(pc: u32, m: &mut M) -> Step {
    match pc {
        0x315950 => {
            m.seh(0x37_5c6e)?;
            m.push(m.c.ecx)?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.push(m.c.edi)?;
            m.set_s(8, m.c.esi)?;
            m.w32(m.c.esi, 0x41_37a4)?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x4c))?;
            m.c.edi = m.c.eax.wrapping_sub(1);
            m.test(m.c.edi);
            m.set_s(0x14, 2)?;
            if m.less() {
                return free_overlap_listeners(m);
            }
            notify_listeners(m)
        }
        0x315995 => {
            m.c.edi = m.dec(m.c.edi);
            if m.sf() {
                free_overlap_listeners(m)
            } else {
                notify_listeners(m)
            }
        }
        0x3159be => free_phantom_listeners(m),
        0x3159e4 => destruct_world_object(m),
        _ => unwind(m, 0x0c, true),
    }
}

/// Tell each phantom listener, newest first.
fn notify_listeners(m: &mut M) -> Step {
    loop {
        m.c.eax = m.r32(m.c.esi.wrapping_add(0x48))?;
        m.c.ecx = m.r32(m.c.eax.wrapping_add(m.c.edi.wrapping_mul(4)))?;
        m.test(m.c.ecx);
        if !m.zf() {
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.esi)?;
            return m.call_at(m.c.edx, 0x315995);
        }
        m.c.edi = m.dec(m.c.edi);
        if m.sf() {
            return free_overlap_listeners(m);
        }
    }
}

/// Free a phantom listener array, `capacity` and `data` its fields; `None`
/// when the storage is borrowed.
fn free_listeners(
    m: &mut M,
    capacity: u32,
    data: u32,
    mark: u32,
    resume: u32,
) -> Fault<Option<TransferAbi>> {
    m.c.eax = m.r32(m.c.esi.wrapping_add(capacity))?;
    m.test(m.c.eax);
    m.w8(m.sp(0x14), mark)?;
    if m.sf() {
        return Ok(None);
    }
    m.c.edx = m.r32(m.c.esi.wrapping_add(data))?;
    m.c.ecx = m.r32(MEMORY)?;
    m.c.edi = m.r32(m.c.ecx)?;
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.push(0x12)?;
    m.c.eax = m.shl(m.c.eax, 2);
    m.push(m.c.eax)?;
    m.push(m.c.edx)?;
    Ok(Some(m.call_at(m.c.edi.wrapping_add(0x14), resume)?))
}

fn free_overlap_listeners(m: &mut M) -> Step {
    match free_listeners(m, 0x50, 0x48, 1, 0x3159be)? {
        Some(call) => Ok(call),
        None => free_phantom_listeners(m),
    }
}

fn free_phantom_listeners(m: &mut M) -> Step {
    match free_listeners(m, 0x44, 0x3c, 0, 0x3159e4)? {
        Some(call) => Ok(call),
        None => destruct_world_object(m),
    }
}

fn destruct_world_object(m: &mut M) -> Step {
    m.c.ecx = m.c.esi;
    m.set_s(0x14, u32::MAX)?;
    m.call(WORLD_OBJECT_DESTRUCT, 0x3159f3)
}

fn update_broadphase(pc: u32, m: &mut M) -> Step {
    match pc {
        0x315a10 => {
            m.c.eax = m.r32(m.c.fs_base)?;
            m.push(u32::MAX)?;
            m.push(0x37_5c90)?;
            m.push(m.c.eax)?;
            m.w32(m.c.fs_base, m.c.esp)?;
            m.sub_esp(0x2c);
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
            m.test(m.c.eax);
            if m.zf() {
                return broadphase_done(m);
            }
            m.c.eax = m.r32(m.c.eax.wrapping_add(0x238))?;
            m.push(m.c.eax)?;
            m.c.ecx = m.sp(0x20);
            m.call(HANDLE_BUFFER, 0x315a46)
        }
        0x315a46 => {
            m.c.ecx = m.r32(m.c.esi.wrapping_add(8))?;
            m.c.edx = m.r32(m.c.ecx.wrapping_add(0x238))?;
            m.push(m.c.edx)?;
            m.c.ecx = m.sp(0x0c);
            m.set_s(0x3c, 0)?;
            m.call(HANDLE_BUFFER, 0x315a61)
        }
        0x315a61 => {
            m.c.eax = m.c.esi.wrapping_add(0x0c);
            m.test(m.c.eax);
            m.w8(m.sp(0x38), 1)?;
            if m.zf() {
                m.set_s(4, 0)?;
            } else {
                m.c.ecx = m.c.esi.wrapping_add(0x1c);
                m.set_s(4, m.c.ecx)?;
            }
            m.c.edx = m.r32(m.c.esi.wrapping_add(8))?;
            m.c.ecx = m.r32(m.c.edx.wrapping_add(0xc4))?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.c.edx = m.sp(8);
            m.push(m.c.edx)?;
            m.c.edx = m.sp(0x20);
            m.push(m.c.edx)?;
            m.c.edx = m.s(0x48)?;
            m.push(1)?;
            m.push(m.c.edx)?;
            m.c.edx = m.sp(0x14);
            m.push(m.c.edx)?;
            m.call_at(m.c.eax.wrapping_add(0x14), 0x315aa2)
        }
        0x315aa2 => {
            m.c.eax = m.s(0x20)?;
            m.test(m.c.eax);
            if m.zf() {
                m.c.ecx = m.s(0x0c)?;
                m.test(m.c.ecx);
                if m.zf() {
                    return free_added(m);
                }
            }
            m.push(m.c.eax)?;
            m.c.eax = m.s(0x20)?;
            m.push(m.c.eax)?;
            m.call(PREFETCH, 0x315abd)
        }
        0x315abd => {
            m.c.ecx = m.s(0x14)?;
            m.c.edx = m.s(0x10)?;
            m.push(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.call(PREFETCH, 0x315acc)
        }
        0x315acc => {
            m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(0xd0))?;
            m.add_esp(0x10);
            m.test(m.c.ecx);
            if m.zf() {
                m.c.ecx = m.zero();
            } else {
                m.c.ecx = m.add(m.c.ecx, 8);
            }
            m.c.edx = m.s(8)?;
            m.c.eax = m.r32(m.c.eax.wrapping_add(0x138))?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.s(0x10)?;
            m.push(m.c.ecx)?;
            m.c.ecx = m.s(0x28)?;
            m.push(m.c.edx)?;
            m.c.edx = m.s(0x28)?;
            m.push(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.c.ecx = m.c.eax;
            m.call(UPDATE_AABB, 0x315b05)
        }
        0x315b05 => {
            m.c.eax = m.c.esi.wrapping_add(0x3c);
            m.call(COMPACT, 0x315b0d)
        }
        0x315b0d => free_added(m),
        0x315b1b => {
            m.c.ecx = m.sp(0x1c);
            m.set_s(0x38, u32::MAX)?;
            m.call(FREE_BUFFER, 0x315b2c)
        }
        _ => broadphase_done(m),
    }
}

fn free_added(m: &mut M) -> Step {
    m.c.ecx = m.sp(8);
    m.w8(m.sp(0x38), 0)?;
    m.call(FREE_BUFFER, 0x315b1b)
}

fn broadphase_done(m: &mut M) -> Step {
    m.c.ecx = m.s(0x30)?;
    m.c.esi = m.pop()?;
    m.w32(m.c.fs_base, m.c.ecx)?;
    m.add_esp(0x38);
    m.ret(4)
}

// Shape phantoms.

fn approximately_equal(pc: u32, m: &mut M) -> Step {
    if pc == 0x312630 {
        m.align_frame()?;
        m.sub_esp(8);
        m.c.eax = m.arg(0x10)?;
        m.push(m.c.esi)?;
        m.push(m.c.edi)?;
        m.c.edi = m.arg(0x0c)?;
        m.push(m.c.eax)?;
        m.c.esi = m.c.ecx;
        m.push(m.c.edi)?;
        m.c.ecx = m.sp(0x13);
        m.push(m.c.ecx)?;
        m.c.ecx = m.c.esi;
        return m.call(EQUAL_BASE, 0x312651);
    }
    let base = m.r8(m.c.eax)?;
    sub_flags(m.c, base, 0, 8);
    if !m.zf() {
        m.c.edx = m.arg(0x10)?;
        m.load(0x312659, 0, ABS_MASK)?;
        m.load(0x312660, 1, m.c.edi.wrapping_add(0x30))?;
        m.load(0x312664, 2, m.c.esi.wrapping_add(0x30))?;
        m.sse(0x312668, SseOp::SubPs, 2, 1)?;
        m.andps(2, 0);
        m.set_s(0x0c, m.c.edx)?;
        m.load_ss(0, m.sp(0x0c))?;
        m.shuf(0, 0, 0);
        m.sse(0x31267c, SseOp::CmpPs, 0, 2)?;
        m.c.eax = m.movmskps(0);
        m.test8(m.c.eax & 7);
        if m.zf() {
            m.c.eax = m.arg(8)?;
            m.c.ecx = (m.c.ecx & !0xff) | 1;
            m.w8(m.c.eax, m.c.ecx)?;
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            return m.leave(0x0c);
        }
    }
    m.c.eax = m.arg(8)?;
    m.c.ecx &= !0xff;
    m.zero();
    m.c.edi = m.pop()?;
    m.w8(m.c.eax, m.c.ecx)?;
    m.c.esi = m.pop()?;
    m.leave(0x0c)
}

fn set_transform(pc: u32, m: &mut M) -> Step {
    match pc {
        0x3126f0 => {
            m.align_frame()?;
            m.sub_esp(0x28);
            m.c.eax = m.arg(8)?;
            m.load(0x3126fc, 0, m.c.eax)?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.store(0x312702, m.c.esi.wrapping_add(0x80), 0)?;
            m.load(0x312709, 0, m.c.eax.wrapping_add(0x10))?;
            m.store(0x31270d, m.c.esi.wrapping_add(0x90), 0)?;
            m.load(0x312714, 0, m.c.eax.wrapping_add(0x20))?;
            m.push(m.c.edi)?;
            m.store(0x312719, m.c.esi.wrapping_add(0xa0), 0)?;
            m.load(0x312720, 0, m.c.eax.wrapping_add(0x30))?;
            m.store(0x312724, m.c.esi.wrapping_add(0xb0), 0)?;
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.c.edi = m.sp(0x10);
            m.push(m.c.edi)?;
            m.c.edi = m.r32(m.c.esi.wrapping_add(8))?;
            m.c.edi = m.r32(m.c.edi.wrapping_add(0xcc))?;
            m.c.edi = m.r32(m.c.edi.wrapping_add(8))?;
            m.push(m.c.edi)?;
            m.push(m.c.eax)?;
            m.call_at(m.c.edx.wrapping_add(0x18), 0x312746)
        }
        0x312746 => {
            m.c.eax = m.sp(0x10);
            m.push(m.c.eax)?;
            m.c.ecx = m.c.esi;
            m.call(UPDATE_BROADPHASE, 0x312752)
        }
        _ => {
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            m.leave(4)
        }
    }
}

fn shape_calc_aabb(pc: u32, m: &mut M) -> Step {
    if pc == 0x312760 {
        m.push(m.c.esi)?;
        m.c.esi = m.s(8)?;
        m.push(m.c.esi)?;
        m.c.eax = m.c.ecx;
        m.c.esi = m.r32(m.c.eax.wrapping_add(8))?;
        m.c.esi = m.r32(m.c.esi.wrapping_add(0xcc))?;
        m.c.ecx = m.r32(m.c.eax.wrapping_add(0x0c))?;
        m.c.esi = m.r32(m.c.esi.wrapping_add(8))?;
        m.c.edx = m.r32(m.c.ecx)?;
        m.push(m.c.esi)?;
        m.c.eax = m.add(m.c.eax, 0x80);
        m.push(m.c.eax)?;
        return m.call_at(m.c.edx.wrapping_add(0x18), 0x312783);
    }
    m.c.esi = m.pop()?;
    m.ret(4)
}

fn shape_update_from_cinfo(pc: u32, m: &mut M) -> Step {
    match pc {
        0x312790 => base_cinfo(m, BASE_UPDATE, 0x31279e),
        0x31279e => {
            m.push(TOLERANCE)?;
            m.c.eax = m.c.esi.wrapping_add(0x80);
            m.push(m.c.eax)?;
            m.c.ecx = m.sp(0x14);
            m.c.edi = m.add(m.c.edi, 0x20);
            m.push(m.c.ecx)?;
            m.c.ecx = m.c.edi;
            m.call(EQUAL, 0x3127b9)
        }
        0x3127b9 => {
            let equal = m.r8(m.c.eax)?;
            sub_flags(m.c, equal, 0, 8);
            if m.zf() {
                m.push(m.c.edi)?;
                m.c.ecx = m.c.esi;
                return m.call(SET_TRANSFORM, 0x3127c6);
            }
            shape_updated(m)
        }
        _ => shape_updated(m),
    }
}

fn shape_updated(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.ret(4)
}

fn shape_construct(pc: u32, m: &mut M) -> Step {
    match pc {
        0x312800 => {
            m.align_frame()?;
            m.seh(0x37_59c8)?;
            m.sub_esp(0x0c);
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.arg(8)?;
            m.c.eax = m.r32(m.c.edi.wrapping_add(4))?;
            m.push(2)?;
            m.c.esi = m.c.ecx;
            m.push(m.c.eax)?;
            m.set_s(0x14, m.c.esi)?;
            m.call(SHAPE_PHANTOM_BASE, 0x312834)
        }
        0x312834 => {
            m.c.eax = m.zero();
            m.w32(m.c.esi.wrapping_add(0x3c), m.c.eax)?;
            m.w32(m.c.esi.wrapping_add(0x40), m.c.eax)?;
            m.c.ecx = 0x8000_0000;
            m.w32(m.c.esi.wrapping_add(0x44), m.c.ecx)?;
            m.w32(m.c.esi.wrapping_add(0x48), m.c.eax)?;
            m.w32(m.c.esi.wrapping_add(0x4c), m.c.eax)?;
            m.w32(m.c.esi.wrapping_add(0x50), m.c.ecx)?;
            m.w32(m.c.esi.wrapping_add(0x2c), m.c.esi)?;
            m.w32(m.c.esi, 0x41_44fc)?;
            m.set_s(0x1c, m.c.eax)?;
            m.c.eax = m.c.esi.wrapping_add(0x60);
            m.set_x(0, 0);
            m.store(0x312860, m.c.eax, 0)?;
            m.store(0x312863, m.c.eax.wrapping_add(0x10), 0)?;
            m.c.ecx = 0x7149_f2ca;
            m.w32(m.c.eax.wrapping_add(0x0c), m.c.ecx)?;
            m.w32(m.c.eax.wrapping_add(0x1c), m.c.ecx)?;
            m.c.ecx = m.r32(m.c.edi)?;
            m.w32(m.c.esi.wrapping_add(0x28), m.c.ecx)?;
            m.w32(m.c.esi.wrapping_add(0x14), m.c.eax)?;
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.call_at(m.c.edx.wrapping_add(0x14), 0x312882)
        }
        _ => {
            m.c.ecx = m.s(0x14)?;
            m.w32(m.c.esi.wrapping_add(0x54), m.c.eax)?;
            for (load, from, store, to) in [
                (0x312889, 0x20, 0x31288d, 0x80),
                (0x312894, 0x30, 0x312898, 0x90),
                (0x31289f, 0x40, 0x3128a3, 0xa0),
                (0x3128aa, 0x50, 0x3128ae, 0xb0),
            ] {
                m.load(load, 0, m.c.edi.wrapping_add(from))?;
                m.store(store, m.c.esi.wrapping_add(to), 0)?;
            }
            m.c.edi = m.pop()?;
            m.c.eax = m.c.esi;
            m.w32(m.c.fs_base, m.c.ecx)?;
            m.c.esi = m.pop()?;
            m.leave(4)
        }
    }
}

// The broad-phase ray.

/// `castRay(input, collector)`: each overlapping shape, in its own frame.
fn phantom_cast_ray(pc: u32, m: &mut M) -> Step {
    if pc == 0x30b130 {
        m.align_frame()?;
        m.sub_esp(0x34);
        m.push(m.c.ebx)?;
        m.push(m.c.esi)?;
        m.push(m.c.edi)?;
        m.c.edi = m.arg(8)?;
        m.c.eax = m.r32(m.c.edi.wrapping_add(0x24))?;
        m.set_s(0x30, m.c.eax)?;
        m.c.eax = (m.c.eax & !0xff) | m.r8(m.c.edi.wrapping_add(0x20))?;
        m.c.edx = m.zero();
        m.test8(m.c.eax);
        m.set_s(0x34, m.c.edx)?;
        let mut group = false;
        if !m.zf() {
            m.c.eax = m.r32(m.c.ecx.wrapping_add(8))?;
            m.c.eax = m.r32(m.c.eax.wrapping_add(0xd0))?;
            m.cmp(m.c.eax, m.c.edx);
            if !m.zf() {
                m.c.eax = m.add(m.c.eax, 0x10);
                m.set_s(0x34, m.c.eax)?;
                group = true;
            }
        }
        if !group {
            m.set_s(0x34, m.c.edx)?;
        }
        m.c.eax = m.r32(m.c.ecx.wrapping_add(0x84))?;
        m.c.eax = m.dec(m.c.eax);
        m.c.esi = m.r32(m.c.ecx.wrapping_add(0x80))?;
        if m.sf() {
            return ray_done(m);
        }
        m.c.ebx = m.arg(0x0c)?;
        m.c.eax = m.inc(m.c.eax);
        m.set_s(0x0c, m.c.eax)?;
    } else if !next_collidable(m)? {
        return ray_done(m);
    }
    loop {
        m.c.eax = m.r32(m.c.esi)?;
        m.c.ecx = m.r32(m.c.eax)?;
        m.test(m.c.ecx);
        if !m.zf() {
            return cast_local(m);
        }
        if !next_collidable(m)? {
            return ray_done(m);
        }
    }
}

fn next_collidable(m: &mut M) -> Fault<bool> {
    m.c.eax = m.s(0x0c)?;
    m.c.esi = m.add(m.c.esi, 4);
    m.c.eax = m.dec(m.c.eax);
    m.set_s(0x0c, m.c.eax)?;
    Ok(!m.zf())
}

fn ray_done(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.leave(8)
}

/// Transform the ray into the collidable's frame and cast it at the shape.
fn cast_local(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.eax.wrapping_add(8))?;
    for (pc, r, offset) in [
        (0x30b197, 3, 0x40),
        (0x30b19b, 1, 0x50),
        (0x30b19f, 2, 0x20),
        (0x30b1a3, 5, 0x30),
    ] {
        m.load(pc, r, m.c.eax.wrapping_add(offset))?;
    }
    m.load(0x30b1a7, 0, m.c.edi)?;
    m.sse(0x30b1aa, SseOp::SubPs, 0, 1)?;
    m.c.eax = m.add(m.c.eax, 0x20);
    m.spread(4, 3, 3, 0x44);
    m.spread(7, 3, 3, 0xee);
    m.spread(1, 2, 5, 0x44);
    m.shuf(2, 5, 0xee);
    m.spread(5, 1, 4, 0xdd);
    m.shuf(1, 4, 0x88);
    m.spread(3, 0, 0, 0x55);
    m.sse(0x30b1db, SseOp::MulPs, 5, 3)?;
    m.shuf(2, 7, 0x88);
    m.spread(3, 0, 0, 0);
    m.sse(0x30b1e9, SseOp::MulPs, 1, 3)?;
    m.sse(0x30b1ec, SseOp::AddPs, 1, 5)?;
    m.spread(6, 0, 0, 0xaa);
    m.load(0x30b1f6, 0, m.c.edi.wrapping_add(0x10))?;
    m.sse(0x30b1fa, SseOp::MulPs, 2, 6)?;
    m.sse(0x30b1fd, SseOp::AddPs, 1, 2)?;
    m.store(0x30b200, m.sp(0x10), 1)?;
    for (pc, r, offset) in [
        (0x30b205, 3, 0x20),
        (0x30b209, 1, 0x30),
        (0x30b20d, 2, 0),
        (0x30b210, 5, 0x10),
    ] {
        m.load(pc, r, m.c.eax.wrapping_add(offset))?;
    }
    m.sse(0x30b214, SseOp::SubPs, 0, 1)?;
    m.spread(4, 3, 3, 0x44);
    m.mov(7, 3);
    m.spread(1, 2, 5, 0x44);
    m.shuf(7, 3, 0xee);
    m.shuf(2, 5, 0xee);
    m.mov(5, 1);
    m.spread(3, 0, 0, 0x55);
    m.shuf(5, 4, 0xdd);
    m.sse(0x30b23e, SseOp::MulPs, 5, 3)?;
    m.shuf(1, 4, 0x88);
    m.mov(3, 0);
    m.mov(6, 0);
    m.shuf(3, 0, 0);
    m.sse(0x30b24f, SseOp::MulPs, 1, 3)?;
    m.shuf(6, 0, 0xaa);
    m.shuf(2, 7, 0x88);
    m.sse(0x30b25a, SseOp::MulPs, 2, 6)?;
    m.sse(0x30b25d, SseOp::AddPs, 1, 5)?;
    m.sse(0x30b260, SseOp::AddPs, 1, 2)?;
    m.store(0x30b263, m.sp(0x20), 1)?;
    m.c.eax = m.r32(m.c.esi)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.ebx)?;
    m.push(m.c.eax)?;
    m.c.eax = m.sp(0x18);
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(0x24), 0x30b276)
}

// Entities.

fn entity_cinfo(pc: u32, m: &mut M) -> Step {
    if pc == 0x315be0 {
        m.push(m.c.esi)?;
        m.c.esi = m.c.ecx;
        return m.call(CINFO_BASE, 0x315be8);
    }
    m.w8(m.c.esi.wrapping_add(0x18), 1)?;
    m.w16(m.c.esi.wrapping_add(0x1a), 0xffff)?;
    m.c.eax = m.c.esi;
    m.c.esi = m.pop()?;
    m.ret(0)
}

fn entity_deleted(pc: u32, m: &mut M) -> Step {
    entity_walk(pc, m, 4, [0x315c20, 0x315c47, 0x315c77])
}

fn entity_removed(pc: u32, m: &mut M) -> Step {
    entity_walk(pc, m, 8, [0x315cb0, 0x315cd7, 0x315d07])
}

/// Tell an entity's own listeners (`+0x7c`, newest first), then its
/// activation (`+0x88`) and collision (`+0x94`) listeners, through `slot`.
fn entity_walk(pc: u32, m: &mut M, slot: u32, resumes: [u32; 3]) -> Step {
    let [first, second, third] = resumes;
    if pc != second && pc != third {
        if pc != first {
            m.push(m.c.esi)?;
            m.c.esi = m.s(8)?;
            m.push(m.c.edi)?;
            m.c.edi = m.r32(m.c.esi.wrapping_add(0x80))?;
        }
        while next_own(m) {
            m.c.eax = m.r32(m.c.esi.wrapping_add(0x7c))?;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(m.c.edi.wrapping_mul(4)))?;
            m.test(m.c.ecx);
            if !m.zf() {
                m.c.edx = m.r32(m.c.ecx)?;
                m.push(m.c.esi)?;
                return m.call_at(m.c.edx.wrapping_add(slot), first);
            }
        }
        start_forward(m, 0x88)?;
    }
    if pc != third {
        if let Some(call) = walk_forward(m, slot, 0x88, second, pc == second)? {
            return Ok(call);
        }
        start_forward(m, 0x94)?;
    }
    if let Some(call) = walk_forward(m, slot, 0x94, third, pc == third)? {
        return Ok(call);
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.ret(0)
}

/// `dec edi; jns`.
fn next_own(m: &mut M) -> bool {
    m.c.edi = m.dec(m.c.edi);
    !m.sf()
}

/// Test the count of the listeners at `+array` and start at the first.
fn start_forward(m: &mut M, array: u32) -> Fault {
    m.c.eax = m.r32(m.c.esi.wrapping_add(array + 4))?;
    m.c.edi = m.zero();
    m.test(m.c.eax);
    Ok(())
}

/// The listeners at `+array`, their count at `+array+4`, each called through
/// its sub-object at `+8`. `resumed` steps past the listener just called;
/// otherwise the flags hold the test of the count.
fn walk_forward(
    m: &mut M,
    slot: u32,
    array: u32,
    resume: u32,
    resumed: bool,
) -> Fault<Option<TransferAbi>> {
    let mut more = if resumed {
        next_forward(m, array)?
    } else {
        !(m.zf() || m.less())
    };
    while more {
        m.c.eax = m.r32(m.c.esi.wrapping_add(array))?;
        m.c.eax = m.r32(m.c.eax.wrapping_add(m.c.edi.wrapping_mul(4)))?;
        m.test(m.c.eax);
        if !m.zf() {
            m.c.edx = m.r32(m.c.eax.wrapping_add(8))?;
            m.c.ecx = m.c.eax.wrapping_add(8);
            m.push(m.c.esi)?;
            return Ok(Some(m.call_at(m.c.edx.wrapping_add(slot), resume)?));
        }
        more = next_forward(m, array)?;
    }
    Ok(None)
}

fn next_forward(m: &mut M, array: u32) -> Fault<bool> {
    m.c.eax = m.r32(m.c.esi.wrapping_add(array + 4))?;
    m.c.edi = m.inc(m.c.edi);
    m.cmp(m.c.edi, m.c.eax);
    Ok(m.less())
}

fn contact_added(pc: u32, m: &mut M) -> Step {
    contact_walk(pc, m, 0x315d20, 0, 0x315d43)
}

fn contact_removed(pc: u32, m: &mut M) -> Step {
    contact_walk(pc, m, 0x315d90, 4, 0x315db4)
}

fn contact_process(pc: u32, m: &mut M) -> Step {
    contact_walk(pc, m, 0x315e00, 8, 0x315e24)
}

/// `(entity, event)`: set the event's entity, call `slot` of each collision
/// listener, newest first, then drop the entries the calls cleared.
fn contact_walk(pc: u32, m: &mut M, entry: u32, slot: u32, resume: u32) -> Step {
    if pc == entry {
        m.push(m.c.ebx)?;
        m.c.ebx = m.s(0x0c)?;
        m.push(m.c.esi)?;
        m.c.esi = m.s(0x0c)?;
        m.push(m.c.edi)?;
        m.w32(m.c.ebx.wrapping_add(0x10), m.c.esi)?;
        m.c.edi = m.r32(m.c.esi.wrapping_add(0x64))?;
    }
    while next_own(m) {
        m.c.eax = m.r32(m.c.esi.wrapping_add(0x60))?;
        m.c.ecx = m.r32(m.c.eax.wrapping_add(m.c.edi.wrapping_mul(4)))?;
        m.test(m.c.ecx);
        if !m.zf() {
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.ebx)?;
            return m.call_at(m.c.edx.wrapping_add(slot), resume);
        }
    }
    m.c.edx = m.r32(m.c.esi.wrapping_add(0x64))?;
    m.c.edx = m.dec(m.c.edx);
    while !m.sf() {
        m.c.eax = m.r32(m.c.esi.wrapping_add(0x60))?;
        m.cmp(m.r32(m.c.eax.wrapping_add(m.c.edx.wrapping_mul(4)))?, 0);
        if m.zf() {
            m.c.ebx = m.r32(m.c.esi.wrapping_add(0x64))?;
            m.c.ebx = m.dec(m.c.ebx);
            m.c.ecx = m.c.ebx;
            m.cmp(m.c.edx, m.c.ecx);
            m.w32(m.c.esi.wrapping_add(0x64), m.c.ebx)?;
            m.c.eax = m.c.edx;
            if m.less() {
                loop {
                    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x60))?;
                    let slot = m.c.ecx.wrapping_add(m.c.eax.wrapping_mul(4));
                    m.c.edi = m.r32(slot.wrapping_add(4))?;
                    m.c.ecx = slot;
                    m.w32(m.c.ecx, m.c.edi)?;
                    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x64))?;
                    m.c.eax = m.inc(m.c.eax);
                    m.cmp(m.c.eax, m.c.ecx);
                    if !m.less() {
                        break;
                    }
                }
            }
        }
        m.c.edx = m.dec(m.c.edx);
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.ret(0)
}

#[cfg(test)]
mod tests;
