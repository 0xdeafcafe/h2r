//! Traverse the element's frame, sound and effect lists over [low, high).
//! Each callback gets its own record in the suspended guest frame.
use super::*;

fn reload_interval(c: &mut CpuAbi, g: &impl Memory) -> Checked<()> {
    scalar(c, 2, g.u32(at(c.esp, 0x48))?);
    scalar(c, 1, g.u32(at(c.esp, 0x44))?);
    Ok(())
}

#[derive(Clone, Copy)]
struct EventFrame(i16);

impl EventFrame {
    fn in_window(self, c: &mut CpuAbi, g: &mut impl Memory, local: u32) -> Checked<bool> {
        c.ecx = self.0 as u32;
        cvt(c, 0, c.ecx);
        let frame = bits(c, 0);
        let lower = g.u32(at(c.esp, 0x10))?;
        // The frame spill precedes the upper-bound read, which can alias it.
        let flags = simd::comiss(&mut c.mxcsr, frame, lower).expect("masked SSE");
        g.set_u32(at(c.esp, local), frame)?;
        if flags & 1 != 0 {
            return Ok(false);
        }
        scalar(c, 3, g.u32(at(c.esp, 0x14))?);
        Ok(above(c, bits(c, 3), frame))
    }
}

#[derive(Clone, Copy)]
struct ClipEvent {
    record: u32,
    frame: EventFrame,
}

impl ClipEvent {
    fn read(g: &impl Memory, records: u32, index: i32, stride: u32) -> Checked<Self> {
        let record = at(records, (index as u32).wrapping_mul(stride));
        Ok(Self {
            record,
            frame: EventFrame(g.u16(at(record, 2))? as i16),
        })
    }

    fn id(self, g: &impl Memory) -> Checked<i16> {
        Ok(g.u16(self.record)? as i16)
    }
}

fn frame_event(c: &mut CpuAbi, g: &mut impl Memory, index: i32) -> Checked<bool> {
    c.ecx = g.u32(at(c.esp, 0x3c))?;
    c.edx = g.u32(at(c.ecx, 0x50))?;
    let event = ClipEvent::read(g, c.edx, index, 4)?;
    c.eax = event.record;
    c.edx = w16(c.edx, event.frame.0 as u16);
    if !event.frame.in_window(c, g, 0x18)? {
        return Ok(false);
    }
    c.ecx = event.id(g)? as u32;
    c.ebp = g.u32(at(c.esp, 12))? | 1u32.wrapping_shl(c.ecx);
    g.set_u32(at(c.esp, 12), c.ebp)?;
    if c.ebx == 0 {
        return Ok(false);
    }
    c.eax = 0;
    logic(c, 0, 1 << 31);
    g.set_u32(at(c.esp, 0x28), c.ecx)?;
    c.ecx = at(c.esp, 0x20);
    g.set_u16(at(c.esp, 0x22), c.edx as u16)?;
    c.edx = g.u32(at(c.esp, 0x18))?;
    push(c, g, c.ecx)?;
    g.set_u16(at(c.esp, 0x24), 0)?;
    g.set_u32(at(c.esp, 0x30), 0)?;
    c.eax = g.u32(at(c.esp, 0x50))?;
    push(c, g, c.edx)?;
    push(c, g, c.eax)?;
    g.set_u32(at(c.esp, 0x30), u32::MAX)?;
    let name = g.u32(0x1c7519)?;
    g.set_u32(at(c.esp, 0x3c), name)?;
    Ok(true)
}

#[derive(Clone, Copy)]
enum ResourceKind {
    Sound,
    Effect,
}

impl ResourceKind {
    fn offsets(self) -> (u32, u32, u32) {
        match self {
            Self::Sound => (0x58, 0x18, 8),
            Self::Effect => (0x60, 0x20, 4),
        }
    }
}

#[derive(Clone, Copy)]
struct ResourceFlags(u16);

impl ResourceFlags {
    fn object_requirements(self) -> impl Iterator<Item = u32> {
        [(2, 0x2000), (4, 0x1000)]
            .into_iter()
            .filter_map(move |(flag, required)| (self.0 & flag != 0).then_some(required))
    }

    fn skip_descending(&self) -> bool {
        self.0 & 16 != 0
    }

    fn skip_ascending(&self) -> bool {
        self.0 & 32 != 0
    }
}

/// Both resource event lists filter the graph reference by its direction
/// and object flags. They write different payloads for the callback.
fn resource_event(
    c: &mut CpuAbi,
    g: &mut impl Memory,
    kind: ResourceKind,
    index: i32,
) -> Checked<bool> {
    let sound = matches!(kind, ResourceKind::Sound);
    let local = if sound { 0x18 } else { 0x1c };
    let (list_offset, refs_offset, stride) = kind.offsets();
    c.edx = g.u32(at(c.esp, 0x3c))?;
    c.eax = g.u32(at(c.edx, list_offset))?;
    let event = ClipEvent::read(g, c.eax, index, stride)?;
    let frame = event.frame.0 as u16;
    if sound {
        c.edi = w16(c.edi, frame);
        c.esi = event.record;
    } else {
        c.esi = w16(c.esi, frame);
        c.eax = event.record;
    }
    if !event.frame.in_window(c, g, local)? {
        return Ok(false);
    }
    let reference = event.id(g)?;
    c.eax = w16(c.eax, reference as u16);
    if reference == -1 {
        return Ok(false);
    }
    c.edx = (reference as u32).wrapping_mul(3);
    c.eax = g.u32(at(c.esp, 0x38))?;
    c.ecx = g.u32(at(c.eax, refs_offset))?;
    c.eax = at(c.ecx, c.edx.wrapping_mul(4));
    if c.eax == 0 {
        return Ok(false);
    }
    c.edx = g.u32(at(c.eax, 4))?;
    if c.edx == u32::MAX || (sound && c.ebx == 0) {
        return Ok(false);
    }
    let flags = g.u16(at(c.eax, 8))?;
    c.eax = w16(c.eax, flags);
    let flags = ResourceFlags(flags);
    for require in flags.object_requirements() {
        c.ecx = g.u32(at(c.esp, 0x40))?;
        if c.ecx & require == 0 {
            return Ok(false);
        }
    }
    c.ecx = w8(c.ecx, 1);
    if flags.skip_descending() && above(c, bits(c, 1), bits(c, 2)) {
        c.ecx = w8(c.ecx, 0);
    }
    if flags.skip_ascending() && above(c, bits(c, 2), bits(c, 1)) {
        return Ok(false);
    }
    if c.ecx as u8 == 0 || c.ebx == 0 {
        return Ok(false);
    }
    logic(
        c,
        if sound { 1 } else { c.ebx },
        if sound { 128 } else { 1 << 31 },
    );
    if sound {
        g.set_u32(at(c.esp, 0x24), c.edx)?;
        c.edx = g.u32(at(c.esi, 4))?;
        c.eax &= 0xffff;
        c.ecx = at(c.esp, 0x20);
        g.set_u32(at(c.esp, 0x30), c.edx)?;
        c.edx = g.u32(at(c.esp, 0x18))?;
        push(c, g, c.ecx)?;
        g.set_u32(at(c.esp, 0x30), c.eax)?;
        c.eax = g.u32(at(c.esp, 0x50))?;
        push(c, g, c.edx)?;
        push(c, g, c.eax)?;
    } else {
        c.ecx = g.u32(at(c.esp, 0x1c))?;
        g.set_u32(at(c.esp, 0x24), c.edx)?;
        c.edx = c.eax & 0xffff;
        c.eax = at(c.esp, 0x20);
        push(c, g, c.eax)?;
        g.set_u32(at(c.esp, 0x30), c.edx)?;
        c.edx = g.u32(at(c.esp, 0x50))?;
        push(c, g, c.ecx)?;
        push(c, g, c.edx)?;
    }
    g.set_u16(at(c.esp, 0x2c), if sound { 1 } else { 2 })?;
    g.set_u32(at(c.esp, 0x34), u32::MAX)?;
    g.set_u16(at(c.esp, 0x2e), frame)?;
    if !sound {
        let name = g.u32(0x1c775e)?;
        g.set_u32(at(c.esp, 0x3c), name)?;
    }
    Ok(true)
}

#[derive(Clone, Copy)]
enum EventList {
    Frames,
    Resources(ResourceKind),
}

impl EventList {
    fn enabled(self, flags: u32) -> bool {
        let disabled_bit = match self {
            Self::Frames => 0x80,
            Self::Resources(ResourceKind::Sound) => 0x100,
            Self::Resources(ResourceKind::Effect) => 0x200,
        };
        flags & disabled_bit == 0
    }

    fn resume(self) -> u32 {
        match self {
            Self::Frames => 0x1c751f,
            Self::Resources(ResourceKind::Sound) => 0x1c7643,
            Self::Resources(ResourceKind::Effect) => 0x1c7764,
        }
    }

    fn cursor(self, c: &mut CpuAbi) -> &mut u32 {
        match self {
            Self::Frames => &mut c.esi,
            Self::Resources(ResourceKind::Sound) => &mut c.ebp,
            Self::Resources(ResourceKind::Effect) => &mut c.edi,
        }
    }

    fn scan(self, c: &mut CpuAbi, g: &mut Bus<'_>, mut count: i32) -> Checked<Option<TransferAbi>> {
        let mut index = *self.cursor(c) as i32;
        while index < count {
            let dispatch = match self {
                Self::Frames => frame_event(c, g, index)?,
                Self::Resources(kind) => resource_event(c, g, kind, index)?,
            };
            if dispatch {
                return g.call(c, c.ebx, self.resume()).map(Some);
            }
            if matches!(self, Self::Resources(ResourceKind::Sound)) {
                c.eax = g.u32(at(c.esp, 28))?;
                count = c.eax as i32;
            }
            index = index.wrapping_add(1);
            *self.cursor(c) = index as u32;
        }
        Ok(None)
    }
}

pub(super) fn run(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> Transfer {
    let frames = EventList::Frames;
    let sounds = EventList::Resources(ResourceKind::Sound);
    let effects = EventList::Resources(ResourceKind::Effect);
    if pc == 0x1c7450 {
        c.esp = c.esp.wrapping_sub(40);
        scalar(c, 2, g.u32(at(c.esp, 0x3c))?);
        scalar(c, 1, g.u32(at(c.esp, 0x38))?);
        push(c, g, c.ebp)?;
        push(c, g, c.esi)?;
        c.esi = 0;
        let a = bits(c, 1);
        let b = bits(c, 2);
        let descending = above(c, a, b);
        push(c, g, c.edi)?;
        g.set_u32(at(c.esp, 12), 0)?;
        g.set_u32(at(c.esp, 16), b)?;
        if !descending {
            g.set_u32(at(c.esp, 16), a)?;
        }
        let descending = above(c, a, b);
        g.set_u32(at(c.esp, 20), a)?;
        if !descending {
            g.set_u32(at(c.esp, 20), b)?;
        }
        c.eax = w8(c.eax, g.u8(at(c.esp, 0x40))?);
        if frames.enabled(c.eax) {
            c.eax = g.u32(at(c.esp, 0x3c))?;
            c.edi = g.u32(at(c.eax, 0x4c))?;
        }
    } else {
        reload_interval(c, g)?;
    }

    if pc == 0x1c751f || (pc == 0x1c7450 && frames.enabled(g.u8(at(c.esp, 0x40))?.into())) {
        if pc == 0x1c751f {
            c.esi = c.esi.wrapping_add(1);
        }
        if let Some(call) = frames.scan(c, g, c.edi as i32)? {
            return Ok(call);
        }
    }
    if pc != 0x1c7764 {
        let sound_count = if pc == 0x1c7643 {
            c.eax = g.u32(at(c.esp, 28))?;
            c.ebp = c.ebp.wrapping_add(1);
            Some(c.eax)
        } else {
            c.eax = g.u32(at(c.esp, 0x40))?;
            if sounds.enabled(c.eax) {
                c.ecx = g.u32(at(c.esp, 0x3c))?;
                c.eax = g.u32(at(c.ecx, 0x54))?;
                c.ebp = 0;
                g.set_u32(at(c.esp, 28), c.eax)?;
                Some(c.eax)
            } else {
                None
            }
        };
        if let Some(count) = sound_count {
            if let Some(call) = sounds.scan(c, g, count as i32)? {
                return Ok(call);
            }
        }
    }
    let scan_effects = if pc == 0x1c7764 {
        c.edi = c.edi.wrapping_add(1);
        true
    } else {
        c.eax = g.u32(at(c.esp, 0x40))?;
        if effects.enabled(c.eax) {
            c.ecx = g.u32(at(c.esp, 0x3c))?;
            c.ebp = g.u32(at(c.ecx, 0x5c))?;
            c.edi = 0;
            true
        } else {
            false
        }
    };
    if scan_effects {
        if let Some(call) = effects.scan(c, g, c.ebp as i32)? {
            return Ok(call);
        }
    }
    c.eax = g.u32(at(c.esp, 12))?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    add_sp(c, 40);
    g.ret(c, 24)
}
