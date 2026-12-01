//! Submit a BSP decal decorator at its sorted layer-15 dispatch position.

use std::sync::{Arc, Mutex};

use frame_scene::decorator::DecalDecorator;
use guest_layout::{memory::GuestMemory, points};
use hooks::{BuildError, Builder, Feature, Manifest};
use scene_extract::GuestRead;
use scene_extract::layout::decorators::read_decal;

pub const ID: &str = "native-decal-decorators";
pub const SWITCH: &str = "impl.render.native-decal-decorators";
const ARG_BYTES: u32 = 0x1c;

pub fn on(switches: &hooks::Switches) -> bool {
    switches.feature(SWITCH, true)
}

pub trait Host: Send + Sync {
    fn draw(&self, mem: &dyn GuestMemory, item: &DecalDecorator) -> Result<(), String>;
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);

pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

struct ReadMemory<'a>(&'a dyn GuestMemory);

impl GuestRead for ReadMemory<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

fn read_call(mem: &dyn GuestMemory, esp: u32) -> Result<(DecalDecorator, Option<(u32, u32)>), String> {
    let arg = |n: u32| mem.u32(esp + 4 + 4 * n).map_err(|_| "unread stack");
    let layer = u8::try_from(arg(3)?).map_err(|_| "layer")?;
    if layer != native_render::layer_items::TRANSPARENT_LAYER {
        return Err(format!("unexpected layer {layer}"));
    }
    let entry = arg(6)?;
    if mem.u8(entry + 4).map_err(|_| "unread implementation")? != 0 {
        return Err("nonzero shader implementation".into());
    }
    let variant = u8::try_from(arg(2)?).map_err(|_| "shader detail level")?;
    let pass = u8::try_from(arg(4)?).map_err(|_| "shader pass")?;
    read_decal(&ReadMemory(mem), arg(0)?, variant, layer, pass, arg(5)?)
        .map_err(|why| format!("placement: {why:?}"))
}

pub struct NativeDecalDecorators;

impl Feature for NativeDecalDecorators {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "BSP decal decorators in the native sorted layer").always_on()
            .doc("docs/graphics/retire-d3d-decal-decorators.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        if !on(b.switches()) {
            return Ok(());
        }
        b.raw()
            .implement(
                &points::DECAL_DECORATOR_DRAW,
                "native_decal_decorators",
                |cpu, ctx, addr| {
                    assert_eq!(addr, points::DECAL_DECORATOR_DRAW.base, "decal decorator entry");
                    let rt = Arc::clone(ctx.runtime());
                    let mut mem = rt.memory();
                    let (item, stamp) = read_call(&*mem, cpu.esp)
                        .unwrap_or_else(|why| panic!("decal decorators: {why}"));
                    if let Some((address, value)) = stamp {
                        mem.set_u32(address, value)?;
                    }
                    if !item.vertices.is_empty() {
                        // No host when native rendering is off (headless): nothing draws.
                        let host = HOST.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        if let Some(Err(why)) = host.map(|h| h.draw(&*mem, &item)) {
                            crate::gap::once(format_args!("decal decorators: placement {}: {why}", item.placement));
                        }
                    }
                    mem.ret(cpu, ARG_BYTES)
                },
            )
            .context_only().replaces_guest();
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
