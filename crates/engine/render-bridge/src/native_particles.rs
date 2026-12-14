//! Particle submission walk, on with the native renderer
//! (`impl.render.native`). The helper's parents still run: especially the
//! state updates in `0x00174420`.
//! A host may replace only the helper's single, fully captured draw, after
//! every target copy is prepared. It must preserve attribute carry/state.

use std::sync::{Arc, Mutex};

use hooks::{BuildError, Builder, Feature, Flow, Manifest};
use guest_layout::memory::GuestMemory;

pub const ID: &str = "native-particles";

/// Refusal lines printed per kind before they go quiet.
pub(crate) const LOG_LIMIT: u64 = 8;

pub use guest_layout::points::scene_effects::{
    EFFECT_END as DYNAMIC_END, EFFECT_PUBLISH as DYNAMIC_PUBLISH, EFFECT_QUAD_READY as DYNAMIC_QUAD_READY,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Producer {
    Particle,
    Dynamic,
    Immediate(native_render::effect_immediate::Site),
}

pub fn on(_: &hooks::Switches) -> bool {
    true
}

pub trait Host: Send + Sync {
    /// The dynamic upload `0x0004b220`'s call whose frame is at `esp`: an
    /// effect quad at `EFFECT_QUAD_READY` (`data` `None`, its vertices are
    /// the call's context), a contrail at `EFFECT_PUBLISH` (`data` its
    /// generated stream). True: the host made the draw and the helper
    /// returns without running the guest's.
    fn try_dynamic(&self, _mem: &mut dyn GuestMemory, _esp: u32, _data: Option<u32>) -> bool { false }
    /// Makes the Rust material of the setup of `kind` running now
    /// (`effect_materials`): `Ok` holds it as the state the device's
    /// supplied draw takes, for `try_dynamic` to draw the setup's draws
    /// from; `Err` names the cause it cannot be made, which
    /// panics (the guest's setup never runs).
    fn material_cut(&self, _mem: &mut dyn GuestMemory, _kind: crate::effect_materials::Kind) -> Result<(), &'static str> {
        Err("no_host")
    }

    /// Decodes the image `image` of the bitmap tag `bitmap` from the
    /// running map and registers it with the effect stage
    /// (`native_render::effect_bitmaps`), for a billboard
    /// (`native_billboards`) to sample; `Err` names the cause.
    fn register_bitmap(&self, _mem: &dyn GuestMemory, _bitmap: u32, _image: i16) -> Result<(), &'static str> {
        Err("no_host")
    }
    /// The name of the bitmap tag `bitmap` in the running map, for a log
    /// line; none when the host cannot tell.
    fn bitmap_name(&self, _bitmap: u32) -> Option<String> { None }
    fn publish(&self, mem: &mut dyn GuestMemory, producer: Producer, data: u32);
    fn finish(&self, mem: &mut dyn GuestMemory, producer: Producer);
}

pub(crate) static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);

pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

fn boundary(mem: &mut dyn GuestMemory, producer: Producer, data: Option<u32>) {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(h) = host {
        if let Some(data) = data {
            h.publish(mem, producer, data);
        } else {
            h.finish(mem, producer);
        }
    }
}

/// The host's draw of a dynamic upload Rust staged in place of the
/// guest's `0x0004b220` (`crate::one_frame::effects`): `frame` holds the
/// call as the helper's frame does (the return address, then its five
/// stack arguments), `data` the builder's generated stream. Whether the
/// host made the draw; false with no host.
pub(crate) fn draw_staged(mem: &mut dyn GuestMemory, frame: u32, data: u32) -> bool {
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    host.is_some_and(|h| h.try_dynamic(mem, frame, Some(data)))
}

struct DynamicTail {
    edi: u32,
    esi: u32,
    ebx: u32,
    return_slot: u32,
}

fn walk_dynamic(mem: &mut dyn GuestMemory, esp: u32, data: Option<u32>) -> Option<DynamicTail> {
    let return_slot = esp.checked_add(12)?;
    let tail = DynamicTail {
        edi: mem.u32(esp).ok()?,
        esi: mem.u32(esp + 4).ok()?,
        ebx: mem.u32(esp + 8).ok()?,
        return_slot,
    };
    let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    host.try_dynamic(mem, return_slot, data).then_some(tail)
}

fn return_dynamic(c: &mut hooks::Call<'_>, tail: DynamicTail) -> Result<Flow, runtime::GuestFault> {
    c.cpu.edi = tail.edi;
    c.cpu.esi = tail.esi;
    c.cpu.ebx = tail.ebx;
    c.cpu.esp = tail.return_slot;
    c.cpu.eax = u32::MAX;
    c.ret(20).map(Flow::Return)
}

pub struct NativeParticles;
impl Feature for NativeParticles {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            ID,
            "Native dynamic particle submissions; guest updates preserved",
        ).always_on()
        .doc("docs/engine/native-render/objects/native-particles.md")
    }
    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        if !on(b.switches()) {
            return Ok(());
        }
        b.raw().before(&DYNAMIC_QUAD_READY, "native_effects_walk_quad", |c| {
            let rt = Arc::clone(c.ctx.runtime());
            let tail = walk_dynamic(&mut *rt.memory(), c.cpu.esp, None);
            match tail {
                Some(tail) => return_dynamic(c, tail),
                None => Ok(Flow::Continue),
            }
        }).context_only().optional();
        b.raw()
            .before(&DYNAMIC_PUBLISH, "native_particles_dynamic_publish", |c| {
                let rt = Arc::clone(c.ctx.runtime());
                let mut mem = rt.memory();
                let data = c.cpu.esi;
                if let Some(tail) = walk_dynamic(&mut *mem, c.cpu.esp, Some(data)) {
                    drop(mem);
                    return return_dynamic(c, tail);
                }
                boundary(&mut *mem, Producer::Dynamic, Some(data));
                Ok(Flow::Continue)
            })
            .context_only()
            .optional();
        b.raw()
            .observe_before(&DYNAMIC_END, "native_particles_end", |o| {
                let mut mem = o.guest();
                boundary(&mut *mem, Producer::Dynamic, None);
            })
            .context_only()
            .optional();
        crate::effect_materials::build(b);
        crate::native_particle_walk::build(b);
        crate::cut::build(b);
        crate::native_effects::build(b);
        crate::native_billboards::build(b);
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}
