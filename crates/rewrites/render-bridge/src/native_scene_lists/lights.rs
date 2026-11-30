//! The seams of the light leaves: each reads the guest function's
//! registers and stack, calls the leaf in `engine::render::light_gather`
//! (docs/rewrites/native-render/lighting/native-light-gather.md, slice L1) and publishes its
//! writes.

use super::*;
use engine::light_constants::Fpu;
use engine::render::light_gather::{self as gather, extra_caster, geometry, visible};

pub(super) const LIGHTS: u32 = engine::render::light::ARRAY_POINTER;
pub(super) const LIGHT_BYTES: u32 = engine::render::light::RECORD_SIZE as u32;
pub(super) const LIGHT_EPOCH: u32 = 0x004e_0308;
pub(super) use visible::{MIN_DEPTH, PIXEL_SCALE, PROJECTION_DEPTH, SIZE_FACTOR};

impl From<gather::Refusal> for Refusal {
    fn from(r: gather::Refusal) -> Self {
        match r {
            gather::Refusal::Memory => Self::Memory,
            gather::Refusal::Layout => Self::Layout,
            gather::Refusal::Unsupported => Self::Unsupported(UnsupportedRefusal::LightGather),
            gather::Refusal::Residency => Self::Residency,
        }
    }
}

impl Output {
    fn writes(&mut self, writes: gather::Writes) {
        for w in writes {
            self.array(w.addr, w.bytes);
        }
    }
}

pub(super) fn pool(m: &dyn GuestMemory) -> Result<Pool> {
    Pool::read(m, ptr(m, LIGHTS)?, LIGHT_BYTES)
}

pub(super) fn root_owner(m: &dyn GuestMemory, owner: u32) -> Result<u32> {
    Ok(visible::root_owner(m, owner)?)
}

pub(super) fn candidate_eligible(
    m: &dyn GuestMemory,
    light: u32,
    definition: u32,
    flags: u32,
) -> Result<bool> {
    Ok(visible::candidate_eligible(m, light, definition, flags)?)
}

fn read_visible(m: &dyn GuestMemory, cpu: &CpuAbi) -> Result<Output> {
    let output_addr = stack(m, cpu, 4)?;
    let list = visible::list(
        m,
        output_addr,
        Fpu {
            mxcsr: cpu.mxcsr,
            x87_control: cpu.x87.control,
        },
    )?;
    let mut out = Output::default();
    out.writes(list.writes);
    out.eax = Some(list.count);
    Ok(out)
}

pub(super) fn visible(m: &dyn GuestMemory, cpu: &CpuAbi) -> (SceneList, Result<Output>) {
    (SceneList::VisibleLights, read_visible(m, cpu))
}

pub(super) fn geometry(m: &dyn GuestMemory, cpu: &CpuAbi) -> (SceneList, Result<Output>) {
    (SceneList::LightGeometry, geometry_flags(m, cpu))
}

pub(super) fn extra_caster(m: &dyn GuestMemory, cpu: &CpuAbi) -> (SceneList, Result<Output>) {
    (SceneList::LightExtraCaster, extra_caster_list(m, cpu))
}

fn extra_caster_list(m: &dyn GuestMemory, cpu: &CpuAbi) -> Result<Output> {
    let vis = if cpu.ecx == NONE {
        0
    } else {
        stack(m, cpu, 4)?
    };
    let mut out = Output::default();
    out.writes(extra_caster::list(m, cpu.eax as u8, cpu.ecx, vis)?);
    Ok(out)
}

fn geometry_flags(m: &dyn GuestMemory, cpu: &CpuAbi) -> Result<Output> {
    let args = geometry::Arguments {
        light: cpu.eax,
        definition: cpu.ecx,
        vis: cpu.esi,
        owner: stack(m, cpu, 4)?,
        root: stack(m, cpu, 8)?,
        point: stack(m, cpu, 12)?,
        shadow: stack(m, cpu, 16)?,
    };
    let mut out = Output::default();
    out.writes(geometry::flags(m, args)?);
    Ok(out)
}
