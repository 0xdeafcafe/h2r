//! Resolve an action or overlay through the named state hierarchy, then request its
//! clip and the resources for the requested and selected states.
use super::{path::ANY, *};

pub(super) const ENTRY: u32 = 0x1dbc80;
pub(super) const FIND_RECORD: u32 = 0x1dd560;
pub(super) const REQUEST: u32 = 0x1236f0;
const PRELOAD: u32 = 0x1dd9d0;
const AFTER_PATH: u32 = 0x1dbcfa;
const AFTER_OVERLAY: u32 = 0x1dbd17;
const AFTER_PRELOAD: u32 = 0x1dbd78;

/// The two retail bodies have identical instruction layouts. Only the
/// block inside the weapon type differs (actions +4, overlays +12).
#[derive(Clone, Copy)]
pub(super) enum Lookup {
    Action,
    Overlay,
}

impl Lookup {
    const fn site(self, overlay: u32) -> u32 {
        match self {
            Self::Action => overlay - (ENTRY - 0x1db170),
            Self::Overlay => overlay,
        }
    }
    fn block_offset(self) -> u32 {
        match self {
            Self::Action => 4,
            Self::Overlay => 12,
        }
    }
}

#[derive(Clone, Copy)]
enum ResourceRegisters {
    Edx,
    Ecx,
    Eax,
}

use ResourceRegisters::*;

/// The image unrolls the same five dependency paths for each of these
/// passes. Only the ABI's return selectors and scratch registers vary.
#[derive(Clone, Copy)]
enum Pass {
    Requested,
    InheritedRequested,
    Selected,
    InheritedSelected,
}

#[derive(Clone, Copy)]
struct DependencyPath {
    sites: [u32; 4],
    registers: ResourceRegisters,
}

const PATHS: [[DependencyPath; 5]; 4] = [
    [
        path([0x1dbd8c, 0x1dbda0, 0x1dbdb4, 0x1dbde3], Edx),
        path([0x1dbdfd, 0x1dbe11, 0x1dbe25, 0x1dbe54], Ecx),
        path([0x1dbe6d, 0x1dbe81, 0x1dbe95, 0x1dbec4], Ecx),
        path([0x1dbedd, 0x1dbef1, 0x1dbf05, 0x1dbf34], Edx),
        path([0x1dbf51, 0x1dbf67, 0x1dbf7b, 0x1dbfb1], Eax),
    ],
    [
        path([0x1dc012, 0x1dc026, 0x1dc03a, 0x1dc070], Edx),
        path([0x1dc085, 0x1dc099, 0x1dc0ad, 0x1dc0e0], Ecx),
        path([0x1dc0f5, 0x1dc109, 0x1dc11d, 0x1dc150], Ecx),
        path([0x1dc165, 0x1dc179, 0x1dc18d, 0x1dc1c0], Edx),
        path([0x1dc1d5, 0x1dc1e9, 0x1dc1fd, 0x1dc230], Edx),
    ],
    [
        path([0x1dc278, 0x1dc28c, 0x1dc2a0, 0x1dc2d0], Ecx),
        path([0x1dc2e5, 0x1dc2f9, 0x1dc30d, 0x1dc340], Ecx),
        path([0x1dc355, 0x1dc369, 0x1dc37d, 0x1dc3b0], Ecx),
        path([0x1dc3c5, 0x1dc3d9, 0x1dc3ed, 0x1dc420], Edx),
        path([0x1dc441, 0x1dc457, 0x1dc46b, 0x1dc4a1], Eax),
    ],
    [
        path([0x1dc502, 0x1dc516, 0x1dc52a, 0x1dc560], Edx),
        path([0x1dc575, 0x1dc589, 0x1dc59d, 0x1dc5d0], Ecx),
        path([0x1dc5e5, 0x1dc5f9, 0x1dc60d, 0x1dc640], Ecx),
        path([0x1dc655, 0x1dc669, 0x1dc67d, 0x1dc6b0], Edx),
        path([0x1dc6c5, 0x1dc6d9, 0x1dc6ed, 0x1dc720], Edx),
    ],
];

const fn path(sites: [u32; 4], registers: ResourceRegisters) -> DependencyPath {
    DependencyPath { sites, registers }
}

pub(super) const SITES: &[u32] = &sites(Lookup::Overlay);
pub(super) const ACTION_SITES: &[u32] = &sites(Lookup::Action);

const fn sites(lookup: Lookup) -> [u32; 83] {
    let mut sites = [0; 83];
    sites[0] = lookup.site(AFTER_PATH);
    sites[1] = lookup.site(AFTER_OVERLAY);
    sites[2] = lookup.site(AFTER_PRELOAD);
    let mut n = 0;
    while n < 80 {
        sites[n + 3] = lookup.site(PATHS[n / 20][n / 4 % 5].sites[n % 4]);
        n += 1;
    }
    sites
}

const PASSES: [Pass; 4] = [
    Pass::Requested,
    Pass::InheritedRequested,
    Pass::Selected,
    Pass::InheritedSelected,
];

#[derive(Clone, Copy)]
struct Dependencies {
    lookup: Lookup,
    pass: Pass,
    variant: usize,
}

impl Dependencies {
    fn row(self) -> DependencyPath {
        PATHS[self.pass as usize][self.variant]
    }

    fn child_names(self) -> (u32, u32) {
        match self.pass {
            Pass::Requested | Pass::InheritedRequested => (0x4c, 0x50),
            Pass::Selected | Pass::InheritedSelected => (0x14, 0x18),
        }
    }

    fn start(self, c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
        let base = match self.pass {
            Pass::Requested if self.variant == 0 => {
                c.ebp = g.u32(at(c.esp, 0x48))?;
                c.eax = at(c.ebx, 0x34);
                c.eax
            }
            Pass::Selected if self.variant == 0 => {
                c.ebp = g.u32(at(c.esp, 0x10))?;
                c.ecx = g.u32(at(c.esp, 0x54))?;
                c.ecx
            }
            Pass::Requested | Pass::Selected => {
                let base = g.u32(at(c.esp, 0x54))?;
                match (self.pass, self.variant) {
                    (Pass::Requested, 1 | 4) | (Pass::Selected, 4) => c.eax = base,
                    _ => c.edx = base,
                }
                base
            }
            Pass::InheritedRequested | Pass::InheritedSelected => c.ebp,
        };
        let name = match (self.pass, self.variant) {
            (Pass::Requested | Pass::Selected, 0..=3) => c.ebp,
            (Pass::InheritedRequested | Pass::InheritedSelected, 0..=3) => {
                let offset = if matches!(self.pass, Pass::InheritedRequested) {
                    0x48
                } else {
                    0x10
                };
                let name = g.u32(at(c.esp, offset))?;
                if self.variant < 2 {
                    c.eax = name;
                } else {
                    c.edx = name;
                }
                name
            }
            (_, 4) => ANY,
            _ => unreachable!("dependency path variant"),
        };
        push(c, g, 0x14)?;
        push(c, g, name)?;
        let base = if matches!(
            self.pass,
            Pass::InheritedRequested | Pass::InheritedSelected
        ) && self.variant == 0
        {
            c.ebp = at(c.ebx, 0x34);
            c.ebp
        } else {
            base
        };
        push(c, g, base)?;
        if matches!(self.pass, Pass::Requested) && self.variant == 0 {
            g.set_u32(at(c.esp, 0x60), base)?;
        }
        g.call(c, FIND_RECORD, self.lookup.site(self.row().sites[0]))
    }

    fn find_child(self, c: &mut CpuAbi, g: &mut Bus<'_>, component: usize) -> sim_native::Result {
        let (class, kind) = self.child_names();
        let wildcard = if component == 1 {
            self.variant >= 2
        } else {
            matches!(self.variant, 1 | 3 | 4)
        };
        let name = if wildcard {
            ANY
        } else {
            let name = g.u32(at(c.esp, if component == 1 { class } else { kind }))?;
            let in_edx = match self.pass {
                Pass::Requested | Pass::InheritedRequested | Pass::InheritedSelected => {
                    component == 2 && self.variant == 0
                }
                Pass::Selected => component == 1 && self.variant == 0,
            };
            if in_edx {
                c.edx = name;
            } else {
                c.ecx = name;
            }
            name
        };
        push(c, g, if component == 1 { 0x14 } else { 0x34 })?;
        push(c, g, name)?;
        c.eax = arithmetic(c, c.eax, 4, false);
        push(c, g, c.eax)?;
        g.call(
            c,
            FIND_RECORD,
            self.lookup.site(self.row().sites[component]),
        )
    }

    fn resume(self, c: &mut CpuAbi, g: &mut Bus<'_>, stage: usize) -> sim_native::Result {
        let local_any = self.variant == 4 && matches!(self.pass, Pass::Requested | Pass::Selected);
        if stage < 3 {
            if local_any {
                if stage == 0 {
                    c.ebp = 0;
                    logic(c, 0, 1 << 31);
                }
                sub_flags(c, c.eax, c.ebp, 32);
            } else {
                logic(c, c.eax, 1 << 31);
            }
            if stage == 2 {
                c.esi = c.eax;
            }
            if c.eax == 0 {
                return self.next(c, g);
            }
            if stage < 2 {
                return self.find_child(c, g, stage + 1);
            }
            c.eax = g.u32(at(c.esi, 0x24))?;
            c.edi = 0;
            if local_any {
                sub_flags(c, c.eax, c.ebp, 32);
            } else {
                logic(c, c.eax, 1 << 31);
            }
            if c.eax as i32 <= 0 {
                return self.next(c, g);
            }
        }
        let mut after_request = stage == 3;
        loop {
            if after_request {
                c.eax = g.u32(at(c.esi, 0x24))?;
                c.edi = c.edi.wrapping_add(1);
                sub_flags(c, c.edi, c.eax, 32);
                if (c.edi as i32) >= (c.eax as i32) {
                    return self.next(c, g);
                }
            }
            if self.resource(c, g)? {
                return g.call(c, REQUEST, self.lookup.site(self.row().sites[3]));
            }
            after_request = true;
        }
    }

    fn resource(self, c: &mut CpuAbi, g: &Bus<'_>) -> Result<bool, GuestFault> {
        let list = g.u32(at(c.esi, 0x28))?;
        let index = g.u32(at(list, c.edi.wrapping_mul(4)))?;
        let scaled = index.wrapping_mul(5);
        let records = g.u32(at(c.ebx, 0xb0))?;
        let record = at(records, scaled.wrapping_mul(4));
        match self.row().registers {
            Edx => {
                c.ecx = scaled;
                c.edx = records;
            }
            Ecx => {
                c.ecx = records;
                c.edx = list;
            }
            Eax => {
                c.ecx = list;
                c.edx = scaled;
            }
        }
        c.eax = record;
        let queued = g.u8(at(record, 0x10))?;
        logic(c, queued.into(), 0x80);
        c.ecx = byte(c.ecx, if queued == 0 { 0 } else { 1 });
        Ok(queued != 0)
    }

    fn next(self, c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
        if self.variant < 4 {
            return Self {
                variant: self.variant + 1,
                ..self
            }
            .start(c, g);
        }
        let (index_slot, offset_slot) = match self.pass {
            Pass::Requested | Pass::InheritedRequested => (0x58, 0x5c),
            Pass::Selected | Pass::InheritedSelected => (0x4c, 0x48),
        };
        let local = matches!(self.pass, Pass::Requested | Pass::Selected);
        let inherited_pass = match self.pass {
            Pass::Requested | Pass::InheritedRequested => Pass::InheritedRequested,
            Pass::Selected | Pass::InheritedSelected => Pass::InheritedSelected,
        };
        if local {
            c.eax = g.u32(at(c.ebx, 0x4c))?;
            sub_flags(c, c.eax, c.ebp, 32);
            g.set_u32(at(c.esp, index_slot), c.ebp)?;
            if (c.eax as i32) > (c.ebp as i32) {
                g.set_u32(at(c.esp, offset_slot), c.ebp)?;
                return self.inherited(c, g, inherited_pass, index_slot, offset_slot);
            }
        } else {
            c.ecx = g.u32(at(c.esp, index_slot))?;
            c.esi = g.u32(at(c.esp, offset_slot))?;
            let graph = g.u32(at(c.esp, 0x40))?;
            c.eax = g.u32(at(graph, 0x4c))?;
            c.ecx = c.ecx.wrapping_add(1);
            c.esi = c.esi.wrapping_add(0x20);
            sub_flags(c, c.ecx, c.eax, 32);
            g.set_u32(at(c.esp, index_slot), c.ecx)?;
            g.set_u32(at(c.esp, offset_slot), c.esi)?;
            if (c.ecx as i32) < (c.eax as i32) {
                return self.inherited(c, g, inherited_pass, index_slot, offset_slot);
            }
        }
        match self.pass {
            Pass::InheritedRequested => {
                c.ebx = g.u32(at(c.esp, 0x40))?;
                Self {
                    pass: Pass::Selected,
                    variant: 0,
                    ..self
                }
                .start(c, g)
            }
            Pass::Requested => Self {
                pass: Pass::Selected,
                variant: 0,
                ..self
            }
            .start(c, g),
            Pass::Selected => {
                c.edx = g.u32(at(c.esp, 0x1c))?;
                finish(c, g, c.edx)
            }
            Pass::InheritedSelected => {
                c.ecx = g.u32(at(c.esp, 0x1c))?;
                finish(c, g, c.ecx)
            }
        }
    }

    fn inherited(
        self,
        c: &mut CpuAbi,
        g: &mut Bus<'_>,
        pass: Pass,
        index_slot: u32,
        offset_slot: u32,
    ) -> sim_native::Result {
        c.ecx = g.u32(at(c.esp, index_slot))?;
        c.ebx = 0;
        sub_flags(c, c.ecx, c.eax, 32);
        if (c.ecx as i32) < (c.eax as i32) {
            c.ecx = g.u32(at(c.esp, 0x40))?;
            let parents = g.u32(at(c.ecx, 0x50))?;
            let offset = g.u32(at(c.esp, offset_slot))?;
            let parent = arithmetic(c, parents, offset, false);
            c.eax = g.u32(at(parent, 4))?;
            sub_flags(c, c.eax, u32::MAX, 32);
            if c.eax != u32::MAX {
                c.edx = g.u32(TAG_ENTRIES.base)?;
                c.eax = (c.eax & 0xffff) << 4;
                logic(c, c.eax, 1 << 31);
                c.eflags_defined &= !0x800;
                c.ebx = g.u32(at(at(c.eax, c.edx), 8))?;
            }
        }
        Self {
            pass,
            variant: 0,
            ..self
        }
        .start(c, g)
    }
}

fn finish(c: &mut CpuAbi, g: &mut Bus<'_>, clip: u32) -> sim_native::Result {
    c.eax = g.u32(at(c.esp, 0x44))?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.edi = pop(c, g)?;
    g.set_u32(c.eax, clip)?;
    c.ebp = pop(c, g)?;
    c.esp = arithmetic(c, c.esp, 0x2c, false);
    g.ret(c, 0x20)
}

fn next_type(lookup: Lookup, c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
    c.ecx = at(c.esp, 0x14);
    c.edx = at(c.esp, 0x10);
    push(c, g, c.ecx)?;
    c.esi = at(c.esp, 0x24);
    c.ebx = at(c.esp, 0x1c);
    push(c, g, c.edx)?;
    g.call(c, super::path::ENTRY, lookup.site(AFTER_PATH))
}

pub(super) fn run(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    run_lookup(Lookup::Overlay, c, g, pc)
}

pub(super) fn action(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    run_lookup(Lookup::Action, c, g, pc)
}

fn run_lookup(lookup: Lookup, c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    let pc = ENTRY + (pc - lookup.site(ENTRY));
    match pc {
        ENTRY => {
            c.esp = arithmetic(c, c.esp, 0x2c, true);
            c.edx = g.u32(at(c.esp, 0x3c))?;
            push(c, g, c.ebp)?;
            c.ebp = g.u32(at(c.esp, 0x48))?;
            c.ecx = u32::MAX;
            sub_flags(c, c.edx, c.ecx, 32);
            push(c, g, c.edi)?;
            c.edi = c.eax;
            c.eax = g.u32(at(c.esp, 0x3c))?;
            for offset in [0x14, 0x16] {
                g.set_u16(at(c.esp, offset), u16::MAX)?;
            }
            if c.edx == u32::MAX {
                c.ecx = g.u32(at(c.esp, 0x14))?;
                c.edi = pop(c, g)?;
                g.set_u32(c.eax, c.ecx)?;
                c.ebp = pop(c, g)?;
                c.esp = arithmetic(c, c.esp, 0x2c, false);
                return g.ret(c, 0x20);
            }

            c.ecx = g.u32(at(c.esp, 0x40))?;
            for offset in [8, 0xc, 0x10] {
                g.set_u32(at(c.esp, offset), u32::MAX)?;
            }
            c.eax = g.u32(at(c.esp, 0x38))?;
            g.set_u32(at(c.esp, 0x18), c.eax)?;
            logic(c, 0, 1 << 31);
            for offset in [0x28, 0x2c, 0x30] {
                g.set_u32(at(c.esp, offset), 0)?;
            }
            c.eax = g.u32(at(c.esp, 0x48))?;
            push(c, g, c.ebx)?;
            push(c, g, c.esi)?;
            for (offset, name) in [(0x24, c.ecx), (0x28, c.edx), (0x2c, c.eax)] {
                g.set_u32(at(c.esp, offset), name)?;
            }
            next_type(lookup, c, g)
        }
        AFTER_PATH | AFTER_OVERLAY => {
            if pc == AFTER_PATH {
                c.esi = u32::MAX;
                logic(c, c.eax, 1 << 31);
                if c.eax != 0 {
                    push(c, g, 8)?;
                    push(c, g, c.edi)?;
                    c.eax = arithmetic(c, c.eax, lookup.block_offset(), false);
                    push(c, g, c.eax)?;
                    for offset in [0x60, 0x62] {
                        g.set_u16(at(c.esp, offset), u16::MAX)?;
                    }
                    return g.call(c, FIND_RECORD, lookup.site(AFTER_OVERLAY));
                }
                c.ecx = g.u32(at(c.esp, 0x1c))?;
            } else {
                logic(c, c.eax, 1 << 31);
                if c.eax != 0 {
                    c.eax = g.u32(at(c.eax, 4))?;
                    g.set_u32(at(c.esp, 0x54), c.eax)?;
                }
                c.ecx = g.u32(at(c.esp, 0x54))?;
                let clip = ClipRef(c.ecx);
                c.eax = clip.index().into();
                sub_flags(c, c.eax, c.esi, 16);
                g.set_u32(at(c.esp, 0x1c), clip.0)?;
                if clip.index() == c.esi as u16 {
                    return next_type(lookup, c, g);
                }
            }
            logic(c, c.ebp, 1 << 31);
            if c.ebp != 0 {
                c.eax = g.u32(at(c.esp, 0x10))?;
                g.set_u32(c.ebp, c.eax)?;
            }
            for (output, name) in [(0x58, 0x14), (0x5c, 0x18)] {
                c.eax = g.u32(at(c.esp, output))?;
                logic(c, c.eax, 1 << 31);
                if c.eax != 0 {
                    c.edx = g.u32(at(c.esp, name))?;
                    g.set_u32(c.eax, c.edx)?;
                }
            }
            let index = g.u16(at(c.esp, 0x1e))?;
            sub_flags(c, index.into(), c.esi, 16);
            if index == c.esi as u16 {
                return finish(c, g, c.ecx);
            }
            c.ebx = g.u32(at(c.esp, 0x40))?;
            push(c, g, c.ecx)?;
            c.edx = c.ebx;
            g.call(c, PRELOAD, lookup.site(AFTER_PRELOAD))
        }
        AFTER_PRELOAD => Dependencies {
            lookup,
            pass: Pass::Requested,
            variant: 0,
        }
        .start(c, g),
        _ => {
            for pass in PASSES {
                for (variant, row) in PATHS[pass as usize].iter().enumerate() {
                    if let Some(stage) = row.sites.iter().position(|&site| site == pc) {
                        return Dependencies {
                            lookup,
                            pass,
                            variant,
                        }
                        .resume(c, g, stage);
                    }
                }
            }
            Err(bad(pc))
        }
    }
}
