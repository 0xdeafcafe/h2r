//! Retail consumers of the channel event records. The synchronously called
//! sound, effect and biped subsystems may mutate the object and slot records.
use super::*;
use crate::light_constants::X87;
use crate::sim_physics::spatial::{finish_fpu, fp_error, load_fpu};
use crate::sim_physics::{ARITH, arithmetic, logic};

pub const GUEST_CALLS: &[u32] = &[
    0xbadc0, 0xb8d30, 0x189060, 0x176780, 0xe5040, 0x155760, 0x166cd1,
];

pub(super) const BODIES: &[Body] = &[
    body!(
        0xbf600,
        0xbf758,
        &[0xbf661, 0xbf697, 0xbf6f2, 0xbf71e, 0xbf74f],
        object_event
    ),
    body!(0x166cd1, 0x166d50, &[0x166d03, 0x166d36], weapon_event),
    body!(0x166d50, 0x166d62, &[0x166d5f], slot_callback),
    body!(0x166d62, 0x166d75, &[0x166d72], slot_callback),
];

/// World-held projection of the current dispatch record. A slot is reused at
/// each iteration of the event list. The write watch observes replacement
/// through any alias, including changes by the sound/marker consumers.
#[derive(Default)]
pub struct EventPayloads {
    watch: super::watch::Watch,
    current: Option<(u32, DecodedPayload)>,
}

#[derive(Clone, Copy)]
struct DecodedPayload {
    kind: u16,
    resource: u32,
    flags: u8,
    marker: u32,
}

impl EventPayloads {
    fn read(&mut self, plan: &mut Bus<'_>, addr: u32) -> Option<DecodedPayload> {
        let ram = plan.unstaged_read(addr, 20)?;
        let replaced = self.current.is_some_and(|(old, _)| old != addr);
        let (id, reset) = self.watch.refresh(ram, "animation-event-record", replaced);
        if !reset && let Some((_, event)) = self.current {
            return Some(event);
        }
        self.current = None;
        ram.watch_virtual_read(id, addr, 20).ok()?;
        let event = DecodedPayload {
            kind: ram.u16(addr).ok()?,
            resource: ram.u32(at(addr, 4)).ok()?,
            flags: ram.u8(at(addr, 12)).ok()?,
            marker: ram.u32(at(addr, 16)).ok()?,
        };
        self.current = Some((addr, event));
        Some(event)
    }
}

struct Payload(u32);
impl Payload {
    fn kind(
        &self,
        g: &mut Bus<'_>,
        cache: &mut Option<&mut EventPayloads>,
    ) -> Result<u16, GuestFault> {
        if let Some(event) = cache.as_deref_mut().and_then(|store| store.read(g, self.0)) {
            return Ok(event.kind);
        }
        g.u16(self.0)
    }
    fn resource(
        &self,
        g: &mut Bus<'_>,
        cache: &mut Option<&mut EventPayloads>,
    ) -> Result<u32, GuestFault> {
        if let Some(event) = cache.as_deref_mut().and_then(|store| store.read(g, self.0)) {
            return Ok(event.resource);
        }
        g.u32(at(self.0, 4))
    }
    fn flags(
        &self,
        g: &mut Bus<'_>,
        cache: &mut Option<&mut EventPayloads>,
    ) -> Result<u8, GuestFault> {
        if let Some(event) = cache.as_deref_mut().and_then(|store| store.read(g, self.0)) {
            return Ok(event.flags);
        }
        g.u8(at(self.0, 12))
    }
    fn marker(
        &self,
        g: &mut Bus<'_>,
        cache: &mut Option<&mut EventPayloads>,
    ) -> Result<u32, GuestFault> {
        if let Some(event) = cache.as_deref_mut().and_then(|store| store.read(g, self.0)) {
            return Ok(event.marker);
        }
        g.u32(at(self.0, 16))
    }
}

fn slot_callback(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    if matches!(pc, 0x166d5f | 0x166d72) {
        return g.ret(c, 12);
    }
    push(c, g, g.u32(at(c.esp, 12))?)?;
    c.eax = 0;
    logic(c, 0, 1 << 31);
    push(c, g, g.u32(at(c.esp, 8))?)?;
    if pc == 0x166d62 {
        // INC preserves the carry cleared by XOR.
        c.eax = arithmetic(c, 0, 1, false);
        return g.call(c, 0x166cd1, 0x166d72);
    }
    g.call(c, 0x166cd1, 0x166d5f)
}

fn weapon_event(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    weapon_event_with(c, g, pc, None)
}

pub(super) fn weapon_event_with(
    c: &mut CpuAbi,
    g: &mut Bus<'_>,
    pc: u32,
    mut cache: Option<&mut EventPayloads>,
) -> sim_native::Result {
    if pc == 0x166cd1 {
        push(c, g, c.esi)?;
        let seat = g.u32(at(c.esp, 8))?;
        c.esi = arithmetic(c, seat.wrapping_mul(0x20cc), g.u32(0x4e9bc8)?, false);
        push(c, g, c.edi)?;
        c.edi = c.eax;
        if c.esi != 0 {
            c.eax = g.u32(at(c.esp, 16))?;
            let event = Payload(c.eax);
            let kind = event.kind(g, &mut cache)?;
            sim_native::sub_flags(c, u32::from(kind), 1, 16);
            if kind == 1 {
                push(c, g, c.ebx)?;
                c.ebx = event.resource(g, &mut cache)?;
                if arithmetic(c, c.ebx, u32::MAX, true) != 0 {
                    c.eax = g.u32(at(c.esp, 16))?;
                    return g.call(c, 0x155760, 0x166d03);
                }
                c.ebx = pop(c, g)?;
            }
        }
    } else if pc == 0x166d03 {
        logic(c, c.eax, 1 << 31);
        let suppress = if c.eax != 0 {
            c.eax = g.u32(at(c.esp, 20))?;
            let bit = Payload(c.eax).flags(g, &mut cache)? & 8;
            logic(c, u32::from(bit), 128);
            bit != 0
        } else {
            false
        };
        if !suppress {
            c.eax = g.u32(0x4687a8)?;
            let offset = i64::from(c.edi as i32) * 0x1010;
            c.edi = offset as u32;
            c.eflags = (c.eflags & !ARITH)
                | if offset != i64::from(c.edi as i32) {
                    0x801
                } else {
                    0
                };
            c.eflags_defined = (c.eflags_defined | ARITH) & !0xd4;
            let mut x = load_fpu(c);
            X87::ok(x87::abi::ld_const(&mut x.0, 0)).map_err(fp_error)?;
            push(c, g, c.ecx)?;
            c.ecx = g.u32(0x468788)?;
            c.esi = at(at(c.edi, c.esi), 12);
            g.set_u32(c.esp, x.fstp_m32().map_err(fp_error)?)?;
            finish_fpu(c, g, x, 0x166d29, c.esp)?;
            push(c, g, u32::MAX)?;
            push(c, g, g.u32(at(c.esi, 4))?)?;
            return g.call(c, 0x189060, 0x166d36);
        }
        c.ebx = pop(c, g)?;
    } else {
        g.set_u32(at(c.esi, 0x1008), c.eax)?;
        let frame = g.u16(at(c.esi, 0x84))?;
        c.eax = (c.eax & !0xffff) | u32::from(frame);
        g.set_u16(at(c.esi, 0x100c), frame)?;
        c.ebx = pop(c, g)?;
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    g.ret(c, 8)
}

fn object_event(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    object_event_with(c, g, pc, None)
}

pub(super) fn object_event_with(
    c: &mut CpuAbi,
    g: &mut Bus<'_>,
    pc: u32,
    mut cache: Option<&mut EventPayloads>,
) -> sim_native::Result {
    let mut site = pc;
    if site == 0xbf600 {
        c.esp = arithmetic(c, c.esp, 0x70, true);
        push(c, g, c.ebx)?;
        push(c, g, c.ebp)?;
        c.ebp = g.u32(at(c.esp, 0x84))?;
        let event = Payload(c.ebp);
        let kind = event.kind(g, &mut cache)?;
        c.eax = (c.eax & !0xffff) | u32::from(kind);
        if kind == 1 && event.resource(g, &mut cache)? != u32::MAX {
            c.ecx = g.u32(0x4e0300)?;
            c.ecx = g.u32(at(c.ecx, 0x44))?;
            push(c, g, c.esi)?;
            c.esi = g.u32(at(c.esp, 0x80))?;
            c.eax = g.u32(at(c.ecx, (c.esi & 0xffff) * 12 + 8))?;
            let class = g.u8(at(c.eax, 0xaa))?;
            c.ecx = (c.ecx & !255) | u32::from(class);
            c.ebx = 1u32.wrapping_shl(u32::from(class));
            c.edx = u32::MAX;
            logic(c, c.ebx & 3, 128);
            if c.ebx & 3 != 0 {
                push(c, g, 3)?;
                c.eax = c.esi;
                return g.call(c, 0xbadc0, 0xbf661);
            }
            site = 0xbf66e;
        } else if kind == 2 && {
            c.eax = event.resource(g, &mut cache)?;
            c.eax != u32::MAX
        } {
            c.edx = g.u32(at(c.esp, 0x7c))?;
            c.xmm[0] = [0; 16];
            for arg in [0, 0, 0, c.eax] {
                push(c, g, arg)?;
            }
            c.ebx = 0;
            logic(c, 0, 1 << 31);
            return g.call(c, 0x176780, 0xbf71e);
        } else {
            c.edx = g.u32(0x4e0300)?;
            push(c, g, c.edi)?;
            c.edi = g.u32(at(c.esp, 0x80))?;
            c.ecx = (c.edi & 0xffff) * 3;
            c.eax = g.u32(at(c.edx, 0x44))?;
            let class = g.u8(at(c.eax, c.ecx * 4 + 3))?;
            c.edx = (c.edx & !255) | u32::from(class);
            logic(c, u32::from(class), 128);
            if class == 0 {
                push(c, g, c.ebp)?;
                return g.call(c, 0xe5040, 0xbf74f);
            }
            site = 0xbf74f;
        }
    }
    if site == 0xbf661 {
        c.edx = if c.eax == 0 {
            u32::MAX
        } else {
            g.u32(at(c.eax, 0x13c))?
        };
        site = 0xbf66e;
    }
    if site == 0xbf66e {
        let event = Payload(c.ebp);
        if event.flags(g, &mut cache)? & 1 == 0 && c.edx != u32::MAX {
            site = 0xbf6f2;
        } else {
            c.eax = event.marker(g, &mut cache)?;
            if !matches!(c.eax, u32::MAX | 0x0600008a) {
                push(c, g, 1)?;
                push(c, g, c.eax)?;
                push(c, g, c.esi)?;
                c.ecx &= !255;
                logic(c, 0, 128);
                c.ebx = at(c.esp, 0x18);
                return g.call(c, 0xb8d30, 0xbf697);
            }
            arithmetic(
                c,
                c.eax,
                if c.eax == u32::MAX {
                    u32::MAX
                } else {
                    0x0600008a
                },
                true,
            );
            site = 0xbf69c;
        }
    }
    if site == 0xbf697 {
        logic(c, c.eax & 0xffff, 0x8000);
        site = if c.eax as u16 == 0 { 0xbf69c } else { 0xbf6d7 };
    }
    if site == 0xbf69c {
        c.ecx = g.u32(0x468788)?;
        g.set_u16(at(c.esp, 12), 0)?;
        c.edx = g.u32(c.ecx)?;
        g.set_u32(at(c.esp, 0x38), c.edx)?;
        c.eax = g.u32(at(c.ecx, 4))?;
        c.edx = g.u32(0x4687a8)?;
        g.set_u32(at(c.esp, 0x3c), c.eax)?;
        c.ecx = g.u32(at(c.ecx, 8))?;
        g.set_u32(at(c.esp, 0x40), c.ecx)?;
        c.eax = g.u32(c.edx)?;
        g.set_u32(at(c.esp, 0x14), c.eax)?;
        c.ecx = g.u32(at(c.edx, 4))?;
        g.set_u32(at(c.esp, 0x18), c.ecx)?;
        c.edx = g.u32(at(c.edx, 8))?;
        g.set_u32(at(c.esp, 0x1c), c.edx)?;
        site = 0xbf6d7;
    }
    if site == 0xbf6d7 {
        c.eax = g.u32(at(c.esp, 12))?;
        c.ebx = Payload(c.ebp).resource(g, &mut cache)?;
        for arg in [1f32.to_bits(), c.eax, c.esi] {
            push(c, g, arg)?;
        }
        c.eax = at(c.esp, 0x20);
        c.ecx = at(c.esp, 0x44);
        return g.call(c, 0x189060, 0xbf6f2);
    }
    match site {
        0xbf6f2 => c.esi = pop(c, g)?,
        0xbf74f => c.edi = pop(c, g)?,
        0xbf71e => {}
        _ => unreachable!("object event selector"),
    }
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = arithmetic(c, c.esp, 0x70, false);
    g.ret(c, 12)
}
