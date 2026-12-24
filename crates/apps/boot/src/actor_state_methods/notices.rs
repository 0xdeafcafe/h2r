//! Remove stale references before notifying each layer of the actor's
//! behavior stack. A callback can change the stack depth.
use super::*;

#[derive(Clone, Copy)]
enum Notice {
    Actor,
    Object,
    Prop,
    Positions,
}

impl Notice {
    fn layer(self, c: &CpuAbi) -> u32 {
        match self {
            Self::Actor => c.esi,
            Self::Prop => c.ebp,
            _ => c.edi,
        }
    }
    fn set_layer(self, c: &mut CpuAbi, i: u32) {
        match self {
            Self::Actor => c.esi = i,
            Self::Prop => c.ebp = i,
            _ => c.edi = i,
        }
    }
    fn record(self, c: &CpuAbi) -> u32 {
        match self {
            Self::Actor | Self::Prop => c.edi,
            _ => c.esi,
        }
    }
    fn callback(self) -> (u32, u32) {
        match self {
            Self::Actor => (0x24, 0x1e17b4),
            Self::Object => (0x2c, 0x1e18d4),
            Self::Prop => (0x28, 0x1e22b4),
            Self::Positions => (0x34, 0x1e23a4),
        }
    }
}

fn notify(c: &mut CpuAbi, m: &mut Guest, notice: Notice, resuming: bool) -> Step {
    let (field, resume) = notice.callback();
    let actor = notice.record(c);
    let mut next = resuming;
    loop {
        let i = if next {
            notice.layer(c).wrapping_add(1)
        } else {
            0
        };
        notice.set_layer(c, i);
        let last = word(m, actor.wrapping_add(0x190))?;
        if next {
            cmp16(c, i as u16, last);
        } else {
            cmp16(c, last, 0);
        }
        if (i as i16) > last as i16 {
            break;
        }
        // Four inline records and the final dispatch-only layer.
        if i > 4 {
            return Err(invalid(actor.wrapping_add(0x190)));
        }
        next = true;
        let slot = actor.wrapping_add(0x90 + i * 64);
        let id = signed_word(m, slot)?;
        if !matches!(notice, Notice::Positions) {
            c.edx = id;
        }
        c.eax = slot;
        c.ecx = m.u32(0x46eeb8u32.wrapping_add(id.wrapping_mul(4)))?;
        c.ecx = m.u32(c.ecx.wrapping_add(field))?;
        logic_flags(c, c.ecx);
        if c.ecx == 0 {
            continue;
        }
        let (handle, argument) = match notice {
            Notice::Positions => (c.ebp, c.ebx),
            Notice::Prop => (c.ebx, c.esi),
            _ => (c.ebx, c.ebp),
        };
        c.edx = u32::from(i >= 4);
        cmp16(c, i as u16, 4);
        push(c, m, argument)?;
        c.edx = c.edx.wrapping_sub(1);
        c.eax &= c.edx;
        logic_flags(c, c.eax);
        push(c, m, c.eax)?;
        push(c, m, handle)?;
        return m.call(c, c.ecx, resume);
    }
    if matches!(notice, Notice::Object) {
        push(c, m, c.ebp)?;
        c.eax = c.ebx;
        return m.call(c, 0x25aa10, 0x1e18e6);
    }
    finish(c, m, if matches!(notice, Notice::Prop) { 0 } else { 4 })
}

fn finish(c: &mut CpuAbi, m: &Guest, n: u32) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.ret(c, n)
}

fn begin(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.eax = m.u32(ACTORS)?;
    c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
    push(c, m, c.ebp)?;
    c.ebp = arg(c, m, 8)?;
    push(c, m, c.esi)?;
    Ok(())
}

pub(super) fn handle_deleted_actor(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1e1740 {
        begin(c, m)?;
        push(c, m, c.edi)?;
        c.edi = offset(c, c.ebx);
        c.eax = m.u32(c.edi.wrapping_add(c.ecx).wrapping_add(0x3cc))?;
        c.edi = c.edi.wrapping_add(c.ecx);
        cmp(c, c.eax, c.ebp);
        if c.eax == c.ebp {
            m.set_u32(c.edi.wrapping_add(0x3cc), NONE)?;
        }
    }
    notify(c, m, Notice::Actor, pc == 0x1e17b4)
}

fn forget(m: &mut Guest, at: u32, deleted: u32) -> Result<bool, GuestFault> {
    let held = m.u32(at)? == deleted;
    if held {
        m.set_u32(at, NONE)?;
    }
    Ok(held)
}

pub(super) fn handle_deleted_object(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1e18e6 {
        return finish(c, m, 4);
    }
    if pc == 0x1e17d0 {
        begin(c, m)?;
        c.esi = offset(c, c.ebx);
        c.eax = m.u32(c.esi.wrapping_add(c.ecx).wrapping_add(0x26c))?;
        c.esi = add(c, c.esi, c.ecx);
        push(c, m, c.edi)?;
        c.edi = NONE;
        let a = c.esi;
        if c.eax == c.ebp {
            m.set_u32(a.wrapping_add(0x26c), NONE)?;
            m.set_u8(a.wrapping_add(0x266), 0)?;
            m.set_u8(a.wrapping_add(0x267), 0)?;
            set_word(m, a.wrapping_add(0x270), 0)?;
        }
        if forget(m, a.wrapping_add(0x274), c.ebp)? {
            m.set_u8(a.wrapping_add(0x268), 0)?;
        }
        if forget(m, a.wrapping_add(0x5ac), c.ebp)? {
            set_word(m, a.wrapping_add(0x5b0), 0xffff)?;
        }
        forget(m, a.wrapping_add(0x348), c.ebp)?;
        if forget(m, a.wrapping_add(0x300), c.ebp)? {
            set_word(m, a.wrapping_add(0x304), 0)?;
        }
        for field in [0x2e8, 0x7e4] {
            forget(m, a.wrapping_add(field), c.ebp)?;
        }
        let target = m.u32(a.wrapping_add(0x3f8))?;
        cmp(c, target, c.ebp);
        if target == c.ebp {
            c.eax = c.ebx;
            return m.call(c, 0x26def0, 0x1e1894);
        }
    }
    notify(c, m, Notice::Object, pc == 0x1e18d4)
}

pub(super) fn flush_prop(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1e2150 {
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = offset(c, c.ebx);
        c.esi = c.eax;
        c.eax = m.u32(ACTORS)?;
        c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
        c.eax = m.u32(c.edi.wrapping_add(c.ecx).wrapping_add(0x338))?;
        c.edi = c.edi.wrapping_add(c.ecx);
        c.ecx = NONE;
        let a = c.edi;
        if c.eax == c.esi {
            m.set_u32(a.wrapping_add(0x338), NONE)?;
        }
        for field in [0x32c, 0x344] {
            forget(m, a.wrapping_add(field), c.esi)?;
        }
        if forget(m, a.wrapping_add(0x368), c.esi)? {
            set_word(m, a.wrapping_add(0x358), 0)?;
        }
        c.eax = 1;
        if word(m, a.wrapping_add(0x722))? == 1 && forget(m, a.wrapping_add(0x724), c.esi)? {
            set_word(m, a.wrapping_add(0x722), 0)?;
        }
        for field in [0x7e0, 0x3b4] {
            forget(m, a.wrapping_add(field), c.esi)?;
        }
        if word(m, a.wrapping_add(0x4ac))? == 7 && m.u32(a.wrapping_add(0x4b8))? == c.esi {
            set_word(m, a.wrapping_add(0x4ac), 0)?;
            m.set_u32(a.wrapping_add(0x4e4), NONE)?;
        }
        for field in [0x688, 0x6a0, 0x6b0] {
            if word(m, a.wrapping_add(field))? == 1 {
                forget(m, a.wrapping_add(field + 4), c.esi)?;
            }
        }
        low(&mut c.eax, m.u8(a.wrapping_add(7))?);
        test_byte(c, c.eax as u8);
        if c.eax as u8 != 0 {
            c.eax = m.u32(a.wrapping_add(0x1c))?;
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                return m.call(c, 0x28fd90, 0x1e226e);
            }
        }
    }
    notify(c, m, Notice::Prop, pc == 0x1e22b4)
}

pub(super) fn flush_position_indices(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1e22d0 {
        begin(c, m)?;
        c.esi = offset(c, c.ebp);
        push(c, m, c.edi)?;
        c.esi = add(c, c.esi, c.ecx);
        c.ecx = m.u32(0x470fa0)?;
        push(c, m, c.ecx)?;
        push(c, m, c.ebp)?;
        return m.call(c, 0x2628f0, 0x1e22fc);
    }
    if pc == 0x1e22fc {
        let kind = word(m, c.esi.wrapping_add(0x4ac))?;
        low_word(&mut c.eax, kind);
        c.edi = 0x8000;
        if (4..=6).contains(&kind) {
            test_byte(c, c.ebx as u8);
            let mut clear = c.ebx as u8 == 0;
            if !clear {
                let bits = word(m, c.esi.wrapping_add(0x4ba))? & 0x8000;
                logic_flags(c, bits as i16 as u32);
                clear = bits != 0;
            }
            if clear {
                c.eax = c.ebp;
                return m.call(c, 0x1f86a0, 0x1e232e);
            }
        }
    }
    if pc != 0x1e23a4 {
        c.eax = c.esi.wrapping_add(0x402);
        c.ecx = 4;
        while c.ecx != 0 {
            if c.ebx as u8 == 0 || word(m, c.eax.wrapping_add(2))? & c.edi as u16 != 0 {
                c.edx = m.u32(0x470fa0)?;
                m.set_u32(c.eax, c.edx)?;
            }
            c.eax = c.eax.wrapping_add(6);
            c.ecx -= 1;
        }
    }
    notify(c, m, Notice::Positions, pc == 0x1e23a4)
}
